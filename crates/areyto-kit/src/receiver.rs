//! Project a receiver's declared formats and bounds into a playback ask.

use areyto_api::cibucan;
use areyto_api::guatiao::{FromValue, Map, ToValue, Value};
use areyto_api::kinds::output::{OutputAsk, OutputTake};
use cibucan::receivers::Takes;
use cibucan_media::Format;
use cibucan_media::limits::MAX_FRAME_RATE;

/// The receiver's takes, in their order. Within a take, use limits safe for every listed encoding.
pub fn ask(takes: impl IntoIterator<Item = Takes>) -> OutputAsk {
    OutputAsk {
        takes: takes
            .into_iter()
            .map(|take| {
                let encodings: Vec<_> = take
                    .tracks
                    .iter()
                    .map(|track| track.encoding.clone())
                    .collect();
                let mut limits = Map::new();
                for bound in take
                    .tracks
                    .iter()
                    .flat_map(|track| &track.limits)
                    .chain(&take.limits)
                {
                    let name = bound.key();
                    let value = bound.value();
                    let numeric = |value: &Value| f64::from_value(value).ok();
                    if limits
                        .get(name)
                        .and_then(numeric)
                        .zip(numeric(value))
                        .is_none_or(|(held, new)| new < held)
                    {
                        limits.set(name, value.clone());
                    }
                }
                // Cibucan describes the rate in thousandths. Playback expresses it in units per second.
                if let Some(rate) = limits
                    .get(MAX_FRAME_RATE)
                    .and_then(|rate| u64::from_value(rate).ok())
                    .and_then(|rate| (rate as f64 / 1_000.0).to_value().ok())
                {
                    limits.set(MAX_FRAME_RATE, rate);
                }
                OutputTake {
                    format: if encodings.is_empty() {
                        take.format
                    } else {
                        Format::with_codecs(&take.format, &encodings).to_string()
                    },
                    piece_format: take.piece_format,
                    limits,
                }
            })
            .collect(),
        ..OutputAsk::default()
    }
}
