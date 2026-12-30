//! One making reads an item through a lent engine and cuts what the engine gives.

use alloc::collections::VecDeque;
use std::io::Read as _;

use areyto_api::error;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{Lent, Making, Next};
use cibucan::unit::unit_of_vec;
use cibucan::{RunHandle, Signal, Slots};
use cibucan_kit::{Cutter, Segment, slice};
use cibucan_media::edges;

use crate::file::{File, Sliceable};
use crate::ways::{Made, Own, SEGMENT};
use crate::{avi, program};

extern crate alloc;

/// The most of an item's end that may hold no picture before that is taken for a failure, in milliseconds.
const EMPTY_END_MS: u64 = 30_000;
/// The bytes offered to an engine at a time.
const UNIT: usize = 64 * 1024;
/// Units offered, and taken, at a time.
const UNITS: usize = 4;

/// The item read from a place on.
pub(crate) enum Input {
    Sliced(slice::Slice<Sliceable>),
    Program(program::Begun<File>),
    Avi(avi::Begun<File>),
}

impl std::io::Read for Input {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Input::Sliced(input) => input.read(bytes),
            Input::Program(input) => input.read(bytes),
            Input::Avi(input) => input.read(bytes),
        }
    }
}

/// The lent file read from `at_ms` on as `own` says, and the time on the item's clock of what it shows first.
pub(crate) fn opened(
    own: &Own,
    at_ms: u64,
    lent: &mut dyn Lent,
) -> Result<(Input, u64), ProviderError> {
    let unread =
        |why: &dyn core::fmt::Display| error::internal(&format!("not begun at {at_ms} ms: {why}"));
    let mut file = File::open(lent)?;
    Ok(match own {
        Own::Sliced | Own::Parts => {
            let file = Sliceable::of(file, own)?;
            let input = slice::open(file, at_ms).map_err(|why| unread(&why))?;
            let begins = input.begins_at_ms();
            (Input::Sliced(input), begins)
        }
        Own::Program(timing) => {
            let size = file.size()?;
            let (input, begins) =
                program::begin(file, size, timing, at_ms).map_err(|why| unread(&why))?;
            (Input::Program(input), begins)
        }
        Own::Avi => {
            let header = avi::header(&mut file)?;
            let (input, begins) = avi::begin(file, &header, at_ms).map_err(|why| unread(&why))?;
            (Input::Avi(input), begins)
        }
    })
}

pub(crate) fn begin(
    mut made: Made,
    engine: &str,
    first: usize,
    lent: &mut dyn Lent,
    wake: Object<dyn Signal>,
) -> Result<Object<dyn Making>, ProviderError> {
    // A picture handed on may be shown after others that follow it in the file, and the sound of its first moments
    // then lies before its place there: begun a segment earlier, that sound is read too.
    let begins = if made.handed_on {
        first.saturating_sub(1)
    } else {
        first
    };
    let (at_ms, _) = made
        .segments
        .get(begins)
        .copied()
        .ok_or_else(|| error::not_found("no such piece"))?;
    let (input, begins_at_ms) = opened(&made.own, at_ms, lent)?;
    if !made.handed_on
        && let Some(stream) = &mut made.spec.stream
    {
        stream.starts_at_ms = Some(begins_at_ms);
    }
    let cutter =
        Cutter::for_format(SEGMENT).ok_or_else(|| error::internal("no cutter of segments"))?;
    let cutter = if made.handed_on {
        cutter.cutting_at(made.segments.iter().map(|(time, _)| *time).collect())
    } else {
        cutter
    };
    let run = RunHandle::new(lent.run(engine, edges::open_of(made.ability, &made.spec), wake)?);
    Ok(Conversion {
        input,
        run,
        cutter,
        segments: made.segments,
        made: first,
        first,
        ready: VecDeque::new(),
        into: Slots::new(UNITS),
        from: Slots::new(UNITS),
        read_all: false,
        said_end: false,
        stopped: None,
        ran_short: None,
        held: None,
        last: None,
        cut: false,
        ended: false,
    }
    .into_object())
}

struct Conversion {
    input: Input,
    run: RunHandle,
    cutter: Cutter,
    segments: Vec<(u64, u64)>,
    made: usize,
    first: usize,
    ready: VecDeque<Next>,
    into: Slots,
    from: Slots,
    read_all: bool,
    said_end: bool,
    // Why the item could be read no further. What was read before is converted still, but for the last segment cut
    // after it: the engine, its input ended, may have cut that one short.
    stopped: Option<ProviderError>,
    // Said once the pieces made before the item ran short of its length have been given.
    ran_short: Option<ProviderError>,
    held: Option<Segment>,
    // A cut after the last listed piece is the sliver the index folded into it.
    last: Option<Vec<u8>>,
    cut: bool,
    ended: bool,
}

impl Conversion {
    fn keep(&mut self, bytes: Vec<u8>) {
        self.ready.push_back(Next::Piece {
            number: self.made as u64,
            bytes: bytes.into(),
        });
        self.made += 1;
    }

    /// For each piece listed before this one that has no picture of its own, give the tables alone.
    fn cut(&mut self, segment: Segment) -> Result<(), ProviderError> {
        let number = usize::try_from(segment.number).unwrap_or(usize::MAX);
        // What comes before the first is of a segment begun part of the way through.
        if number < self.first {
            return Ok(());
        }
        if number >= self.segments.len() {
            if let Some(last) = &mut self.last {
                last.extend_from_slice(&segment.bytes);
            }
            return Ok(());
        }
        if number < self.made || self.last.is_some() {
            return Err(error::internal(&format!("segment {number} was cut twice")));
        }
        while self.made < number {
            self.keep(self.cutter.preamble().to_vec());
        }
        if number + 1 == self.segments.len() {
            self.last = Some(segment.bytes);
        } else {
            self.keep(segment.bytes);
        }
        Ok(())
    }

    /// The item ended: what is listed after the last piece is empty when that is no more than its end without
    /// pictures. A conversion begun there keeps only those empty pieces.
    fn finish(&mut self) -> Result<(), ProviderError> {
        if let Some(last) = self.last.take() {
            self.keep(last);
        }
        let missing: u64 = self
            .segments
            .iter()
            .skip(self.made)
            .map(|(_, length)| length)
            .sum();
        if missing > EMPTY_END_MS || !self.cut {
            let (time, _) = self.segments.get(self.made).copied().unwrap_or_default();
            return Err(error::internal(&format!(
                "it ended at {} s, {} s before the item does",
                time / 1_000,
                missing / 1_000
            )));
        }
        while self.made < self.segments.len() {
            self.keep(self.cutter.preamble().to_vec());
        }
        self.ended = true;
        Ok(())
    }

    fn pump(&mut self) -> Result<bool, ProviderError> {
        while !self.read_all && !self.into.is_full() {
            let mut bytes = vec![0; UNIT];
            let got = self.input.read(&mut bytes).unwrap_or_else(|why| {
                self.stopped = Some(error::internal(&format!("it could not be read: {why}")));
                0
            });
            if got == 0 {
                self.read_all = true;
                break;
            }
            bytes.truncate(got);
            let _ = self.into.put(unit_of_vec(bytes));
        }
        let mut moved = 0;
        if !self.into.is_empty() {
            moved += self.run.offer(0, &mut self.into)?.count;
        } else if !self.said_end {
            self.run.end(0)?;
            self.said_end = true;
            moved += 1;
        }
        let pulled = self.run.pull(0, &mut self.from)?;
        moved += pulled.count;
        while let Some(unit) = self.from.take() {
            for segment in self.cutter.push(unit.bytes(0).unwrap_or(&[])) {
                self.cut = true;
                let whole = if self.stopped.is_some() {
                    self.held.replace(segment)
                } else {
                    Some(segment)
                };
                if let Some(segment) = whole {
                    self.cut(segment)?;
                }
            }
        }
        if pulled.ended {
            if let Some(why) = self.stopped.take() {
                return Err(why);
            }
            if !self.read_all {
                return Err(error::internal("the engine ended before the item did"));
            }
            if let Some(last) = self.cutter.finish() {
                self.cut = true;
                self.cut(last)?;
            }
            self.ran_short = self.finish().err();
        }
        Ok(moved != 0)
    }
}

impl Making for Conversion {
    fn next(&mut self) -> Result<Next, ProviderError> {
        loop {
            if let Some(piece) = self.ready.pop_front() {
                return Ok(piece);
            }
            if let Some(why) = self.ran_short.take() {
                let _ = self.cancel();
                return Err(why);
            }
            if self.ended {
                return Ok(Next::Ended);
            }
            match self.pump() {
                Ok(moved) if !moved && self.ready.is_empty() && !self.ended => {
                    return Ok(Next::Wait);
                }
                Ok(_) => {}
                Err(why) => {
                    let _ = self.cancel();
                    return Err(why);
                }
            }
        }
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        self.ended = true;
        self.ready.clear();
        self.run.cancel()
    }
}
