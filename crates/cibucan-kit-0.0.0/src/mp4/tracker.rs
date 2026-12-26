//! Following a fragmented MP4 stream: whole fragments out, and the
//! initialization segment a decoder needs before any of them.
//!
//! A fragmented MP4 is a run of boxes, each a four-byte length, a
//! four-byte type and a body. It opens with `ftyp` and `moov`, which say
//! what the tracks are; after that come fragments, each a `moof` that
//! describes a run of samples and the `mdat` that holds them. A fragment
//! decodes by itself once the opening boxes are known, and not at all
//! without them; and by itself only when the picture in it starts with
//! one a decoder can begin at, which a stream made in fragments shorter
//! than its groups of pictures does not always.

/// The length and type every box starts with.
const HEADER: usize = 8;
/// The most that is held waiting for a box to end. A fragment is a couple
/// of seconds of video; anything this long is not one.
const HELD_LIMIT: usize = 64 * 1024 * 1024;

/// One fragmented MP4 stream, followed from its first byte.
#[derive(Default)]
pub struct Mp4Tracker {
    /// Bytes not sent on yet: whole boxes waiting for their fragment to
    /// end, and the start of the box being received.
    held: Vec<u8>,
    /// How much of `held` is whole boxes.
    whole: usize,
    /// The boxes before the first fragment, until that fragment starts.
    opening: Vec<u8>,
    /// Whether a `moof` has been seen.
    in_fragments: bool,
    /// Whether the opening has been answered as the preamble.
    reported: bool,
    /// Set when the bytes turn out not to be boxes: everything passes.
    lost: bool,
    /// How many units of time a second is, for each track.
    timescales: Vec<(u32, u32)>,
    /// The tracks that are a picture, and what each track's samples are
    /// said to be when a fragment does not say.
    pictures: Vec<u32>,
    defaults: Vec<(u32, u32)>,
    /// How long each track's samples are when a fragment does not say.
    lengths: Vec<(u32, u32)>,
    /// Where the bytes last answered can be cut: each a fragment.
    cuts: Vec<Fragment>,
}

/// One fragment among the bytes last answered: a place they can be cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fragment {
    /// Where it begins among those bytes.
    pub at: usize,
    /// The time its first track starts at, in milliseconds, when it says.
    pub time_ms: Option<u64>,
    /// Whether a decoder can begin at it.
    pub begins: bool,
    /// How long that track runs in it, in milliseconds, when it says.
    pub lasts_ms: Option<u64>,
}

impl core::fmt::Debug for Mp4Tracker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Mp4Tracker")
            .field("cuts", &self.cuts)
            .finish_non_exhaustive()
    }
}

impl Mp4Tracker {
    /// A tracker that has seen nothing.
    pub fn new() -> Mp4Tracker {
        Mp4Tracker::default()
    }

    /// Takes the next bytes of the stream.
    ///
    /// Answers the bytes to send on: the opening boxes once the `moov`
    /// among them is whole, and after that only whole fragments, each
    /// ending with its `mdat`, so that whatever follows a cut between two
    /// answers starts a fragment. With them, once, the preamble: the
    /// opening boxes, which a client that joins later is sent first.
    ///
    /// Bytes that are not boxes are handed on as they are from then on.
    pub fn push(&mut self, bytes: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
        self.cuts.clear();
        if self.lost {
            return (bytes.to_vec(), None);
        }
        self.held.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            let rest = &self.held[self.whole..];
            if rest.len() < HEADER {
                break;
            }
            if long_length_cut(rest) {
                break;
            }
            let Some(size) = box_size(rest) else {
                // Not a box: stop following, and let everything through.
                self.lost = true;
                out.append(&mut self.held);
                self.whole = 0;
                return (out, None);
            };
            if rest.len() < size {
                if self.held.len() > HELD_LIMIT {
                    self.lost = true;
                    out.append(&mut self.held);
                    self.whole = 0;
                    return (out, None);
                }
                break;
            }
            let kind = [rest[4], rest[5], rest[6], rest[7]];
            if &kind == b"moof" {
                self.in_fragments = true;
            }
            if !self.in_fragments {
                self.opening.extend_from_slice(&rest[..size]);
            }
            self.whole += size;
            // The opening is sent as soon as it can be decoded with, and
            // a fragment once the samples it describes are all there.
            if &kind == b"mdat" || (&kind == b"moov" && !self.in_fragments) {
                if self.in_fragments {
                    // A fragment starts with a picture a decoder can
                    // begin at: that is what it is cut at.
                    let fragment = &self.held[..self.whole];
                    self.cuts.push(Fragment {
                        at: out.len(),
                        time_ms: fragment_time(fragment, &self.timescales),
                        begins: begins_alone(fragment, &self.pictures, &self.defaults),
                        lasts_ms: fragment_lasts(fragment, &self.timescales, &self.lengths),
                    });
                } else {
                    let opening = &self.held[..self.whole];
                    self.timescales = timescales(opening);
                    self.pictures = pictures(opening);
                    self.defaults = defaults(opening, 20);
                    self.lengths = defaults(opening, 12);
                }
                out.extend(self.held.drain(..self.whole));
                self.whole = 0;
            }
        }
        let preamble = (!self.reported && self.has_tracks()).then(|| {
            self.reported = true;
            self.opening.clone()
        });
        (out, preamble)
    }

    /// Where the bytes last answered by [`push`](Mp4Tracker::push) can
    /// be cut: at each fragment among them, every one of which is whole.
    pub fn cuts(&self) -> &[Fragment] {
        &self.cuts
    }

    /// Whether the opening boxes include the `moov` that describes the
    /// tracks.
    fn has_tracks(&self) -> bool {
        let mut rest = self.opening.as_slice();
        while rest.len() >= HEADER {
            if &rest[4..8] == b"moov" {
                return true;
            }
            match box_size(rest) {
                Some(size) if size <= rest.len() => rest = &rest[size..],
                _ => break,
            }
        }
        false
    }
}

/// The boxes `bytes` are, one after another: each one's type and body.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    core::iter::from_fn(move || {
        let size = box_size(bytes).filter(|size| *size <= bytes.len())?;
        let kind = [bytes[4], bytes[5], bytes[6], bytes[7]];
        let header = if bytes[..4] == [0, 0, 0, 1] {
            16
        } else {
            HEADER
        };
        let body = bytes.get(header..size)?;
        bytes = &bytes[size..];
        Some((kind, body))
    })
}

/// The body of the first box of this type among `bytes`.
fn inside<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(bytes)
        .find(|(found, _)| found == kind)
        .map(|(_, body)| body)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// How many units of time a second is on each track, from the opening
/// boxes: each track's id and its timescale.
fn timescales(opening: &[u8]) -> Vec<(u32, u32)> {
    let Some(moov) = inside(opening, b"moov") else {
        return Vec::new();
    };
    let tracks = boxes(moov).filter(|(kind, _)| kind == b"trak");
    tracks
        .filter_map(|(_, trak)| {
            let (header, media) = (
                inside(trak, b"tkhd")?,
                inside(inside(trak, b"mdia")?, b"mdhd")?,
            );
            // A header of the later kind keeps its times in eight bytes.
            let long = |header: &[u8]| header.first() == Some(&1);
            let id = number(header, if long(header) { 20 } else { 12 })?;
            let scale = number(media, if long(media) { 20 } else { 12 })?;
            Some((id, scale))
        })
        .collect()
}

/// The tracks of the opening boxes that are a picture, by id.
fn pictures(opening: &[u8]) -> Vec<u32> {
    let Some(moov) = inside(opening, b"moov") else {
        return Vec::new();
    };
    let tracks = boxes(moov).filter(|(kind, _)| kind == b"trak");
    tracks
        .filter_map(|(_, trak)| {
            let header = inside(trak, b"tkhd")?;
            let handler = inside(inside(trak, b"mdia")?, b"hdlr")?;
            let id = number(header, if header.first() == Some(&1) { 20 } else { 12 })?;
            (handler.get(8..12)? == b"vide").then_some(id)
        })
        .collect()
}

/// What each track's samples are when a fragment does not say: its id
/// and one of the things the opening boxes give every sample of it, by
/// where that is written (12: how long it is; 20: its flags).
fn defaults(opening: &[u8], at: usize) -> Vec<(u32, u32)> {
    let extends = inside(opening, b"moov").and_then(|moov| inside(moov, b"mvex"));
    let Some(extends) = extends else {
        return Vec::new();
    };
    let each = boxes(extends).filter(|(kind, _)| kind == b"trex");
    each.filter_map(|(_, trex)| Some((number(trex, 4)?, number(trex, at)?)))
        .collect()
}

/// A sample's flags say it is not one a decoder can begin at.
const NOT_SYNC: u32 = 0x0001_0000;

/// Whether a decoder can begin at a fragment: its picture starts with a
/// sample that depends on none before it. A stream with no picture can
/// be begun anywhere. A fragment that has none of a stream's picture
/// cannot be begun at; one that does not say is taken to be as every
/// fragment was before any said.
fn begins_alone(fragment: &[u8], pictures: &[u32], defaults: &[(u32, u32)]) -> bool {
    if pictures.is_empty() {
        return true;
    }
    let Some(moof) = inside(fragment, b"moof") else {
        return true;
    };
    let runs = boxes(moof).filter(|(kind, _)| kind == b"traf");
    let mut of_picture = runs.filter_map(|(_, traf)| {
        let header = inside(traf, b"tfhd")?;
        let track = number(header, 4)?;
        pictures.contains(&track).then_some((traf, header, track))
    });
    let Some((traf, header, track)) = of_picture.next() else {
        return false;
    };
    first_sample_flags(traf, header)
        .or_else(|| {
            defaults
                .iter()
                .find(|(id, _)| *id == track)
                .map(|(_, flags)| *flags)
        })
        .is_none_or(|flags| flags & NOT_SYNC == 0)
}

/// The flags of the first sample of a track's run in a fragment, from
/// wherever the fragment says them: for the first sample alone, for
/// every sample, or for the track in this fragment.
fn first_sample_flags(traf: &[u8], header: &[u8]) -> Option<u32> {
    let said = |body: &[u8]| number(body, 0).map(|flags| flags & 0x00ff_ffff);
    if let Some(run) = inside(traf, b"trun") {
        let has = said(run)?;
        // After the count of samples, and where the samples are if said.
        let after = 8 + if has & 0x1 != 0 { 4 } else { 0 };
        if has & 0x4 != 0 {
            return number(run, after);
        }
        if has & 0x400 != 0 {
            // Each sample: its length in time, its size, then its flags.
            let before = [0x100, 0x200].iter().filter(|bit| has & **bit != 0).count();
            return number(run, after + 4 * before);
        }
    }
    let has = said(header)?;
    if has & 0x20 == 0 {
        return None;
    }
    // After the track: where its data is, which description, how long
    // and how large each sample is, each only if said.
    let before = [(0x1, 8), (0x2, 4), (0x8, 4), (0x10, 4)];
    let skipped: usize = before
        .iter()
        .filter(|(bit, _)| has & bit != 0)
        .map(|(_, size)| size)
        .sum();
    number(header, 8 + skipped)
}

/// The time a fragment's first track starts at, in milliseconds.
fn fragment_time(fragment: &[u8], timescales: &[(u32, u32)]) -> Option<u64> {
    let run = inside(inside(fragment, b"moof")?, b"traf")?;
    let track = number(inside(run, b"tfhd")?, 4)?;
    let decoded = inside(run, b"tfdt")?;
    let ticks = match decoded.first()? {
        1 => u64::from_be_bytes(decoded.get(4..12)?.try_into().ok()?),
        _ => u64::from(number(decoded, 4)?),
    };
    let (_, scale) = timescales.iter().find(|(id, _)| *id == track)?;
    (*scale > 0).then(|| ticks.saturating_mul(1000) / u64::from(*scale))
}

/// How long a fragment's first track runs in it, in milliseconds: its
/// samples' own lengths where its runs say them, and else as many times
/// the one length the fragment gives them all, or the opening boxes do.
fn fragment_lasts(
    fragment: &[u8],
    timescales: &[(u32, u32)],
    lengths: &[(u32, u32)],
) -> Option<u64> {
    let traf = inside(inside(fragment, b"moof")?, b"traf")?;
    let header = inside(traf, b"tfhd")?;
    let track = number(header, 4)?;
    let has = number(header, 0)? & 0x00ff_ffff;
    // After the track: where its data is and which description, each
    // only if said.
    let before = [(0x1, 8), (0x2, 4)];
    let skipped: usize = before
        .iter()
        .filter(|(bit, _)| has & bit != 0)
        .map(|(_, size)| size)
        .sum();
    let every = match has & 0x8 != 0 {
        true => number(header, 8 + skipped),
        false => lengths
            .iter()
            .find(|(id, _)| *id == track)
            .map(|(_, long)| *long),
    };
    let mut ticks = 0u64;
    for (_, run) in boxes(traf).filter(|(kind, _)| kind == b"trun") {
        let has = number(run, 0)? & 0x00ff_ffff;
        let count = number(run, 4)? as usize;
        if has & 0x100 == 0 {
            ticks += count as u64 * u64::from(every?);
            continue;
        }
        // After the count: where the samples are and the first one's
        // flags, each only if said. Then each sample: its length first.
        let after = 8 + [0x1, 0x4].iter().filter(|bit| has & **bit != 0).count() * 4;
        let each = [0x100, 0x200, 0x400, 0x800]
            .iter()
            .filter(|bit| has & **bit != 0)
            .count()
            * 4;
        for sample in 0..count {
            ticks += u64::from(number(run, after + sample * each)?);
        }
    }
    let (_, scale) = timescales.iter().find(|(id, _)| *id == track)?;
    (*scale > 0 && ticks > 0).then(|| ticks.saturating_mul(1000) / u64::from(*scale))
}

/// The length of the box `bytes` starts with, header included, or `None`
/// when they do not start a box: a type that is not four lower-case
/// characters, a length that cannot be one, or one not all there
/// ([`long_length_cut`]).
fn box_size(bytes: &[u8]) -> Option<usize> {
    let kind = bytes.get(4..8)?;
    // The boxes a file has at its top level are all named in lower case.
    let named = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b' ';
    if !kind.iter().all(named) {
        return None;
    }
    let size = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    match size {
        // A length of one says the real length follows, in eight bytes.
        1 => {
            let large = bytes.get(8..16)?;
            let size = u64::from_be_bytes(large.try_into().ok()?);
            usize::try_from(size).ok().filter(|size| *size >= 16)
        }
        // Zero is "to the end of the file", which a stream does not have.
        0..HEADER_U32 => None,
        size => Some(size as usize),
    }
}

const HEADER_U32: u32 = HEADER as u32;

/// Whether `bytes`, at least a header, start a box whose length is given in the eight bytes after it, and not all of
/// those are there yet.
fn long_length_cut(bytes: &[u8]) -> bool {
    bytes[..4] == [0, 0, 0, 1] && bytes.len() < 16
}

/// Whether `head` starts like an MP4 file: a `ftyp` box first.
pub fn starts_mp4(head: &[u8]) -> bool {
    head.len() >= HEADER
        && &head[4..8] == b"ftyp"
        && (long_length_cut(head) || box_size(head).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A box of this type with a body of `body` bytes of `fill`.
    fn boxed(kind: &[u8; 4], body: usize, fill: u8) -> Vec<u8> {
        let mut bytes = ((HEADER + body) as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.resize(HEADER + body, fill);
        bytes
    }

    fn stream() -> (Vec<u8>, Vec<u8>, Vec<Vec<u8>>) {
        let opening = [boxed(b"ftyp", 16, 1), boxed(b"moov", 300, 2)].concat();
        let fragments: Vec<Vec<u8>> = (0..4u8)
            .map(|n| {
                [
                    boxed(b"moof", 80, n),
                    boxed(b"mdat", 1000 + usize::from(n), n),
                ]
                .concat()
            })
            .collect();
        let all = [opening.clone(), fragments.concat()].concat();
        (all, opening, fragments)
    }

    #[test]
    fn bytes_given_in_pieces_come_out_as_the_opening_and_then_whole_fragments() {
        let (all, opening, fragments) = stream();
        let mut tracker = Mp4Tracker::new();
        let mut answers = Vec::new();
        let mut preambles = Vec::new();
        for piece in all.chunks(97) {
            let (out, preamble) = tracker.push(piece);
            if !out.is_empty() {
                answers.push(out);
            }
            preambles.extend(preamble);
        }
        // Every byte comes back, in order.
        assert_eq!(answers.concat(), all);
        // First the opening, then one fragment at a time, each starting
        // with its `moof`: a client cut in between any two can decode.
        assert_eq!(answers[0], opening);
        assert_eq!(answers[1..], fragments[..]);
        assert!(answers[1..].iter().all(|answer| &answer[4..8] == b"moof"));
        // The preamble is the opening, answered once.
        assert_eq!(preambles, [opening]);
    }

    #[test]
    fn a_long_length_cut_anywhere_is_waited_for() {
        let mut long = 1u32.to_be_bytes().to_vec();
        long.extend_from_slice(b"mdat");
        long.extend_from_slice(&(16u64 + 40).to_be_bytes());
        long.resize(16 + 40, 9);
        let opening = [boxed(b"ftyp", 8, 1), boxed(b"moov", 8, 2)].concat();
        let fragment = [boxed(b"moof", 8, 3), long].concat();
        let all = [opening.clone(), fragment.clone()].concat();
        for cut in 0..=all.len() {
            let mut tracker = Mp4Tracker::new();
            let (first, before) = tracker.push(&all[..cut]);
            let (second, after) = tracker.push(&all[cut..]);
            assert_eq!([first, second].concat(), all, "cut at {cut}");
            assert_eq!(before.or(after), Some(opening.clone()), "cut at {cut}");
            assert!(!tracker.lost, "cut at {cut}");
            assert_eq!(
                tracker.cuts().len(),
                usize::from(cut < all.len()),
                "cut at {cut}"
            );
        }
    }

    /// A box of this type around `body`.
    fn around(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut bytes = (8 + body.len() as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn a_stream_can_be_cut_at_each_fragment_and_says_when_that_is() {
        // One track, numbered 2, with 90000 units to the second.
        let mut header = vec![0; 12];
        header.extend_from_slice(&2u32.to_be_bytes());
        let mut media = vec![0; 12];
        media.extend_from_slice(&90_000u32.to_be_bytes());
        let track = around(
            b"trak",
            &[
                around(b"tkhd", &header),
                around(b"mdia", &around(b"mdhd", &media)),
            ]
            .concat(),
        );
        let opening = [boxed(b"ftyp", 16, 1), around(b"moov", &track)].concat();
        let fragment = |ticks: u64| {
            let mut decoded = vec![1, 0, 0, 0];
            decoded.extend_from_slice(&ticks.to_be_bytes());
            let run = around(
                b"traf",
                &[
                    around(b"tfhd", &[0, 0, 0, 0, 0, 0, 0, 2]),
                    around(b"tfdt", &decoded),
                ]
                .concat(),
            );
            [around(b"moof", &run), boxed(b"mdat", 500, 7)].concat()
        };
        let (first, second) = (fragment(900_000), fragment(1_080_000));
        let mut tracker = Mp4Tracker::new();
        tracker.push(&opening);
        assert!(tracker.cuts().is_empty());
        // Two fragments in one push: two places, each with its time.
        let (out, _) = tracker.push(&[first.clone(), second].concat());
        let places = |tracker: &Mp4Tracker| -> Vec<(usize, Option<u64>, bool)> {
            let cuts = tracker.cuts().iter();
            cuts.map(|cut| (cut.at, cut.time_ms, cut.begins)).collect()
        };
        assert_eq!(
            places(&tracker),
            [(0, Some(10_000), true), (first.len(), Some(12_000), true)]
        );
        // Neither says how long its samples are: nor is it said of them.
        assert!(tracker.cuts().iter().all(|cut| cut.lasts_ms.is_none()));
        assert_eq!(&out[first.len() + 4..first.len() + 8], b"moof");
        // A fragment of a track the opening did not describe has no time.
        let mut tracker = Mp4Tracker::new();
        tracker.push(&[boxed(b"ftyp", 16, 1), boxed(b"moov", 300, 2)].concat());
        tracker.push(&first);
        assert_eq!(places(&tracker), [(0, None, true)]);
    }

    #[test]
    fn a_fragment_whose_picture_starts_mid_group_is_not_one_to_begin_at() {
        // Two tracks: a picture, numbered 1, and sound, numbered 2.
        let track = |id: u32, kind: &[u8; 4]| {
            let mut header = vec![0; 12];
            header.extend_from_slice(&id.to_be_bytes());
            let mut media = vec![0; 12];
            media.extend_from_slice(&90_000u32.to_be_bytes());
            let mut handler = vec![0; 8];
            handler.extend_from_slice(kind);
            let media = [around(b"mdhd", &media), around(b"hdlr", &handler)].concat();
            around(
                b"trak",
                &[around(b"tkhd", &header), around(b"mdia", &media)].concat(),
            )
        };
        // Every sample of the picture is said not to be one to begin at,
        // unless a fragment says otherwise of its first.
        let mut every = vec![0; 4];
        every.extend_from_slice(&1u32.to_be_bytes());
        every.extend_from_slice(&[0; 12]);
        every.extend_from_slice(&NOT_SYNC.to_be_bytes());
        let extends = around(b"mvex", &around(b"trex", &every));
        let moov = around(
            b"moov",
            &[track(1, b"vide"), track(2, b"soun"), extends].concat(),
        );
        let opening = [boxed(b"ftyp", 16, 1), moov].concat();

        let run = |track: u32, first: Option<u32>| {
            let samples = match first {
                // The first sample's flags are said: flag 0x4.
                Some(flags) => [
                    vec![0, 0, 0, 4],
                    1u32.to_be_bytes().to_vec(),
                    flags.to_be_bytes().to_vec(),
                ]
                .concat(),
                None => [vec![0, 0, 0, 0], 1u32.to_be_bytes().to_vec()].concat(),
            };
            let header = [vec![0, 0, 0, 0], track.to_be_bytes().to_vec()].concat();
            around(
                b"traf",
                &[around(b"tfhd", &header), around(b"trun", &samples)].concat(),
            )
        };
        let fragment =
            |runs: &[Vec<u8>]| [around(b"moof", &runs.concat()), boxed(b"mdat", 100, 7)].concat();
        let begun = |fragments: &[Vec<u8>]| {
            let mut tracker = Mp4Tracker::new();
            tracker.push(&opening);
            tracker.push(&fragments.concat());
            let cuts = tracker.cuts().iter();
            cuts.map(|cut| cut.begins).collect::<Vec<bool>>()
        };
        let key = fragment(&[run(1, Some(0x0200_0000)), run(2, None)]);
        let mid = fragment(&[run(1, None), run(2, None)]);
        let said_mid = fragment(&[run(1, Some(0x0100_0000 | NOT_SYNC)), run(2, None)]);
        let sound_alone = fragment(&[run(2, None)]);
        assert_eq!(
            begun(&[key.clone(), mid, said_mid, sound_alone, key]),
            [true, false, false, false, true]
        );

        // Every sample's flags given one by one, after its size.
        let mut each = vec![0, 0, 0x06, 0];
        each.extend_from_slice(&1u32.to_be_bytes());
        each.extend_from_slice(&[0, 0, 0, 9]);
        each.extend_from_slice(&0x0200_0000u32.to_be_bytes());
        let header = [vec![0, 0, 0, 0], 1u32.to_be_bytes().to_vec()].concat();
        let listed = around(
            b"traf",
            &[around(b"tfhd", &header), around(b"trun", &each)].concat(),
        );
        assert_eq!(begun(&[fragment(&[listed])]), [true]);
        // Said for the track in this fragment, after how long each is.
        let mut said = vec![0, 0, 0, 0x28];
        said.extend_from_slice(&1u32.to_be_bytes());
        said.extend_from_slice(&3000u32.to_be_bytes());
        said.extend_from_slice(&0x0200_0000u32.to_be_bytes());
        let quiet = around(b"traf", &around(b"tfhd", &said));
        assert_eq!(begun(&[fragment(&[quiet])]), [true]);
    }

    #[test]
    fn a_fragment_says_how_long_it_lasts_wherever_its_samples_lengths_are_written() {
        // One track, numbered 1, a thousand units to the second, whose
        // samples are 33 units long unless a fragment says otherwise.
        let mut header = vec![0; 12];
        header.extend_from_slice(&1u32.to_be_bytes());
        let mut media = vec![0; 12];
        media.extend_from_slice(&1000u32.to_be_bytes());
        let track = around(
            b"trak",
            &[
                around(b"tkhd", &header),
                around(b"mdia", &around(b"mdhd", &media)),
            ]
            .concat(),
        );
        let mut every = vec![0; 4];
        every.extend_from_slice(&1u32.to_be_bytes());
        every.extend_from_slice(&[0; 4]);
        every.extend_from_slice(&33u32.to_be_bytes());
        every.extend_from_slice(&[0; 8]);
        let extends = around(b"mvex", &around(b"trex", &every));
        let opening = [
            boxed(b"ftyp", 16, 1),
            around(b"moov", &[track, extends].concat()),
        ]
        .concat();
        let words =
            |numbers: &[u32]| -> Vec<u8> { numbers.iter().flat_map(|n| n.to_be_bytes()).collect() };
        let fragment = |header: &[u32], runs: &[&[u32]]| {
            let runs: Vec<u8> = runs
                .iter()
                .flat_map(|run| around(b"trun", &words(run)))
                .collect();
            let traf = around(b"traf", &[around(b"tfhd", &words(header)), runs].concat());
            [around(b"moof", &traf), boxed(b"mdat", 50, 7)].concat()
        };
        let lasts = |fragment: Vec<u8>| {
            let mut tracker = Mp4Tracker::new();
            tracker.push(&opening);
            tracker.push(&fragment);
            tracker.cuts()[0].lasts_ms
        };
        // Each sample's own length, after where the samples are and the
        // first one's flags, and before its size: in two runs.
        let each = fragment(
            &[0, 1],
            &[
                &[0x305, 2, 99, 0x0200_0000, 100, 7, 200, 7],
                &[0x100, 1, 250],
            ],
        );
        assert_eq!(lasts(each), Some(550));
        // One length for every sample of the fragment, after which
        // description they are of.
        let said = fragment(&[0x0a, 1, 1, 40], &[&[0, 5]]);
        assert_eq!(lasts(said), Some(200));
        // And when the fragment says none, the opening's.
        let unsaid = fragment(&[0, 1], &[&[0, 3]]);
        assert_eq!(lasts(unsaid), Some(99));
        // A run that says more samples than it has says nothing.
        let short = fragment(&[0, 1], &[&[0x100, 4, 250]]);
        assert_eq!(lasts(short), None);
    }

    #[test]
    fn a_box_with_a_long_length_is_followed_too() {
        let mut long = 1u32.to_be_bytes().to_vec();
        long.extend_from_slice(b"mdat");
        long.extend_from_slice(&(16u64 + 40).to_be_bytes());
        long.resize(16 + 40, 9);
        let all = [
            boxed(b"ftyp", 8, 1),
            boxed(b"moov", 8, 2),
            boxed(b"moof", 8, 3),
            long,
        ]
        .concat();
        let mut tracker = Mp4Tracker::new();
        let (first, preamble) = tracker.push(&all[..40]);
        assert_eq!(first, all[..32]);
        assert_eq!(preamble, Some(all[..32].to_vec()));
        let (rest, again) = tracker.push(&all[40..]);
        assert_eq!((rest.as_slice(), again), (&all[32..], None));
    }

    #[test]
    fn bytes_that_are_not_boxes_pass_as_they_are() {
        let mut tracker = Mp4Tracker::new();
        let noise = [0x47u8; 500];
        let (out, preamble) = tracker.push(&noise);
        assert_eq!((out.as_slice(), preamble), (&noise[..], None));
        let (out, _) = tracker.push(b"more");
        assert_eq!(out, b"more");
    }

    #[test]
    fn a_file_is_recognized_by_its_first_box() {
        assert!(starts_mp4(&boxed(b"ftyp", 16, 0)));
        assert!(!starts_mp4(&boxed(b"moov", 16, 0)));
        assert!(!starts_mp4(&[0x47; 188]));
    }
}
