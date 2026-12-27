//! Films the tests make, and an engine that "converts" them where there is no real one: each block of the Matroska
//! holds the transport stream packets of its picture or its sound, and the engine hands those on.

use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use cibucan::{Edges, Open, Run, Signal, Step};
use cibucan_kit::ByteStep;
use cibucan_media::limits;
use cibucan_media::testing::mocks::{Copying, MockStreams};
use cibucan_media::{Abilities, ByteConverter, Media, Session, SessionInfo, Spec};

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
#[derive(Debug)]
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
