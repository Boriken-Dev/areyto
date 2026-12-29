//! Films the tests make, and engines that read them where there is no real one: each block of the Matroska holds the
//! transport stream packets of its picture or its sound, which one engine hands on, and each subtitle block its words,
//! which the other gives as screens.

extern crate alloc;

use alloc::collections::VecDeque;

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map};
use cibucan::model::{Edge, Input, Limit, Output, Progress};
use cibucan::unit::{Batch, unit_of_vec};
use cibucan::{BYTES, Edges, Flow, Open, Run, Signal, Step, into_run, moved};
use cibucan_kit::ByteStep;
use cibucan_media::cues::{CueDescription, CueLine, CueScreen, CueSpan, content};
use cibucan_media::forms::{CUES, PACKETS};
use cibucan_media::testing::mocks::{Copying, MockStreams};
use cibucan_media::{
    Abilities, ByteConverter, Media, Session, SessionInfo, Spec, TimeBase, limits,
};

/// How far apart pictures and frames of sound are, in milliseconds.
pub const APART_MS: u64 = 500;
const PICTURE: u16 = 0x100;
const SOUND: u16 = 0x101;

/// A film to make.
#[derive(Debug, Clone)]
pub struct Film {
    /// The picture's Matroska codec; none for sound alone.
    pub picture: Option<&'static str>,
    /// Each sound track's Matroska codec and channels.
    pub sounds: Vec<(&'static str, u64)>,
    /// Where it can be begun, the first at 0.
    pub keys_ms: Vec<u64>,
    /// How long the generated samples run.
    pub duration_ms: u64,
    /// How much longer than that the file says it runs: an end with no picture.
    pub past_ms: u64,
    /// What its filling is of: two films that differ in this differ in their bytes alone.
    pub mark: u8,
    /// The AVC profile byte in the file's codec private data.
    pub avc_profile: u8,
    /// Its subtitle tracks.
    pub said: Vec<Said>,
}

/// A subtitle track to make.
#[derive(Debug, Clone)]
pub struct Said {
    /// Its Matroska codec.
    pub codec: &'static str,
    /// Each thing said: when, for how long, and the words.
    pub cues: Vec<(u64, u64, String)>,
}

impl Film {
    /// H.264 with 5.1 AC-3, begun at places that are not two seconds apart.
    pub fn common(duration_ms: u64) -> Film {
        let mut keys_ms = vec![0];
        let mut at = 0;
        for step in [2_500, 1_000, 3_500, 500, 4_000].iter().cycle() {
            at += step;
            if at >= duration_ms {
                break;
            }
            keys_ms.push(at);
        }
        Film {
            picture: Some("V_MPEG4/ISO/AVC"),
            sounds: vec![("A_AC3", 6)],
            keys_ms,
            duration_ms,
            past_ms: 0,
            mark: 7,
            avc_profile: 0x64,
            said: Vec::new(),
        }
    }

    /// `picture` and `sound` begun every two seconds.
    pub fn on_the_grid(
        picture: Option<&'static str>,
        sound: &'static str,
        duration_ms: u64,
    ) -> Film {
        Film {
            picture,
            sounds: vec![(sound, 2)],
            keys_ms: (0..duration_ms).step_by(2_000).collect(),
            duration_ms,
            past_ms: 0,
            mark: 7,
            avc_profile: 0x64,
            said: Vec::new(),
        }
    }

    /// The time of every picture (of every frame of sound, for sound alone).
    pub fn times(&self) -> Vec<u64> {
        (0..self.duration_ms).step_by(APART_MS as usize).collect()
    }

    fn block(&self, track: u8, relative_ms: u64, key: bool, body: &[u8]) -> Vec<u8> {
        let mut block = vec![0x80 | track];
        block.extend_from_slice(&(relative_ms as i16).to_be_bytes());
        block.push(if key { 0x80 } else { 0 });
        block.extend_from_slice(body);
        el(&[0xa3], &block)
    }

    /// The cluster from the key at `from` to `to`.
    fn cluster(&self, from: u64, to: u64) -> Vec<u8> {
        let mut body = uint(&[0xe7], from);
        let mut tables = tables(self.picture.is_some());
        for time in (from..to).step_by(APART_MS as usize) {
            let mut track = 1;
            if self.picture.is_some() {
                let mut packets = core::mem::take(&mut tables);
                packets.extend(picture(time, time == from, self.mark));
                body.extend(self.block(track, time - from, time == from, &packets));
                track += 1;
            }
            for _ in &self.sounds {
                let mut packets = core::mem::take(&mut tables);
                packets.extend(sound(time, self.mark));
                body.extend(self.block(track, time - from, true, &packets));
                track += 1;
            }
            for said in &self.said {
                for (at, lasts, words) in &said.cues {
                    if (time..(time + APART_MS).min(to)).contains(at) {
                        let mut block = vec![0x80 | track];
                        block.extend_from_slice(&((at - from) as i16).to_be_bytes());
                        block.push(0);
                        block.extend_from_slice(words.as_bytes());
                        let group = [el(&[0xa1], &block), uint(&[0x9b], *lasts)].concat();
                        body.extend(el(&[0xa0], &group));
                    }
                }
                track += 1;
            }
        }
        el(&[0x1f, 0x43, 0xb6, 0x75], &body)
    }

    /// The Matroska file, with cues.
    pub fn matroska(&self) -> Vec<u8> {
        let header = el(
            &[0x1a, 0x45, 0xdf, 0xa3],
            &[
                uint(&[0x42, 0x86], 1),
                uint(&[0x42, 0xf7], 1),
                uint(&[0x42, 0xf2], 4),
                uint(&[0x42, 0xf3], 8),
                el(&[0x42, 0x82], b"matroska"),
                uint(&[0x42, 0x87], 4),
                uint(&[0x42, 0x85], 2),
            ]
            .concat(),
        );
        let info = el(
            &[0x15, 0x49, 0xa9, 0x66],
            &[
                uint(&[0x2a, 0xd7, 0xb1], 1_000_000),
                el(
                    &[0x44, 0x89],
                    &((self.duration_ms + self.past_ms) as f64).to_be_bytes(),
                ),
                el(&[0x4d, 0x80], b"test"),
                el(&[0x57, 0x41], b"test"),
            ]
            .concat(),
        );
        let mut entries = Vec::new();
        let mut number = 1;
        if let Some(codec) = self.picture {
            let mut rest = el(
                &[0xe0],
                &[uint(&[0xb0], 1920), uint(&[0xba], 1080)].concat(),
            );
            if codec == "V_MPEG4/ISO/AVC" {
                // At level 4, no parameter sets.
                rest.extend(el(
                    &[0x63, 0xa2],
                    &[
                        1,
                        self.avc_profile,
                        0,
                        0x28,
                        0xff,
                        0xe0,
                        0,
                        0xfd,
                        0xf8,
                        0xf8,
                        0,
                    ],
                ));
            }
            entries.extend(track(number, 1, codec, &rest));
            number += 1;
        }
        for (codec, channels) in &self.sounds {
            let rest = el(
                &[0xe1],
                &[
                    el(&[0xb5], &48_000f64.to_be_bytes()),
                    uint(&[0x9f], *channels),
                ]
                .concat(),
            );
            entries.extend(track(number, 2, codec, &rest));
            number += 1;
        }
        for said in &self.said {
            entries.extend(track(number, 0x11, said.codec, &[]));
            number += 1;
        }
        let tracks = el(&[0x16, 0x54, 0xae, 0x6b], &entries);

        let entry = |id: [u8; 4], at: usize| {
            el(
                &[0x4d, 0xbb],
                &[el(&[0x53, 0xab], &id), uint(&[0x53, 0xac], at as u64)].concat(),
            )
        };
        let seek_head = |info: usize, tracks: usize, cues: usize| {
            el(
                &[0x11, 0x4d, 0x9b, 0x74],
                &[
                    entry([0x15, 0x49, 0xa9, 0x66], info),
                    entry([0x16, 0x54, 0xae, 0x6b], tracks),
                    entry([0x1c, 0x53, 0xbb, 0x6b], cues),
                ]
                .concat(),
            )
        };
        let head = seek_head(0, 0, 0).len();
        let lead = head + info.len() + tracks.len();
        let mut clusters = Vec::new();
        let mut points = Vec::new();
        let ends = self.keys_ms.iter().skip(1).chain([&self.duration_ms]);
        for (from, to) in self.keys_ms.iter().zip(ends) {
            let at = (lead + clusters.len()) as u64;
            let place = el(&[0xb7], &[uint(&[0xf7], 1), uint(&[0xf1], at)].concat());
            points.extend(el(&[0xbb], &[uint(&[0xb3], *from), place].concat()));
            clusters.extend(self.cluster(*from, *to));
        }
        let segment = [
            seek_head(head, head + info.len(), lead + clusters.len()),
            info,
            tracks,
            clusters,
            el(&[0x1c, 0x53, 0xbb, 0x6b], &points),
        ]
        .concat();
        [header, el(&[0x18, 0x53, 0x80, 0x67], &segment)].concat()
    }
}

/// An EBML element with an eight-byte size.
fn el(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

fn uint(id: &[u8], value: u64) -> Vec<u8> {
    el(id, &value.to_be_bytes())
}

fn track(number: u64, kind: u64, codec: &str, rest: &[u8]) -> Vec<u8> {
    let body = [
        uint(&[0xd7], number),
        uint(&[0x73, 0xc5], number),
        uint(&[0x83], kind),
        el(&[0x86], codec.as_bytes()),
        uint(&[0x23, 0xe3, 0x83], APART_MS * 1_000_000),
        rest.to_vec(),
    ];
    el(&[0xae], &body.concat())
}

fn packet(pid: u16, starts: bool, payload: &[u8]) -> Vec<u8> {
    let mut packet = vec![
        0x47,
        (u8::from(starts) << 6) | (pid >> 8) as u8,
        pid as u8,
        0x10,
    ];
    packet.extend_from_slice(payload);
    packet.resize(188, 0xff);
    packet
}

fn section(table: u8, body: &[u8]) -> Vec<u8> {
    let length = 5 + body.len() + 4;
    let mut bytes = vec![0, table, 0xb0 | (length >> 8) as u8, length as u8];
    bytes.extend_from_slice(&[0, 1, 0xc1, 0, 0]);
    bytes.extend_from_slice(body);
    bytes.extend_from_slice(&[0; 4]);
    bytes
}

/// A program of H.264 (with a picture) and AAC.
fn tables(picture: bool) -> Vec<u8> {
    let mut map = vec![0xe1, 0x00, 0xf0, 0x00];
    if picture {
        map.extend([0x1b, 0xe1, 0x00, 0xf0, 0x00]);
    }
    map.extend([0x0f, 0xe1, 0x01, 0xf0, 0x00]);
    [
        packet(0, true, &section(0, &[0, 1, 0xf0, 0])),
        packet(0x1000, true, &section(2, &map)),
    ]
    .concat()
}

fn stamped(stream: u8, time_ms: u64, body: &[u8]) -> Vec<u8> {
    let ticks = time_ms * 90;
    let mut payload = vec![0, 0, 1, stream, 0, 0, 0x80, 0x80, 5];
    payload.extend([
        0x21 | ((ticks >> 30) as u8 & 0x07) << 1,
        (ticks >> 22) as u8,
        ((ticks >> 15) as u8 & 0x7f) << 1 | 1,
        (ticks >> 7) as u8,
        (ticks as u8 & 0x7f) << 1 | 1,
    ]);
    payload.extend_from_slice(body);
    payload
}

fn picture(time_ms: u64, key: bool, mark: u8) -> Vec<u8> {
    let unit: &[u8] = if key {
        &[0, 0, 1, 0x65]
    } else {
        &[0, 0, 1, 0x41]
    };
    let mut packets = packet(PICTURE, true, &stamped(0xe0, time_ms, unit));
    for _ in 0..80 {
        packets.extend(packet(PICTURE, false, &[mark; 184]));
    }
    packets
}

fn sound(time_ms: u64, mark: u8) -> Vec<u8> {
    packet(SOUND, true, &stamped(0xc0, time_ms, &[mark; 16]))
}

/// The times of the pictures (`picture`) or frames of sound that begin in a transport stream, in order.
pub fn begun(stream: &[u8], picture: bool) -> Vec<u64> {
    let wanted = if picture { PICTURE } else { SOUND };
    assert_eq!(stream.len() % 188, 0, "whole packets");
    stream
        .as_chunks::<188>()
        .0
        .iter()
        .filter(|p| p[1] & 0x40 != 0 && u16::from(p[1] & 0x1f) << 8 | u16::from(p[2]) == wanted)
        .map(|p| {
            let ticks = u64::from(p[13] >> 1 & 0x07) << 30
                | u64::from(p[14]) << 22
                | u64::from(p[15] >> 1) << 15
                | u64::from(p[16]) << 7
                | u64::from(p[17] >> 1);
            ticks / 90
        })
        .collect()
}

/// What an engine that hands on the blocks of a Matroska stream has read and not finished with.
#[derive(Default)]
struct Blocks {
    held: Vec<u8>,
}

impl Blocks {
    /// The bodies of the blocks now whole.
    fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(&first) = self.held.get(at) {
            let id_len = first.leading_zeros() as usize + 1;
            let Some(&size_first) = self.held.get(at + id_len) else {
                break;
            };
            let size_len = size_first.leading_zeros() as usize + 1;
            let body = at + id_len + size_len;
            if self.held.len() < body {
                break;
            }
            // The segment and its clusters are gone into, whatever their size.
            if matches!(
                self.held[at..at + id_len],
                [0x18, 0x53, 0x80, 0x67] | [0x1f, 0x43, 0xb6, 0x75]
            ) {
                at = body;
                continue;
            }
            let mut size = (u64::from(size_first) & ((1 << (8 - size_len)) - 1)) as usize;
            for byte in &self.held[at + id_len + 1..body] {
                size = size << 8 | usize::from(*byte);
            }
            if self.held.len() < body + size {
                break;
            }
            if self.held[at] == 0xa3 {
                out.extend_from_slice(&self.held[body + 4..body + size]);
            }
            at = body + size;
        }
        self.held.drain(..at);
        out
    }
}

/// A session that hands on the blocks of what it is given.
struct Unwrapping {
    blocks: Blocks,
    /// What the inner one had no room for yet.
    waiting: Vec<u8>,
    ends: bool,
    inner: Copying,
}

impl Unwrapping {
    fn settle(&mut self) -> Result<(), ProviderError> {
        let taken = match self.waiting.is_empty() {
            true => 0,
            false => self.inner.write(&self.waiting)? as usize,
        };
        self.waiting.drain(..taken);
        if self.ends && self.waiting.is_empty() {
            self.inner.end_input()?;
        }
        Ok(())
    }
}

impl Session for Unwrapping {
    fn poll(&mut self, interest: u32, timeout_ms: u32) -> Result<u32, ProviderError> {
        self.settle()?;
        let ready = self.inner.poll(interest, timeout_ms)?;
        Ok(match self.waiting.is_empty() {
            true => ready,
            false => ready & !cibucan_media::readiness::WRITABLE,
        })
    }
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let got = self.inner.read(dst)?;
        self.settle()?;
        Ok(got)
    }
    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        self.settle()?;
        if !self.waiting.is_empty() {
            return Ok(0);
        }
        self.waiting = self.blocks.push(src);
        self.settle()?;
        Ok(src.len() as i64)
    }
    fn end_input(&mut self) -> Result<(), ProviderError> {
        self.ends = true;
        self.settle()
    }
    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        self.inner.info()
    }
    fn close(&mut self) -> Result<(), ProviderError> {
        self.inner.close()
    }
}

/// The engine: the mock's abilities, held to channels as well.
struct Unwraps;

impl ByteConverter for Unwraps {
    fn abilities(&self) -> Result<Abilities, ProviderError> {
        let mut abilities = MockStreams::abilities();
        for ability in &mut abilities {
            if !ability.lossless {
                ability.limits.push(limits::MAX_CHANNELS.to_string());
            }
        }
        Ok(Abilities {
            engine: "test films".to_string(),
            abilities,
            ..Abilities::default()
        })
    }

    fn open(&self, spec: Spec) -> Result<Object<dyn Session>, ProviderError> {
        // An item is all there, and the engine is told: it may look ahead.
        if spec.stream.as_ref().and_then(|stream| stream.whole) != Some(true) {
            return Err(ProviderError::bad_value("a film not said to be whole"));
        }
        let output = Media {
            format: spec.to,
            ..Media::default()
        };
        // Little is held, so how far ahead a conversion is, is how far it has cut.
        Ok(Unwrapping {
            blocks: Blocks::default(),
            waiting: Vec::new(),
            ends: false,
            inner: Copying::new(output, None, 64 * 1024),
        }
        .into_object())
    }
}

/// The engine as a plugin's provider.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Step, crate = ::areyto_api::guatiao, id = "test_films", name = "Test films")]
pub struct Films;

impl Step for Films {
    fn edges(&self) -> Result<Edges, ProviderError> {
        ByteStep::new(Unwraps).edges()
    }
    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        ByteStep::new(Unwraps).open(open, signal)
    }
}

/// What the engine of screens does besides reading.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fault {
    /// Nothing.
    #[default]
    None,
    /// It takes its input and then moves nothing more.
    Silent,
    /// It gives one screen over and over.
    Endless,
    /// It says a time far past any film.
    Absurd,
}

/// The codecs the engine of screens says it reads.
const READS: [&str; 4] = ["subrip", "ass", "webvtt", "hdmv_pgs_subtitle"];

/// A stand-in for the edges `split` and `cues`: the subtitle blocks of a film [`Film::matroska`] made, as screens.
/// A thing said that ends before the next begins is followed by a cleared screen, given once the next is seen or the
/// input ends.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Step, crate = ::areyto_api::guatiao, id = "test_cues", name = "Test cues")]
pub struct Cued(pub Fault);

impl Step for Cued {
    fn edges(&self) -> Result<Edges, ProviderError> {
        let split = Edge {
            name: "split".to_string(),
            takes: vec![Input::of(BYTES)],
            gives: vec![Output::of(PACKETS)],
            ..Edge::default()
        };
        let cues = Edge {
            name: "cues".to_string(),
            takes: vec![Input::of(PACKETS).accepting(Limit::one_of("codec", READS))],
            gives: vec![Output::of(CUES)],
            ..Edge::default()
        };
        Ok(Edges {
            step: "test cues".to_string(),
            edges: vec![split, cues],
            why: None,
        })
    }

    fn open(
        &self,
        open: Open,
        signal: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        let wanted = open
            .options
            .get("text_track")
            .and_then(|value| u64::from_value(value).ok())
            .ok_or_else(|| ProviderError::bad_value("no `text_track`"))?;
        Ok(into_run(Reading {
            fault: self.0,
            wanted,
            signal,
            held: Vec::new(),
            tracks: Vec::new(),
            track: None,
            codec: "",
            cluster: 0,
            showing_until: None,
            screens: VecDeque::new(),
            said: false,
            ended: false,
        }))
    }
}

struct Reading {
    fault: Fault,
    wanted: u64,
    signal: Object<dyn Signal>,
    held: Vec<u8>,
    /// The subtitle tracks' numbers and codecs, in the file's order.
    tracks: Vec<(u8, &'static str)>,
    track: Option<u8>,
    codec: &'static str,
    cluster: u64,
    /// Until when what was said last shows.
    showing_until: Option<u64>,
    /// When, how long, and what.
    screens: VecDeque<(i64, u64, CueScreen)>,
    /// Whether the description was said.
    said: bool,
    ended: bool,
}

/// The id, where the data begins and how long it is, of the element at the start of `bytes`.
fn element(bytes: &[u8]) -> Option<(u32, usize, usize)> {
    let id_len = bytes.first()?.leading_zeros() as usize + 1;
    let size_first = *bytes.get(id_len)?;
    let size_len = size_first.leading_zeros() as usize + 1;
    let data = id_len + size_len;
    if bytes.len() < data {
        return None;
    }
    let id = bytes[..id_len]
        .iter()
        .fold(0, |id, byte| id << 8 | u32::from(*byte));
    let mask = (1u64 << (8 - size_len)) - 1;
    let size = bytes[id_len + 1..data]
        .iter()
        .fold(u64::from(size_first) & mask, |size, byte| {
            size << 8 | u64::from(*byte)
        });
    Some((id, data, usize::try_from(size).ok()?))
}

/// The elements directly inside `bytes`.
fn inside(mut bytes: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    core::iter::from_fn(move || {
        let (id, data, size) = element(bytes)?;
        let body = bytes.get(data..data.checked_add(size)?)?;
        bytes = &bytes[data + size..];
        Some((id, body))
    })
}

fn number(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, byte| n << 8 | u64::from(*byte))
}

impl Reading {
    fn clear(&mut self, before: u64) {
        if let Some(until) = self.showing_until.take_if(|until| *until < before) {
            self.screens
                .push_back((until as i64, 0, CueScreen::default()));
        }
    }

    fn entries(&mut self, tracks: &[u8]) -> Result<(), ProviderError> {
        for (_, entry) in inside(tracks).filter(|(id, _)| *id == 0xae) {
            let (mut of, mut kind, mut codec) = (0, 0, "");
            for (id, body) in inside(entry) {
                match id {
                    0xd7 => of = number(body) as u8,
                    0x83 => kind = number(body),
                    0x86 => {
                        codec = match body {
                            b"S_TEXT/UTF8" => "subrip",
                            b"S_TEXT/ASS" => "ass",
                            b"S_TEXT/WEBVTT" => "webvtt",
                            b"S_HDMV/PGS" => "hdmv_pgs_subtitle",
                            _ => "other",
                        }
                    }
                    _ => {}
                }
            }
            if kind == 0x11 {
                self.tracks.push((of, codec));
            }
        }
        let found = usize::try_from(self.wanted)
            .ok()
            .and_then(|at| self.tracks.get(at));
        let (track, codec) = *found
            .ok_or_else(|| ProviderError::bad_value(&format!("no text track {}", self.wanted)))?;
        self.track = Some(track);
        self.codec = codec;
        Ok(())
    }

    fn group(&mut self, group: &[u8]) {
        let (mut block, mut lasts) = (None, 0);
        for (id, body) in inside(group) {
            match id {
                0xa1 => block = Some(body),
                0x9b => lasts = number(body),
                _ => {}
            }
        }
        let Some([track, high, low, _, words @ ..]) = block else {
            return;
        };
        if Some(*track & 0x7f) != self.track {
            return;
        }
        let after = i16::from_be_bytes([*high, *low]);
        let at = self.cluster.saturating_add_signed(i64::from(after));
        self.clear(at);
        self.showing_until = Some(at + lasts);
        let screen = CueScreen {
            lines: vec![CueLine {
                spans: vec![CueSpan {
                    text: String::from_utf8_lossy(words).into_owned(),
                    italic: false,
                }],
            }],
            ..CueScreen::default()
        };
        self.screens.push_back((at as i64, lasts, screen));
    }

    fn read(&mut self, bytes: &[u8]) -> Result<(), ProviderError> {
        self.held.extend_from_slice(bytes);
        let held = core::mem::take(&mut self.held);
        let mut at = 0;
        while let Some((id, data, size)) = element(&held[at..]) {
            // The segment and its clusters are gone into, whatever their size.
            if matches!(id, 0x1853_8067 | 0x1f43_b675) {
                at += data;
                continue;
            }
            let Some(body) = size
                .checked_add(data)
                .and_then(|end| held[at..].get(data..end))
            else {
                break;
            };
            match id {
                0x1654_ae6b => self.entries(body)?,
                0xe7 => self.cluster = number(body),
                0xa0 => self.group(body),
                _ => {}
            }
            at += data + size;
        }
        self.held = held[at..].to_vec();
        Ok(())
    }
}

impl Flow for Reading {
    fn poll(&mut self) -> u32 {
        0
    }

    fn offer(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        let mut taken = 0;
        for at in 0..units.capacity() {
            let Some(unit) = units.take(at) else {
                break;
            };
            self.read(unit.bytes(0).unwrap_or_default())?;
            taken += 1;
        }
        self.signal.wake();
        Ok(taken)
    }

    fn pull(&mut self, _: u32, units: &mut Batch<'_>) -> Result<u64, ProviderError> {
        if self.fault == Fault::Silent {
            return Ok(0);
        }
        let mut answer = 0;
        if !self.said && self.track.is_some() {
            self.said = true;
            answer |= moved::CHANGED;
        }
        if !self.said {
            return Ok(if self.ended { moved::ENDED } else { 0 });
        }
        let mut given = 0;
        while given < units.capacity() {
            let next = match self.fault {
                Fault::Endless => Some((0, 0, CueScreen::default())),
                Fault::Absurd => Some((i64::MAX / 4, 0, CueScreen::default())),
                _ => self.screens.pop_front(),
            };
            let Some((at, lasts, screen)) = next else {
                break;
            };
            let mut unit = unit_of_vec(screen.to_bytes());
            unit.set_place(at, lasts);
            if let Err(_full) = units.put(unit) {
                break;
            }
            given += 1;
        }
        answer |= given as u64;
        if self.ended && self.screens.is_empty() && self.fault == Fault::None {
            answer |= moved::ENDED;
        }
        Ok(answer)
    }

    fn end(&mut self, _: u32) -> Result<(), ProviderError> {
        self.clear(u64::MAX);
        self.ended = true;
        self.signal.wake();
        Ok(())
    }

    fn outputs(&mut self) -> u32 {
        1
    }

    fn describe(&mut self, _: u32) -> Result<Map, ProviderError> {
        Ok(CueDescription {
            time_base: TimeBase::of(1, 1_000),
            codec: self.codec.to_string(),
            content: content::TEXT.to_string(),
            ..CueDescription::default()
        }
        .to_map())
    }

    fn progress(&mut self) -> Progress {
        Progress::default()
    }
}
