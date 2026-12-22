//! areyto's packet captures: pcap and pcapng files as items.
//!
//! [`Pcap`] is a content type. It recognises a capture by its magic bytes, groups ring-buffer
//! files (`<name>_<n>_<time>.pcapng`) into a capture session, and probes a capture with a walk
//! over its block headers: link types, interfaces, packet count, and first and last packet
//! times. It does not dissect packets; an enricher does.
//!
//! A capture is untrusted input: the walk reads through a buffer of [`walk::BUFFER`] bytes and
//! refuses a block larger than it.

#![forbid(unsafe_code)]

pub mod flow;
pub mod slice;
pub use areyto_kit::capture as walk;

extern crate alloc;

use alloc::collections::BTreeSet;

use areyto_api::facets::FacetDef;
use areyto_api::facets::Selector;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, Timestamp, ToValue};
use areyto_api::kinds::content_type::{
    ContentTypeInfo, ItemKindInfo, Probe, Probed, Recognition, SelectorDef,
};
use areyto_api::models::{GroupKey, IconRef, ItemRecord, OwnRows, RecordDecl};
use areyto_api::shape::{self, Position, SetRef, Shape, StreamShape, Track};
use areyto_api::time::TimeValue;
use areyto_api::{ByteStream, ContentType, error, formats, names};
use areyto_kit::{Memory, Reader};

/// This content type's id.
pub const ID: &str = "pcap";

/// The item kinds.
pub mod kind {
    /// One capture file.
    pub const CAPTURE: &str = "capture";
    /// The files of one ring buffer, in order.
    pub const CAPTURE_SESSION: &str = "capture_session";
    /// A flow derived from a capture.
    pub const FLOW: &str = "flow";
}

/// The facets a probe fills.
pub mod facet {
    /// The link types of the capture's interfaces (`ethernet`, `linux_sll`, ...).
    pub const LINK_TYPE: &str = "link_type";
    /// Packets in the capture, over every interface.
    pub const PACKETS: &str = "packets";
    /// Interfaces the capture declares.
    pub const INTERFACES: &str = "interfaces";
}

/// The name of the content type's own table, one [`CaptureFile`] row per probed capture.
pub const FILE_RECORD: &str = "file";

/// A probed capture's row in the content type's table: its file format, and its link types, packet count
/// and interface count as facet values of the item, each kept once. Each interface's link is also a track
/// of the item's stream shape, and its first and last packet times the item's time.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct CaptureFile {
    /// `pcapng`, or `pcap` for the legacy format.
    pub format: String,
    /// The link types of its interfaces, each once: the `link_type` facet.
    #[map(default)]
    #[schema(annotate("x-facet", "link_type"))]
    pub link_type: Vec<String>,
    /// Packets over every interface: the `packets` facet.
    #[schema(annotate("x-facet", "packets"))]
    pub packets: Option<u64>,
    /// Interfaces it declares: the `interfaces` facet.
    #[schema(annotate("x-facet", "interfaces"))]
    pub interfaces: Option<u64>,
}

impl CaptureFile {
    /// The declaration of the table, as the content type's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<CaptureFile>(FILE_RECORD)
            .map_err(|e| error::bad_value(&format!("the file table: {e:?}")))?;
        Ok(decl.title("Capture file"))
    }
}

/// Packet captures, as a content type.
#[derive(Debug, Clone, Default, Provider)]
#[provider(
    ContentType,
    crate = ::areyto_api::guatiao,
    id = "areyto_content_pcap",
    name = "Packet captures"
)]
pub struct Pcap;

fn source() -> String {
    names::source::of(names::source::TYPE, ID)
}

fn capture_shape(
    tracks: Vec<Track>,
    start_wall: Option<Timestamp>,
    duration_ms: Option<u64>,
) -> Shape {
    Shape {
        stream: Some(StreamShape {
            tracks,
            clock: shape::clock::WALL.to_string(),
            start_wall,
            duration_ms,
        }),
        ..Shape::new(shape::temporality::RECORDED, shape::structure::STREAM)
    }
}

fn item_kind(id: &str, title: &str, card: &str, shape: Shape) -> ItemKindInfo {
    ItemKindInfo {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(IconRef::symbol(id)),
        card: Some(card.to_string()),
        shape,
        ..ItemKindInfo::default()
    }
}

/// A ring-buffer file name: `<name>_<5 digits>_<14 digits>.<ext>`, answering the name and the
/// file's number.
fn ring_file(name: &str) -> Option<(&str, u64)> {
    let (stem, _) = name.rsplit_once('.')?;
    let (rest, time) = stem.rsplit_once('_')?;
    let (prefix, number) = rest.rsplit_once('_')?;
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    if prefix.is_empty() || !digits(number, 5) || !digits(time, 14) {
        return None;
    }
    Some((prefix, number.parse().ok()?))
}

fn timestamp((seconds, nanos): (i64, u32)) -> Result<Timestamp, ProviderError> {
    Timestamp::from_unix(seconds, nanos).map_err(|_| error::bad_value("a packet time out of range"))
}

/// Why a walk stopped, as a refusal.
fn stopped(stop: walk::Stop) -> ProviderError {
    match stop {
        walk::Stop::NotCapture => error::bad_value("not a pcap or pcapng capture"),
        walk::Stop::TooLarge => error::refused(&format!(
            "a capture block larger than {} KiB or past the end of the file, or a slice larger than {} MiB",
            walk::BUFFER / 1024,
            slice::MAX_SLICE >> 20
        )),
        walk::Stop::Malformed(what) => error::bad_value(&format!("a malformed capture: {what}")),
        walk::Stop::Read => error::internal("the capture could not be read"),
    }
}

impl ContentType for Pcap {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut capture = item_kind(
            kind::CAPTURE,
            "Capture",
            names::card::WIDE,
            capture_shape(Vec::new(), None, None),
        );
        capture.parent = Some(kind::CAPTURE_SESSION.to_string());
        capture.list_columns = vec![facet::LINK_TYPE.to_string(), facet::PACKETS.to_string()];
        let selector = |kind: &str, title: &str, syntax: &str, examples: &[&str]| SelectorDef {
            kind: kind.to_string(),
            title: title.to_string(),
            syntax: syntax.to_string(),
            examples: examples.iter().map(|e| (*e).to_string()).collect(),
        };
        capture.selectors = vec![
            selector(
                names::selector::TIME,
                "Time",
                "START_MS-END_MS after the first packet; START_MS- runs to the end",
                &["0-60000", "30000-"],
            ),
            selector(
                names::selector::FLOW,
                "Flow",
                "<tcp|udp> <address:port> <address:port>",
                &["tcp 10.0.0.1:49152 10.0.0.2:443"],
            ),
            selector(
                names::selector::FILTER,
                "Capture filter",
                "a tcpdump capture filter: host, net, port, protocols, src/dst, and, or, not",
                &[
                    "dst host 93.184.215.14",
                    "tcp port 443 and not src net 10.0.0.0/8",
                ],
            ),
        ];
        let mut flow = item_kind(
            kind::FLOW,
            "Flow",
            names::card::WIDE,
            capture_shape(Vec::new(), None, None),
        );
        flow.parent = Some(kind::CAPTURE.to_string());
        let session = item_kind(
            kind::CAPTURE_SESSION,
            "Capture session",
            names::card::WIDE,
            Shape::new(shape::temporality::RECORDED, shape::structure::CONTAINER),
        );
        let facet_def = |id: &str, title: &str, value: &str, multi: bool| FacetDef {
            id: id.to_string(),
            title: title.to_string(),
            value: value.to_string(),
            multi,
            ..FacetDef::default()
        };
        Ok(ContentTypeInfo {
            id: ID.to_string(),
            title: "Packet captures".to_string(),
            icon: Some(IconRef::symbol(kind::CAPTURE)),
            item_kinds: vec![capture, session, flow],
            facets: vec![
                facet_def(facet::LINK_TYPE, "Link type", names::value::TERM, true),
                facet_def(facet::PACKETS, "Packets", names::value::NUMBER, false),
                facet_def(facet::INTERFACES, "Interfaces", names::value::NUMBER, false),
            ],
            formats: vec![formats::PCAP.to_string(), formats::PCAPNG.to_string()],
            name_hints: ["*.pcap", "*.pcapng", "*.cap", "*.ntar"]
                .map(String::from)
                .to_vec(),
            records: vec![CaptureFile::declaration()?],
            // Raised whenever recognising or probing reads a file differently, so the next scan reads its files again.
            reader_version: Some(1),
            ..ContentTypeInfo::default()
        })
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let Some(format) = probe
            .head
            .as_ref()
            .and_then(|head| walk::magic(head.as_ref()))
        else {
            return Ok(Recognition::not_mine());
        };
        let mut recognition = Recognition {
            item_kind: kind::CAPTURE.to_string(),
            confidence: 95,
            format: Some(
                if format == "pcapng" {
                    formats::PCAPNG
                } else {
                    formats::PCAP
                }
                .to_string(),
            ),
            ..Recognition::default()
        };
        if let Some((prefix, number)) = ring_file(&probe.name) {
            let folder = probe.key.rsplit_once('/').map_or("", |(folder, _)| folder);
            let group = GroupKey {
                kind: kind::CAPTURE_SESSION.to_string(),
                key: if folder.is_empty() {
                    prefix.to_string()
                } else {
                    format!("{folder}/{prefix}")
                },
                title: prefix.to_string(),
                index: None,
                within: None,
            };
            recognition.positions.push(Position {
                set: SetRef {
                    group: Some(group.clone()),
                    ..SetRef::default()
                },
                axis: names::axis::PART.to_string(),
                index: number.to_string(),
                ..Position::default()
            });
            recognition.group = Some(group);
        }
        Ok(recognition)
    }

    fn icon(&self, item: &Map) -> Result<IconRef, ProviderError> {
        let record = ItemRecord::from_map(item)
            .map_err(|e| error::bad_value(&format!("not an item record: {e:?}")))?;
        Ok(IconRef::symbol(&record.item_kind))
    }

    fn check_selector(
        &self,
        item_kind: String,
        selector: Selector,
    ) -> Result<Selector, ProviderError> {
        if item_kind != kind::CAPTURE {
            return Err(error::bad_value(&format!(
                "a {item_kind} is not cut: cut its capture"
            )));
        }
        slice::Slice::parse(&selector).map(|s| s.selector())
    }

    fn select(
        &self,
        item_kind: String,
        mut input: Object<dyn ByteStream>,
        selector: Selector,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let selector = self.check_selector(item_kind, selector)?;
        let mut slice = slice::Slice::parse(&selector)?;
        let origin = if matches!(slice, slice::Slice::Time(_)) {
            let found = walk::walk(Reader::new(&mut *input)).map_err(stopped)?;
            input.seek(0)?;
            found.first
        } else {
            None
        };
        let mut out = Vec::new();
        slice::cut(Reader::new(&mut *input), &mut slice, origin, &mut out).map_err(stopped)?;
        Ok(Memory::new(out).into_object())
    }

    fn probe(&self, stream: &mut dyn ByteStream) -> Result<Probed, ProviderError> {
        let found = walk::walk(Reader::new(stream)).map_err(stopped)?;
        let source = source();
        let links: BTreeSet<String> = found
            .interfaces
            .iter()
            .map(|i| walk::link_name(i.link))
            .collect();
        let tracks = found
            .interfaces
            .iter()
            .map(|i| Track {
                kind: shape::track::PACKETS.to_string(),
                format: Some(walk::link_name(i.link)),
                ..Track::default()
            })
            .collect();
        let (start, end) = match (found.first, found.last) {
            (Some(first), Some(last)) => (Some(timestamp(first)?), Some(timestamp(last)?)),
            _ => (None, None),
        };
        let duration_ms = match (found.first, found.last) {
            (Some(first), Some(last)) => {
                let ms = |(s, n): (i64, u32)| i128::from(s) * 1000 + i128::from(n / 1_000_000);
                u64::try_from(ms(last) - ms(first)).ok()
            }
            _ => None,
        };
        let file = CaptureFile {
            format: found.format.to_string(),
            link_type: links.into_iter().collect(),
            packets: Some(found.packets),
            interfaces: Some(found.interfaces.len() as u64),
        };
        let own = OwnRows::of(FILE_RECORD, &[file])
            .map_err(|e| error::bad_value(&format!("a file row: {e:?}")))?;
        let times = match start {
            Some(start) => vec![TimeValue {
                start,
                end,
                reason: names::time_reason::CAPTURED.to_string(),
                precision: names::precision::SECOND.to_string(),
                tz: None,
                source: source.clone(),
            }],
            None => Vec::new(),
        };
        Ok(Probed {
            shape: Some(capture_shape(tracks, start, duration_ms)),
            times,
            own: vec![own],
            ..Probed::default()
        })
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
