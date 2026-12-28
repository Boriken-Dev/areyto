//! Taking a fragmented MP4 apart by track, without touching a sample.
//!
//! A fragmented MP4 as a transcoder writes it carries its picture and its
//! sound together: one opening that describes both tracks, then fragments
//! that each hold a run of both. DASH wants them apart, each track a
//! stream of its own. Nothing has to be decoded or re-timed for that: a
//! fragment says where each track's bytes lie, so a track's fragment is
//! the same descriptions with the other track's left out, and the bytes
//! they point at.
//!
//! This reads only what that takes, and gives up (`None`) on anything it
//! does not recognize rather than write a file that is wrong.

/// What a track carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Carries {
    /// A picture.
    Picture,
    /// Sound.
    Sound,
    /// Text, data, or something not known here.
    Other,
}

/// One track of a fragmented MP4, as its opening describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// Its id, which is what fragments name it by.
    pub id: u32,
    /// What it carries.
    pub carries: Carries,
    /// Its codec as a manifest names it (`avc1.64001f`, `mp4a.40.2`), or
    /// the name of its sample entry where no more of it is known here.
    /// `None` when the opening does not describe the track's samples.
    pub codec: Option<String>,
}

const HEADER: usize = 8;

/// The boxes `bytes` are, one after another: type, the whole box, and
/// its body.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8], &[u8])> {
    core::iter::from_fn(move || {
        let size = u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?);
        let kind: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
        let (size, header) = match size {
            // A length of one says the real length follows.
            1 => {
                let long = u64::from_be_bytes(bytes.get(8..16)?.try_into().ok()?);
                (usize::try_from(long).ok()?, 16)
            }
            size => (size as usize, HEADER),
        };
        if size < header || size > bytes.len() {
            return None;
        }
        let whole = &bytes[..size];
        bytes = &bytes[size..];
        Some((kind, whole, &whole[header..]))
    })
}

fn inside<'a>(bytes: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(bytes)
        .find(|(found, _, _)| found == kind)
        .map(|(_, _, body)| body)
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// A box of this type around `body`.
fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut bytes = ((HEADER + body.len()) as u32).to_be_bytes().to_vec();
    bytes.extend_from_slice(kind);
    bytes.extend_from_slice(body);
    bytes
}

/// The id of the track a `trak` box describes.
fn track_id(trak: &[u8]) -> Option<u32> {
    let header = inside(trak, b"tkhd")?;
    // A header of the later kind keeps its times in eight bytes.
    number(header, if header.first() == Some(&1) { 20 } else { 12 })
}

/// The tracks an opening (`ftyp` and `moov`) describes.
pub fn tracks(opening: &[u8]) -> Vec<Track> {
    let Some(moov) = inside(opening, b"moov") else {
        return Vec::new();
    };
    let described = boxes(moov).filter(|(kind, _, _)| kind == b"trak");
    described
        .filter_map(|(_, _, trak)| {
            let media = inside(trak, b"mdia")?;
            let handler = inside(media, b"hdlr")?.get(8..12)?;
            let carries = match handler {
                b"vide" => Carries::Picture,
                b"soun" => Carries::Sound,
                _ => Carries::Other,
            };
            Some(Track {
                id: track_id(trak)?,
                carries,
                codec: codec(media),
            })
        })
        .collect()
}

/// The codec a track's samples are described as, as a manifest names it.
fn codec(media: &[u8]) -> Option<String> {
    let described = inside(inside(inside(media, b"minf")?, b"stbl")?, b"stsd")?;
    // After the count of descriptions comes the first one: its length,
    // its type, and then what that type keeps.
    let entry = described.get(8..)?;
    let kind = entry.get(4..8)?;
    let found = |inner: &[u8; 4]| entry.windows(4).position(|window| window == inner);
    match kind {
        // What an H.264 track is decoded with begins with its profile,
        // what it is compatible with, and its level.
        b"avc1" | b"avc3" => {
            let set = entry.get(found(b"avcC")? + 5..)?.get(..3)?;
            Some(format!(
                "{}.{:02x}{:02x}{:02x}",
                String::from_utf8_lossy(kind),
                set[0],
                set[1],
                set[2]
            ))
        }
        b"mp4a" => Some("mp4a.40.2".to_string()),
        b"ac-3" => Some("ac-3".to_string()),
        b"ec-3" => Some("ec-3".to_string()),
        b"Opus" => Some("opus".to_string()),
        b"hvc1" | b"hev1" => hevc(kind, entry.get(found(b"hvcC")? + 4..)?),
        b"av01" => av1(entry.get(found(b"av1C")? + 4..)?),
        // Encrypted: the entry's name says that, and not what is in it.
        b"encv" | b"enca" => None,
        _ => kind
            .iter()
            .all(u8::is_ascii_alphanumeric)
            .then(|| String::from_utf8_lossy(kind).into_owned()),
    }
}

/// An H.265 codec as RFC 6381 has it, from its configuration record: the
/// profile and the space it is of, what it is compatible with, the tier
/// and level, and the constraints up to the last that says anything.
fn hevc(kind: &[u8], record: &[u8]) -> Option<String> {
    let general = *record.get(1)?;
    let space = ["", "A", "B", "C"][usize::from(general >> 6)];
    let compatible = number(record, 2)?.reverse_bits();
    let tier = if general & 0x20 == 0 { 'L' } else { 'H' };
    let mut said = format!(
        "{}.{space}{}.{compatible:X}.{tier}{}",
        String::from_utf8_lossy(kind),
        general & 0x1f,
        record.get(12)?
    );
    let constraints = record.get(6..12)?;
    let used = constraints.iter().rposition(|byte| *byte != 0);
    for byte in &constraints[..used.map_or(0, |at| at + 1)] {
        said.push_str(&format!(".{byte:X}"));
    }
    Some(said)
}

/// An AV1 codec as its binding to MP4 names it: profile, level and tier,
/// and how many bits a sample has.
fn av1(record: &[u8]) -> Option<String> {
    let (first, second) = (*record.get(1)?, *record.get(2)?);
    let profile = first >> 5;
    let tier = if second & 0x80 == 0 { 'M' } else { 'H' };
    let depth = match (second & 0x40 != 0, second & 0x20 != 0) {
        (true, true) if profile == 2 => 12,
        (true, _) => 10,
        _ => 8,
    };
    Some(format!(
        "av01.{profile}.{:02}{tier}.{depth:02}",
        first & 0x1f
    ))
}

/// The opening with one track left in it: what a player of that track
/// alone is given first. `None` when `opening` has no such track.
pub fn opening_of(opening: &[u8], track: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut kept = false;
    for (kind, whole, body) in boxes(opening) {
        if &kind != b"moov" {
            out.extend_from_slice(whole);
            continue;
        }
        let mut movie = Vec::new();
        for (kind, whole, body) in boxes(body) {
            match &kind {
                b"trak" if track_id(body) == Some(track) => {
                    kept = true;
                    movie.extend_from_slice(whole);
                }
                b"trak" => {}
                // What every fragment of a track defaults to, one per
                // track: the other tracks' are left out with them.
                b"mvex" => {
                    let mut extended = Vec::new();
                    for (kind, whole, body) in boxes(body) {
                        if &kind != b"trex" || number(body, 4) == Some(track) {
                            extended.extend_from_slice(whole);
                        }
                    }
                    movie.extend(boxed(b"mvex", &extended));
                }
                _ => movie.extend_from_slice(whole),
            }
        }
        out.extend(boxed(b"moov", &movie));
    }
    kept.then_some(out)
}

/// One run of a track's samples: where the box that describes it says
/// its bytes begin (when it says), and how many they are.
struct Run<'a> {
    described: &'a [u8],
    /// Where in the `trun` body the offset of its bytes is written.
    offset_at: Option<usize>,
    bytes: usize,
}

/// Reads a `trun` body. `each` is the size of a sample when the run does
/// not give them one by one.
fn run(body: &[u8], each: Option<u32>) -> Option<Run<'_>> {
    let flags = number(body, 0)? & 0x00ff_ffff;
    let samples = number(body, 4)? as usize;
    let mut at = 8;
    let offset_at = (flags & 0x1 != 0).then_some(at);
    at += if flags & 0x1 != 0 { 4 } else { 0 };
    at += if flags & 0x4 != 0 { 4 } else { 0 };
    // What is written for each sample, in this order: how long, how
    // big, its flags, and how far its picture is shown from its place.
    let before_size = if flags & 0x100 != 0 { 4 } else { 0 };
    let per_sample = [0x100, 0x200, 0x400, 0x800]
        .iter()
        .filter(|field| flags & **field != 0)
        .count()
        * 4;
    let bytes = if flags & 0x200 != 0 {
        let mut total = 0usize;
        for sample in 0..samples {
            total += number(body, at + sample * per_sample + before_size)? as usize;
        }
        total
    } else {
        samples.checked_mul(each? as usize)?
    };
    Some(Run {
        described: body,
        offset_at,
        bytes,
    })
}

/// A fragment (one or more `moof` each followed by its `mdat`) with one
/// track left in it. One that holds nothing of `track`, as where a
/// broadcast's sound stops for a while, is a fragment with no samples.
/// `None` when it is no fragment, or not laid out in a way known here:
/// sample bytes placed from anywhere but the start of their `moof`, or of
/// a size nothing says.
pub fn fragment_of(fragment: &[u8], track: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut found = false;
    for (kind, whole, body) in boxes(fragment) {
        let begins = at;
        at += whole.len();
        if &kind != b"moof" {
            // The samples are written again with their descriptions;
            // anything else between fragments is not carried over.
            continue;
        }
        let mut header = Vec::new();
        let mut kept: Vec<(Vec<u8>, Vec<Run<'_>>)> = Vec::new();
        let mut data: Vec<&[u8]> = Vec::new();
        for (kind, whole, body) in boxes(body) {
            if &kind != b"traf" {
                header.extend_from_slice(whole);
                continue;
            }
            let said = inside(body, b"tfhd")?;
            let flags = number(said, 0)? & 0x00ff_ffff;
            // Placed from somewhere named, not from the fragment's own
            // start: not a layout that is taken apart here.
            if flags & 0x1 != 0 {
                return None;
            }
            // The default size of a sample comes after the optional
            // description index and default duration.
            let each = (flags & 0x10 != 0)
                .then(|| {
                    let skipped = [0x2, 0x8].iter().filter(|f| flags & **f != 0).count() * 4;
                    number(said, 8 + skipped)
                })
                .flatten();
            let mine = number(said, 4)? == track;
            let mut others = Vec::new();
            let mut runs = Vec::new();
            // Where the next run's bytes are when it does not say: right
            // after the one before.
            let mut next = None;
            for (kind, whole, body) in boxes(body) {
                if &kind != b"trun" {
                    others.extend_from_slice(whole);
                    continue;
                }
                let run = run(body, each)?;
                let from = match run.offset_at {
                    Some(offset_at) => begins + number(body, offset_at)? as usize,
                    None => next?,
                };
                next = Some(from + run.bytes);
                if mine {
                    data.push(fragment.get(from..from + run.bytes)?);
                    runs.push(run);
                }
            }
            if mine {
                kept.push((others, runs));
            }
        }
        found = true;
        // The descriptions are as long as they were, so where the bytes
        // will lie is known before they are written.
        let described: usize = kept
            .iter()
            .map(|(others, runs)| {
                let runs: usize = runs.iter().map(|run| HEADER + run.described.len()).sum();
                HEADER + others.len() + runs
            })
            .sum();
        let mut lies = HEADER + header.len() + described + HEADER;
        let mut movie = header;
        for (others, runs) in kept {
            let mut track = others;
            for run in runs {
                let mut body = run.described.to_vec();
                // Every run says where its bytes are, counted from the
                // start of its fragment.
                let offset_at = run.offset_at?;
                body[offset_at..offset_at + 4].copy_from_slice(&(lies as u32).to_be_bytes());
                lies += run.bytes;
                track.extend(boxed(b"trun", &body));
            }
            movie.extend(boxed(b"traf", &track));
        }
        out.extend(boxed(b"moof", &movie));
        out.extend(boxed(b"mdat", &data.concat()));
    }
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(version: u8, flags: u32, rest: &[u8]) -> Vec<u8> {
        let mut body = (u32::from(version) << 24 | flags).to_be_bytes().to_vec();
        body.extend_from_slice(rest);
        body
    }

    fn words(values: &[u32]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| value.to_be_bytes())
            .collect()
    }

    /// An opening with a picture track, numbered 1, and a sound track,
    /// numbered 2.
    fn opening() -> Vec<u8> {
        let track = |id: u32, handler: &[u8; 4], entry: Vec<u8>| {
            let header = boxed(b"tkhd", &full(0, 3, &words(&[0, 0, id, 0])));
            let said = boxed(
                b"hdlr",
                &full(0, 0, &[&[0u8; 4][..], handler, &[0u8; 12]].concat()),
            );
            let described = boxed(b"stsd", &full(0, 0, &[&words(&[1])[..], &entry].concat()));
            let table = boxed(b"minf", &boxed(b"stbl", &described));
            boxed(
                b"trak",
                &[header, boxed(b"mdia", &[said, table].concat())].concat(),
            )
        };
        let picture = boxed(
            b"avc1",
            &[
                &[0u8; 78][..],
                &boxed(b"avcC", &[1, 0x64, 0x00, 0x1f, 0xff]),
            ]
            .concat(),
        );
        let sound = boxed(b"mp4a", &[0u8; 28]);
        let extended = [
            boxed(b"trex", &full(0, 0, &words(&[1, 1, 0, 0, 0]))),
            boxed(b"trex", &full(0, 0, &words(&[2, 1, 0, 0, 0]))),
        ]
        .concat();
        let movie = [
            boxed(b"mvhd", &[0u8; 100]),
            track(1, b"vide", picture),
            track(2, b"soun", sound),
            boxed(b"mvex", &extended),
        ]
        .concat();
        [boxed(b"ftyp", b"isom\0\0\0\0isom"), boxed(b"moov", &movie)].concat()
    }

    /// A fragment whose picture has two samples in one run and whose
    /// sound has two runs, one sample each, laid out sound, picture,
    /// sound.
    fn fragment(sequence: u32) -> Vec<u8> {
        let build = |offsets: [u32; 3]| {
            let picture = [
                boxed(b"tfhd", &full(0, 0x020000, &words(&[1]))),
                boxed(b"tfdt", &full(1, 0, &[0, 0, 0, 0, 0, 0, 0x10, 0])),
                // Its offset, then each sample's length and size.
                boxed(
                    b"trun",
                    &full(0, 0x301, &words(&[2, offsets[1], 3000, 4, 3000, 3])),
                ),
            ]
            .concat();
            let sound = [
                // Every sample three bytes, unless a run says.
                boxed(b"tfhd", &full(0, 0x020010, &words(&[2, 3]))),
                boxed(b"tfdt", &full(0, 0, &words(&[4096]))),
                boxed(b"trun", &full(0, 0x001, &words(&[1, offsets[0]]))),
                boxed(b"trun", &full(0, 0x001, &words(&[1, offsets[2]]))),
            ]
            .concat();
            let header = boxed(b"mfhd", &full(0, 0, &words(&[sequence])));
            boxed(
                b"moof",
                &[header, boxed(b"traf", &picture), boxed(b"traf", &sound)].concat(),
            )
        };
        let lies = build([0; 3]).len() as u32 + 8;
        let described = build([lies, lies + 3, lies + 10]);
        [described, boxed(b"mdat", b"s1!PICTUREs2!")].concat()
    }

    #[test]
    fn an_opening_says_what_its_tracks_are() {
        assert_eq!(
            tracks(&opening()),
            [
                Track {
                    id: 1,
                    carries: Carries::Picture,
                    codec: Some("avc1.64001f".to_string())
                },
                Track {
                    id: 2,
                    carries: Carries::Sound,
                    codec: Some("mp4a.40.2".to_string())
                },
            ]
        );
        assert!(tracks(b"not boxes at all").is_empty());
    }

    #[test]
    fn every_sample_entry_is_a_codec_a_manifest_can_name() {
        let named = |kind: &[u8; 4], inner: Vec<u8>| {
            let entry = boxed(kind, &[&[0u8; 78][..], &inner].concat());
            let described = boxed(b"stsd", &full(0, 0, &[&words(&[1])[..], &entry].concat()));
            codec(&boxed(b"minf", &boxed(b"stbl", &described)))
        };
        // Main profile at level 3.1, and Main 10 of the high tier.
        let main = [1, 0x01, 0x60, 0, 0, 0, 0xb0, 0, 0, 0, 0, 0, 93];
        let ten = [1, 0x22, 0x20, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 153];
        assert_eq!(
            named(b"hvc1", boxed(b"hvcC", &main)),
            Some("hvc1.1.6.L93.B0".to_string())
        );
        assert_eq!(
            named(b"hev1", boxed(b"hvcC", &ten)),
            Some("hev1.2.4.H153.90".to_string())
        );
        assert_eq!(
            named(b"av01", boxed(b"av1C", &[0x81, 0x04, 0x0c, 0])),
            Some("av01.0.04M.08".to_string())
        );
        assert_eq!(
            named(b"av01", boxed(b"av1C", &[0x81, 0x08, 0x40, 0])),
            Some("av01.0.08M.10".to_string())
        );
        assert_eq!(named(b"fLaC", Vec::new()), Some("fLaC".to_string()));
        assert_eq!(named(b"encv", Vec::new()), None);
        assert_eq!(named(b"enca", Vec::new()), None);
        // A record that is not there, or is cut short, says nothing.
        assert_eq!(named(b"hvc1", Vec::new()), None);
        assert_eq!(named(b"av01", boxed(b"av1C", &[0x81])), None);
    }

    #[test]
    fn an_opening_is_left_with_one_track_and_what_goes_with_it() {
        let sound = opening_of(&opening(), 2).expect("a sound track");
        assert_eq!(
            tracks(&sound),
            [Track {
                id: 2,
                carries: Carries::Sound,
                codec: Some("mp4a.40.2".to_string())
            }]
        );
        // The file's type and the movie's header stay; one default is
        // left of the two.
        assert_eq!(&sound[4..8], b"ftyp");
        let movie = inside(&sound, b"moov").unwrap();
        assert!(inside(movie, b"mvhd").is_some());
        let defaults = inside(movie, b"mvex").unwrap();
        assert_eq!(boxes(defaults).count(), 1);
        assert_eq!(number(inside(defaults, b"trex").unwrap(), 4), Some(2));
        assert_eq!(opening_of(&opening(), 9), None);
    }

    #[test]
    fn a_fragment_is_left_with_one_tracks_runs_and_their_bytes() {
        let both = [fragment(7), fragment(8)].concat();
        for (track, bytes) in [(1, &b"PICTURE"[..]), (2, &b"s1!s2!"[..])] {
            let alone = fragment_of(&both, track).expect("a fragment");
            let parts: Vec<_> = boxes(&alone).collect();
            assert_eq!(
                parts.iter().map(|(kind, _, _)| kind).collect::<Vec<_>>(),
                [b"moof", b"mdat", b"moof", b"mdat"]
            );
            assert_eq!(parts[1].2, bytes);
            // Its sequence number and its time are as they were, and
            // each run points at its own bytes from the fragment's start.
            let movie = parts[0].2;
            assert_eq!(number(inside(movie, b"mfhd").unwrap(), 4), Some(7));
            assert_eq!(
                boxes(movie).filter(|(kind, _, _)| kind == b"traf").count(),
                1
            );
            let runs = inside(movie, b"traf").unwrap();
            assert_eq!(number(inside(runs, b"tfhd").unwrap(), 4), Some(track));
            let mut read = Vec::new();
            for (_, _, body) in boxes(runs).filter(|(kind, _, _)| kind == b"trun") {
                let from = number(body, 8).unwrap() as usize;
                let run = run(body, Some(3)).unwrap();
                read.extend_from_slice(&alone[from..from + run.bytes]);
            }
            assert_eq!(read, bytes);
        }
        assert_eq!(fragment_of(b"not a fragment", 1), None);
    }

    #[test]
    fn a_fragment_with_nothing_of_a_track_is_one_with_no_samples() {
        let both = fragment(7);
        let picture = fragment_of(&both, 1).expect("the picture's");
        let whole = [both, picture].concat();
        let sound = fragment_of(&whole, 2).expect("the sound's");
        let parts: Vec<_> = boxes(&sound).collect();
        let kinds: Vec<_> = parts.iter().map(|(kind, ..)| kind).collect();
        assert_eq!(kinds, [b"moof", b"mdat", b"moof", b"mdat"]);
        let within: Vec<_> = boxes(parts[2].2).map(|(kind, ..)| kind).collect();
        assert_eq!(within, [*b"mfhd"]);
        assert!(parts[3].2.is_empty());
    }
}
