//! Slices of a capture: its frames in a time range, of one flow, or matching a capture filter,
//! written as a pcapng.
//!
//! A capture filter is the `tcpdump` syntax (hosts, nets, ports and protocols, `src`/`dst`,
//! `and`, `or`, `not`, parentheses), compiled to classic BPF and run in memory by `pktbaffle`,
//! without libpcap. It matches frames of Ethernet, raw IP, BSD loopback and Linux cooked
//! captures; a frame of another link type matches no filter.

use alloc::collections::BTreeMap;
use std::io::Read;

use areyto_api::facets::Selector;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::{error, names, selector};
use pktbaffle::{LinkType, Program, Target};

use crate::flow::{self, FlowKey};
use crate::walk::{self, Stop};

/// The largest slice made, in bytes: it is built in memory.
pub const MAX_SLICE: usize = 1 << 30;

/// A capture filter, compiled for each link type as frames of it are met.
#[derive(Debug, Clone)]
pub struct Filter {
    text: String,
    programs: BTreeMap<i32, Option<Program>>,
}

/// How `link` is framed for a filter, and the bytes before that framing.
fn framing(link: i32) -> Option<(LinkType, usize)> {
    match link {
        1 => Some((LinkType::Ethernet, 0)),
        101 | 228 | 229 => Some((LinkType::RawIp, 0)),
        // BSD loopback: a four-byte address family before the IP header.
        0 | 108 => Some((LinkType::RawIp, 4)),
        113 => Some((LinkType::LinuxSll, 0)),
        _ => None,
    }
}

impl Filter {
    /// `text` as a filter, its words separated by one space.
    ///
    /// # Errors
    ///
    /// What the compiler refused, naming the word it stopped at.
    pub fn parse(text: &str) -> Result<Filter, String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let program = pktbaffle::compile(&text, LinkType::Ethernet, Target::Classic)
            .map_err(|e| e.to_string())?;
        Ok(Filter {
            text,
            programs: BTreeMap::from([(1, Some(program))]),
        })
    }

    /// The filter as written.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether a frame of `link` matches.
    pub fn matches(&mut self, link: i32, data: &[u8]) -> bool {
        let Some((link_type, skip)) = framing(link) else {
            return false;
        };
        let text = &self.text;
        let program = self
            .programs
            .entry(link)
            .or_insert_with(|| pktbaffle::compile(text, link_type, Target::Classic).ok());
        let frame = data.get(skip..).unwrap_or_default();
        program
            .as_ref()
            .and_then(Program::as_classic)
            .is_some_and(|p| p.matches(frame))
    }
}

/// A slice a capture is cut to.
#[derive(Debug, Clone)]
pub enum Slice {
    /// Frames from `start_ms` to before `end_ms` after the capture's earliest frame.
    Time(selector::TimeRange),
    /// The frames of one flow, both ways.
    Flow(FlowKey),
    /// The frames a capture filter matches.
    Filter(Filter),
}

impl Slice {
    /// The slice `selector` names: a `time`, `flow` or `filter` selector.
    ///
    /// # Errors
    ///
    /// `bad_value` for another kind or a value that does not read.
    pub fn parse(selector: &Selector) -> Result<Slice, ProviderError> {
        match selector.kind.as_str() {
            names::selector::TIME => Ok(Slice::Time(selector::time(&selector.value)?)),
            names::selector::FLOW => selector
                .value
                .parse()
                .map(Slice::Flow)
                .map_err(|e| error::bad_value(&format!("'{}' is {e}", selector.value))),
            names::selector::FILTER => {
                Filter::parse(&selector.value)
                    .map(Slice::Filter)
                    .map_err(|e| {
                        error::bad_value(&format!(
                            "'{}' is not a capture filter: {e}",
                            selector.value
                        ))
                    })
            }
            other => Err(error::bad_value(&format!(
                "a capture is not cut by '{other}': by time, flow or filter"
            ))),
        }
    }

    /// The slice as a selector, in its plain form.
    pub fn selector(&self) -> Selector {
        match self {
            Slice::Time(t) => Selector::time(t.start_ms, t.end_ms),
            Slice::Flow(key) => Selector {
                kind: names::selector::FLOW.to_string(),
                value: key.to_string(),
            },
            Slice::Filter(f) => Selector {
                kind: names::selector::FILTER.to_string(),
                value: f.text().to_string(),
            },
        }
    }

    fn keeps(&mut self, frame: &walk::Frame<'_>, origin: Option<(i64, u32)>) -> bool {
        match self {
            Slice::Time(range) => {
                let (Some(at), Some(origin)) = (frame.at, origin) else {
                    return false;
                };
                let nanos = |(s, n): (i64, u32)| i128::from(s) * 1_000_000_000 + i128::from(n);
                let ms = (nanos(at) - nanos(origin)) / 1_000_000;
                ms >= i128::from(range.start_ms)
                    && range.end_ms.is_none_or(|end| ms < i128::from(end))
            }
            Slice::Flow(key) => flow::key(frame.link, frame.data).as_ref() == Some(key),
            Slice::Filter(filter) => filter.matches(frame.link, frame.data),
        }
    }
}

fn block(out: &mut Vec<u8>, kind: u32, body: &[u8]) {
    let length = u32::try_from(12 + body.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&length.to_le_bytes());
}

fn section_header(out: &mut Vec<u8>) {
    let mut body = Vec::with_capacity(16);
    body.extend_from_slice(&0x1A2B_3C4D_u32.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    // The section's length is not stated.
    body.extend_from_slice(&(-1i64).to_le_bytes());
    block(out, 0x0A0D_0D0A, &body);
}

fn interface(out: &mut Vec<u8>, link: u16) {
    let mut body = Vec::with_capacity(20);
    body.extend_from_slice(&link.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    // if_tsresol: nanoseconds, then the end of the options.
    body.extend_from_slice(&[9, 0, 1, 0, 9, 0, 0, 0, 0, 0, 0, 0]);
    block(out, 1, &body);
}

fn packet(out: &mut Vec<u8>, interface: u32, frame: &walk::Frame<'_>) {
    let nanos = frame.at.map_or(0, |(s, n)| {
        u64::try_from(s)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::from(n))
    });
    let captured = u32::try_from(frame.data.len()).unwrap_or(u32::MAX);
    let mut body = Vec::with_capacity(20 + frame.data.len() + 3);
    body.extend_from_slice(&interface.to_le_bytes());
    body.extend_from_slice(&u32::try_from(nanos >> 32).unwrap_or(0).to_le_bytes());
    body.extend_from_slice(
        &u32::try_from(nanos & 0xFFFF_FFFF)
            .unwrap_or(0)
            .to_le_bytes(),
    );
    body.extend_from_slice(&captured.to_le_bytes());
    body.extend_from_slice(&frame.original.max(captured).to_le_bytes());
    body.extend_from_slice(frame.data);
    body.resize(body.len().next_multiple_of(4), 0);
    block(out, 6, &body);
}

/// A reader whose reads fill the buffer unless the input ends: the capture reader takes a short
/// first read for a truncated header, and the peeked bytes would make one.
struct Full<R>(R);

impl<R: Read> Read for Full<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut filled = 0;
        while filled < buf.len() {
            match self.0.read(&mut buf[filled..])? {
                0 => break,
                n => filled += n,
            }
        }
        Ok(filled)
    }
}

fn legacy_record(out: &mut Vec<u8>, frame: &walk::Frame<'_>) {
    let (seconds, nanos) = frame.at.unwrap_or((0, 0));
    let captured = u32::try_from(frame.data.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&u32::try_from(seconds).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(&nanos.to_le_bytes());
    out.extend_from_slice(&captured.to_le_bytes());
    out.extend_from_slice(&frame.original.max(captured).to_le_bytes());
    out.extend_from_slice(frame.data);
}

fn legacy_header(out: &mut Vec<u8>, link: i32) {
    // The nanosecond magic, little-endian.
    out.extend_from_slice(&0xA1B2_3C4D_u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&262_144u32.to_le_bytes());
    out.extend_from_slice(&u32::try_from(link).unwrap_or(0).to_le_bytes());
}

/// Writes the frames of the capture `reader` reads that `slice` keeps, in file order, in the
/// capture's own format: a legacy capture as a legacy pcap with nanosecond times, a pcapng as a
/// pcapng with one interface per input interface that has a kept frame. A time slice counts
/// from `origin`, the capture's earliest frame. Answers how many frames it kept.
///
/// # Errors
///
/// Why the walk stopped; [`Stop::TooLarge`] when the slice passes [`MAX_SLICE`].
pub fn cut(
    mut reader: impl Read + Send,
    slice: &mut Slice,
    origin: Option<(i64, u32)>,
    out: &mut Vec<u8>,
) -> Result<u64, Stop> {
    let mut head = [0u8; 4];
    let mut got = 0;
    while got < head.len() {
        match reader.read(&mut head[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(_) => return Err(Stop::Read),
        }
    }
    let legacy = walk::magic(&head[..got]) == Some("pcap");
    let reader = Full(std::io::Cursor::new(head[..got].to_vec()).chain(reader));
    let mut body = Vec::new();
    let mut interfaces: BTreeMap<usize, u32> = BTreeMap::new();
    let mut kept = 0u64;
    let mut failed = None;
    if !legacy {
        section_header(&mut body);
    }
    let found = walk::frames(reader, |frame| {
        if !slice.keeps(&frame, origin) {
            return true;
        }
        if legacy {
            legacy_record(&mut body, &frame);
        } else {
            let next = u32::try_from(interfaces.len()).unwrap_or(u32::MAX);
            let id = match interfaces.get(&frame.interface) {
                Some(id) => *id,
                None => {
                    let Ok(link) = u16::try_from(frame.link) else {
                        failed = Some(Stop::Malformed(format!("link type {}", frame.link)));
                        return false;
                    };
                    interface(&mut body, link);
                    interfaces.insert(frame.interface, next);
                    next
                }
            };
            packet(&mut body, id, &frame);
        }
        kept += 1;
        if body.len() > MAX_SLICE {
            failed = Some(Stop::TooLarge);
            return false;
        }
        true
    })?;
    if let Some(stop) = failed {
        return Err(stop);
    }
    if legacy {
        legacy_header(out, found.interfaces.first().map_or(1, |i| i.link));
    }
    out.extend_from_slice(&body);
    Ok(kept)
}
