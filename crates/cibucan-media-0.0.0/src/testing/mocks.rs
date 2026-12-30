//! Two mock engines, one per shape of work the contract has to fit.
//!
//! - [`MockStreams`] is a stream of picture and sound: it starts writing before its input ends, holds a rate, runs on a
//!   device, and stops taking input when nobody reads it. What it "converts" it copies, so a test can tell bytes
//!   apart.
//! - [`MockPictures`] is a still picture: it takes its whole input before it makes anything, has no clock, and holds
//!   its output to a size. It really converts: a portable pixmap or graymap into a graymap, made smaller to fit.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use guatiao::library::{Object, ProviderError};

use crate::formats::{Format, known};
use crate::kinds::{ByteConverter, Session, readiness};
use crate::limits::{self, Limits, property};
use crate::models::{Abilities, Ability, Cost, Device, Media, Notice, SessionInfo, Spec};
use crate::{ability_for, check_limits, device_kind, error, seek};

/// How much a mock stream holds between its input and its output: what it buffers when nobody reads.
pub const STREAM_HELD: usize = 1024 * 1024;

/// A mock engine of picture-and-sound streams: a transport stream in, the same bytes out.
#[derive(Debug, Clone, Default)]
pub struct MockStreams;

impl MockStreams {
    /// What it can do: repackage any stream into a transport stream, and "encode" one as H.264 and AAC on the
    /// processor or on a mock device.
    pub fn abilities() -> Vec<Ability> {
        let devices = vec![
            Device {
                id: "software".to_string(),
                name: "The processor".to_string(),
                kind: device_kind::SOFTWARE.to_string(),
                decodes: vec![
                    "h264".to_string(),
                    "mpeg2video".to_string(),
                    "aac".to_string(),
                ],
                encodes: vec!["h264".to_string(), "aac".to_string()],
                at_once: None,
            },
            Device {
                id: "mock:0".to_string(),
                name: "A mock encoder".to_string(),
                kind: device_kind::HARDWARE.to_string(),
                decodes: vec!["h264".to_string(), "mpeg2video".to_string()],
                encodes: vec!["h264".to_string()],
                at_once: Some(2),
            },
        ];
        vec![
            Ability {
                from: "video/*".to_string(),
                to: known::MPEG_TS.to_string(),
                limits: Vec::new(),
                options: None,
                seek: seek::BY_INPUT.to_string(),
                streaming: true,
                lossless: true,
                devices: Vec::new(),
                cost: Cost {
                    cpu: 0.1,
                    ratio: 1.0,
                    latency_ms: 10,
                },
            },
            Ability {
                from: "video/*".to_string(),
                to: "video/mp2t; codecs=\"avc1,mp4a.40.2\"".to_string(),
                limits: vec![
                    limits::MAX_WIDTH.to_string(),
                    limits::MAX_HEIGHT.to_string(),
                    limits::MAX_RATE_KBPS.to_string(),
                ],
                options: None,
                seek: seek::BY_INPUT.to_string(),
                streaming: true,
                lossless: false,
                devices,
                cost: Cost {
                    cpu: 1.0,
                    ratio: 0.5,
                    latency_ms: 200,
                },
            },
        ]
    }

    /// A conversion it makes, as the suite opens it.
    pub fn spec() -> Spec {
        Spec {
            from: "video/mp2t; codecs=\"mp4v.61,ac-3\"".to_string(),
            to: "video/mp2t; codecs=\"avc1,mp4a.40.2\"".to_string(),
            limits: Limits::new().with(limits::MAX_HEIGHT, 720),
            ..Spec::default()
        }
    }
}

impl ByteConverter for MockStreams {
    fn abilities(&self) -> Result<Abilities, ProviderError> {
        Ok(Abilities {
            engine: "mock streams".to_string(),
            abilities: MockStreams::abilities(),
            failed: Vec::new(),
            why: None,
        })
    }

    fn open(&self, spec: Spec) -> Result<Object<dyn Session>, ProviderError> {
        let abilities = MockStreams::abilities();
        let ability = ability_for(&abilities, &spec)
            .ok_or_else(|| error::unsupported("the mock makes transport streams of streams"))?;
        check_limits(ability, &spec)?;
        if let Some(device) = &spec.device
            && !ability.devices.iter().any(|known| &known.id == device)
        {
            return Err(error::not_found("no such device"));
        }
        let output = Media {
            format: spec.to.clone(),
            properties: spec
                .limits
                .get(limits::MAX_HEIGHT)
                .map(|height| Limits::new().with(property::HEIGHT, height))
                .unwrap_or_default(),
        };
        Ok(Copying::new(output, spec.device, STREAM_HELD).into_object())
    }

    fn notices(&self) -> Result<Vec<Notice>, ProviderError> {
        Ok(vec![Notice {
            component: "mock streams".to_string(),
            version: None,
            license: Some("MPL-2.0".to_string()),
            text: "Copies what it is given.".to_string(),
        }])
    }
}

/// A session that hands on what it is given, holding at most so much between the two.
#[derive(Debug)]
pub struct Copying {
    held: VecDeque<u8>,
    room: usize,
    input_ended: bool,
    closed: bool,
    info: SessionInfo,
}

impl Copying {
    /// One that makes `output` on `device`, holding up to `room` bytes.
    pub fn new(output: Media, device: Option<String>, room: usize) -> Copying {
        Copying {
            held: VecDeque::new(),
            room,
            input_ended: false,
            closed: false,
            info: SessionInfo {
                output,
                device,
                again: None,
                clock_keyframes: None,
            },
        }
    }
}

impl Session for Copying {
    fn poll(&mut self, interest: u32, _timeout_ms: u32) -> Result<u32, ProviderError> {
        let mut ready = 0;
        if !self.held.is_empty() && !self.closed {
            ready |= readiness::READABLE;
        }
        if !self.input_ended && !self.closed && self.held.len() < self.room {
            ready |= readiness::WRITABLE;
        }
        if self.closed || self.input_ended {
            ready |= readiness::ENDED;
        }
        Ok(ready & (interest | readiness::ENDED))
    }

    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        if self.closed {
            return Ok(0);
        }
        let count = dst.len().min(self.held.len());
        for (slot, byte) in dst.iter_mut().zip(self.held.drain(..count)) {
            *slot = byte;
        }
        Ok(count as i64)
    }

    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        if self.input_ended || self.closed {
            return Err(error::gone("the input has ended"));
        }
        let count = src.len().min(self.room.saturating_sub(self.held.len()));
        self.held.extend(&src[..count]);
        Ok(count as i64)
    }

    fn end_input(&mut self) -> Result<(), ProviderError> {
        self.input_ended = true;
        Ok(())
    }

    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        Ok(self.info.clone())
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        self.closed = true;
        self.held.clear();
        Ok(())
    }
}

/// A mock engine of still pictures: a portable pixmap or graymap in, a graymap out, as small as its limits say.
#[derive(Debug, Clone, Default)]
pub struct MockPictures;

/// The limit of its own the picture engine holds: the most bytes its output may have. Not well known; it is held
/// because the ability names it.
pub const MAX_BYTES: &str = "max_bytes";

impl MockPictures {
    /// What it can do: any portable pixmap or graymap into a graymap, within a size.
    pub fn abilities() -> Vec<Ability> {
        vec![Ability {
            from: "image/*".to_string(),
            to: known::PGM.to_string(),
            limits: vec![
                limits::MAX_WIDTH.to_string(),
                limits::MAX_HEIGHT.to_string(),
                limits::MAX_EDGE.to_string(),
                MAX_BYTES.to_string(),
            ],
            options: None,
            seek: seek::NONE.to_string(),
            streaming: false,
            lossless: false,
            devices: Vec::new(),
            cost: Cost {
                cpu: 0.2,
                ratio: 0.3,
                latency_ms: 0,
            },
        }]
    }

    /// A conversion it makes, as the suite opens it, and its input: a pixmap of `width` by `height`.
    pub fn case(width: u32, height: u32) -> (Spec, Vec<u8>) {
        let spec = Spec {
            from: known::PPM.to_string(),
            to: known::PGM.to_string(),
            limits: Limits::new().with(limits::MAX_EDGE, 16),
            ..Spec::default()
        };
        (spec, pixmap(width, height))
    }
}

impl ByteConverter for MockPictures {
    fn abilities(&self) -> Result<Abilities, ProviderError> {
        Ok(Abilities {
            engine: "mock pictures".to_string(),
            abilities: MockPictures::abilities(),
            failed: Vec::new(),
            why: None,
        })
    }

    fn open(&self, spec: Spec) -> Result<Object<dyn Session>, ProviderError> {
        let abilities = MockPictures::abilities();
        let from =
            Format::parse(&spec.from).map_err(|_| error::bad_value("the input is not a format"))?;
        if ![known::PPM, known::PGM].contains(&from.essence()) {
            return Err(error::unsupported(
                "the mock reads portable pixmaps and graymaps",
            ));
        }
        let ability = ability_for(&abilities, &spec)
            .ok_or_else(|| error::unsupported("the mock makes graymaps"))?;
        check_limits(ability, &spec)?;
        if spec.stream.is_some() {
            return Err(error::unsupported("a picture has no clock and no tracks"));
        }
        Ok(Resizing {
            input: Vec::new(),
            output: VecDeque::new(),
            limits: spec.limits,
            state: State::Taking,
            info: SessionInfo {
                output: Media {
                    format: known::PGM.to_string(),
                    properties: Limits::new(),
                },
                device: Some(device_kind::SOFTWARE.to_string()),
                again: None,
                clock_keyframes: None,
            },
        }
        .into_object())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    Taking,
    Made,
    Closed,
}

/// A picture being taken whole, then made smaller.
#[derive(Debug)]
struct Resizing {
    input: Vec<u8>,
    output: VecDeque<u8>,
    limits: Limits,
    state: State,
    info: SessionInfo,
}

impl Session for Resizing {
    fn poll(&mut self, interest: u32, _timeout_ms: u32) -> Result<u32, ProviderError> {
        let ready = match self.state {
            State::Taking => readiness::WRITABLE,
            State::Made if self.output.is_empty() => readiness::ENDED,
            State::Made => readiness::READABLE | readiness::ENDED,
            State::Closed => readiness::ENDED,
        };
        Ok(ready & (interest | readiness::ENDED))
    }

    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let count = dst.len().min(self.output.len());
        for (slot, byte) in dst.iter_mut().zip(self.output.drain(..count)) {
            *slot = byte;
        }
        Ok(count as i64)
    }

    fn write(&mut self, src: &[u8]) -> Result<i64, ProviderError> {
        if self.state != State::Taking {
            return Err(error::gone("the input has ended"));
        }
        self.input.extend_from_slice(src);
        Ok(src.len() as i64)
    }

    fn end_input(&mut self) -> Result<(), ProviderError> {
        if self.state != State::Taking {
            return Ok(());
        }
        let picture = Picture::read(&self.input).map_err(|why| error::bad_value(&why))?;
        let made = picture.within(&self.limits);
        let bytes = made.graymap();
        if let Some(most) = self.limits.get(MAX_BYTES)
            && bytes.len() as u64 > most
        {
            return Err(error::unsupported(
                "the picture does not fit in the bytes allowed",
            ));
        }
        self.info.output.properties = Limits::new()
            .with(property::WIDTH, u64::from(made.width))
            .with(property::HEIGHT, u64::from(made.height));
        self.output = bytes.into();
        self.input = Vec::new();
        self.state = State::Made;
        Ok(())
    }

    fn info(&mut self) -> Result<SessionInfo, ProviderError> {
        Ok(self.info.clone())
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        self.state = State::Closed;
        self.output.clear();
        Ok(())
    }
}

/// A grey picture: its size and a byte a pixel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Its pixels, row by row, from the top.
    pub grey: Vec<u8>,
}

impl Picture {
    /// Reads a binary portable pixmap (`P6`) or graymap (`P5`) of eight bits a sample; a pixmap's colour is made grey
    /// by ITU-R BT.601's weights.
    ///
    /// # Errors
    ///
    /// What is not such a picture, in words.
    pub fn read(bytes: &[u8]) -> Result<Picture, String> {
        let mut fields = Vec::new();
        let mut at = 0;
        while fields.len() < 4 {
            while at < bytes.len() && bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if bytes.get(at) == Some(&b'#') {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
                continue;
            }
            let begun = at;
            while at < bytes.len() && !bytes[at].is_ascii_whitespace() {
                at += 1;
            }
            if begun == at {
                return Err("the picture's header ends early".to_string());
            }
            fields.push(String::from_utf8_lossy(&bytes[begun..at]).into_owned());
        }
        at += 1;
        let number = |field: &str| {
            field
                .parse::<u32>()
                .map_err(|_| "the picture's header is not numbers".to_string())
        };
        let (width, height, most) = (
            number(&fields[1])?,
            number(&fields[2])?,
            number(&fields[3])?,
        );
        if most != 255 || width == 0 || height == 0 {
            return Err("only pictures of eight bits a sample are read".to_string());
        }
        let pixels = (width as usize) * (height as usize);
        let samples = match fields[0].as_str() {
            "P5" => 1,
            "P6" => 3,
            _ => return Err("not a binary portable pixmap or graymap".to_string()),
        };
        let body = bytes
            .get(at..at + pixels * samples)
            .ok_or_else(|| "the picture is cut short".to_string())?;
        let grey = match samples {
            1 => body.to_vec(),
            _ => body
                .as_chunks::<3>()
                .0
                .iter()
                .map(|rgb| {
                    let luma =
                        299 * u32::from(rgb[0]) + 587 * u32::from(rgb[1]) + 114 * u32::from(rgb[2]);
                    (luma / 1000) as u8
                })
                .collect(),
        };
        Ok(Picture {
            width,
            height,
            grey,
        })
    }

    /// The picture made no larger than `limits` allow, its shape kept, by taking the nearest pixel.
    pub fn within(&self, limits: &Limits) -> Picture {
        let (width, height) = (u64::from(self.width), u64::from(self.height));
        let mut by = (1u64, 1u64);
        let mut fit = |most: Option<u64>, side: u64| {
            if let Some(most) = most
                && most * by.1 < side * by.0
            {
                by = (most.max(1), side);
            }
        };
        fit(limits.get(limits::MAX_WIDTH), width);
        fit(limits.get(limits::MAX_HEIGHT), height);
        fit(limits.get(limits::MAX_EDGE), width.max(height));
        let to_width = ((width * by.0) / by.1).max(1) as u32;
        let to_height = ((height * by.0) / by.1).max(1) as u32;
        let mut grey = Vec::with_capacity((to_width * to_height) as usize);
        for row in 0..to_height {
            let from_row = (u64::from(row) * height / u64::from(to_height)) as usize;
            for column in 0..to_width {
                let from_column = (u64::from(column) * width / u64::from(to_width)) as usize;
                grey.push(self.grey[from_row * self.width as usize + from_column]);
            }
        }
        Picture {
            width: to_width,
            height: to_height,
            grey,
        }
    }

    /// The picture as a binary portable graymap.
    pub fn graymap(&self) -> Vec<u8> {
        let mut bytes = format!("P5\n{} {}\n255\n", self.width, self.height).into_bytes();
        bytes.extend_from_slice(&self.grey);
        bytes
    }
}

/// A binary portable pixmap of `width` by `height`, its colours a gradient a test can tell rows apart by.
pub fn pixmap(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = format!("P6\n# made by a test\n{width} {height}\n255\n").into_bytes();
    for row in 0..height {
        for column in 0..width {
            bytes.extend_from_slice(&[(row % 256) as u8, (column % 256) as u8, 128]);
        }
    }
    bytes
}
