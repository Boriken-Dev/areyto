//! Following a transport stream: whole packets out, and the tables a
//! decoder needs before anything else.
//!
//! A decoder that joins a stream can do nothing until it has seen the
//! program association table (PID 0), which says where each program's map
//! table is, and that map table, which says what the program's streams
//! are. Both repeat, but a joiner handed the last ones first does not have
//! to wait for them.

use std::collections::HashMap;

use cibucan_media::formats::codec;

use crate::mpegts::sync::{SYNC_BYTE, find_sync};

/// The size of the part of a packet every packet size shares.
const PACKET: usize = 188;
/// The PID of the program association table.
const PAT_PID: u16 = 0;
/// The table ids of a program association and a program map section.
const PAT_TABLE: u8 = 0x00;
const PMT_TABLE: u8 = 0x02;
/// How many consecutive packets are taken as a boundary found.
const SURE_PACKETS: usize = 3;
/// How much is searched for a packet boundary before the bytes are handed
/// on as they are.
const LOOK_LIMIT: usize = 64 * 1024;
/// How many programs' map tables are kept.
const MAX_PROGRAMS: usize = 16;
/// The most packets one section is followed across. A map table fits in a
/// few; anything longer is not one worth keeping.
const MAX_SECTION_PACKETS: usize = 8;

/// A section being collected: the packets seen and the section's bytes.
struct Building {
    packets: Vec<u8>,
    count: usize,
    section: Vec<u8>,
}

/// One transport stream, followed from wherever its bytes start.
#[derive(Default)]
pub struct TsTracker {
    /// Bytes that do not make a whole packet yet.
    carry: Vec<u8>,
    packet_size: Option<usize>,
    /// The packets of the last complete association table.
    pat: Option<Vec<u8>>,
    /// The PIDs of the map tables it lists, in its order.
    pmt_pids: Vec<u16>,
    /// The packets of the last complete map table on each of those PIDs.
    pmts: HashMap<u16, Vec<u8>>,
    building: HashMap<u16, Building>,
    /// The preamble as last reported.
    reported: Vec<u8>,
    /// The stream the first program is cut by: its picture, or its
    /// sound when it has none.
    paced: Option<(u16, Paced)>,
    /// What the first program's map table says its picture and its
    /// sound are, in the names of `cibucan_media::formats::codec`.
    carried: (Option<&'static str>, Option<&'static str>),
    /// Where the bytes last answered can be cut, and the time there.
    cuts: Vec<(usize, Option<u64>)>,
}

/// What a program is cut by, and so how a place to cut is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paced {
    Mpeg2,
    H264,
    Hevc,
    /// Sound alone: every frame of it stands by itself.
    Sound,
}

impl Paced {
    /// The kind of an elementary stream, by its type in the map table.
    fn of(stream_type: u8) -> Option<Paced> {
        Some(match stream_type {
            0x01 | 0x02 => Paced::Mpeg2,
            0x1b => Paced::H264,
            0x24 => Paced::Hevc,
            0x03 | 0x04 | 0x0f | 0x11 | 0x81 | 0x87 => Paced::Sound,
            _ => return None,
        })
    }

    /// Whether the start of an access unit is one a decoder can begin
    /// at: it carries what a picture is decoded with, or is one whole.
    fn begins(self, unit: &[u8]) -> bool {
        self == Paced::Sound
            || unit.windows(4).any(|code| {
                code[..3] == [0, 0, 1]
                    && match self {
                        Paced::Mpeg2 => code[3] == 0xb3,
                        Paced::H264 => matches!(code[3] & 0x1f, 5 | 7),
                        Paced::Hevc => matches!((code[3] >> 1) & 0x3f, 16..=21 | 32..=34),
                        Paced::Sound => true,
                    }
            })
    }
}

impl core::fmt::Debug for TsTracker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TsTracker")
            .field("packet_size", &self.packet_size)
            .field("carried", &self.carried)
            .field("cuts", &self.cuts)
            .finish_non_exhaustive()
    }
}

impl TsTracker {
    /// A tracker that has seen nothing.
    pub fn new() -> TsTracker {
        TsTracker::default()
    }

    /// Takes the next bytes of the stream.
    ///
    /// Answers the whole packets now complete, which is every byte given
    /// so far but an incomplete last packet and anything before the first
    /// packet boundary; and the preamble, when it is not the one last
    /// answered: the packets of the last association table, then those of
    /// each map table it lists.
    ///
    /// Bytes in which no boundary is found are handed on unchanged once
    /// there are too many to hold, so a stream that is not a transport
    /// stream after all still flows.
    pub fn push(&mut self, bytes: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
        self.carry.extend_from_slice(bytes);
        self.cuts.clear();
        let mut out = Vec::new();
        loop {
            let Some(size) = self.packet_size else {
                match find_sync(&self.carry).filter(|sync| sync.packets >= SURE_PACKETS) {
                    Some(sync) => {
                        self.carry.drain(..sync.offset);
                        self.packet_size = Some(sync.packet_size);
                        continue;
                    }
                    None => {
                        if self.carry.len() > LOOK_LIMIT {
                            out.append(&mut self.carry);
                        }
                        break;
                    }
                }
            };
            let whole = self.carry.len() / size;
            let good = (0..whole)
                .take_while(|packet| self.carry[packet * size] == SYNC_BYTE)
                .count();
            let aligned: Vec<u8> = self.carry.drain(..good * size).collect();
            for (index, packet) in aligned.chunks_exact(size).enumerate() {
                self.see(packet);
                if let Some(time) = self.cut(packet) {
                    self.cuts.push((out.len() + index * size, time));
                }
            }
            out.extend_from_slice(&aligned);
            if good == whole {
                break;
            }
            // A packet that does not start with the sync byte: the
            // boundary moved, and is looked for again from here.
            self.packet_size = None;
        }
        (out, self.changed_preamble())
    }

    /// The distance from one packet to the next in the bytes [`push`](TsTracker::push) answers, once found.
    pub fn packet_size(&self) -> Option<usize> {
        self.packet_size
    }

    /// Where the bytes last answered by [`push`](TsTracker::push) can be
    /// cut: the offset of each packet that starts a picture a decoder can
    /// begin at (or, in a stream of sound alone, any frame), with the
    /// stream's time there in milliseconds when the packet says. Empty
    /// until the first program's map table has been seen.
    pub fn cuts(&self) -> &[(usize, Option<u64>)] {
        &self.cuts
    }

    /// The codecs of the first program's picture and of its sound, as
    /// its map table types them, once one has been seen: each `None`
    /// for a type this does not know, or a stream the program has not.
    pub fn carried(&self) -> (Option<&'static str>, Option<&'static str>) {
        self.carried
    }

    /// Whether `packet` starts something the stream can be cut before,
    /// and the time it carries.
    fn cut(&self, packet: &[u8]) -> Option<Option<u64>> {
        let (paced_pid, paced) = self.paced?;
        let pid = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        // Only the packet a frame starts in.
        if pid != paced_pid || packet[1] & 0x40 == 0 {
            return None;
        }
        let (marked, payload) = match packet[3] & 0x30 {
            0x10 => (false, &packet[4..PACKET]),
            0x30 => {
                let field = usize::from(packet[4]);
                // The stream may say itself that a decoder can begin here.
                let marked = field > 0 && packet[5] & 0x40 != 0;
                (marked, packet.get(5 + field..PACKET)?)
            }
            _ => return None,
        };
        if payload.len() < 9 || payload[..3] != [0, 0, 1] {
            return None;
        }
        let time = stamp_of(payload).map(|ticks| ticks / 90);
        let unit = payload
            .get(9 + usize::from(payload[8])..)
            .unwrap_or_default();
        (marked || paced.begins(unit)).then_some(time)
    }

    /// The preamble, when there is one and it is not the one last answered.
    fn changed_preamble(&mut self) -> Option<Vec<u8>> {
        let mut preamble = self.pat.clone()?;
        for pid in &self.pmt_pids {
            if let Some(packets) = self.pmts.get(pid) {
                preamble.extend_from_slice(packets);
            }
        }
        if preamble == self.reported {
            return None;
        }
        self.reported.clone_from(&preamble);
        Some(preamble)
    }

    /// Looks at one packet, for the tables.
    fn see(&mut self, packet: &[u8]) {
        let pid = u16::from(packet[1] & 0x1f) << 8 | u16::from(packet[2]);
        if pid != PAT_PID && !self.pmt_pids.contains(&pid) {
            return;
        }
        // Where the payload starts: after the header, and after the
        // adaptation field when the packet has one.
        let payload = match packet[3] & 0x30 {
            0x10 => &packet[4..PACKET],
            0x30 => match packet.get(5 + usize::from(packet[4])..PACKET) {
                Some(payload) => payload,
                None => return,
            },
            _ => return,
        };
        let starts = packet[1] & 0x40 != 0;
        if starts {
            // The first payload byte says how far in the section starts; an adaptation field may leave none.
            let section = payload
                .first()
                .and_then(|pointer| payload.get(1 + usize::from(*pointer)..));
            let Some(section) = section else {
                self.building.remove(&pid);
                return;
            };
            self.building.insert(
                pid,
                Building {
                    packets: packet.to_vec(),
                    count: 1,
                    section: section.to_vec(),
                },
            );
        } else if let Some(building) = self.building.get_mut(&pid) {
            if building.count == MAX_SECTION_PACKETS {
                self.building.remove(&pid);
                return;
            }
            building.packets.extend_from_slice(packet);
            building.count += 1;
            building.section.extend_from_slice(payload);
        }

        let Some(building) = self.building.get(&pid) else {
            return;
        };
        let section = &building.section;
        if section.len() < 3 {
            return;
        }
        let length = 3 + (usize::from(section[1] & 0x0f) << 8 | usize::from(section[2]));
        if section.len() < length {
            return;
        }
        let Some(building) = self.building.remove(&pid) else {
            return;
        };
        let section = &building.section[..length];
        // Eight bytes of header and four of checksum around the body, and
        // a table that is in force now rather than announced for later.
        if length < 12 || section[5] & 0x01 == 0 {
            return;
        }
        match (pid, section[0]) {
            (PAT_PID, PAT_TABLE) => {
                self.pmt_pids.clear();
                for entry in section[8..length - 4].as_chunks::<4>().0 {
                    let program = u16::from(entry[0]) << 8 | u16::from(entry[1]);
                    let map = u16::from(entry[2] & 0x1f) << 8 | u16::from(entry[3]);
                    // Program 0 points at the network table, not a program.
                    let listed = self.pmt_pids.contains(&map);
                    if program != 0 && !listed && self.pmt_pids.len() < MAX_PROGRAMS {
                        self.pmt_pids.push(map);
                    }
                }
                let listed = &self.pmt_pids;
                self.pmts.retain(|pid, _| listed.contains(pid));
                self.building
                    .retain(|pid, _| *pid == PAT_PID || listed.contains(pid));
                self.pat = Some(building.packets);
            }
            (pid, PMT_TABLE) if pid != PAT_PID => {
                if self.pmt_pids.first() == Some(&pid) {
                    self.paced = paced_by(section);
                    self.carried = carried_by(section);
                }
                self.pmts.insert(pid, building.packets);
            }
            _ => {}
        }
    }
}

/// The time the frame that starts in `payload`, the head of a packetized stream, is shown at.
fn stamp_of(payload: &[u8]) -> Option<u64> {
    let stamped = payload.len() >= 14 && payload[..3] == [0, 0, 1] && payload[7] & 0x80 != 0;
    stamped.then(|| {
        u64::from(payload[9] >> 1 & 0x07) << 30
            | u64::from(payload[10]) << 22
            | u64::from(payload[11] >> 1) << 15
            | u64::from(payload[12]) << 7
            | u64::from(payload[13] >> 1)
    })
}

/// The time the frame that starts in `packet` is shown at, in the 33 bits of the stream's 90 kHz clock: what a
/// [`cut`](TsTracker::cuts) gives in milliseconds, exact. `None` for a packet no frame with a time starts in.
pub fn shown_at(packet: &[u8]) -> Option<u64> {
    let packet = packet.get(..PACKET)?;
    if packet[0] != SYNC_BYTE || packet[1] & 0x40 == 0 {
        return None;
    }
    match packet[3] & 0x30 {
        0x10 => stamp_of(&packet[4..]),
        0x30 => stamp_of(packet.get(5 + usize::from(packet[4])..)?),
        _ => None,
    }
}

/// The elementary streams of a map table: each one's type, its PID and
/// what the table says more of it.
fn streams_of(section: &[u8]) -> impl Iterator<Item = (u8, u16, &[u8])> {
    let described = |section: &[u8]| {
        Some(12 + (usize::from(section.get(10)? & 0x0f) << 8 | usize::from(*section.get(11)?)))
    };
    let all = described(section)
        .and_then(|from| section.get(from..section.len().checked_sub(4)?))
        .unwrap_or_default();
    let mut left = all;
    core::iter::from_fn(move || {
        if left.len() < 5 {
            return None;
        }
        let pid = u16::from(left[1] & 0x1f) << 8 | u16::from(left[2]);
        let more = usize::from(left[3] & 0x0f) << 8 | usize::from(left[4]);
        let stream = (left[0], pid, left.get(5..5 + more)?);
        left = &left[5 + more..];
        Some(stream)
    })
}

/// What a program's map table says its first picture and its first
/// sound are, by their types. A stream of private data is the sound a
/// descriptor says it is, which is how AC-3 is carried outside America.
fn carried_by(section: &[u8]) -> (Option<&'static str>, Option<&'static str>) {
    let (mut picture, mut sound) = (None, None);
    for (kind, _, more) in streams_of(section) {
        let tagged = |tag: u8| {
            let mut left = more;
            core::iter::from_fn(|| {
                let found = *left.first()?;
                left = left.get(2 + usize::from(*left.get(1)?)..)?;
                Some(found)
            })
            .any(|found| found == tag)
        };
        match kind {
            0x02 => picture = picture.or(Some(codec::MPEG2)),
            0x1b => picture = picture.or(Some(codec::H264)),
            0x24 => picture = picture.or(Some(codec::HEVC)),
            0x03 | 0x04 => sound = sound.or(Some(codec::MP2)),
            0x0f => sound = sound.or(Some(codec::AAC)),
            0x81 => sound = sound.or(Some(codec::AC3)),
            0x87 => sound = sound.or(Some(codec::EAC3)),
            0x06 if tagged(0x6a) => sound = sound.or(Some(codec::AC3)),
            0x06 if tagged(0x7a) => sound = sound.or(Some(codec::EAC3)),
            _ => {}
        }
    }
    (picture, sound)
}

/// The stream a program is cut by, from its map table: its first picture,
/// or its first sound when it has no picture.
fn paced_by(section: &[u8]) -> Option<(u16, Paced)> {
    let described =
        12 + (usize::from(section.get(10)? & 0x0f) << 8 | usize::from(*section.get(11)?));
    let mut streams = section.get(described..section.len().checked_sub(4)?)?;
    let mut sound = None;
    while streams.len() >= 5 {
        let pid = u16::from(streams[1] & 0x1f) << 8 | u16::from(streams[2]);
        let described = usize::from(streams[3] & 0x0f) << 8 | usize::from(streams[4]);
        match Paced::of(streams[0]) {
            Some(Paced::Sound) => sound = sound.or(Some((pid, Paced::Sound))),
            Some(picture) => return Some((pid, picture)),
            None => {}
        }
        streams = streams.get(5 + described..)?;
    }
    sound
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One packet on `pid` whose payload is `payload`, padded with `0xff`.
    pub(crate) fn packet(pid: u16, starts: bool, counter: u8, payload: &[u8]) -> Vec<u8> {
        let mut packet = vec![
            SYNC_BYTE,
            (u8::from(starts) << 6) | (pid >> 8) as u8,
            pid as u8,
            0x10 | (counter & 0x0f),
        ];
        packet.extend_from_slice(payload);
        packet.resize(PACKET, 0xff);
        packet
    }

    /// A section with this table id and body, as the payload of the packet
    /// it starts in: a pointer, the header, the body, and a checksum that
    /// is not checked.
    pub(crate) fn section(table: u8, body: &[u8]) -> Vec<u8> {
        let length = 5 + body.len() + 4;
        let mut bytes = vec![0x00, table, 0xb0 | (length >> 8) as u8, length as u8];
        bytes.extend_from_slice(&[0x00, 0x01, 0xc1, 0x00, 0x00]);
        bytes.extend_from_slice(body);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes
    }

    /// An association table that puts program 1's map on `map`.
    pub(crate) fn pat(counter: u8, map: u16) -> Vec<u8> {
        let body = [0x00, 0x01, 0xe0 | (map >> 8) as u8, map as u8];
        packet(PAT_PID, true, counter, &section(PAT_TABLE, &body))
    }

    /// A map table on `pid` with one video stream.
    pub(crate) fn pmt(pid: u16, counter: u8) -> Vec<u8> {
        let body = [0xe1, 0x00, 0xf0, 0x00, 0x02, 0xe1, 0x00, 0xf0, 0x00];
        packet(pid, true, counter, &section(PMT_TABLE, &body))
    }

    fn video(counter: u8) -> Vec<u8> {
        packet(0x100, false, counter, &[counter; 16])
    }

    #[test]
    fn a_frames_time_is_read_to_the_tick_from_the_packet_it_starts_in() {
        let ticks = (1 << 32) + 12_345;
        let started = frame(0x100, 0, ticks, &[0, 0, 1, 0xb3]);
        assert_eq!(shown_at(&started), Some(ticks));
        assert_eq!(shown_at(&video(1)), None);
        assert_eq!(shown_at(&started[..100]), None);
    }

    #[test]
    fn a_table_packet_whose_adaptation_field_leaves_no_payload_is_passed_over() {
        let mut tracker = TsTracker::new();
        for pid in [PAT_PID, 0x30] {
            // The table announces the map's PID, so that its packets are looked into as well.
            tracker.push(&pat(0, 0x30));
            for length in 176..=255u8 {
                let mut full = packet(pid, true, 0, &[]);
                full[3] = 0x30;
                full[4] = length;
                tracker.push(&full);
            }
        }
        tracker.push(&pat(1, 0x30));
        let (_, preamble) = tracker.push(&pmt(0x30, 1));
        assert!(preamble.is_some(), "the stream is still followed");
    }

    /// The start of a frame on `pid`, shown at `ticks` of the 90 kHz
    /// clock, whose first bytes are `unit`.
    fn frame(pid: u16, counter: u8, ticks: u64, unit: &[u8]) -> Vec<u8> {
        let stamp = [
            0x21 | ((ticks >> 30) as u8 & 0x07) << 1,
            (ticks >> 22) as u8,
            ((ticks >> 15) as u8 & 0x7f) << 1 | 1,
            (ticks >> 7) as u8,
            (ticks as u8 & 0x7f) << 1 | 1,
        ];
        let mut payload = vec![0, 0, 1, 0xe0, 0, 0, 0x80, 0x80, 5];
        payload.extend_from_slice(&stamp);
        payload.extend_from_slice(unit);
        packet(pid, true, counter, &payload)
    }

    /// A map table on `pid` whose streams are these types, on PIDs from
    /// 0x100 up.
    fn map_of(pid: u16, types: &[u8]) -> Vec<u8> {
        let mut body = vec![0xe1, 0x00, 0xf0, 0x00];
        for (index, kind) in types.iter().enumerate() {
            body.extend_from_slice(&[*kind, 0xe1, index as u8, 0xf0, 0x00]);
        }
        packet(pid, true, 0, &section(PMT_TABLE, &body))
    }

    #[test]
    fn the_map_table_says_what_the_program_carries() {
        let carried = |tables: &[Vec<u8>]| {
            let mut tracker = TsTracker::new();
            tracker.push(&[pat(0, 0x1000)].concat());
            tracker.push(&tables.concat());
            // Enough packets for the stream to be taken for one.
            tracker.push(&[packet(0x1fff, false, 0, &[]), packet(0x1fff, false, 1, &[])].concat());
            tracker.carried()
        };
        // Nothing, before a map table is seen.
        assert_eq!(carried(&[]), (None, None));
        // A broadcast in America: MPEG-2 and AC-3, and a second sound
        // that is not the one said.
        assert_eq!(
            carried(&[map_of(0x1000, &[0x02, 0x81, 0x0f])]),
            (Some("mpeg2video"), Some("ac3"))
        );
        assert_eq!(
            carried(&[map_of(0x1000, &[0x0f, 0x1b])]),
            (Some("h264"), Some("aac"))
        );
        assert_eq!(
            carried(&[map_of(0x1000, &[0x24, 0x87])]),
            (Some("hevc"), Some("eac3"))
        );
        // Sound alone, and a type nothing here knows.
        assert_eq!(
            carried(&[map_of(0x1000, &[0x04, 0xea])]),
            (None, Some("mp2"))
        );
        // Private data that a descriptor says is AC-3, after one that
        // says something else, as it is carried in Europe.
        let mut body = vec![0xe1, 0x00, 0xf0, 0x00];
        body.extend_from_slice(&[0x1b, 0xe1, 0x00, 0xf0, 0x00]);
        body.extend_from_slice(&[0x06, 0xe1, 0x01, 0xf0, 0x09]);
        body.extend_from_slice(&[0x0a, 0x04, b'e', b'n', b'g', 0x00, 0x6a, 0x01, 0x00]);
        let private = packet(0x1000, true, 0, &section(PMT_TABLE, &body));
        assert_eq!(carried(&[private]), (Some("h264"), Some("ac3")));
    }

    #[test]
    fn a_stream_can_be_cut_where_a_decoder_can_begin() {
        // MPEG-2: a picture that brings its sequence header, and two that
        // do not; then the next one that does, three seconds on.
        let key = [0, 0, 1, 0xb3, 0x16, 0, 0xf0];
        let other = [0, 0, 1, 0x00, 0x00, 0x58];
        let stream = [
            pat(0, 0x1000),
            pmt(0x1000, 0),
            frame(0x100, 0, 900_000, &key),
            video(1),
            frame(0x100, 2, 903_000, &other),
            frame(0x100, 3, 906_000, &other),
            frame(0x100, 4, 1_170_000, &key),
        ]
        .concat();
        let mut tracker = TsTracker::new();
        let (out, _) = tracker.push(&stream);
        assert_eq!(out, stream);
        assert_eq!(
            tracker.cuts(),
            [(2 * PACKET, Some(10_000)), (6 * PACKET, Some(13_000))]
        );
        // Asked again with nothing new, there is nothing to cut.
        tracker.push(&[]);
        assert!(tracker.cuts().is_empty());

        // H.264: a frame that is whole in itself, or brings its
        // parameters; and one the stream itself marks, whatever it holds.
        let idr = [0, 0, 1, 0x09, 0x10, 0, 0, 1, 0x67, 0x64];
        let inter = [0, 0, 1, 0x09, 0x30, 0, 0, 1, 0x41, 0x9a];
        let mut marked = frame(0x100, 3, 180_000, &inter);
        // An adaptation field of one byte that says "begin here".
        marked.splice(3..4, [0x30 | 3, 1, 0x40]);
        marked.truncate(PACKET);
        let stream = [
            pat(0, 0x1000),
            map_of(0x1000, &[0x0f, 0x1b]),
            frame(0x101, 0, 0, &idr),
            frame(0x101, 1, 3_000, &inter),
            frame(0x100, 0, 90_000, &[0xff, 0xf1]),
            marked.clone(),
        ]
        .concat();
        let mut tracker = TsTracker::new();
        tracker.push(&stream);
        // The picture is on the second stream; the sound's frames are
        // not places to cut while there is a picture.
        assert_eq!(tracker.cuts(), [(2 * PACKET, Some(0))]);

        // Sound alone: any frame.
        let stream = [
            pat(0, 0x1000),
            map_of(0x1000, &[0x0f]),
            frame(0x100, 0, 90_000, &[0xff, 0xf1]),
            frame(0x100, 1, 92_000, &[0xff, 0xf1]),
            marked,
        ]
        .concat();
        let mut tracker = TsTracker::new();
        tracker.push(&stream);
        assert_eq!(
            tracker
                .cuts()
                .iter()
                .map(|(at, _)| at / PACKET)
                .collect::<Vec<_>>(),
            [2, 3, 4]
        );
    }

    #[test]
    fn bytes_given_in_pieces_come_out_as_whole_packets_and_nothing_is_lost() {
        let stream: Vec<u8> = (0..40).flat_map(video).collect();
        let mut tracker = TsTracker::new();
        let mut out = Vec::new();
        // Pieces of 100 bytes split every packet.
        for piece in stream.chunks(100) {
            let (aligned, _) = tracker.push(piece);
            assert_eq!(aligned.len() % PACKET, 0, "{} bytes", aligned.len());
            assert!(aligned.chunks(PACKET).all(|packet| packet[0] == SYNC_BYTE));
            out.extend(aligned);
        }
        assert_eq!(out, stream);
    }

    #[test]
    fn what_comes_before_the_first_packet_is_dropped_and_a_lost_boundary_is_found_again() {
        let packets: Vec<u8> = (0..10).flat_map(video).collect();
        let mut tracker = TsTracker::new();

        // Half a packet first, as a client that tuned in mid-packet gets.
        let mut started = vec![0xaa; 77];
        started.extend_from_slice(&packets);
        assert_eq!(tracker.push(&started).0, packets);

        // Then bytes go missing, and the stream carries on from elsewhere.
        let mut resumed = vec![0x55; 31];
        resumed.extend_from_slice(&packets);
        assert_eq!(tracker.push(&resumed).0, packets);
    }

    #[test]
    fn bytes_that_are_no_transport_stream_are_handed_on_once_there_are_too_many() {
        let mut tracker = TsTracker::new();
        let noise = vec![0x11; LOOK_LIMIT / 2 + 1];
        assert!(tracker.push(&noise).0.is_empty());
        let (out, preamble) = tracker.push(&noise);
        assert_eq!((out.len(), preamble), (noise.len() * 2, None));
    }

    #[test]
    fn the_preamble_is_the_association_table_then_the_map_table_it_lists() {
        let mut tracker = TsTracker::new();
        let mut stream = Vec::new();
        for packet in [video(0), pat(0, 0x30), video(1), video(2)] {
            stream.extend(packet);
        }
        // The association table alone, until the map table is seen.
        assert_eq!(tracker.push(&stream).1, Some(pat(0, 0x30)));

        // A map table on a PID the association table does not list is
        // some other table.
        let mut more = pmt(0x31, 0);
        more.extend(pmt(0x30, 0));
        more.extend(video(3));
        let both = [pat(0, 0x30), pmt(0x30, 0)].concat();
        assert_eq!(tracker.push(&more).1, Some(both));

        // The same tables again are nothing new; a later copy of one is.
        assert_eq!(tracker.push(&video(4)).1, None);
        let later = [pat(1, 0x30), pmt(0x30, 0)].concat();
        assert_eq!(tracker.push(&pat(1, 0x30)).1, Some(later));

        // The program moves to another PID: its old map table is dropped.
        assert_eq!(tracker.push(&pat(2, 0x40)).1, Some(pat(2, 0x40)));
        let moved = [pat(2, 0x40), pmt(0x40, 5)].concat();
        assert_eq!(tracker.push(&pmt(0x40, 5)).1, Some(moved));
    }

    #[test]
    fn a_table_that_spans_packets_is_kept_whole() {
        // A map table long enough to need a second packet.
        let body: Vec<u8> = [0xe1, 0x00, 0xf0, 0x00]
            .into_iter()
            .chain((0..50).flat_map(|n| [0x02, 0xe1, n, 0xf0, 0x00]))
            .collect();
        let whole = section(PMT_TABLE, &body);
        let (first, rest) = whole.split_at(PACKET - 4);
        let packets = [packet(0x30, true, 0, first), packet(0x30, false, 1, rest)].concat();

        let mut tracker = TsTracker::new();
        let mut stream = pat(0, 0x30);
        stream.extend_from_slice(&packets);
        stream.extend(video(0));
        let expected = [pat(0, 0x30), packets].concat();
        assert_eq!(tracker.push(&stream).1, Some(expected));
    }
}
