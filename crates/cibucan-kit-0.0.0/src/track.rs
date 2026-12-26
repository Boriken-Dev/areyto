//! Following a converted stream by its format: whole pieces out, what a joiner needs first, and where it can be cut.

use cibucan_media::formats::{Format, known};

use crate::mp4::Mp4Tracker;
use crate::mpegts::TsTracker;

/// A place the bytes last answered can be cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cut {
    /// Where it is among those bytes.
    pub at: usize,
    /// The stream's own time there, in milliseconds, when it says.
    pub time_ms: Option<u64>,
    /// Whether a decoder can begin there: a picture it can begin at, any frame of sound alone, a fragment that begins
    /// with such a picture.
    pub independent: bool,
}

/// What a [`Tracker`] made of the bytes it was given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tracked {
    /// The whole pieces now complete, to pass on in place of the bytes pushed.
    pub data: Vec<u8>,
    /// What a client that joins from here on is sent before anything else, when it changed: a transport stream's
    /// tables, a fragmented MP4's opening boxes.
    pub preamble: Option<Vec<u8>>,
    /// Where `data` can be cut, in order.
    pub cuts: Vec<Cut>,
}

/// One stream of a format that can be cut: a transport stream or a fragmented MP4.
pub enum Tracker {
    /// A transport stream.
    Ts(alloc::boxed::Box<TsTracker>),
    /// A fragmented MP4.
    Mp4(alloc::boxed::Box<Mp4Tracker>),
}

impl core::fmt::Debug for Tracker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Tracker::Ts(_) => "Tracker::Ts",
            Tracker::Mp4(_) => "Tracker::Mp4",
        })
    }
}

impl Tracker {
    /// A tracker for a stream of `format`, or `None` for a format that is not cut here.
    pub fn for_format(format: &str) -> Option<Tracker> {
        let format = Format::parse(format).ok()?;
        match format.essence() {
            known::MPEG_TS => Some(Tracker::Ts(alloc::boxed::Box::default())),
            known::MP4 | known::AUDIO_MP4 => Some(Tracker::Mp4(alloc::boxed::Box::default())),
            _ => None,
        }
    }

    /// Takes the next bytes of the stream.
    pub fn push(&mut self, bytes: &[u8]) -> Tracked {
        match self {
            Tracker::Ts(ts) => {
                let (data, preamble) = ts.push(bytes);
                let cuts = ts
                    .cuts()
                    .iter()
                    .map(|&(at, time_ms)| Cut {
                        at,
                        time_ms,
                        independent: true,
                    })
                    .collect();
                Tracked {
                    data,
                    preamble,
                    cuts,
                }
            }
            Tracker::Mp4(mp4) => {
                let (data, preamble) = mp4.push(bytes);
                let cuts = mp4
                    .cuts()
                    .iter()
                    .map(|fragment| Cut {
                        at: fragment.at,
                        time_ms: fragment.time_ms,
                        independent: fragment.begins,
                    })
                    .collect();
                Tracked {
                    data,
                    preamble,
                    cuts,
                }
            }
        }
    }
}
