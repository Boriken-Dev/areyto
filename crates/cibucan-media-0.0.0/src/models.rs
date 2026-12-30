//! What crosses the kind: what an engine can do, what it is asked, what it says of an output.

use alloc::string::String;
use alloc::vec::Vec;

use guatiao::{FromValue, Map, Schema, ToValue, Value};

use crate::limits::{Limits, Range};

/// What an engine can do on this machine now.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Abilities {
    /// The engine and its version, to show: `FFmpeg 7.1.1`.
    pub engine: String,
    /// Each conversion it can make.
    #[map(default)]
    pub abilities: Vec<Ability>,
    /// Devices that were tried and failed, each with why: never offered until the engine is built again.
    #[map(default)]
    pub failed: Vec<DeviceFailure>,
    /// Why it can do nothing, when it can do nothing: no program, no libraries. A host shows it.
    pub why: Option<String>,
}

/// One conversion an engine can make: from formats to a format, holding an output to some limits.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Ability {
    /// What it takes: a format or a pattern (`video/*`). Codecs listed are the only ones it reads.
    pub from: String,
    /// What it makes. Codecs listed are those it can write; an ability that lists none keeps the codecs it is given.
    pub to: String,
    /// The limits it can hold an output to, by name: [`limits`](crate::limits) and any of its own.
    #[map(default)]
    pub limits: Vec<String>,
    /// The schema of the options a spec may give it; none when it takes none.
    pub options: Option<Value>,
    /// How its output can be begun part of the way through: [`seek`](crate::seek).
    #[map(default = String::from(crate::seek::NONE))]
    pub seek: String,
    /// Whether its output begins before its input ends.
    #[map(default)]
    pub streaming: bool,
    /// Whether it only ever repackages: every track is copied, nothing is coded again.
    #[map(default)]
    pub lossless: bool,
    /// What it would run on; empty when that is not the engine's to say.
    #[map(default)]
    pub devices: Vec<Device>,
    /// What it costs, for choosing between ways.
    #[map(default)]
    pub cost: Cost,
}

/// Something a conversion runs on.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Device {
    /// What a spec and a configuration name it by: `software`, `cuda:0`, `vaapi:/dev/dri/renderD128`.
    pub id: String,
    /// A name to show.
    pub name: String,
    /// [`device_kind`](crate::device_kind): `software` or `hardware`.
    pub kind: String,
    /// What it decodes, as [`codec`](crate::formats::codec) names (or an engine's own medium's).
    #[map(default)]
    pub decodes: Vec<String>,
    /// What it encodes.
    #[map(default)]
    pub encodes: Vec<String>,
    /// How many conversions it may run at once; unbounded when absent.
    pub at_once: Option<u32>,
}

/// A device that was tried and did not work.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct DeviceFailure {
    /// Its id.
    pub device: String,
    /// What it was asked to do: `encode h264`, `decode hevc`.
    pub tried: String,
    /// What went wrong, as the engine heard it.
    pub reason: String,
}

/// What a conversion costs, relative to others of the same engine.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Cost {
    /// Relative work per second of output (or per item, for an engine of whole items).
    #[map(default)]
    pub cpu: f32,
    /// Output size over input size.
    #[map(default = 1.0)]
    pub ratio: f32,
    /// Time to the first output byte, in milliseconds.
    #[map(default)]
    pub latency_ms: u32,
}

/// One conversion, as a host asks for it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct Spec {
    /// What is written in: its format, with its codecs where they are known. `video/*` or `audio/*` where the
    /// container is not known, for an engine that finds it out.
    pub from: String,
    /// What is to come out: its format, never a pattern, with the codecs each track is to have. A track whose codec
    /// is the one it has and that no limit touches is copied.
    pub to: String,
    /// What the output is held to. Only what changes something belongs here: a host plans first.
    #[map(default)]
    pub limits: Limits,
    /// Which part of the item is wanted; the whole when absent.
    pub range: Option<Range>,
    /// The device to run on: an id from [`Ability::devices`], `software`, or absent for the engine's choice.
    pub device: Option<String>,
    /// Options, checked against the ability's schema.
    #[map(default)]
    pub options: Map,
    /// What only a stream of picture and sound says: its clock, its tracks, its fragments.
    pub stream: Option<StreamSpec>,
}

/// The detail only streams of picture and sound have.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct StreamSpec {
    /// What is known of the input beyond its format.
    #[map(default)]
    pub input: StreamInfo,
    /// `Some(true)`: the output keeps the item's clock. Its times are the item's, and its pictures a decoder can begin
    /// at are where every other conversion of the item keeping the clock has them, so outputs begun at different
    /// times are cut at the same places. An engine that cannot refuses.
    pub keep_clock: Option<bool>,
    /// Where on the item's clock the input given begins, in milliseconds: the time of its first picture, which is one
    /// a decoder can begin at (of its first sound where it has none). With `keep_clock` that picture is shown there,
    /// whatever the input's own times are, and an input whose times say so already, within the millisecond, is not
    /// moved; its keyframes are the first picture of every two seconds of that clock.
    pub starts_at_ms: Option<u64>,
    /// The longest a fragment of a fragmented container may be, in milliseconds.
    pub fragment_ms: Option<u32>,
    /// `Some(true)`: make interlaced pictures progressive. `Some(false)`: keep the fields of those that are encoded,
    /// in a codec that codes them. Not said, an engine makes those it encodes progressive wherever the codec's players
    /// want them so, whatever `input` says of them.
    pub deinterlace: Option<bool>,
    /// `Some(true)`: pictures keep the size of the first one, later ones fitted into it, also in a container that
    /// could say a new size. A picture that could be handed on is then encoded.
    pub keep_size: Option<bool>,
    /// `Some(false)`: leave the picture out. `Some(true)`: make a blank one for an input that has none.
    pub picture: Option<bool>,
    /// The picture track to take, counted from 0 among the input's pictures; the first when absent.
    pub picture_track: Option<u32>,
    /// The sound track to take, counted from 0 among the input's sounds; the first when absent.
    pub sound_track: Option<u32>,
    /// Every sound track, where the output can carry more than one. Wins over `sound_track`.
    pub every_sound: Option<bool>,
    /// How sound is mixed down: [`downmix`](crate::downmix). Not said, its channels are kept.
    pub downmix: Option<String>,
    /// `Some(true)`: the host can give the input again from a time the session asks for
    /// ([`readiness::AGAIN`](crate::readiness::AGAIN)), so a device that fails part of the way is replaced and the
    /// output goes on. Not said, such a failure ends the session.
    pub input_again: Option<bool>,
    /// `Some(true)`: the input is all there, not still being made, so an engine may hold pictures back to look ahead at
    /// those that follow, which is faster and codes them better. Not said, each is coded as it comes, as a live input
    /// needs.
    pub whole: Option<bool>,
    /// `Some(true)`, with `keep_clock` and `starts_at_ms`: an encoded picture has its keyframes at the first picture of
    /// every two seconds of the item's clock whatever codec the input's is in. Not said, one encoded in the codec it is
    /// in may keep the input's own, to be cut where the input itself is. [`SessionInfo::clock_keyframes`] says whether
    /// it was done.
    pub clock_keyframes: Option<bool>,
}

/// What is known of a stream beyond its format. `None` is unknown, never absent.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct StreamInfo {
    /// Picture width in pixels.
    pub width: Option<u32>,
    /// Picture height in pixels.
    pub height: Option<u32>,
    /// The whole stream's rate, in kilobits per second.
    pub rate_kbps: Option<u32>,
    /// Pictures a second, in thousandths.
    pub frame_rate: Option<u32>,
    /// Whether the picture is interlaced.
    pub interlaced: Option<bool>,
    /// Whether there is a picture at all; not said, there is when the format's codecs or type say so.
    pub has_picture: Option<bool>,
}

/// What an output is, or an item: its format and its properties.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Media {
    /// Its format, with its codecs.
    pub format: String,
    /// Its properties, by [`property`](crate::limits::property) names. Absent is unknown.
    #[map(default)]
    pub properties: Limits,
}

/// What a session says of itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct SessionInfo {
    /// What comes out.
    pub output: Media,
    /// What it runs on: a device's id, or `software`.
    pub device: Option<String>,
    /// Where it wants its input again from, while [`readiness::AGAIN`](crate::readiness::AGAIN) holds: a time or a
    /// unit on the item's own axis.
    pub again: Option<Range>,
    /// `Some(true)`: the picture is encoded with its keyframes at the first picture of every two seconds of the item's
    /// clock, asked for or not. Not said, they may be anywhere.
    pub clock_keyframes: Option<bool>,
}

/// Something an engine uses that is somebody else's: the core's notice.
pub use cibucan::model::Notice;
