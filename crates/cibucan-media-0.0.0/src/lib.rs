#![doc = include_str!("../README.md")]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]

extern crate alloc;

pub use cibucan;
pub use cibucan::error;
pub use cibucan::guatiao;

pub mod cues;
pub mod edges;
pub mod facts;
pub mod formats;
pub mod forms;
pub mod kinds;
pub mod limits;
pub mod models;
pub mod outlets;
pub mod plan;
pub mod surface;

#[cfg(feature = "testing")]
#[cfg_attr(docsrs, doc(cfg(feature = "testing")))]
pub mod testing;

pub use cues::{CueCanvas, CueDescription, CueLine, CuePicture, CueScreen, CueSpan};
pub use formats::Format;
pub use forms::{
    PacketDescription, PictureDescription, PictureDetail, PictureLayout, PictureView, PixelAspect,
    SoundDescription, SoundLayout, TimeBase, Visible,
};
pub use kinds::{ByteConverter, Session, readiness};
pub use limits::{Limits, Range};
pub use models::{
    Abilities, Ability, Cost, Device, DeviceFailure, Media, Notice, SessionInfo, Spec, StreamInfo,
    StreamSpec,
};
pub use plan::{Accept, Change, PlanError, Request, Way, plan};

use alloc::format;
use alloc::string::String;

use guatiao::library::ProviderError;

/// The kinds here, for `guatiao::library::kind::kind_document` (`include/cibucan-media.kinds.json`): the byte
/// session an engine hands back.
pub const KINDS: &[guatiao::library::kind::Describe] =
    &[<dyn Session as guatiao::library::Kind>::describe];

/// How an ability's output can be begun part of the way through.
pub mod seek {
    /// Only from the beginning of its input.
    pub const NONE: &str = "none";
    /// From wherever its input is given from: a host hands it the input from a place it can begin at.
    pub const BY_INPUT: &str = "by_input";
    /// From a [`Range`](crate::Range) on the time axis.
    pub const BY_TIME: &str = "by_time";
    /// From a [`Range`](crate::Range) of units.
    pub const BY_UNITS: &str = "by_units";
}

/// What a [`Device`] is.
pub mod device_kind {
    /// The processor, by the engine's own code.
    pub const SOFTWARE: &str = "software";
    /// Hardware made for the work: a graphics device's encoder and decoder, a system's codecs.
    pub const HARDWARE: &str = "hardware";
}

/// How sound is mixed down ([`StreamSpec::downmix`]).
pub mod downmix {
    /// Two channels by ITU-R BS.775: left and right as they are, the centre and each surround added at −3 dB to its
    /// side, the low-frequency channel left out, the whole scaled so it cannot clip.
    pub const STEREO: &str = "stereo";
}

/// Refuses `spec` by the name of the first limit it holds that `ability` cannot hold an output to. A limit nobody
/// knows is never ignored: an output that ignored it would not be what was asked for.
///
/// # Errors
///
/// `bad value`, naming the limit.
pub fn check_limits(ability: &Ability, spec: &Spec) -> Result<(), ProviderError> {
    match spec
        .limits
        .names()
        .find(|name| !ability.limits.iter().any(|held| held == name))
    {
        Some(name) => Err(error::bad_value(&unknown_limit(name))),
        None => Ok(()),
    }
}

/// How a limit nobody holds an output to is refused, by its name.
pub fn unknown_limit(name: &str) -> String {
    format!("no output here can be held to the limit `{name}`")
}

/// The ability of `abilities` that makes `spec`: the first whose `from` covers the spec's input, whose `to` covers its
/// output, that writes every codec the output lists (a repackager that lists none keeps the input's, and makes nothing
/// else), and that holds every limit the spec names. When none holds them all, the first that makes it otherwise,
/// for [`check_limits`] to refuse by name.
pub fn ability_for<'a>(abilities: &'a [Ability], spec: &Spec) -> Option<&'a Ability> {
    let (Ok(from), Ok(to)) = (Format::parse(&spec.from), Format::parse(&spec.to)) else {
        return None;
    };
    let makes_it = |ability: &&Ability| {
        let (Ok(takes), Ok(makes)) = (Format::parse(&ability.from), Format::parse(&ability.to))
        else {
            return false;
        };
        let can = makes.codecs_or_implied();
        let written = match (can.is_empty(), ability.lossless) {
            (false, _) => to.codecs().iter().all(|wanted| can.contains(wanted)),
            (true, true) => {
                let kept = from.codecs_or_implied();
                to.codecs().iter().all(|wanted| kept.contains(wanted))
            }
            (true, false) => true,
        };
        takes.covers(&from) && makes.covers_essence(to.essence()) && written
    };
    let holds = |ability: &&Ability| {
        spec.limits
            .names()
            .all(|name| ability.limits.iter().any(|held| held == name))
    };
    abilities
        .iter()
        .filter(makes_it)
        .find(holds)
        .or_else(|| abilities.iter().find(makes_it))
}
