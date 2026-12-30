//! A HEIF picture drawn at a size: its tiles go to the decoder the node lends, and each is added into the small picture
//! as it comes back. The picture at its full size is never held: what is held is one decoded tile, and the sums of the
//! rows of the small one that are not done.

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::time::Duration;
use std::io::{Read, Seek, SeekFrom};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, Map, Status};
use areyto_api::kinds::output::{Engine, Lent};
use areyto_kit::from_io;
use areyto_kit::picture::Picture;
use cibucan::model::{Described, Open};
use cibucan::unit::{flags, unit_of_vec};
use cibucan::{RunHandle, Slots};
use cibucan_media::TimeBase;
use cibucan_media::formats::medium;
use cibucan_media::forms::colour::{matrix, range};
use cibucan_media::forms::{
    PACKETS, PICTURE, PacketDescription, PictureDescription, PictureLayout, framing, layout,
};

use crate::heif::{Change, Heif, Tile, Tiled};

/// How many tiles wait before the decoder, and how many decoded after it.
const SLOTS: usize = 4;
/// How long the decoder may do nothing, and how long it may take in all.
const SILENT: Duration = Duration::from_secs(30);
const DEADLINE: Duration = Duration::from_secs(300);
/// The rows of a tile that are added at once, when it is the whole width of its picture.
const ROWS: usize = 64;

/// The codec of the tiles, by the name decoders know it.
const CODEC: &str = "hevc";

/// What a node without a decoder says of a file.
pub(crate) const NO_DECODER: &str =
    "HEIC: no converter on this node decodes it, so it cannot be drawn here";

/// The step that decodes a tile into memory, by its engine and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decoder {
    engine: String,
    edge: String,
}

/// The decoder `lent` has for the tiles, `None` when it has none.
///
/// # Errors
///
/// `busy` while the node does not know yet what its converters do.
pub(crate) fn decoder(lent: &mut dyn Lent) -> Result<Option<Decoder>, ProviderError> {
    let flow = Described {
        form: PACKETS.to_string(),
        description: described(&[], (1, 1)).to_map(),
    };
    let found = |engine: &Engine| {
        engine.edges.edges.iter().find_map(|edge| {
            let [takes] = edge.takes.as_slice() else {
                return None;
            };
            let [gives] = edge.gives.as_slice() else {
                return None;
            };
            let fits = takes.takes(&flow, None) && gives.form == PICTURE && gives.on.is_none();
            fits.then(|| Decoder {
                engine: engine.id.clone(),
                edge: edge.name.clone(),
            })
        })
    };
    Ok(lent.engines()?.iter().find_map(found))
}

fn described(setup: &[u8], (width, height): (u32, u32)) -> PacketDescription {
    PacketDescription {
        codec: CODEC.to_string(),
        medium: medium::PICTURE.to_string(),
        time_base: TimeBase { num: 1, den: 1 },
        setup: Some(Bytes::from(setup.to_vec())),
        width: Some(width),
        height: Some(height),
        alone: Some(true),
        framing: Some(framing::LENGTH.to_string()),
        // Its 22nd byte ends in the bytes of a length, less one (ISO/IEC 14496-15, 8.3.3.1.2).
        length_size: setup.get(21).map(|byte| u32::from(byte & 3) + 1),
        ..PacketDescription::default()
    }
}

/// Whether `heif`'s colours can be drawn, and why not.
///
/// # Errors
///
/// `unsupported` for a picture graded for a brighter screen.
pub(crate) fn drawable(heif: &Heif) -> Result<(), ProviderError> {
    match heif.picture.colours.coded.map(|coded| coded.transfer) {
        Some(16 | 18) => Err(error::unsupported(
            "HEIC: its colours are graded for an HDR screen (PQ or HLG), which is not turned into ordinary ones here",
        )),
        _ => Ok(()),
    }
}

/// The picture of `heif` no larger than `edge`: of its small one when that is large enough and lies as the picture
/// does.
///
/// # Errors
///
/// What reading and decoding answer, `busy` when the decoder has no place now.
pub(crate) fn draw(
    lent: &mut dyn Lent,
    from: &mut (impl Read + Seek),
    heif: &Heif,
    edge: u32,
) -> Result<Picture, ProviderError> {
    drawable(heif)?;
    let decoder = decoder(lent)?.ok_or_else(|| error::unsupported(NO_DECODER))?;
    let small = heif
        .thumbnails
        .iter()
        .filter(|small| stands_for(small, &heif.picture, edge))
        .min_by_key(|small| u64::from(small.width) * u64::from(small.height));
    if let Some(small) = small {
        // It may be coded in a way the picture is not: then the picture itself is drawn.
        match tiled(lent, from, &decoder, small, &heif.picture, edge) {
            Err(why) if why.status != Status::GUATIAO_ERR_BUSY => {}
            drawn => return drawn,
        }
    }
    tiled(lent, from, &decoder, &heif.picture, &heif.picture, edge)
}

/// Whether `small` is as good as `picture` at `edge`: large enough, of the same proportions, and turned alike.
fn stands_for(small: &Tiled, picture: &Tiled, edge: u32) -> bool {
    let ((w, h), (whole_w, whole_h)) = (small.shown(), picture.shown());
    let turns = |of: &Tiled| {
        let turns = of.changes.iter().copied();
        turns
            .filter(|change| !matches!(change, Change::Crop { .. }))
            .collect::<Vec<_>>()
    };
    let cropped = |of: &Tiled| {
        of.changes
            .iter()
            .any(|change| matches!(change, Change::Crop { .. }))
    };
    // One side of the small one was rounded to a whole pixel, or to an even one.
    let off = (f64::from(w) * f64::from(whole_h) / f64::from(whole_w) - f64::from(h)).abs();
    w.max(h) >= edge && off <= 2.0 && turns(small) == turns(picture) && !cropped(picture)
}

/// Wakes the one that waits for the decoder.
#[derive(Debug, Default)]
struct Woken {
    woken: Mutex<bool>,
    changed: Condvar,
}

impl Woken {
    fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_one();
    }

    fn wait(&self, most: Duration) {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self
            .changed
            .wait_timeout_while(woken, most, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        *woken = false;
    }
}

/// Draws `of`, with the colours of `picture` where it says none.
fn tiled(
    lent: &mut dyn Lent,
    from: &mut (impl Read + Seek),
    decoder: &Decoder,
    of: &Tiled,
    picture: &Tiled,
    edge: u32,
) -> Result<Picture, ProviderError> {
    let mut canvas = Canvas::new(of, edge);
    let coded = of.colours.coded.or(picture.colours.coded);
    let profile = of
        .colours
        .profile
        .clone()
        .or_else(|| picture.colours.profile.clone());
    let mut first = 0;
    while first < of.tiles.len() {
        let setup = of.tiles[first].setup;
        let alike = of.tiles[first..]
            .iter()
            .take_while(|tile| tile.setup == setup);
        let after = first + alike.count();
        let woken = Arc::new(Woken::default());
        let wake = {
            let woken = Arc::clone(&woken);
            cibucan::flow::signal(move || woken.wake())
        };
        let open = Open {
            edges: vec![decoder.edge.clone()],
            inputs: vec![Described {
                form: PACKETS.to_string(),
                description: described(&of.setups[setup], of.tile).to_map(),
            }],
            ..Open::default()
        };
        let mut run = RunHandle::new(lent.run(&decoder.engine, open, wake)?);
        let decoded = decode(
            &mut run,
            from,
            &of.tiles,
            first..after,
            &woken,
            |at, said, row| {
                if at == 0 {
                    canvas.colour = Colour::new(coded.as_ref(), said, profile.is_some());
                }
                canvas.add(at, said, row)
            },
        );
        let _ = run.cancel();
        decoded?;
        first = after;
    }
    let ((width, height), pixels) = canvas.finished()?;
    Picture::of_rgb(width, height, pixels, profile)
}

/// The bytes of `tile`.
fn coded(from: &mut (impl Read + Seek), tile: &Tile) -> Result<Vec<u8>, ProviderError> {
    let size: u64 = tile.places.iter().map(|(_, size)| size).sum();
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    for (at, size) in &tile.places {
        from.seek(SeekFrom::Start(*at))
            .and_then(|_| from.by_ref().take(*size).read_to_end(&mut bytes))
            .map_err(|e| from_io(&e))?;
    }
    if bytes.len() as u64 != size {
        return Err(error::bad_value("HEIC: the file is cut short"));
    }
    Ok(bytes)
}

/// The layout a decoder says its pictures have. FFmpeg names those in full range apart, though they lie the same.
fn layout_said(said: &Map) -> Result<PictureLayout, ProviderError> {
    let mut said = said.clone();
    if let Some(mut picture) = PictureDescription::of(&said) {
        let plain = match picture.layout.as_str() {
            "yuvj420p" => Some(layout::YUV420P),
            "yuvj422p" => Some(layout::YUV422P),
            "yuvj444p" => Some(layout::YUV444P),
            _ => None,
        };
        if let Some(plain) = plain {
            picture.layout = plain.to_string();
            picture.range = Some(range::FULL.to_string());
            said = picture.to_map();
        }
    }
    PictureLayout::of(&said)
        .map_err(|why| error::unsupported(&format!("HEIC: the decoder gave {why}")))
}

/// The bytes of a row of a decoded tile: the plane it is in, and which of its rows.
type Row<'a> = &'a dyn Fn(usize, usize) -> Option<&'a [u8]>;

/// Gives the tiles of `range` to `run`, and each picture that comes back to `took`, in the same order.
fn decode(
    run: &mut RunHandle,
    from: &mut (impl Read + Seek),
    tiles: &[Tile],
    range: core::ops::Range<usize>,
    woken: &Woken,
    mut took: impl FnMut(usize, &PictureDescription, Row<'_>) -> Result<(), ProviderError>,
) -> Result<(), ProviderError> {
    let failed = |why: ProviderError| match why.status {
        Status::GUATIAO_ERR_BUSY => why,
        _ => ProviderError::new(
            why.status,
            &format!("HEIC: it could not be decoded: {}", why.message()),
        ),
    };
    let mut into = Slots::new(SLOTS);
    let mut out = Slots::new(SLOTS);
    let (mut next, mut due) = (range.start, range.start);
    let mut said_end = false;
    let mut layout: Option<PictureLayout> = None;
    let began = Instant::now();
    let mut moved_at = began;
    loop {
        while next < range.end && !into.is_full() {
            let mut unit = unit_of_vec(coded(from, &tiles[next])?);
            unit.set_place(next as i64, 1);
            unit.set_flags(flags::BEGINS);
            let _ = into.put(unit);
            next += 1;
        }
        let mut moved = 0;
        if !into.is_empty() {
            moved += run.offer(0, &mut into).map_err(failed)?.count;
        } else if !said_end {
            run.end(0).map_err(failed)?;
            said_end = true;
            moved += 1;
        }
        let pulled = run.pull(0, &mut out).map_err(failed)?;
        moved += pulled.count;
        if pulled.changed {
            let said = run.describe(0).map_err(failed)?;
            layout = Some(layout_said(&said)?);
        }
        while let Some(unit) = out.take() {
            let layout = layout
                .as_ref()
                .ok_or_else(|| error::internal("a picture before what it is was said"))?;
            if due >= range.end || unit.start() != due as i64 {
                return Err(error::bad_value("HEIC: a tile of it did not decode"));
            }
            let view = layout
                .view(&unit)
                .map_err(|why| error::internal(&format!("the decoder gave {why}")))?
                .ok_or_else(|| error::internal("the decoder gave a picture not in memory"))?;
            took(due, &layout.description, &|plane, y| view.row(plane, y))?;
            due += 1;
        }
        if pulled.ended {
            break;
        }
        if moved > 0 {
            moved_at = Instant::now();
        } else if moved_at.elapsed() > SILENT {
            return Err(error::internal("HEIC: the decoder stopped answering"));
        } else {
            woken.wait(Duration::from_millis(100));
        }
        if began.elapsed() > DEADLINE {
            return Err(error::internal(&format!(
                "HEIC: it could not be decoded in {} s",
                DEADLINE.as_secs()
            )));
        }
    }
    if due != range.end {
        return Err(error::bad_value("HEIC: a tile of it did not decode"));
    }
    Ok(())
}

/// How the picture shown lies in the tiles: a part of them, turned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Lie {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    /// A row of what is shown is a column of the tiles; then which way each of the tiles' own sides runs.
    swapped: bool,
    leftward: bool,
    upward: bool,
}

impl Lie {
    fn of(tiled: &Tiled) -> Lie {
        let mut lie = Lie {
            left: 0,
            top: 0,
            width: tiled.width,
            height: tiled.height,
            swapped: false,
            leftward: false,
            upward: false,
        };
        for change in &tiled.changes {
            lie.change(*change);
        }
        lie
    }

    fn change(&mut self, change: Change) {
        match change {
            // What was the top right comes to the top left: the side that ran along the rows now runs up them.
            Change::Quarter => {
                if self.swapped {
                    self.upward ^= true;
                } else {
                    self.leftward ^= true;
                }
                self.swapped ^= true;
            }
            Change::Upended if self.swapped => self.leftward ^= true,
            Change::Mirrored if !self.swapped => self.leftward ^= true,
            Change::Upended | Change::Mirrored => self.upward ^= true,
            Change::Crop {
                left,
                top,
                width,
                height,
            } => {
                let ((x, w), (y, h)) = if self.swapped {
                    ((top, height), (left, width))
                } else {
                    ((left, width), (top, height))
                };
                self.left += if self.leftward { self.width - x - w } else { x };
                self.top += if self.upward { self.height - y - h } else { y };
                (self.width, self.height) = (w, h);
            }
        }
    }
}

/// The samples of a line that one pixel of the small picture is made of: whole ones, and a part of the first and last.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    pixel: usize,
    first: usize,
    count: usize,
    /// How much of the first and of the last is meant; of a single one, the first says it.
    begins: f32,
    ends: f32,
}

/// One side of the picture made smaller: `length` pixels from `begins` on, made `made`.
#[derive(Debug, Clone, Copy)]
struct Side {
    begins: u32,
    length: u32,
    made: u32,
}

impl Side {
    /// The pixels made from `count` samples, each `step` pixels long, that begin at pixel `at`.
    fn spans(self, at: u32, count: usize, step: u32) -> Vec<Span> {
        let ratio = f64::from(self.length) / f64::from(self.made);
        let (at, step) = (f64::from(at) - f64::from(self.begins), f64::from(step));
        let to = (at + count as f64 * step).min(f64::from(self.length));
        if to <= 0.0 || at >= f64::from(self.length) {
            return Vec::new();
        }
        let from = at.max(0.0);
        let mut spans = Vec::new();
        for pixel in (from / ratio) as u32..self.made {
            let begins = (f64::from(pixel) * ratio).max(from);
            let ends = (f64::from(pixel + 1) * ratio).min(to);
            if f64::from(pixel) * ratio >= to {
                break;
            }
            let (begins, ends) = ((begins - at) / step, (ends - at) / step);
            // What rounding leaves of a sample is none of it.
            if ends - begins < 1e-6 {
                continue;
            }
            let first = (begins + 1e-9) as usize;
            let last = (((ends - 1e-9).ceil() as usize).max(first + 1)).min(count) - 1;
            let (head, tail) = if last <= first {
                (ends - begins, 0.0)
            } else {
                (first as f64 + 1.0 - begins, ends - last as f64)
            };
            spans.push(Span {
                pixel: pixel as usize,
                first,
                count: last.saturating_sub(first) + 1,
                begins: head as f32,
                ends: tail as f32,
            });
        }
        spans
    }
}

/// Adds `line` into `sums` as `spans` say, each `weight` of it.
fn add_line(line: &[f32], spans: &[Span], weight: f32, sums: &mut [f32]) {
    for span in spans {
        let samples = &line[span.first..span.first + span.count];
        let sum = match samples {
            [one] => one * span.begins,
            [first, middle @ .., last] => {
                first * span.begins + middle.iter().sum::<f32>() + last * span.ends
            }
            [] => 0.0,
        };
        sums[span.pixel] += sum * weight;
    }
}

/// The small picture, being made.
struct Canvas {
    lie: Lie,
    tile: (u32, u32),
    columns: u32,
    /// Its size as the tiles lie.
    across: Side,
    down: Side,
    /// The sums of light and the two colour differences, a line each, of the rows from `done` on.
    rows: VecDeque<[Vec<f32>; 3]>,
    done: usize,
    colour: Colour,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(of: &Tiled, edge: u32) -> Canvas {
        let lie = Lie::of(of);
        let (width, height) = areyto_kit::picture::fitted((lie.width, lie.height), edge);
        Canvas {
            lie,
            tile: of.tile,
            columns: of.columns,
            across: Side {
                begins: lie.left,
                length: lie.width,
                made: width,
            },
            down: Side {
                begins: lie.top,
                length: lie.height,
                made: height,
            },
            rows: VecDeque::new(),
            done: 0,
            colour: Colour::default(),
            pixels: vec![0; width as usize * height as usize * 3],
        }
    }

    /// Adds tile `at`, which comes after every one before it.
    fn add(
        &mut self,
        at: usize,
        said: &PictureDescription,
        row_of: Row<'_>,
    ) -> Result<(), ProviderError> {
        let at = u32::try_from(at).map_err(|_| error::internal("too many tiles"))?;
        let (column, row) = (at % self.columns, at / self.columns);
        let (left, top) = (column * self.tile.0, row * self.tile.1);
        let planes = planes_of(&said.layout)?;
        let visible = said.visible;
        let (width, height) =
            visible.map_or((said.width, said.height), |part| (part.width, part.height));
        if (width, height) != self.tile
            || visible.is_some_and(|part| (part.left, part.top) != (0, 0))
        {
            return Err(error::bad_value(
                "HEIC: a tile is not of the size its file says",
            ));
        }
        // One as wide as the picture need not wait for others before its rows are done.
        let at_once = if self.columns == 1 {
            ROWS
        } else {
            height as usize
        };
        let mut line = Vec::new();
        for begins in (0..height as usize).step_by(at_once) {
            let ends = (begins + at_once).min(height as usize);
            for (channel, plane) in planes.iter().enumerate() {
                let (x_step, y_step) = plane.steps;
                let count = width.div_ceil(x_step) as usize;
                let across = self.across.spans(left, count, x_step);
                if across.is_empty() {
                    break;
                }
                let step = y_step as usize;
                let (first, last) = (begins.div_ceil(step), ends.div_ceil(step));
                // The weights of a pixel's samples come to one.
                let whole = f64::from(self.across.made) / f64::from(self.across.length)
                    * (f64::from(self.down.made) / f64::from(self.down.length))
                    * f64::from(x_step * y_step);
                let down = self
                    .down
                    .spans(top + (first * step) as u32, last - first, y_step);
                for y in down {
                    for offset in 0..y.count {
                        let weight = match offset {
                            0 => y.begins,
                            offset if offset + 1 == y.count => y.ends,
                            _ => 1.0,
                        };
                        let row = row_of(plane.at, first + y.first + offset);
                        let row = row.ok_or_else(|| error::internal("a tile with rows missing"))?;
                        plane.read(row, count, &mut line);
                        let made = self.across.made as usize;
                        while self.done + self.rows.len() <= y.pixel {
                            self.rows
                                .push_back(core::array::from_fn(|_| vec![0.0; made]));
                        }
                        let sums = &mut self.rows[y.pixel - self.done][channel];
                        add_line(&line, &across, weight * whole as f32, sums);
                    }
                }
            }
            if column + 1 == self.columns {
                self.finish(top + ends as u32, planes.len() == 1);
            }
        }
        Ok(())
    }

    /// Writes the rows that nothing below line `to` of the tiles adds to.
    fn finish(&mut self, to: u32, grey: bool) {
        let to = u64::from(to.saturating_sub(self.down.begins).min(self.down.length));
        let done = to * u64::from(self.down.made) / u64::from(self.down.length);
        while (self.done as u64) < done {
            let Some([light, blue, red]) = self.rows.pop_front() else {
                break;
            };
            for x in 0..light.len() {
                let (b, r) = if grey {
                    (128.0, 128.0)
                } else {
                    (blue[x], red[x])
                };
                let place = self.place(x, self.done);
                self.pixels[place..place + 3].copy_from_slice(&self.colour.rgb(light[x], b, r));
            }
            self.done += 1;
        }
    }

    /// Where the pixel at `x`, `y` of the tiles goes in what is shown.
    fn place(&self, x: usize, y: usize) -> usize {
        let (width, height) = (self.across.made as usize, self.down.made as usize);
        let x = if self.lie.leftward { width - 1 - x } else { x };
        let y = if self.lie.upward { height - 1 - y } else { y };
        3 * if self.lie.swapped {
            x * height + y
        } else {
            y * width + x
        }
    }

    fn finished(self) -> Result<((u32, u32), Vec<u8>), ProviderError> {
        if self.done != self.down.made as usize {
            return Err(error::bad_value("HEIC: its tiles do not cover its picture"));
        }
        let (width, height) = (self.across.made, self.down.made);
        let size = if self.lie.swapped {
            (height, width)
        } else {
            (width, height)
        };
        Ok((size, self.pixels))
    }
}

/// How the samples of one channel lie in a plane.
#[derive(Debug, Clone, Copy)]
struct Plane {
    at: usize,
    /// How many pixels a sample is wide and high.
    steps: (u32, u32),
    /// The bytes of one sample, those from one to the next, and where in them this channel's is.
    bytes: usize,
    stride: usize,
    offset: usize,
    /// What a sample is divided by to be from 0 to 255.
    scale: f32,
}

impl Plane {
    fn read(&self, row: &[u8], count: usize, line: &mut Vec<f32>) {
        line.clear();
        if self.bytes == 1 {
            let samples = row[self.offset..].iter().step_by(self.stride);
            line.extend(samples.take(count).map(|sample| f32::from(*sample)));
        } else {
            let samples = row.chunks_exact(self.stride).take(count);
            line.extend(samples.map(|bytes| {
                let sample = u16::from_le_bytes([bytes[self.offset], bytes[self.offset + 1]]);
                f32::from(sample) / self.scale
            }));
        }
        line.resize(count, 0.0);
    }
}

/// Where light and the two colour differences are in a decoded tile of `layout`; light alone in a grey one, and green,
/// blue and red in one that has them.
fn planes_of(layout: &str) -> Result<Vec<Plane>, ProviderError> {
    let apart = |steps: (u32, u32), bytes: usize| {
        let scale = if bytes == 2 { 4.0 } else { 1.0 };
        (0..3)
            .map(|at| Plane {
                at,
                steps: if at == 0 { (1, 1) } else { steps },
                bytes,
                stride: bytes,
                offset: 0,
                scale,
            })
            .collect()
    };
    // The two differences side by side in one plane; ten bits lie in the high ones of two bytes.
    let paired = |bytes: usize| {
        let scale = if bytes == 2 { 256.0 } else { 1.0 };
        [
            (0, (1, 1), bytes, 0),
            (1, (2, 2), 2 * bytes, 0),
            (1, (2, 2), 2 * bytes, bytes),
        ]
        .into_iter()
        .map(|(at, steps, stride, offset)| Plane {
            at,
            steps,
            bytes,
            stride,
            offset,
            scale,
        })
        .collect()
    };
    let mixed = |stride: usize, blue: usize, red: usize| {
        let of = |offset| Plane {
            at: 0,
            steps: (1, 1),
            bytes: 1,
            stride,
            offset,
            scale: 1.0,
        };
        vec![of(1), of(blue), of(red)]
    };
    let planes: Vec<Plane> = match layout {
        layout::YUV420P => apart((2, 2), 1),
        layout::YUV422P => apart((2, 1), 1),
        layout::YUV444P => apart((1, 1), 1),
        layout::YUV420P10 => apart((2, 2), 2),
        layout::YUV422P10 => apart((2, 1), 2),
        layout::YUV444P10 => apart((1, 1), 2),
        layout::NV12 => paired(1),
        layout::P010 => paired(2),
        layout::LUMA8 => apart((1, 1), 1).into_iter().take(1).collect(),
        layout::RGB8 => mixed(3, 2, 0),
        layout::RGBA8 => mixed(4, 2, 0),
        layout::BGRA8 => mixed(4, 0, 2),
        other => {
            return Err(error::unsupported(&format!(
                "HEIC: it decodes to pictures of the layout {other}, which is not read here"
            )));
        }
    };
    Ok(planes)
}

/// From light and colour differences to the red, green and blue that are written.
#[derive(Debug, Clone)]
struct Colour {
    /// What is taken from light and multiplies it, and what multiplies the differences.
    black: f32,
    light: f32,
    chroma: f32,
    /// The parts of red and blue in light; `None` when the samples are green, blue and red themselves.
    parts: Option<(f32, f32)>,
    /// From the file's primaries to those of sRGB, on light that adds up.
    primaries: Option<[[f32; 3]; 3]>,
}

impl Default for Colour {
    fn default() -> Colour {
        Colour {
            black: 0.0,
            light: 1.0,
            chroma: 1.0,
            parts: Some(BT601),
            primaries: None,
        }
    }
}

const BT601: (f32, f32) = (0.299, 0.114);
const BT709: (f32, f32) = (0.2126, 0.0722);
const BT2020: (f32, f32) = (0.2627, 0.0593);

/// Linear Display P3 and BT.2020 to linear sRGB, by the white point and primaries each is defined with.
const FROM_P3: [[f32; 3]; 3] = [
    [1.224_94, -0.224_94, 0.0],
    [-0.042_057, 1.042_057, 0.0],
    [-0.019_638, -0.078_636, 1.098_274],
];
const FROM_BT2020: [[f32; 3]; 3] = [
    [1.660_491, -0.587_641, -0.072_85],
    [-0.124_55, 1.132_9, -0.008_349],
    [-0.018_151, -0.100_579, 1.118_73],
];

impl Colour {
    /// As the file says (`coded`), else as the decoder found in the tiles, else BT.601 in full range, which is what a
    /// file that says nothing is (ISO/IEC 23000-22, 7.3.6.4). With a profile, whoever shows it turns the primaries.
    fn new(
        coded: Option<&crate::heif::Coded>,
        said: &PictureDescription,
        profiled: bool,
    ) -> Colour {
        let of_tiles = match said.matrix.as_deref() {
            Some(matrix::BT709) => Some(BT709),
            Some(matrix::BT2020) => Some(BT2020),
            Some(matrix::RGB) => None,
            _ => Some(BT601),
        };
        let parts = match coded.map(|coded| coded.matrix) {
            Some(0) => None,
            Some(1) => Some(BT709),
            Some(9) => Some(BT2020),
            Some(5 | 6) => Some(BT601),
            _ => of_tiles,
        };
        // What the decoder has turned already is as it is.
        let turned = matches!(
            said.layout.as_str(),
            layout::RGB8 | layout::RGBA8 | layout::BGRA8
        );
        let parts = parts.filter(|_| !turned);
        // A decoder answers "limited" for tiles that say nothing too: it counts where they say their matrix as well.
        let limited = said.matrix.is_some() && said.range.as_deref() == Some(range::LIMITED);
        let full = turned || coded.map_or(!limited, |coded| coded.full);
        let (black, light, chroma) = if full {
            (0.0, 1.0, 1.0)
        } else {
            (16.0, 255.0 / 219.0, 255.0 / 224.0)
        };
        let primaries = match coded.map(|coded| coded.primaries) {
            _ if profiled => None,
            Some(12) => Some(FROM_P3),
            Some(9) => Some(FROM_BT2020),
            _ => None,
        };
        Colour {
            black,
            light,
            chroma,
            parts,
            primaries,
        }
    }

    fn rgb(&self, light: f32, blue: f32, red: f32) -> [u8; 3] {
        let y = (light - self.black) * self.light;
        let rgb = match self.parts {
            Some((of_red, of_blue)) => {
                let b = (blue - 128.0) * self.chroma * 2.0 * (1.0 - of_blue);
                let r = (red - 128.0) * self.chroma * 2.0 * (1.0 - of_red);
                [
                    y + r,
                    y - (of_red * r + of_blue * b) / (1.0 - of_red - of_blue),
                    y + b,
                ]
            }
            None => {
                let of = |sample: f32| (sample - self.black) * self.light;
                [of(red), y, of(blue)]
            }
        };
        let rgb = match &self.primaries {
            None => rgb,
            Some(matrix) => {
                let linear = rgb.map(|value| linear(value / 255.0));
                matrix.map(|row| {
                    let sum: f32 = row
                        .iter()
                        .zip(linear)
                        .map(|(part, value)| part * value)
                        .sum();
                    255.0 * curved(sum)
                })
            }
        };
        rgb.map(|value| value.round().clamp(0.0, 255.0) as u8)
    }
}

/// sRGB's own curve, undone and done (IEC 61966-2-1).
fn linear(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn curved(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_made_smaller_keeps_its_weight_whatever_the_ratio_and_wherever_it_is_cut() {
        for (length, made, step) in [
            (100, 100, 1),
            (100, 7, 1),
            (99, 98, 2),
            (512, 65, 2),
            (5, 4, 2),
        ] {
            let side = Side {
                begins: 0,
                length,
                made,
            };
            let count = length.div_ceil(step) as usize;
            let line = vec![1.0; count];
            let weight = f64::from(made) / f64::from(length) * f64::from(step);
            for cut in [0, count / 3, count / 2, count] {
                let mut sums = vec![0.0; made as usize];
                for (from, to) in [(0, cut), (cut, count)] {
                    let spans = side.spans(from as u32 * step, to - from, step);
                    add_line(&line[from..to], &spans, weight as f32, &mut sums);
                }
                assert!(
                    sums.iter().all(|sum: &f32| (sum - 1.0).abs() < 1e-3),
                    "{length} to {made} by {step}, cut at {cut}: {sums:?}"
                );
            }
        }
    }

    /// A picture of four tiles of one colour each, through the canvas, in `layout`.
    fn drawn(layout: &str, edge: u32) -> Picture {
        let tiles = [
            [76u8, 85, 255],
            [150, 44, 21],
            [29, 255, 107],
            [255, 128, 128],
        ];
        let ten = |value: u8, shift: u32| (u16::from(value) << shift).to_le_bytes();
        let of = Tiled {
            width: 60,
            height: 58,
            tile: (32, 32),
            columns: 2,
            tiles: Vec::new(),
            setups: Vec::new(),
            changes: Vec::new(),
            colours: crate::heif::Colours::default(),
        };
        let said = PictureDescription {
            width: 32,
            height: 32,
            layout: layout.to_string(),
            ..PictureDescription::default()
        };
        let mut canvas = Canvas::new(&of, edge);
        for (at, [y, u, v]) in tiles.into_iter().enumerate() {
            let rows: Vec<Vec<u8>> = match layout {
                layout::NV12 => vec![vec![y; 32], [u, v].repeat(16)],
                layout::P010 => vec![
                    ten(y, 8).repeat(32),
                    [ten(u, 8), ten(v, 8)].concat().repeat(16),
                ],
                layout::YUV444P10 => [y, u, v].map(|c| ten(c, 2).repeat(32)).to_vec(),
                layout::YUV444P => [y, u, v].map(|c| vec![c; 32]).to_vec(),
                _ => vec![vec![y; 32], vec![u; 16], vec![v; 16]],
            };
            let row = |plane: usize, _: usize| rows.get(plane).map(Vec::as_slice);
            canvas.add(at, &said, &row).expect("added");
        }
        let ((width, height), pixels) = canvas.finished().expect("whole");
        assert_eq!((width, height), areyto_kit::picture::fitted((60, 58), edge));
        Picture::of_rgb(width, height, pixels, None).expect("a picture")
    }

    #[test]
    fn every_layout_a_decoder_gives_is_drawn_in_its_colours_at_any_size() {
        for layout in [
            layout::YUV420P,
            layout::YUV422P,
            layout::YUV444P,
            layout::NV12,
            layout::P010,
            layout::YUV444P10,
        ] {
            for edge in [60, 31, 7] {
                let png = drawn(layout, edge).written("image/png").expect("written");
                let picture = image::load_from_memory(&png).expect("a picture").to_rgb8();
                let (w, h) = picture.dimensions();
                let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
                let wanted = [[254, 0, 0], [0, 255, 1], [0, 0, 254], [255, 255, 255]];
                for ((x, y), wanted) in corners.into_iter().zip(wanted) {
                    let got = picture.get_pixel(x, y).0;
                    let near = got.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 3);
                    assert!(near, "{layout} at {edge}, {x} {y}: {got:?}");
                }
            }
        }
    }

    #[test]
    fn each_change_is_done_to_what_the_one_before_left() {
        let whole = |changes: Vec<Change>| Tiled {
            width: 40,
            height: 20,
            tile: (40, 20),
            columns: 1,
            tiles: Vec::new(),
            setups: Vec::new(),
            changes,
            colours: crate::heif::Colours::default(),
        };
        let corner = |changes: Vec<Change>| {
            // Where the top left of the tiles goes, in a picture that is not made smaller.
            let tiled = whole(changes);
            let canvas = Canvas::new(&tiled, 100);
            let (width, _) = tiled.shown();
            let at = canvas.place(0, 0) / 3;
            (at % width as usize, at / width as usize)
        };
        assert_eq!(corner(vec![]), (0, 0));
        assert_eq!(corner(vec![Change::Quarter]), (0, 39), "anticlockwise");
        assert_eq!(corner(vec![Change::Quarter; 2]), (39, 19));
        assert_eq!(corner(vec![Change::Quarter; 3]), (19, 0));
        assert_eq!(corner(vec![Change::Mirrored]), (39, 0));
        assert_eq!(corner(vec![Change::Upended]), (0, 19));
        assert_eq!(corner(vec![Change::Quarter, Change::Mirrored]), (19, 39));
        assert_eq!(corner(vec![Change::Mirrored, Change::Quarter]), (0, 0));
        let crop = Change::Crop {
            left: 2,
            top: 5,
            width: 10,
            height: 30,
        };
        let lie = Lie::of(&whole(vec![Change::Quarter, crop]));
        assert_eq!((lie.left, lie.top, lie.width, lie.height), (5, 2, 30, 10));
    }

    #[test]
    fn tiles_are_in_limited_range_only_where_they_say_their_matrix_too() {
        for (said_matrix, said_range, black) in [
            (None, range::LIMITED, 0.0),
            (Some(matrix::BT709), range::LIMITED, 16.0),
            (Some(matrix::BT709), range::FULL, 0.0),
        ] {
            let said = PictureDescription {
                matrix: said_matrix.map(str::to_string),
                range: Some(said_range.to_string()),
                ..PictureDescription::default()
            };
            assert_eq!(Colour::new(None, &said, true).black, black, "{said:?}");
        }
    }

    #[test]
    fn colours_that_nothing_is_done_to_come_out_as_they_went_in() {
        let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
        let full = Colour::default();
        assert!(near(full.rgb(76.245, 84.972, 255.5), [255, 0, 0]));
        assert_eq!(full.rgb(255.0, 128.0, 128.0), [255; 3]);
        let limited = Colour {
            black: 16.0,
            light: 255.0 / 219.0,
            chroma: 255.0 / 224.0,
            parts: Some(BT709),
            primaries: None,
        };
        assert_eq!(limited.rgb(16.0, 128.0, 128.0), [0; 3]);
        assert_eq!(limited.rgb(235.0, 128.0, 128.0), [255; 3]);
        for primaries in [FROM_P3, FROM_BT2020] {
            let wide = Colour {
                primaries: Some(primaries),
                ..Colour::default()
            };
            assert!(
                near(wide.rgb(180.0, 128.0, 128.0), [180; 3]),
                "grey stays grey"
            );
        }
    }
}
