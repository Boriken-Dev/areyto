//! An output cut into segments on the two-second clock of the item.
//!
//! A segment ends at the first place the stream can be cut in a later two-second stretch of its own clock than it
//! began in. Two conversions that keep the item's clock and put their keyframes on it (a size and another, one begun
//! at 0:00 and one at 40:00) are then cut at the same pictures, and segment `n` is the same stretch of the item
//! whichever produced it: a host can list a whole item's segments before converting any.

use alloc::vec::Vec;

use crate::track::{Tracked, Tracker};

/// How long a stretch of the clock is, in milliseconds.
pub const GRID_MS: u64 = 2000;
/// How long before a stretch begins a place to cut still counts as in it: a keyframe put on the clock lands on the
/// frame nearest, which may be part of a frame early.
pub const EARLY_MS: u64 = 50;
/// How long after a stretch begins a segment still begins with it: the first frame at or after it, which at
/// twenty-five frames a second is this much later at most.
pub const FRAME_MS: u64 = 40;

/// How far from a time it was told a cutter still takes a place to cut for it: a stream's clock and a file's round a
/// time each its own way.
pub const NEAR_MS: u64 = 10;

/// The stretch of the clock `time_ms` is in: the number of the segment that begins there.
pub fn stretch(time_ms: u64) -> u64 {
    (time_ms + EARLY_MS) / GRID_MS
}

/// Whether a segment that began at `began_ms` is due to end at `here_ms`: that is in a later stretch.
pub fn due(began_ms: u64, here_ms: u64) -> bool {
    stretch(here_ms) > stretch(began_ms)
}

/// Whether `time_ms` is where a stretch begins, give or take a frame: a segment that begins there is whole.
pub fn on_the_clock(time_ms: u64) -> bool {
    (time_ms + EARLY_MS) % GRID_MS <= EARLY_MS + FRAME_MS
}

/// Every segment of an item that lasts `duration_ms`, as where each begins and how long it is: what a playlist of the
/// whole item lists before anything is converted.
pub fn segments_of(duration_ms: u64) -> Vec<(u64, u64)> {
    (0..duration_ms.div_ceil(GRID_MS))
        .map(|n| {
            let begins = n * GRID_MS;
            (begins, GRID_MS.min(duration_ms - begins))
        })
        .collect()
}

/// Every segment of an item that lasts `duration_ms` and whose pictures are handed on as they are, as where each
/// begins and how long it is: a segment ends at the first of `begins_ms` (what [`slice::places`](crate::slice::places)
/// says) at or after two seconds from where it began. The first begins at 0, with whatever comes before the first
/// place.
pub fn segments_at(begins_ms: &[u64], duration_ms: u64) -> Vec<(u64, u64)> {
    if duration_ms == 0 {
        return Vec::new();
    }
    let mut times = alloc::vec![0];
    let mut last = 0;
    // No segment ends at the first place: nothing before it can be decoded by itself.
    for &place in begins_ms.iter().skip(1) {
        if place >= last + GRID_MS && place < duration_ms {
            times.push(place);
            last = place;
        }
    }
    let ends = times.iter().skip(1).copied().chain([duration_ms]);
    times
        .iter()
        .zip(ends)
        .map(|(&begins, ends)| (begins, ends - begins))
        .collect()
}

/// One segment cut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    /// Its number: the stretch of the clock it begins in, or its place among the times a cutter was told.
    pub number: u64,
    /// Where on the stream's clock it begins, in milliseconds.
    pub time_ms: u64,
    /// How long it lasts, by the stream's clock, once the next has begun; `None` for the last.
    pub duration_ms: Option<u64>,
    /// Whether it begins where its stretch begins: a segment begun part of the way through a stretch (the first of a
    /// conversion begun between two) is not one a playlist lists.
    pub whole: bool,
    /// Its bytes. For a transport stream they begin with the tables a decoder needs; for a fragmented MP4 they are
    /// fragments, and [`Cutter::preamble`] is what goes before them.
    pub bytes: Vec<u8>,
}

/// An output followed and cut into [`Segment`]s.
#[derive(Debug)]
pub struct Cutter {
    tracker: Tracker,
    /// Whether each segment carries the preamble (a transport stream), or it is sent once (a fragmented MP4).
    carries_preamble: bool,
    preamble: Vec<u8>,
    open: Option<(u64, Vec<u8>)>,
    /// Where each segment begins, when told: else the two-second clock says.
    times: Option<Vec<u64>>,
}

impl Cutter {
    /// A cutter of an output of `format`, or `None` for a format with no places to cut.
    pub fn for_format(format: &str) -> Option<Cutter> {
        let tracker = Tracker::for_format(format)?;
        let carries_preamble = matches!(tracker, Tracker::Ts(_));
        Some(Cutter {
            tracker,
            carries_preamble,
            preamble: Vec::new(),
            open: None,
            times: None,
        })
    }

    /// Cuts at `times`, where each segment of the item begins ([`segments_at`]), and nowhere else: what a conversion
    /// that hands its pictures on as they are is cut at. A segment's number is its place among them.
    pub fn cutting_at(mut self, times: Vec<u64>) -> Cutter {
        self.times = Some(times);
        self
    }

    /// The number of the segment a place to cut at `time_ms` is in.
    fn number(&self, time_ms: u64) -> u64 {
        match &self.times {
            Some(times) => {
                let begun = times.partition_point(|time| *time <= time_ms + NEAR_MS);
                begun.saturating_sub(1) as u64
            }
            None => stretch(time_ms),
        }
    }

    /// Whether a segment that begins at `time_ms` begins where the one of that number does.
    fn whole(&self, number: u64, time_ms: u64) -> bool {
        match &self.times {
            // The first begins with the first picture there is, wherever that is.
            Some(times) => {
                number == 0
                    || usize::try_from(number)
                        .ok()
                        .and_then(|number| times.get(number))
                        .is_some_and(|time| time.abs_diff(time_ms) <= NEAR_MS)
            }
            None => on_the_clock(time_ms),
        }
    }

    /// What goes before any segment: the tables or the opening boxes last seen.
    pub fn preamble(&self) -> &[u8] {
        &self.preamble
    }

    /// Takes the next bytes of the output, and answers the segments they complete.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Segment> {
        let Tracked {
            data,
            preamble,
            cuts,
        } = self.tracker.push(bytes);
        if let Some(preamble) = preamble {
            self.preamble = preamble;
        }
        let mut done = Vec::new();
        let mut from = 0;
        for cut in cuts
            .iter()
            .filter(|cut| cut.independent && cut.at <= data.len())
        {
            let Some(here) = cut.time_ms else {
                continue;
            };
            self.gather(&data[from..cut.at]);
            from = cut.at;
            match &self.open {
                Some((began, bytes))
                    if !bytes.is_empty() && self.number(here) > self.number(*began) =>
                {
                    done.extend(self.close(Some(here)));
                    self.open = Some((here, Vec::new()));
                }
                Some(_) => {}
                None => self.open = Some((here, Vec::new())),
            }
        }
        self.gather(&data[from..]);
        done
    }

    /// The output is over: the segment still open, if any.
    pub fn finish(&mut self) -> Option<Segment> {
        self.close(None)
    }

    fn gather(&mut self, bytes: &[u8]) {
        // Before the first place a decoder can begin, nothing is kept.
        if let Some((_, open)) = &mut self.open {
            open.extend_from_slice(bytes);
        }
    }

    fn close(&mut self, next_ms: Option<u64>) -> Option<Segment> {
        let (time_ms, bytes) = self.open.take()?;
        let bytes = match self.carries_preamble {
            true => [self.preamble.as_slice(), bytes.as_slice()].concat(),
            false => bytes,
        };
        let number = self.number(time_ms);
        Some(Segment {
            number,
            time_ms,
            duration_ms: next_ms.map(|next| next.saturating_sub(time_ms)),
            whole: self.whole(number, time_ms),
            bytes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_a_moment_before_a_stretch_is_the_first_of_it() {
        assert_eq!(stretch(1_960), 1);
        assert_eq!(stretch(1_949), 0);
        assert!(due(0, 1_960));
        assert!(!due(0, 1_940));
        assert!(due(40_000, 42_000));
        assert!(on_the_clock(40_000) && on_the_clock(39_980) && on_the_clock(40_040));
        assert!(!on_the_clock(39_500) && !on_the_clock(40_100));
    }

    #[test]
    fn a_whole_item_is_listed_before_anything_is_converted() {
        assert_eq!(
            segments_of(5_500),
            [(0, 2_000), (2_000, 2_000), (4_000, 1_500)]
        );
        assert_eq!(segments_of(4_000).len(), 2);
        assert!(segments_of(0).is_empty());
    }

    #[test]
    fn pictures_handed_on_are_listed_at_the_first_place_two_seconds_after_the_last() {
        assert_eq!(
            segments_at(&[0, 1_000, 2_000, 2_500, 4_100, 9_000], 10_000),
            [(0, 2_000), (2_000, 2_100), (4_100, 4_900), (9_000, 1_000)]
        );
        // What comes before the first place is in the first segment, and a place at or past the end begins none.
        assert_eq!(segments_at(&[5_000, 6_000], 6_000), [(0, 6_000)]);
        assert_eq!(segments_at(&[], 7_000), [(0, 7_000)]);
        assert!(segments_at(&[0], 0).is_empty());
    }

    #[test]
    fn a_cutter_told_where_numbers_by_what_it_was_told() {
        let cutter = Cutter::for_format("video/mp2t")
            .expect("cut")
            .cutting_at(alloc::vec![0, 2_002, 7_007]);
        let numbers: Vec<u64> = [0, 1_001, 2_001, 2_002, 7_000, 9_000]
            .map(|time| cutter.number(time))
            .to_vec();
        assert_eq!(numbers, [0, 0, 1, 1, 2, 2]);
        assert!(
            cutter.whole(0, 480),
            "the first begins where its picture does"
        );
        assert!(cutter.whole(1, 2_001) && !cutter.whole(1, 3_003));
    }
}
