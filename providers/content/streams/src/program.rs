//! MPEG program streams (`.mpg`, `.vob`), MPEG-1's system streams among them: their packs and packets, the tracks
//! their first bytes hold, how long their clock runs, and a reading that begins at a time.
//!
//! Every pack is stamped with the clock it is read at, and packets with the time what they begin is shown at. Neither
//! reader goes through a whole file.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

/// The most of a file's beginning read for its tracks, in bytes.
pub const PROBE_BYTES: u64 = 4 * 1024 * 1024;
/// The first bytes kept of each track, for its codec's own header, in bytes.
pub const HEAD_BYTES: usize = 4 * 1024;
/// The most tracks of a file that are listed; a disc holds fewer than 50.
pub const MAX_STREAMS: usize = 64;
/// Ticks of the clock in a millisecond.
pub const TICKS_PER_MS: u64 = 90;

/// The bytes read at the first refill.
const FIRST_WINDOW: usize = 16 * 1024;
/// The most read at once; a packet is at most 65,541.
const WINDOW: usize = 256 * 1024;
/// The first stretch of a file's end looked at for its last clock, in bytes, doubled until it holds one.
const TAIL_BYTES: u64 = 256 * 1024;
/// The most of a file's end looked at, in bytes.
const TAIL_MOST: u64 = 8 * 1024 * 1024;
/// How far after a place a pack is looked for there, in bytes.
const SAMPLE_BYTES: u64 = 256 * 1024;
/// Places through a file, evenly apart, whose clock is looked at.
const EVEN_SAMPLES: u64 = 16;
/// The first of the places near a file's beginning, in bytes, each a quarter further than the one before.
const NEAR_SAMPLE: u64 = 1024 * 1024;
/// How long before the time asked for a reading begins, so that its sound is there too, in milliseconds.
const LEAD_MS: u64 = 1_000;
/// How far further back a picture a decoder can begin at is looked for, in milliseconds, one after another.
const BACK_MS: [u64; 4] = [1_000, 5_000, 20_000, 60_000];
/// The most read forward for such a picture from one place, in bytes.
const LOOK_BYTES: u64 = 64 * 1024 * 1024;
/// The most of a reading's beginning rewritten to keep its sound tracks in order, in bytes.
pub const ORDER_BYTES: u64 = 4 * 1024 * 1024;

const PACK: u8 = 0xba;
const STREAM_MAP: u8 = 0xbc;
const PRIVATE_1: u8 = 0xbd;
/// H.264's stream type in a program stream map.
pub const H264_TYPE: u8 = 0x1b;

/// What a track of a program stream is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A picture: stream ids `E0` to `EF`.
    Video,
    /// Sound: stream ids `C0` to `DF`, and private stream 1's `80` to `8F` and `A0` to `A7`.
    Audio,
    /// A DVD's subpictures: private stream 1's `20` to `3F`.
    Subtitle,
}

/// How a DVD's uncompressed sound says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lpcm {
    /// Its channels.
    pub channels: u32,
    /// Samples a second.
    pub rate: u32,
    /// Bits a sample.
    pub bits: u32,
}

/// One track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Elementary {
    /// Its stream id.
    pub id: u8,
    /// Its sub-stream id, in private stream 1.
    pub sub: Option<u8>,
    /// What it is.
    pub kind: Kind,
    /// Its stream type, when the file has a program stream map that says.
    pub stream_type: Option<u8>,
    /// How its uncompressed sound is, for a DVD's LPCM.
    pub lpcm: Option<Lpcm>,
    /// Its first bytes, without the packets and the DVD headers around them; at most [`HEAD_BYTES`].
    pub head: Vec<u8>,
}

/// What a program stream's first bytes hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    /// Whether its packs are MPEG-1's.
    pub mpeg1: bool,
    /// Its tracks, in the order they first appear, as a demuxer numbers them.
    pub streams: Vec<Elementary>,
    /// The first pack's clock.
    pub clock: u64,
    /// The earliest of the tracks' first times, in ticks.
    pub first: Option<u64>,
    /// The first picture's time, in ticks.
    pub picture: Option<u64>,
    /// Whether the clock never went back in these bytes.
    pub steady: bool,
}

/// Whether `head` begins with a pack header, MPEG-1's or MPEG-2's.
pub fn sniff(head: &[u8]) -> bool {
    head.starts_with(&[0, 0, 1, PACK])
        && head
            .get(4)
            .is_some_and(|b| b & 0xc0 == 0x40 || b & 0xf0 == 0x20)
}

/// A time stamp of 33 bits written over five bytes with a marker bit after each part.
fn stamp(b: &[u8]) -> Option<u64> {
    let b: [u8; 5] = b.get(..5)?.try_into().ok()?;
    let [a, b, c, d, e] = b.map(u64::from);
    Some(((a >> 1) & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1)
}

/// A pack header's clock and how long the header is; `None` for bytes that are none.
fn pack(b: &[u8]) -> Option<(u64, usize, bool)> {
    let first = *b.get(4)?;
    if first & 0xc0 == 0x40 {
        let c: [u8; 10] = b.get(4..14)?.try_into().ok()?;
        let [a, b, c2, d, e, _, _, _, _, stuffing] = c.map(u64::from);
        let clock = ((a >> 3) & 7) << 30
            | (a & 3) << 28
            | b << 20
            | ((c2 >> 3) & 31) << 15
            | (c2 & 3) << 13
            | d << 5
            | e >> 3;
        Some((clock, 14 + (stuffing & 7) as usize, false))
    } else if first & 0xf0 == 0x20 {
        b.get(..12)?;
        Some((stamp(&b[4..])?, 12, true))
    } else {
        None
    }
}

/// A packet's time, and where its payload begins in its body.
fn packet_header(body: &[u8]) -> (Option<u64>, usize) {
    if body.first().is_some_and(|b| b & 0xc0 == 0x80) {
        // MPEG-2: flags, then the header's length.
        let (Some(&flags), Some(&length)) = (body.get(1), body.get(2)) else {
            return (None, body.len());
        };
        let time = (flags & 0x80 != 0 && length >= 5)
            .then(|| body.get(3..).and_then(stamp))
            .flatten();
        return (time, (3 + usize::from(length)).min(body.len()));
    }
    // MPEG-1: at most 16 bytes of stuffing, a buffer size, then the times.
    let mut at = body.iter().take(17).take_while(|&&b| b == 0xff).count();
    if body.get(at).is_some_and(|b| b & 0xc0 == 0x40) {
        at += 2;
    }
    let time = match body.get(at).map(|b| b >> 4) {
        Some(2) => {
            let time = body.get(at..).and_then(stamp);
            at += 5;
            time
        }
        Some(3) => {
            let time = body.get(at..).and_then(stamp);
            at += 10;
            time
        }
        _ => {
            at += 1;
            None
        }
    };
    (time, at.min(body.len()))
}

/// Which track a packet is of, and its elementary bytes.
struct Payload<'a> {
    id: u8,
    sub: Option<u8>,
    kind: Kind,
    time: Option<u64>,
    lpcm: Option<Lpcm>,
    bytes: &'a [u8],
}

/// The track's part of a packet of stream `id`; `None` for a packet of none this lists.
fn payload(id: u8, body: &[u8]) -> Option<Payload<'_>> {
    let kind = match id {
        0xe0..=0xef => Kind::Video,
        0xc0..=0xdf => Kind::Audio,
        PRIVATE_1 => Kind::Audio,
        _ => return None,
    };
    let (time, at) = packet_header(body);
    let mut found = Payload {
        id,
        sub: None,
        kind,
        time,
        lpcm: None,
        bytes: body.get(at..)?,
    };
    if id != PRIVATE_1 {
        return Some(found);
    }
    let sub = *found.bytes.first()?;
    found.sub = Some(sub);
    let skip = match sub {
        0x20..=0x3f => {
            found.kind = Kind::Subtitle;
            1
        }
        0x80..=0x8f => 4,
        0xa0..=0xa7 => {
            let said = *found.bytes.get(5)?;
            found.lpcm = Some(Lpcm {
                channels: u32::from(said & 7) + 1,
                rate: match said >> 4 & 3 {
                    0 => 48_000,
                    1 => 96_000,
                    2 => 44_100,
                    _ => 32_000,
                },
                bits: match said >> 6 {
                    0 => 16,
                    1 => 20,
                    _ => 24,
                },
            });
            7
        }
        _ => return None,
    };
    found.bytes = found.bytes.get(skip..)?;
    Some(found)
}

/// A pack header or a packet, and where in the file it lies.
enum Unit<'a> {
    Pack {
        at: u64,
        clock: u64,
        mpeg1: bool,
        bytes: &'a [u8],
    },
    Packet {
        at: u64,
        id: u8,
        body: &'a [u8],
        bytes: &'a [u8],
    },
}

/// The units of a stretch of a file, one after another. Bytes that are none are passed over.
struct Units<'r, R> {
    file: &'r mut R,
    held: Vec<u8>,
    /// The file offset of `held[0]`.
    base: u64,
    at: usize,
    /// No unit beginning at or past this offset is given.
    end: u64,
    drained: bool,
    /// Whether a pack was met: begun inside a file, nothing before one is taken for a packet.
    in_step: bool,
    /// The bytes read at the next refill, larger each time, so that a look at one pack reads little.
    window: usize,
}

impl<'r, R: Read + Seek> Units<'r, R> {
    fn new(file: &'r mut R, from: u64, end: u64) -> io::Result<Self> {
        file.seek(SeekFrom::Start(from))?;
        Ok(Units {
            file,
            held: Vec::new(),
            base: from,
            at: 0,
            end,
            drained: false,
            in_step: from == 0,
            window: FIRST_WINDOW,
        })
    }

    /// Holds at least `need` bytes from the place reached, or all there are.
    fn hold(&mut self, need: usize) -> io::Result<()> {
        if self.held.len() - self.at >= need || self.drained {
            return Ok(());
        }
        self.held.drain(..self.at);
        self.base += self.at as u64;
        self.at = 0;
        let mut got = self.held.len();
        let want = self.window.max(need);
        self.window = (self.window * 2).min(WINDOW);
        self.held.resize(want.max(got), 0);
        while got < want {
            let read = self.file.read(&mut self.held[got..])?;
            if read == 0 {
                self.drained = true;
                break;
            }
            got += read;
        }
        self.held.truncate(got);
        Ok(())
    }

    fn next(&mut self) -> io::Result<Option<Unit<'_>>> {
        loop {
            self.hold(14)?;
            let rest = &self.held[self.at..];
            if rest.len() < 4 || self.base + self.at as u64 >= self.end {
                return Ok(None);
            }
            let unit =
                rest.starts_with(&[0, 0, 1]) && (rest[3] == PACK || self.in_step && rest[3] > PACK);
            if !unit {
                // The next place a prefix may begin.
                let skip = rest
                    .windows(3)
                    .skip(1)
                    .position(|w| w == [0, 0, 1])
                    .map_or(rest.len() - 2, |found| found + 1);
                self.at += skip;
                continue;
            }
            let id = rest[3];
            let at = self.base + self.at as u64;
            if id == PACK {
                let Some((clock, length, mpeg1)) = pack(rest) else {
                    self.at += 4;
                    continue;
                };
                self.hold(length)?;
                let from = self.at;
                let to = (from + length).min(self.held.len());
                self.at = to;
                self.in_step = true;
                return Ok(Some(Unit::Pack {
                    at,
                    clock,
                    mpeg1,
                    bytes: &self.held[from..to],
                }));
            }
            let Some(length) = rest.get(4..6) else {
                return Ok(None);
            };
            let length = 6 + usize::from(u16::from_be_bytes([length[0], length[1]]));
            self.hold(length)?;
            let from = self.at;
            // A packet cut off by the file's end gives what is there.
            let to = (from + length).min(self.held.len());
            self.at = to;
            let bytes = &self.held[from..to];
            return Ok(Some(Unit::Packet {
                at,
                id,
                body: bytes.get(6..).unwrap_or_default(),
                bytes,
            }));
        }
    }
}

/// The stream types a program stream map gives, each with its stream id.
fn stream_map(body: &[u8]) -> Vec<(u8, u8)> {
    let word = |at: usize| {
        body.get(at..at + 2)
            .map(|w| usize::from(u16::from_be_bytes([w[0], w[1]])))
    };
    let mut found = Vec::new();
    let Some(info) = word(2) else { return found };
    let Some(length) = word(4 + info) else {
        return found;
    };
    let mut at = 6 + info;
    let end = (at + length).min(body.len());
    while at + 4 <= end && found.len() < MAX_STREAMS {
        found.push((body[at + 1], body[at]));
        at += 4 + word(at + 2).unwrap_or(0);
    }
    found
}

/// Reads the tracks a file's first [`PROBE_BYTES`] hold.
///
/// # Errors
///
/// The file cannot be read.
pub fn head<R: Read + Seek>(file: &mut R) -> io::Result<Head> {
    let mut head = Head {
        steady: true,
        ..Head::default()
    };
    let mut types = Vec::new();
    let mut before = None;
    let (mut entries, mut stamped) = (None, None);
    let mut units = Units::new(file, 0, PROBE_BYTES)?;
    while let Some(unit) = units.next()? {
        match unit {
            Unit::Pack { clock, mpeg1, .. } => {
                if before.is_none() {
                    head.clock = clock;
                    head.mpeg1 = mpeg1;
                }
                head.steady &= before.is_none_or(|before| clock >= before);
                before = Some(clock);
            }
            Unit::Packet {
                id: STREAM_MAP,
                body,
                ..
            } => types = stream_map(body),
            Unit::Packet { id, body, .. } => {
                let Some(found) = payload(id, body) else {
                    continue;
                };
                let at = head
                    .streams
                    .iter()
                    .position(|s| s.id == found.id && s.sub == found.sub);
                let at = match at {
                    Some(at) => at,
                    None if head.streams.len() < MAX_STREAMS => {
                        head.streams.push(Elementary {
                            id: found.id,
                            sub: found.sub,
                            kind: found.kind,
                            stream_type: None,
                            lpcm: found.lpcm,
                            head: Vec::new(),
                        });
                        if let Some(time) = found.time {
                            head.first = Some(head.first.map_or(time, |first| first.min(time)));
                        }
                        head.streams.len() - 1
                    }
                    None => continue,
                };
                let h264 = types
                    .iter()
                    .any(|&(id, kind)| id == found.id && kind == H264_TYPE);
                if found.kind == Kind::Video && head.picture.is_none() {
                    stamped = stamped.or(found.time);
                    let (picture, entries) =
                        entries.get_or_insert_with(|| (found.id, Entries::new(h264)));
                    if *picture == found.id {
                        head.picture = entries
                            .packet((0, 0), found.time, found.bytes)
                            .map(|(_, time)| time);
                    }
                }
                // A picture is kept from where it says what it is: a capture may begin inside one.
                let kept = &mut head.streams[at].head;
                let from = match found.kind == Kind::Video && kept.is_empty() {
                    true => picture_begins(found.bytes, h264),
                    false => Some(0),
                };
                if let Some(bytes) = from.and_then(|from| found.bytes.get(from..)) {
                    let room = HEAD_BYTES.saturating_sub(kept.len());
                    kept.extend_from_slice(&bytes[..room.min(bytes.len())]);
                }
            }
        }
    }
    head.picture = head.picture.or(stamped);
    for stream in &mut head.streams {
        stream.stream_type = types
            .iter()
            .find(|(id, _)| *id == stream.id)
            .map(|(_, kind)| *kind);
    }
    Ok(head)
}

/// The first pack at or after `from`, within [`SAMPLE_BYTES`]: where it lies and its clock.
fn pack_after<R: Read + Seek>(file: &mut R, from: u64) -> io::Result<Option<(u64, u64)>> {
    let mut units = Units::new(file, from, from.saturating_add(SAMPLE_BYTES))?;
    while let Some(unit) = units.next()? {
        if let Unit::Pack { at, clock, .. } = unit {
            return Ok(Some((at, clock)));
        }
    }
    Ok(None)
}

/// The end of a file: its last clock and its last times.
#[derive(Default)]
struct Tail {
    clock: Option<u64>,
    picture: Option<u64>,
    sound: Option<u64>,
    went_back: bool,
}

fn tail<R: Read + Seek>(file: &mut R, size: u64) -> io::Result<Tail> {
    let mut length = TAIL_BYTES;
    loop {
        let mut found = Tail::default();
        let mut units = Units::new(file, size.saturating_sub(length), size)?;
        while let Some(unit) = units.next()? {
            match unit {
                Unit::Pack { clock, .. } => {
                    found.went_back |= found.clock.is_some_and(|before| clock < before);
                    found.clock = Some(clock);
                }
                Unit::Packet { id, body, .. } => {
                    let Some(part) = payload(id, body) else {
                        continue;
                    };
                    let last = match part.kind {
                        Kind::Video => &mut found.picture,
                        Kind::Audio => &mut found.sound,
                        Kind::Subtitle => continue,
                    };
                    *last = (*last).max(part.time);
                }
            }
        }
        let enough = found.clock.is_some() && (found.picture.is_some() || found.sound.is_some());
        if enough || length >= size || length >= TAIL_MOST {
            return Ok(found);
        }
        length *= 2;
    }
}

/// How long a file of `size` bytes plays, in milliseconds: from its earliest time to the end of its last, the last
/// picture lasting `picture_ticks`. `None` when its clock goes back somewhere, as where a disc's parts are joined, or
/// when its ends say no time: no length rather than a wrong one. A clock that begins again is looked for at places
/// through the file, so one in a part shorter than the way between two of them may not be seen.
///
/// # Errors
///
/// The file cannot be read.
pub fn length_ms<R: Read + Seek>(
    file: &mut R,
    size: u64,
    head: &Head,
    picture_ticks: u64,
) -> io::Result<Option<u64>> {
    if !head.steady {
        return Ok(None);
    }
    let tail = tail(file, size)?;
    let Some(last) = tail.clock else {
        return Ok(None);
    };
    if tail.went_back || last < head.clock {
        return Ok(None);
    }
    let mut places: Vec<u64> = (1..EVEN_SAMPLES).map(|n| size / EVEN_SAMPLES * n).collect();
    let mut near = NEAR_SAMPLE;
    while near < size / 2 {
        places.push(near);
        near += near / 4;
    }
    places.sort_unstable();
    let mut before = (0, head.clock);
    for place in places {
        let Some((at, clock)) = pack_after(file, place)? else {
            continue;
        };
        if at <= before.0 {
            continue;
        }
        if clock < before.1 || clock > last {
            return Ok(None);
        }
        before = (at, clock);
    }
    let picture = tail.picture.map(|time| time.saturating_add(picture_ticks));
    let ticks = match (head.first, picture.max(tail.sound)) {
        (Some(first), Some(end)) => end.checked_sub(first),
        _ => Some(last - head.clock),
    };
    Ok(ticks.map(|t| t / TICKS_PER_MS).filter(|ms| *ms > 0))
}

/// What a reading begun in the middle needs to know of a file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timing {
    /// The time of the item's beginning, in ticks: its first picture's, or its first sound's.
    pub origin: u64,
    /// The picture's stream id.
    pub picture: Option<u8>,
    /// Whether the picture is H.264.
    pub h264: bool,
    /// The sound tracks, in the order they first appear.
    pub sounds: Vec<(u8, Option<u8>)>,
}

impl Head {
    /// What a reading begun in the middle needs, taken from the first bytes.
    pub fn timing(&self) -> Timing {
        let picture = self.streams.iter().find(|s| s.kind == Kind::Video);
        Timing {
            origin: self.picture.or(self.first).unwrap_or(self.clock),
            picture: picture.map(|s| s.id),
            h264: picture.is_some_and(|s| s.stream_type == Some(H264_TYPE)),
            sounds: self
                .streams
                .iter()
                .filter(|s| s.kind == Kind::Audio)
                .map(|s| (s.id, s.sub))
                .collect(),
        }
    }
}

/// Frames a second as a fraction, by a sequence header's frame rate code from 1.
const FRAME_RATES: [(i64, i64); 8] = [
    (24_000, 1_001),
    (24, 1),
    (25, 1),
    (30_000, 1_001),
    (30, 1),
    (50, 1),
    (60_000, 1_001),
    (60, 1),
];

/// Where the first start code `code` accepts begins in `bytes`.
fn start_code(bytes: &[u8], code: impl Fn(u8) -> bool) -> Option<usize> {
    bytes
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && code(w[3]))
}

/// The temporal reference of the MPEG picture header at `at`: its place in display order in its group.
fn reference(bytes: &[u8], at: usize) -> Option<i64> {
    let b = bytes.get(at + 4..at + 6)?;
    Some(i64::from(b[0]) << 2 | i64::from(b[1] >> 6))
}

/// Where a picture packet lies: the offset of its pack, and its own.
type At = (u64, u64);

/// A sequence header whose picture's time is still to be read.
struct Waiting {
    at: At,
    /// The picture's temporal reference; none until it has begun.
    reference: Option<i64>,
    rate: (i64, i64),
}

/// Finds where a decoder can begin, a picture packet at a time, and when the picture there is shown.
///
/// A packet's time stamp is that of the first picture beginning in it, and a picture begins with the headers before
/// it. So a sequence header's packet may be stamped with the end of the group before, which shares it: the picture
/// after the header is then timed from the next stamped one of its group, by the two's temporal references.
struct Entries {
    h264: bool,
    waiting: Option<Waiting>,
}

impl Entries {
    fn new(h264: bool) -> Entries {
        Entries {
            h264,
            waiting: None,
        }
    }

    /// Takes the `bytes` of the picture packet at `at`, stamped `time`: the packet and time of a picture a decoder
    /// can begin at, when this packet settles one.
    fn packet(&mut self, at: At, time: Option<u64>, bytes: &[u8]) -> Option<(At, u64)> {
        let settled = match self.waiting.take() {
            Some(waiting) => self.follow(waiting, time, bytes),
            None => None,
        };
        let Some(begins) = picture_begins(bytes, self.h264) else {
            return settled;
        };
        self.waiting = None;
        let shared = start_code(&bytes[..begins], |c| match self.h264 {
            true => matches!(c & 0x9f, 1 | 5),
            false => c == 0,
        })
        .is_some();
        if !shared {
            return time.map(|time| (at, time)).or(settled);
        }
        // H.264 gives no reference to time it by: the next one is looked for.
        if !self.h264 {
            let header = &bytes[begins..];
            let rate = header
                .get(7)
                .and_then(|b| usize::from(b & 0x0f).checked_sub(1))
                .and_then(|code| FRAME_RATES.get(code));
            if let Some(&rate) = rate {
                self.waiting = Some(Waiting {
                    at,
                    reference: start_code(header, |c| c == 0).and_then(|p| reference(header, p)),
                    rate,
                });
            }
        }
        settled
    }

    /// Reads on for the time of a picture whose sequence header's packet was stamped with another's.
    fn follow(
        &mut self,
        mut waiting: Waiting,
        time: Option<u64>,
        mut bytes: &[u8],
    ) -> Option<(At, u64)> {
        let picture = |bytes: &[u8]| start_code(bytes, |c| c == 0);
        let wanted = match waiting.reference {
            Some(wanted) => wanted,
            // The picture itself has yet to come, and the packet's time is for what begins after it.
            None => {
                let Some(own) = picture(bytes) else {
                    self.waiting = Some(waiting);
                    return None;
                };
                let wanted = reference(bytes, own)?;
                waiting.reference = Some(wanted);
                bytes = &bytes[own + 4..];
                wanted
            }
        };
        let next = picture(bytes);
        let group = start_code(bytes, |c| c == 0xb3 || c == 0xb8);
        // Past its group, the references are another's.
        if group.is_some_and(|group| next.is_none_or(|next| group < next)) {
            return None;
        }
        match (time, next.and_then(|next| reference(bytes, next))) {
            (Some(time), Some(found)) => {
                let (frames, seconds) = waiting.rate;
                let ticks = (wanted - found) * 90_000 * seconds / frames;
                time.checked_add_signed(ticks)
                    .map(|time| (waiting.at, time))
            }
            _ => {
                if group.is_none() {
                    self.waiting = Some(waiting);
                }
                None
            }
        }
    }
}

/// Where a picture's bytes hold what a decoder begins at: MPEG's sequence header, H.264's sequence parameters.
fn picture_begins(bytes: &[u8], h264: bool) -> Option<usize> {
    bytes.windows(4).position(|w| {
        w[..3] == [0, 0, 1]
            && if h264 {
                w[3] & 0x9f == 0x07
            } else {
                w[3] == 0xb3
            }
    })
}

/// A pack at or before `clock`, near the last such, by halving.
fn pack_before<R: Read + Seek>(file: &mut R, size: u64, clock: u64) -> io::Result<u64> {
    let (mut low, mut high) = (0, size);
    while high.saturating_sub(low) > 64 * 1024 {
        let middle = low + (high - low) / 2;
        match pack_after(file, middle)? {
            Some((at, found)) if found <= clock => low = at,
            _ => high = middle,
        }
    }
    Ok(low)
}

/// `time` over five bytes, as [`stamp`] reads it, saying that no decoding time follows.
fn written(time: u64) -> [u8; 5] {
    let bits = |from: u32, mask: u64| ((time >> from) & mask) as u8;
    [
        0x21 | bits(30, 7) << 1,
        bits(22, 0xff),
        bits(15, 0x7f) << 1 | 1,
        bits(7, 0xff),
        bits(0, 0x7f) << 1 | 1,
    ]
}

/// The picture packet `bytes` written anew: it begins where a decoder does and is stamped `time`. A demuxer gives a
/// packet's time to what is first in it, which may be the end of the picture before. `None` for a packet that holds
/// no such beginning.
fn begun_at(bytes: &[u8], h264: bool, time: u64) -> Option<Vec<u8>> {
    let body = bytes.get(6..)?;
    let (_, at) = packet_header(body);
    let payload = body.get(at..)?;
    let rest = payload.get(picture_begins(payload, h264)?..)?;
    let mut header = match body.first() {
        Some(&flags) if flags & 0xc0 == 0x80 => vec![flags, 0x80, 5],
        _ => Vec::new(),
    };
    header.extend(written(time));
    let length = u16::try_from(header.len() + rest.len()).ok()?;
    let mut packet = bytes.get(..4)?.to_vec();
    packet.extend(length.to_be_bytes());
    packet.extend(header);
    packet.extend_from_slice(rest);
    Some(packet)
}

/// Where a reading begins.
struct Place {
    /// The offset of its pack.
    pack: u64,
    /// The offset of the picture packet a decoder begins at; none for a file with no picture.
    picture: Option<u64>,
    /// The time shown there, in ticks.
    time: u64,
}

/// Where a decoder can begin at or before `target`.
fn place<R: Read + Seek>(
    file: &mut R,
    size: u64,
    timing: &Timing,
    target: u64,
) -> io::Result<Option<Place>> {
    for back in BACK_MS {
        let from = pack_before(file, size, target.saturating_sub(back * TICKS_PER_MS))?;
        let mut units = Units::new(file, from, from.saturating_add(LOOK_BYTES))?;
        let (mut pack_at, mut found) = (None, None);
        let mut entries = Entries::new(timing.h264);
        while let Some(unit) = units.next()? {
            match unit {
                Unit::Pack { at, clock, .. } => {
                    if clock > target {
                        break;
                    }
                    pack_at = Some(at);
                }
                Unit::Packet { at, id, body, .. } => {
                    let Some(part) = payload(id, body) else {
                        continue;
                    };
                    let Some(pack) = pack_at else { continue };
                    let here = match timing.picture {
                        Some(picture) if part.id == picture => entries
                            .packet((pack, at), part.time, part.bytes)
                            .map(|((pack, at), time)| Place {
                                pack,
                                picture: Some(at),
                                time,
                            }),
                        None if part.kind == Kind::Audio => part.time.map(|time| Place {
                            pack,
                            picture: None,
                            time,
                        }),
                        _ => None,
                    };
                    found = here.filter(|here| here.time <= target).or(found);
                }
            }
        }
        if found.is_some() || from == 0 {
            return Ok(found);
        }
    }
    Ok(None)
}

/// A program stream read from a place on.
#[derive(Debug)]
pub struct Begun<R> {
    first: Cursor<Vec<u8>>,
    rest: R,
}

impl<R: Read> Read for Begun<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.first.read(buffer)? {
            0 => self.rest.read(buffer),
            read => Ok(read),
        }
    }
}

/// Reads `file` from a place a decoder can begin at, at or a little before `at_ms` on the item's clock, and says the
/// time on that clock of what is shown first. The whole file, at 0, when no such place is found.
///
/// The first picture packet of a reading begun in the middle begins where a decoder does and carries the time of the
/// picture there, and the picture packets before it are left out.
///
/// A demuxer numbers sound tracks as they appear, so in the first bytes of a reading begun in the middle a track's
/// packets are left out until every track before it has appeared. That holds for the first [`ORDER_BYTES`] bytes
/// alone: a track with no packet in them leaves the later ones silent until there, and after them they may be numbered
/// out of order.
///
/// # Errors
///
/// The file cannot be read.
pub fn begin<R: Read + Seek>(
    mut file: R,
    size: u64,
    timing: &Timing,
    at_ms: u64,
) -> io::Result<(Begun<R>, u64)> {
    let target = at_ms
        .saturating_sub(LEAD_MS)
        .saturating_mul(TICKS_PER_MS)
        .saturating_add(timing.origin);
    let found = match at_ms > LEAD_MS {
        true => place(&mut file, size, timing, target)?,
        false => None,
    };
    let (mut from, mut picture, time) = match found {
        Some(place) if place.pack > 0 => (place.pack, place.picture, place.time),
        _ => (0, None, timing.origin),
    };
    let begins_ms = time.saturating_sub(timing.origin) / TICKS_PER_MS;
    let mut first = Vec::new();
    if from > 0 {
        let mut seen = vec![false; timing.sounds.len()];
        let mut units = Units::new(&mut file, from, from.saturating_add(ORDER_BYTES))?;
        while (picture.is_some() || seen.len() > 1 && seen.contains(&false))
            && let Some(unit) = units.next()?
        {
            let (at, bytes, part) = match unit {
                Unit::Pack { at, bytes, .. } => (at, bytes, None),
                Unit::Packet {
                    at,
                    id,
                    body,
                    bytes,
                } => {
                    let part = payload(id, body).map(|p| (p.kind, p.id, p.sub));
                    (at, bytes, part)
                }
            };
            from = at + bytes.len() as u64;
            match part {
                Some((Kind::Audio, id, sub)) => {
                    if let Some(track) = timing.sounds.iter().position(|s| *s == (id, sub)) {
                        if !seen[..track].iter().all(|seen| *seen) {
                            continue;
                        }
                        seen[track] = true;
                    }
                }
                Some((Kind::Video, id, _)) if picture.is_some() && timing.picture == Some(id) => {
                    if picture == Some(at) {
                        picture = None;
                        match begun_at(bytes, timing.h264, time) {
                            Some(packet) => first.extend(packet),
                            None => first.extend_from_slice(bytes),
                        }
                    }
                    continue;
                }
                _ => {}
            }
            first.extend_from_slice(bytes);
        }
    }
    file.seek(SeekFrom::Start(from))?;
    Ok((
        Begun {
            first: Cursor::new(first),
            rest: file,
        },
        begins_ms,
    ))
}
