//! The forms of pictures and sound, their descriptions, and typed views over a unit checked once per flow.
//!
//! A decoded picture is one unit of form [`PICTURE`], its planes the unit's parts; a block of sound is one unit of
//! [`SAMPLES`]. What is true of every unit of a flow (its size, its layout, its rate) is in the flow's description,
//! read once into a [`PictureLayout`] or a [`SoundLayout`]; after that a view of a unit checks only that its parts
//! are as long as the layout says, and allocates nothing.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use cibucan::Unit;
use cibucan::guatiao::{Bytes, FromValue, Map, Schema, ToValue, Value};

/// A decoded picture: one unit, a part a plane.
pub const PICTURE: &str = "picture.frame";
/// Decoded sound: a block of samples a unit.
pub const SAMPLES: &str = "sound.samples";
/// Coded pictures or sound: a packet a unit, as a container carries it.
pub const PACKETS: &str = "media.packets";
/// Subtitles read: the whole screen a unit, as [`cues`](crate::cues) describes it.
pub const CUES: &str = "text.cues";

/// The properties of a picture's description, as limits name them.
pub mod property {
    /// Width in pixels.
    pub const WIDTH: &str = "width";
    /// Height in pixels.
    pub const HEIGHT: &str = "height";
    /// The layout: [`layout`](super::layout).
    pub const LAYOUT: &str = "layout";
    /// Bits a second of coded output: what an encoder holds to, and may be held to anew while it runs.
    pub const BIT_RATE: &str = "bit_rate";
}

/// The requests this crate names ([`Run::ask`](cibucan::kinds::Run::ask)): a step that does not know one answers
/// unsupported, and a runner hands it on to what feeds the step.
pub mod request {
    /// A point a decoder can begin at, now: the next coded picture stands by itself. Asked of an encoder by a host,
    /// or by a decoder that lost its place of what feeds it. Its value is null.
    pub const KEY_FRAME: &str = "media.key_frame";
}

/// The properties of a bytes flow this crate adds to the core's `type`.
pub mod bytes {
    /// The whole format, with its codecs: `video/mp4; codecs="avc1"`. Text.
    pub const FORMAT: &str = "format";
    /// The format's top-level type: `video`, `audio`, `image`. Text.
    pub const TOP: &str = "top";
}

/// How a picture's pixels are laid out ([`PictureDescription::layout`]).
pub mod layout {
    /// Red, green, blue and alpha, a byte each, in one plane.
    pub const RGBA8: &str = "rgba8";
    /// Blue, green, red and alpha, a byte each, in one plane: what most displays and system surfaces take.
    pub const BGRA8: &str = "bgra8";
    /// A device's private format: read through its driver's own sampler, or shown, never by planes.
    pub const OPAQUE: &str = "opaque";
    /// Red, green and blue, a byte each, in one plane.
    pub const RGB8: &str = "rgb8";
    /// One byte of light, one plane.
    pub const LUMA8: &str = "luma8";
    /// Light, then blue and red difference at half width and half height: three planes.
    pub const YUV420P: &str = "yuv420p";
    /// Light, then blue and red difference interleaved at half width and half height: two planes.
    pub const NV12: &str = "nv12";
    /// Light, then blue and red difference at half width and full height: three planes (4:2:2).
    pub const YUV422P: &str = "yuv422p";
    /// Light, blue and red difference, each at full size: three planes (4:4:4).
    pub const YUV444P: &str = "yuv444p";
    /// As [`NV12`], each sample 10 bits in the high bits of a little-endian 16-bit word: two planes.
    pub const P010: &str = "p010";
    /// As [`YUV420P`], each sample 10 bits in the low bits of a little-endian 16-bit word: three planes.
    pub const YUV420P10: &str = "yuv420p10";
    /// As [`YUV422P`], 10 bits in the low bits of a little-endian 16-bit word.
    pub const YUV422P10: &str = "yuv422p10";
    /// As [`YUV444P`], 10 bits in the low bits of a little-endian 16-bit word.
    pub const YUV444P10: &str = "yuv444p10";
}

/// What a picture's alpha means ([`PictureDescription::alpha`]).
pub mod alpha {
    /// Nothing: whatever is there, the picture is opaque (most screens').
    pub const NONE: &str = "none";
    /// How much of the pixel covers what is behind it, its colours as they are.
    pub const STRAIGHT: &str = "straight";
    /// The same, its colours already multiplied by it.
    pub const PREMULTIPLIED: &str = "premultiplied";
}

/// How a picture's colours are to be read: absent means "not stated", and nothing here ever guesses. Each is an open
/// name; these are the usual ones, as FFmpeg and the ITU name them.
pub mod colour {
    /// The matrix from red, green and blue to light and colour difference
    /// ([`PictureDescription::matrix`](crate::PictureDescription::matrix)).
    pub mod matrix {
        /// ITU-R BT.601 for 625 lines (FFmpeg's `bt470bg`).
        pub const BT601_625: &str = "bt601-625";
        /// ITU-R BT.601 for 525 lines (FFmpeg's `smpte170m`): the same coefficients as 625, named apart as sources
        /// do.
        pub const BT601_525: &str = "bt601-525";
        /// ITU-R BT.709.
        pub const BT709: &str = "bt709";
        /// ITU-R BT.2020, not constant light.
        pub const BT2020: &str = "bt2020-ncl";
        /// ITU-R BT.2020, constant light.
        pub const BT2020_CONSTANT: &str = "bt2020-cl";
        /// None: the planes are red, green and blue themselves.
        pub const RGB: &str = "rgb";
    }

    /// The range of the values ([`PictureDescription::range`](crate::PictureDescription::range)).
    pub mod range {
        /// Every value from 0 to the most (JPEG's, a computer's).
        pub const FULL: &str = "full";
        /// Light from 16 to 235 and colour from 16 to 240, in 8 bits (a broadcast's, most video's).
        pub const LIMITED: &str = "limited";
    }

    /// The primaries and white the colours are measured against
    /// ([`PictureDescription::primaries`](crate::PictureDescription::primaries)).
    pub mod primaries {
        /// ITU-R BT.601 for 625 lines (EBU, FFmpeg's `bt470bg`).
        pub const BT601_625: &str = "bt601-625";
        /// ITU-R BT.601 for 525 lines (SMPTE C, FFmpeg's `smpte170m`).
        pub const BT601_525: &str = "bt601-525";
        /// ITU-R BT.709, also sRGB's.
        pub const BT709: &str = "bt709";
        /// ITU-R BT.2020.
        pub const BT2020: &str = "bt2020";
        /// SMPTE EG 432-1, Display P3.
        pub const DISPLAY_P3: &str = "display-p3";
    }

    /// The transfer from light to values ([`PictureDescription::transfer`](crate::PictureDescription::transfer)).
    pub mod transfer {
        /// ITU-R BT.709, also BT.601's and BT.2020's at 10 bits.
        pub const BT709: &str = "bt709";
        /// IEC 61966-2-1, sRGB.
        pub const SRGB: &str = "srgb";
        /// SMPTE ST 2084, perceptual quantiser.
        pub const PQ: &str = "pq";
        /// ARIB STD-B67, hybrid log-gamma.
        pub const HLG: &str = "hlg";
        /// Linear light.
        pub const LINEAR: &str = "linear";
    }
}

/// The part of a picture that is shown, when smaller than the picture: a coded size padded to whole blocks (H.264
/// pads to 16 lines, 1080 shown of 1088), or a picture cropped by its source. In pixels from the top left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct Visible {
    /// Pixels from the left edge.
    #[map(default)]
    pub left: u32,
    /// Pixels from the top edge.
    #[map(default)]
    pub top: u32,
    /// Width shown.
    pub width: u32,
    /// Height shown.
    pub height: u32,
}

/// The shape of a pixel: its width to its height, `width / height`. 1 to 1 is square; a widescreen DVD of 720 by 576
/// says 64 to 45, and is shown 1024 wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PixelAspect {
    /// The width's part, above 0.
    pub width: u32,
    /// The height's part, above 0.
    pub height: u32,
}

/// What a unit's `start`, `order` and `length` count on the `time` axis: `num / den` seconds. A flow of pictures,
/// sound or packets says its own once; nothing is rescaled per unit on the way. A [`Range`](crate::Range) on the
/// `time` axis is in milliseconds instead: [`millis`](TimeBase::millis) and [`place`](TimeBase::place) turn one into
/// the other exactly, so a place counted in the flow's own base never drifts, however long it runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct TimeBase {
    /// The numerator.
    pub num: u32,
    /// The denominator.
    pub den: u32,
}

impl TimeBase {
    /// Nanoseconds.
    pub const NANOSECONDS: TimeBase = TimeBase {
        num: 1,
        den: 1_000_000_000,
    };

    /// `num / den` seconds.
    pub const fn of(num: u32, den: u32) -> TimeBase {
        TimeBase { num, den }
    }

    /// The millisecond place `place` of this base falls in, rounded down; `None` for a base of nothing.
    pub fn millis(&self, place: i64) -> Option<i64> {
        if self.den == 0 {
            return None;
        }
        let exact = i128::from(place) * i128::from(self.num) * 1000;
        i64::try_from(exact.div_euclid(i128::from(self.den))).ok()
    }

    /// The first place of this base at or after millisecond `ms`; `None` for a base of nothing.
    pub fn place(&self, ms: i64) -> Option<i64> {
        if self.num == 0 {
            return None;
        }
        let scaled = i128::from(ms) * i128::from(self.den);
        let per = i128::from(self.num) * 1000;
        let down = scaled.div_euclid(per);
        let place = if scaled.rem_euclid(per) == 0 {
            down
        } else {
            down + 1
        };
        i64::try_from(place).ok()
    }
}

/// The names of the detail layouts this crate declares: a flow's description names one in its `detail`.
pub mod detail {
    /// [`PictureDetail`](super::PictureDetail).
    pub const PICTURE: &str = "media.picture.v1";
}

/// What changes with every picture and is no plane, as a unit's detail (`media.picture.v1`, 16 bytes): read with
/// [`PictureDetail::of`], written with [`PictureDetail::write`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PictureDetail {
    /// How it was coded: 0 unknown, 1 by itself, 2 from earlier ones, 3 from both sides.
    pub kind: u8,
    /// 1 when its two fields were taken at different times.
    pub interlaced: u8,
    /// 1 when its top field comes first.
    pub top_first: u8,
    /// Half-fields it is shown longer, as a source asked.
    pub repeat: u8,
    /// 1 when its decoder says part of it is damaged or made up from others. 0 says nothing: some conceal damage and
    /// do not tell. A decoder that knows gives the picture so, or leaves it out and flags the next with
    /// [`GAP`](cibucan::unit::flags::GAP); it never gives it as whole.
    pub damaged: u8,
    /// Zero.
    pub reserved: [u8; 3],
    /// How long it is shown, in the flow's time base; 0 unknown.
    pub duration: i64,
}

const _: () = assert!(size_of::<PictureDetail>() == 16);

impl PictureDetail {
    /// The bytes of a unit's detail, read; `None` when they are not 16.
    pub fn of(bytes: &[u8]) -> Option<PictureDetail> {
        let bytes: &[u8; 16] = bytes.try_into().ok()?;
        let mut duration = [0u8; 8];
        duration.copy_from_slice(&bytes[8..]);
        Some(PictureDetail {
            kind: bytes[0],
            interlaced: bytes[1],
            top_first: bytes[2],
            repeat: bytes[3],
            damaged: bytes[4],
            reserved: [0; 3],
            duration: i64::from_ne_bytes(duration),
        })
    }

    /// Writes it as a unit's detail; `false` when `bytes` are not 16.
    pub fn write(&self, bytes: &mut [u8]) -> bool {
        let Ok(bytes) = <&mut [u8; 16]>::try_from(bytes) else {
            return false;
        };
        bytes[..4].copy_from_slice(&[self.kind, self.interlaced, self.top_first, self.repeat]);
        bytes[4..8].copy_from_slice(&[self.damaged, 0, 0, 0]);
        bytes[8..].copy_from_slice(&self.duration.to_ne_bytes());
        true
    }
}

/// What every packet of a flow is: one track of a container, coded.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct PacketDescription {
    /// The codec, by [`codec`](crate::formats::codec)'s names (FFmpeg's): `h264`, `aac`.
    pub codec: String,
    /// [`medium`](crate::formats::medium): `picture` or `sound`; another medium by its own name.
    pub medium: String,
    /// What a packet's place counts.
    pub time_base: TimeBase,
    /// What the codec is set up with before the first packet, as the container carried it (FFmpeg's extradata).
    pub setup: Option<Bytes>,
    /// The track's place in the container it came from.
    pub track: Option<u32>,
    /// Width in pixels, for pictures.
    pub width: Option<u32>,
    /// Height in pixels, for pictures.
    pub height: Option<u32>,
    /// The layout pictures decode to.
    pub layout: Option<String>,
    /// Pictures a second, in thousandths.
    pub frame_rate: Option<u32>,
    /// Samples a second, for sound.
    pub sample_rate: Option<u32>,
    /// Channels, for sound.
    pub channels: Option<u32>,
    /// Bits a second, when known.
    pub bit_rate: Option<u64>,
    /// The track's language, as its container says.
    pub language: Option<String>,
    /// The track's title, as its container says; of a track of subtitles.
    pub title: Option<String>,
    /// Whether the container marks a track of subtitles as forced: shown also to a viewer who asked for none.
    pub forced: Option<bool>,
    /// Whether it marks it as for the hard of hearing.
    pub hearing_impaired: Option<bool>,
    /// Whether it marks it as the one to show when nobody chose.
    pub default: Option<bool>,
    /// `true` when every packet stands alone (every one a point to begin at: sound in PCM, pictures coded each by
    /// itself), so a live chain may drop one: the core's [`ALONE`](cibucan::model::property::ALONE). Absent: they
    /// do not, and a live chain makes their producer wait rather than lose what later packets need.
    pub alone: Option<bool>,
    /// How H.264 and HEVC packets are framed: [`framing`] (start codes, or each unit after its length). Absent: not
    /// stated. [`framing::of_setup`] tells it from `setup` where that decides it.
    pub framing: Option<String>,
    /// For packets framed by length, the bytes of each length: 1, 2 or 4.
    pub length_size: Option<u32>,
    /// The matrix the coded pictures say: [`colour::matrix`]. Absent: not stated.
    pub matrix: Option<String>,
    /// Their range: [`colour::range`].
    pub range: Option<String>,
    /// Their primaries: [`colour::primaries`].
    pub primaries: Option<String>,
    /// Their transfer: [`colour::transfer`].
    pub transfer: Option<String>,
    /// The shape of a pixel, when it is not square or is known to be: absent means not stated.
    pub pixel_aspect: Option<PixelAspect>,
    /// How far whoever shows the picture still has to turn it clockwise for it to be upright: 0, 90, 180 or 270
    /// degrees. A step that turned it, or whose device turns it as it shows it, says 0; every size here is of the
    /// picture as it lies, before that turn.
    pub rotation: Option<u32>,
}

/// How the packets of H.264 and HEVC are framed ([`PacketDescription::framing`]).
pub mod framing {
    /// Each unit of the codec after a start code (`00 00 01`), its setup carried in the stream: ITU-T H.264 Annex B,
    /// what a transport stream carries.
    pub const ANNEX_B: &str = "annexb";
    /// Each unit after its length in [`length_size`](super::PacketDescription::length_size) bytes, big-endian, its
    /// setup in `avcC` or `hvcC` form: what MP4 and Matroska carry.
    pub const LENGTH: &str = "length";

    /// The framing `setup` decides for `codec` (`h264` or `hevc`), and the bytes of a length: a setup in `avcC` or
    /// `hvcC` form means length-prefixed packets, one beginning with a start code means Annex B. `None` when
    /// nothing decides it (no setup, another codec): not stated, never guessed.
    pub fn of_setup(codec: &str, setup: Option<&[u8]>) -> Option<(&'static str, Option<u32>)> {
        let setup = setup?;
        if setup.starts_with(&[0, 0, 1]) || setup.starts_with(&[0, 0, 0, 1]) {
            return matches!(codec, "h264" | "hevc").then_some((ANNEX_B, None));
        }
        // The length's size, less one, is in the low two bits of byte 4 of `avcC` and of byte 21 of `hvcC`.
        let at = match codec {
            "h264" => 4,
            "hevc" => 21,
            _ => return None,
        };
        match (setup.first(), setup.get(at)) {
            (Some(1), Some(size)) => Some((LENGTH, Some(u32::from(size & 3) + 1))),
            _ => None,
        }
    }
}

impl PacketDescription {
    /// The description as the map a flow carries.
    ///
    /// # Panics
    ///
    /// Never: every field converts.
    pub fn to_map(&self) -> Map {
        let value = self
            .to_value()
            .expect("a packet flow's description converts");
        Map::try_from(value).unwrap_or_default()
    }

    /// The description a flow carries, read.
    pub fn of(description: &Map) -> Option<PacketDescription> {
        PacketDescription::from_value(&Value::from(description.clone())).ok()
    }
}

/// What every picture of a flow is. Every picture stands alone, which its map says
/// ([`ALONE`](cibucan::model::property::ALONE)). Of the optional fields, absent means "not stated": nothing here, nor
/// any engine of this family, guesses one.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct PictureDescription {
    /// Width in pixels of the picture as it is handed on, from the first pixel of its memory or surface; padding a
    /// codec needs is outside it, or [`visible`](PictureDescription::visible) leaves it out. A surface may itself be
    /// larger, which its own object says.
    pub width: u32,
    /// Height in pixels, as [`width`](PictureDescription::width) is counted.
    pub height: u32,
    /// The layout: [`layout`].
    pub layout: String,
    /// Pictures a second, in thousandths, for a moving picture.
    pub frame_rate: Option<u32>,
    /// Whether it is interlaced.
    pub interlaced: Option<bool>,
    /// The surface kind its pictures are on; memory when absent.
    pub surface: Option<String>,
    /// What a unit's place counts; absent for a still picture.
    pub time_base: Option<TimeBase>,
    /// The layout of each unit's detail, by name ([`detail`]); absent when units carry none.
    pub detail: Option<String>,
    /// The matrix to red, green and blue: [`colour::matrix`].
    pub matrix: Option<String>,
    /// The range of the values: [`colour::range`].
    pub range: Option<String>,
    /// The primaries: [`colour::primaries`].
    pub primaries: Option<String>,
    /// The transfer: [`colour::transfer`].
    pub transfer: Option<String>,
    /// The part shown, when smaller than `width` by `height`.
    pub visible: Option<Visible>,
    /// The shape of a pixel, when it is not square or is known to be: absent means not stated.
    pub pixel_aspect: Option<PixelAspect>,
    /// How far whoever shows the picture still has to turn it clockwise for it to be upright: 0, 90, 180 or 270
    /// degrees. A step that turned it, or whose device turns it as it shows it, says 0; every size here is of the
    /// picture as it lies, before that turn.
    pub rotation: Option<u32>,
    /// What the alpha of a layout that has one means: [`alpha`]. Absent: not stated.
    pub alpha: Option<String>,
    /// The device its surfaces are on, in the form its surface kind names ([`surface`](crate::surface)), so two
    /// devices compare as text. Different text: another device, so go through memory. What equal text allows, the
    /// kind says: two `d3d11` devices of one adapter are still two.
    pub device: Option<String>,
    /// Who may read its surfaces, as its surface kind names them ([`surface::reader`](crate::surface::reader)).
    pub readers: Option<Vec<String>>,
    /// How many units a receiver may hold at once before the producer stops: a device's pool of surfaces.
    pub held: Option<u32>,
    /// The fence kinds its units may name ([`surface::fence`](crate::surface::fence)), which a unit's `fence_kind`
    /// counts from 1. Absent: no unit names one, and [`Unit::ready`](cibucan::Unit::ready) is asked.
    pub fences: Option<Vec<String>>,
}

impl PictureDescription {
    /// The description as the map a flow carries.
    ///
    /// # Panics
    ///
    /// Never: every field converts.
    pub fn to_map(&self) -> Map {
        let value = self.to_value().expect("a picture's description converts");
        let mut map = Map::try_from(value).unwrap_or_default();
        map.set(cibucan::model::property::ALONE, true);
        map
    }

    /// The description a flow carries, read.
    pub fn of(description: &Map) -> Option<PictureDescription> {
        PictureDescription::from_value(&Value::from(description.clone())).ok()
    }
}

/// One plane of a layout: its share of the picture's width and height, and its bytes a pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Plane {
    across: u32,
    down: u32,
    bytes: u32,
}

/// A picture's layout, checked once per flow: then each unit is only measured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureLayout {
    /// The flow's description.
    pub description: PictureDescription,
    planes: Vec<(u64, u64)>,
}

/// Why a description or a unit is not a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotAPicture {
    /// The description does not read as one.
    Description,
    /// A layout this crate does not know.
    Layout,
    /// The unit's parts are not the layout's planes.
    Parts,
}

impl core::fmt::Display for NotAPicture {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            NotAPicture::Description => "the flow's description is not a picture's",
            NotAPicture::Layout => "a picture layout this build does not know",
            NotAPicture::Parts => "the unit's parts are not the picture's planes",
        })
    }
}

impl core::error::Error for NotAPicture {}

/// A plane of `bytes` a sample, one sample every `across` pixels and every `down` rows.
const fn plane(across: u32, down: u32, bytes: u32) -> Plane {
    Plane {
        across,
        down,
        bytes,
    }
}

/// Three planes: light, then two colour differences at `across` and `down`, each sample `bytes`.
const fn planar(across: u32, down: u32, bytes: u32) -> [Plane; 3] {
    [
        plane(1, 1, bytes),
        plane(across, down, bytes),
        plane(across, down, bytes),
    ]
}

/// Each layout's planes: what a row's fewest bytes and the rows of each are, for a picture's width and height.
fn planes_of(layout: &str) -> Option<&'static [Plane]> {
    const RGBA: [Plane; 1] = [plane(1, 1, 4)];
    const RGB: [Plane; 1] = [plane(1, 1, 3)];
    const LUMA: [Plane; 1] = [plane(1, 1, 1)];
    const P420: [Plane; 3] = planar(2, 2, 1);
    const P422: [Plane; 3] = planar(2, 1, 1);
    const P444: [Plane; 3] = planar(1, 1, 1);
    const P420_10: [Plane; 3] = planar(2, 2, 2);
    const P422_10: [Plane; 3] = planar(2, 1, 2);
    const P444_10: [Plane; 3] = planar(1, 1, 2);
    const SEMI: [Plane; 2] = [plane(1, 1, 1), plane(2, 2, 2)];
    const SEMI_10: [Plane; 2] = [plane(1, 1, 2), plane(2, 2, 4)];
    Some(match layout {
        layout::RGBA8 | layout::BGRA8 => &RGBA,
        layout::RGB8 => &RGB,
        layout::LUMA8 => &LUMA,
        layout::YUV420P => &P420,
        layout::YUV422P => &P422,
        layout::YUV444P => &P444,
        layout::YUV420P10 => &P420_10,
        layout::YUV422P10 => &P422_10,
        layout::YUV444P10 => &P444_10,
        layout::NV12 => &SEMI,
        layout::P010 => &SEMI_10,
        _ => return None,
    })
}

impl PictureLayout {
    /// The layout a flow's description says, checked.
    ///
    /// # Errors
    ///
    /// [`NotAPicture`] when it is not one this crate can view.
    pub fn of(description: &Map) -> Result<PictureLayout, NotAPicture> {
        let description = PictureDescription::of(description).ok_or(NotAPicture::Description)?;
        let planes = planes_of(&description.layout).ok_or(NotAPicture::Layout)?;
        let planes = planes
            .iter()
            .map(|plane| {
                let width = u64::from(description.width.div_ceil(plane.across));
                let height = u64::from(description.height.div_ceil(plane.down));
                (width * u64::from(plane.bytes), height)
            })
            .collect();
        Ok(PictureLayout {
            description,
            planes,
        })
    }

    /// How many planes.
    pub fn plane_count(&self) -> usize {
        self.planes.len()
    }

    /// The fewest bytes a row of plane `at` has, and its rows.
    pub fn plane(&self, at: usize) -> Option<(u64, u64)> {
        self.planes.get(at).copied()
    }

    /// The bytes of a picture with rows packed tight.
    pub fn packed_size(&self) -> u64 {
        self.planes.iter().map(|(row, rows)| row * rows).sum()
    }

    /// `unit` as a picture of this layout, its memory measured; `None` for a unit on a surface.
    ///
    /// # Errors
    ///
    /// [`NotAPicture::Parts`] when its parts are fewer or shorter than the planes.
    pub fn view<'a>(&'a self, unit: &'a Unit) -> Result<Option<PictureView<'a>>, NotAPicture> {
        if unit.buffer() != cibucan::unit::buffer::MEMORY {
            return Ok(None);
        }
        if unit.parts().len() < self.planes.len() {
            return Err(NotAPicture::Parts);
        }
        for (at, (row, rows)) in self.planes.iter().enumerate() {
            let part = unit.parts()[at];
            let stride = if part.stride == 0 { *row } else { part.stride };
            if stride < *row || part.len < stride * rows.saturating_sub(1) + row {
                return Err(NotAPicture::Parts);
            }
        }
        Ok(Some(PictureView { layout: self, unit }))
    }
}

/// One picture, viewed through its flow's layout.
#[derive(Debug, Clone, Copy)]
pub struct PictureView<'a> {
    layout: &'a PictureLayout,
    unit: &'a Unit,
}

impl<'a> PictureView<'a> {
    /// The width in pixels.
    pub fn width(&self) -> u32 {
        self.layout.description.width
    }

    /// The height in pixels.
    pub fn height(&self) -> u32 {
        self.layout.description.height
    }

    /// Plane `at`: its bytes and the bytes from one row to the next.
    pub fn plane(&self, at: usize) -> Option<(&'a [u8], usize)> {
        let (row, _) = self.layout.plane(at)?;
        let bytes = self.unit.bytes(at)?;
        let stride = match self.unit.parts()[at].stride {
            0 => row,
            stride => stride,
        };
        Some((bytes, usize::try_from(stride).ok()?))
    }

    /// Row `y` of plane `at`, without its padding.
    pub fn row(&self, at: usize, y: usize) -> Option<&'a [u8]> {
        let (row, _) = self.layout.plane(at)?;
        let (bytes, stride) = self.plane(at)?;
        let begin = y.checked_mul(stride)?;
        bytes.get(begin..begin.checked_add(usize::try_from(row).ok()?)?)
    }
}

/// What a sample is ([`SoundDescription::format`]): open names, these the usual ones. Every sample is little-endian,
/// whatever it came as: a step that is given others turns them.
pub mod sample {
    /// Unsigned, 8 bits.
    pub const U8: &str = "u8";
    /// Signed, 16 bits.
    pub const S16: &str = "s16";
    /// Signed, 24 bits in 3 bytes.
    pub const S24: &str = "s24";
    /// Signed, 24 bits in the low three of 4 bytes, the high byte not read. 24 bits in the high three are
    /// [`S32`], its low byte zero.
    pub const S24_LOW: &str = "s24-low";
    /// Signed, 32 bits.
    pub const S32: &str = "s32";
    /// Signed, 64 bits.
    pub const S64: &str = "s64";
    /// Floating point, 32 bits, full scale at 1.
    pub const F32: &str = "f32";
    /// Floating point, 64 bits, full scale at 1.
    pub const F64: &str = "f64";

    /// The bytes of one sample of `format`; `None` for a name that is not one of these.
    pub fn bytes(format: &str) -> Option<u32> {
        Some(match format {
            U8 => 1,
            S16 => 2,
            S24 => 3,
            S24_LOW | S32 | F32 => 4,
            S64 | F64 => 8,
            _ => return None,
        })
    }
}

/// Where a channel of sound is heard ([`SoundDescription::speakers`]): open names, these FFmpeg's.
pub mod speaker {
    /// Front left.
    pub const FRONT_LEFT: &str = "FL";
    /// Front right.
    pub const FRONT_RIGHT: &str = "FR";
    /// Front centre: most of a film's speech, and mono.
    pub const FRONT_CENTRE: &str = "FC";
    /// The low-frequency effects.
    pub const LOW: &str = "LFE";
    /// Back left.
    pub const BACK_LEFT: &str = "BL";
    /// Back right.
    pub const BACK_RIGHT: &str = "BR";
    /// Back centre.
    pub const BACK_CENTRE: &str = "BC";
    /// Side left.
    pub const SIDE_LEFT: &str = "SL";
    /// Side right.
    pub const SIDE_RIGHT: &str = "SR";
}

/// What every block of sound of a flow is. Every block stands alone, which its map says
/// ([`ALONE`](cibucan::model::property::ALONE)).
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct SoundDescription {
    /// Samples a second.
    pub sample_rate: u32,
    /// Channels.
    pub channels: u32,
    /// Bytes of one sample of one channel: 2 for 16-bit, 4 for 32-bit float.
    pub bytes: u32,
    /// Whether each channel is its own part: of four channels at most, a unit having no more parts. More channels are
    /// interleaved in one part.
    #[map(default)]
    pub planar: bool,
    /// What a sample is: [`sample`]. Absent: a signed integer of `bytes`, unsigned when it is one byte.
    pub format: Option<String>,
    /// What a unit's place counts. Absent: frames of samples, one for each `1 / sample_rate` of a second.
    pub time_base: Option<TimeBase>,
    /// Where each channel is heard, in the order they come: [`speaker`]. Absent: one channel is mono, two are left then
    /// right, and of more it is not stated.
    pub speakers: Option<Vec<String>>,
}

impl SoundDescription {
    /// The description as the map a flow carries.
    ///
    /// # Panics
    ///
    /// Never: every field converts.
    pub fn to_map(&self) -> Map {
        let value = self.to_value().expect("a sound's description converts");
        let mut map = Map::try_from(value).unwrap_or_default();
        map.set(cibucan::model::property::ALONE, true);
        map
    }

    /// The description a flow carries, read.
    pub fn of(description: &Map) -> Option<SoundDescription> {
        SoundDescription::from_value(&Value::from(description.clone())).ok()
    }
}

/// A sound's layout, checked once per flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundLayout {
    /// The flow's description.
    pub description: SoundDescription,
}

impl SoundLayout {
    /// The layout a flow's description says, checked. `None` when it cannot hold: no channels, a [`sample`] of other
    /// `bytes`, planar with more channels than a unit has parts, or [`speakers`](SoundDescription::speakers) of another
    /// number than its channels.
    pub fn of(description: &Map) -> Option<SoundLayout> {
        let description = SoundDescription::from_value(&Value::from(description.clone())).ok()?;
        let fits = description.channels > 0
            && description.bytes > 0
            && (!description.planar || description.channels as usize <= cibucan::unit::MAX_PARTS)
            && description
                .format
                .as_deref()
                .and_then(sample::bytes)
                .is_none_or(|bytes| bytes == description.bytes)
            && description
                .speakers
                .as_ref()
                .is_none_or(|speakers| speakers.len() == description.channels as usize);
        fits.then_some(SoundLayout { description })
    }

    /// How many frames of samples `unit` holds; `None` when its parts do not fit the layout.
    pub fn frames(&self, unit: &Unit) -> Option<u64> {
        let sound = &self.description;
        if sound.planar {
            let parts = unit.parts();
            if parts.len() < sound.channels as usize {
                return None;
            }
            let len = parts[0].len;
            (len.is_multiple_of(u64::from(sound.bytes))
                && parts[..sound.channels as usize]
                    .iter()
                    .all(|part| part.len == len))
            .then(|| len / u64::from(sound.bytes))
        } else {
            let frame = u64::from(sound.bytes) * u64::from(sound.channels);
            let len = unit.parts().first()?.len;
            (len % frame == 0).then(|| len / frame)
        }
    }
}

/// The text form of a layout name: for a host that shows it.
pub fn layout_name(layout: &PictureLayout) -> String {
    layout.description.layout.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cibucan::unit::unit_of_vec;

    #[test]
    fn a_planar_picture_is_viewed_by_its_flows_layout() {
        let description = PictureDescription {
            width: 4,
            height: 2,
            layout: layout::YUV420P.to_string(),
            ..PictureDescription::default()
        };
        let layout = PictureLayout::of(&description.to_map()).expect("a layout");
        assert_eq!(layout.plane_count(), 3);
        assert_eq!(layout.packed_size(), 8 + 2 + 2);
        let one_part = unit_of_vec(alloc::vec![0; 12]);
        assert_eq!(layout.view(&one_part).err(), Some(NotAPicture::Parts));
        let rgba = PictureDescription {
            width: 2,
            height: 2,
            layout: layout::RGBA8.to_string(),
            ..PictureDescription::default()
        };
        let layout = PictureLayout::of(&rgba.to_map()).expect("a layout");
        let unit = unit_of_vec((0..16).collect());
        let view = layout.view(&unit).expect("fits").expect("memory");
        assert_eq!(view.row(0, 1), Some(&[8u8, 9, 10, 11, 12, 13, 14, 15][..]));
    }

    /// Each layout's planes: the fewest bytes of a row and the rows, for a 64 by 48 picture.
    #[test]
    fn every_layout_says_its_planes_sizes() {
        let cases: [(&str, &[(u64, u64)]); 11] = [
            (layout::RGBA8, &[(256, 48)]),
            (layout::BGRA8, &[(256, 48)]),
            (layout::RGB8, &[(192, 48)]),
            (layout::LUMA8, &[(64, 48)]),
            (layout::YUV420P, &[(64, 48), (32, 24), (32, 24)]),
            (layout::YUV422P, &[(64, 48), (32, 48), (32, 48)]),
            (layout::YUV444P, &[(64, 48), (64, 48), (64, 48)]),
            (layout::NV12, &[(64, 48), (64, 24)]),
            (layout::P010, &[(128, 48), (128, 24)]),
            (layout::YUV420P10, &[(128, 48), (64, 24), (64, 24)]),
            (layout::YUV444P10, &[(128, 48), (128, 48), (128, 48)]),
        ];
        for (name, planes) in cases {
            let picture = PictureDescription {
                width: 64,
                height: 48,
                layout: name.to_string(),
                ..PictureDescription::default()
            };
            let layout = PictureLayout::of(&picture.to_map()).expect(name);
            assert_eq!(layout.plane_count(), planes.len(), "{name}");
            for (at, plane) in planes.iter().enumerate() {
                assert_eq!(layout.plane(at), Some(*plane), "{name} plane {at}");
            }
        }
        // A 4:2:2 picture of odd width rounds its colour planes up; a stride wider than the row is read through.
        let picture = PictureDescription {
            width: 5,
            height: 2,
            layout: layout::YUV422P10.to_string(),
            ..PictureDescription::default()
        };
        let layout = PictureLayout::of(&picture.to_map()).expect("a layout");
        assert_eq!(layout.plane(1), Some((6, 2)));
        let mut unit = unit_of_vec(alloc::vec![0; 64]);
        unit.set_len(0, 32);
        unit.set_stride(0, 16);
        assert!(
            matches!(layout.view(&unit), Err(NotAPicture::Parts)),
            "three planes"
        );
    }

    /// What a picture does not state stays absent, both ways; its map says each picture stands alone.
    #[test]
    fn a_picture_states_only_what_it_was_told_and_stands_alone() {
        let picture = PictureDescription {
            width: 1920,
            height: 1088,
            layout: layout::NV12.to_string(),
            range: Some(colour::range::LIMITED.to_string()),
            visible: Some(Visible {
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
            }),
            ..PictureDescription::default()
        };
        let map = picture.to_map();
        assert!(cibucan::model::stands_alone(&map));
        assert!(map.get("matrix").is_none(), "nothing is guessed");
        let back = PictureDescription::of(&map).expect("read back");
        assert_eq!(back, picture);
        assert_eq!(back.matrix, None);
        let sound = SoundDescription {
            sample_rate: 48_000,
            channels: 2,
            bytes: 4,
            ..SoundDescription::default()
        };
        assert!(cibucan::model::stands_alone(&sound.to_map()));
        assert_eq!(SoundDescription::of(&sound.to_map()), Some(sound));
        let packets = PacketDescription {
            codec: "avc1".to_string(),
            ..PacketDescription::default()
        };
        assert!(
            !cibucan::model::stands_alone(&packets.to_map()),
            "absent: not alone"
        );
        let opaque = PictureDescription {
            layout: layout::OPAQUE.to_string(),
            ..picture
        };
        assert!(
            matches!(
                PictureLayout::of(&opaque.to_map()),
                Err(NotAPicture::Layout)
            ),
            "a private format has no planes to read"
        );
    }

    #[test]
    fn a_sound_that_cannot_hold_has_no_layout() {
        let film = SoundDescription {
            sample_rate: 48_000,
            channels: 6,
            bytes: 4,
            format: Some(sample::F32.to_string()),
            speakers: Some(
                [
                    speaker::FRONT_LEFT,
                    speaker::FRONT_RIGHT,
                    speaker::FRONT_CENTRE,
                    speaker::LOW,
                    speaker::SIDE_LEFT,
                    speaker::SIDE_RIGHT,
                ]
                .map(str::to_string)
                .to_vec(),
            ),
            ..SoundDescription::default()
        };
        let layout = |sound: &SoundDescription| SoundLayout::of(&sound.to_map());
        assert_eq!(layout(&film).expect("holds").description, film);
        assert!(
            layout(&SoundDescription {
                bytes: 2,
                ..film.clone()
            })
            .is_none(),
            "f32 is four bytes"
        );
        assert!(
            layout(&SoundDescription {
                channels: 2,
                ..film.clone()
            })
            .is_none(),
            "six speakers for two channels"
        );
        assert!(
            layout(&SoundDescription {
                planar: true,
                ..film.clone()
            })
            .is_none(),
            "a unit has four parts"
        );
        for (format, bytes) in [(sample::S24, 3), (sample::S24_LOW, 4), ("acme-adpcm", 1)] {
            let sound = SoundDescription {
                bytes,
                format: Some(format.to_string()),
                ..film.clone()
            };
            assert!(layout(&sound).is_some(), "{format}");
        }
    }

    #[test]
    fn the_framing_of_h264_and_hevc_is_told_from_their_setup_or_not_at_all() {
        let avcc = [1, 0x64, 0, 0x1f, 0xff, 0xe1, 0, 0];
        assert_eq!(
            framing::of_setup("h264", Some(&avcc)),
            Some((framing::LENGTH, Some(4)))
        );
        let mut hvcc = [0u8; 23];
        hvcc[0] = 1;
        hvcc[21] = 0xf1;
        assert_eq!(
            framing::of_setup("hevc", Some(&hvcc)),
            Some((framing::LENGTH, Some(2)))
        );
        assert_eq!(
            framing::of_setup("h264", Some(&[0, 0, 0, 1, 0x67, 0x64])),
            Some((framing::ANNEX_B, None))
        );
        assert_eq!(
            framing::of_setup("hevc", Some(&[0, 0, 1, 0x40])),
            Some((framing::ANNEX_B, None))
        );
        assert_eq!(
            framing::of_setup("h264", None),
            None,
            "no setup: not stated"
        );
        assert_eq!(
            framing::of_setup("h264", Some(&[1, 0x64])),
            None,
            "too short to say"
        );
        assert_eq!(framing::of_setup("aac", Some(&[0x12, 0x10])), None);
        assert_eq!(framing::of_setup("av1", Some(&[0, 0, 1])), None);
    }

    #[test]
    fn a_layout_nobody_knows_is_refused_once() {
        let odd = PictureDescription {
            width: 1,
            height: 1,
            layout: "acme.secret".to_string(),
            ..PictureDescription::default()
        };
        assert_eq!(
            PictureLayout::of(&odd.to_map()).err(),
            Some(NotAPicture::Layout)
        );
        assert_eq!(
            PictureLayout::of(&Map::new()).err(),
            Some(NotAPicture::Description)
        );
    }

    #[test]
    fn a_picture_detail_crosses_as_sixteen_bytes() {
        let detail = PictureDetail {
            kind: 1,
            interlaced: 1,
            top_first: 1,
            repeat: 0,
            damaged: 1,
            reserved: [0; 3],
            duration: 3003,
        };
        let mut bytes = [0u8; 16];
        assert!(detail.write(&mut bytes));
        assert_eq!(PictureDetail::of(&bytes), Some(detail));
        assert_eq!(PictureDetail::of(&bytes[..15]), None);
    }

    #[test]
    fn a_packet_flow_says_its_codec_clock_and_setup_once() {
        let packets = PacketDescription {
            codec: "h264".to_string(),
            medium: crate::formats::medium::PICTURE.to_string(),
            time_base: TimeBase::of(1, 90_000),
            setup: Some(Bytes::from(alloc::vec![1, 100, 0, 40])),
            width: Some(1920),
            height: Some(1080),
            ..PacketDescription::default()
        };
        assert_eq!(PacketDescription::of(&packets.to_map()), Some(packets));
    }

    #[test]
    fn interleaved_sound_counts_its_frames() {
        let sound = SoundDescription {
            sample_rate: 48_000,
            channels: 2,
            bytes: 2,
            planar: false,
            ..SoundDescription::default()
        };
        let layout =
            SoundLayout::of(&Map::try_from(sound.to_value().expect("converts")).expect("a map"))
                .expect("a layout");
        assert_eq!(layout.frames(&unit_of_vec(alloc::vec![0; 40])), Some(10));
        assert_eq!(layout.frames(&unit_of_vec(alloc::vec![0; 41])), None);
    }

    /// Places counted in the flow's time base never drift from the milliseconds they fall in: 44.1 kHz sound in
    /// units of 1024 frames, and 59.94 pictures a second, over two hours. Milliseconds added up a unit at a time
    /// would be seconds out.
    #[test]
    fn places_in_the_time_base_do_not_drift_from_milliseconds_over_two_hours() {
        let two_hours = 2 * 60 * 60 * 1000;
        let sound = TimeBase::of(1, 44_100);
        let units = two_hours * 44_100 / 1000 / 1024 + 1;
        let mut added = 0i64;
        for unit in 0..units {
            let place = unit * 1024;
            let ms = sound.millis(place).expect("a base");
            assert_eq!(ms, place * 1000 / 44_100, "exact at unit {unit}");
            assert!(sound.place(ms).expect("a base") <= place);
            assert!(sound.place(ms + 1).expect("a base") > place);
            added += 1024 * 1000 / 44_100;
        }
        let end = sound.millis((units - 1) * 1024).expect("a base");
        assert!((two_hours - end).abs() < 24, "{end}");
        assert!(
            end - added > 1000,
            "a millisecond count kept apart drifts: {}",
            end - added
        );

        let pictures = TimeBase::of(1001, 60_000);
        let count = two_hours * 60_000 / 1001 / 1000 + 1;
        let mut added = 0i64;
        for picture in 0..count {
            let ms = pictures.millis(picture).expect("a base");
            assert_eq!(
                ms,
                picture * 1001 * 1000 / 60_000,
                "exact at picture {picture}"
            );
            assert!(pictures.place(ms).expect("a base") <= picture);
            assert!(pictures.place(ms + 1).expect("a base") > picture);
            added += 1001 * 1000 / 60_000;
        }
        let end = pictures.millis(count - 1).expect("a base");
        assert!((two_hours - end).abs() < 17, "{end}");
        assert!(
            end - added > 1000,
            "a millisecond count kept apart drifts: {}",
            end - added
        );
    }
}
