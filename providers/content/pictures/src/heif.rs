//! What a HEIF file (ISO/IEC 23008-12) says of its picture: where its coded tiles are, how they lie together, and how
//! the whole is cropped, turned and coloured. Nothing is decoded here, and no number of the file is believed before it
//! is held against a limit or the file's own length.

use alloc::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_kit::from_io;

/// The most boxes passed over at the top of a file, looking for its `meta`.
const TOP_BOXES: usize = 1024;
/// The most bytes of a `meta` box.
const META: u64 = 16 * 1024 * 1024;
/// The most items, places, references and properties of items read.
const ITEMS: usize = 32 * 1024;
const EXTENTS: usize = 64 * 1024;
const REFERENCES: usize = 128 * 1024;
const ASSOCIATIONS: usize = 256 * 1024;
/// The most tiles of a picture, and its most pixels.
const TILES: u32 = 10_000;
const PIXELS: u64 = 512 * 1024 * 1024;
/// The most pixels coded as one, which a decoder holds whole.
const CODED_PIXELS: u64 = 128 * 1024 * 1024;
/// The most bytes one coded picture is, and what sets its decoder up.
const CODED_BYTES: u64 = 64 * 1024 * 1024;
const SETUP: usize = 64 * 1024;
/// The most times the setup may change from one tile to the next: each change is another run of the decoder.
const SETUPS: usize = 16;

/// Something that is done to a picture after it is decoded, in the order the file says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// Only this part of it is shown.
    Crop {
        left: u32,
        top: u32,
        width: u32,
        height: u32,
    },
    /// It is turned a quarter anticlockwise.
    Quarter,
    /// Its top and bottom change places.
    Upended,
    /// Its left and right change places.
    Mirrored,
}

/// How a colour is coded, by the numbers of ITU-T H.273.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Coded {
    pub primaries: u16,
    pub transfer: u16,
    pub matrix: u16,
    pub full: bool,
}

/// What a file says of a picture's colours; either, both or neither.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Colours {
    pub coded: Option<Coded>,
    pub profile: Option<Vec<u8>>,
}

/// One coded picture: its bytes in the file, in order, and which setup decodes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tile {
    pub places: Vec<(u64, u64)>,
    pub setup: usize,
}

/// A picture of equal tiles; one coded whole is a single tile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tiled {
    /// Its size before anything is done to it; what the last tiles have past it is not shown.
    pub width: u32,
    pub height: u32,
    pub tile: (u32, u32),
    pub columns: u32,
    pub tiles: Vec<Tile>,
    /// What sets the decoder up (`hvcC`), each once in a row.
    pub setups: Vec<Vec<u8>>,
    pub changes: Vec<Change>,
    pub colours: Colours,
}

impl Tiled {
    /// Its size as it is shown.
    pub fn shown(&self) -> (u32, u32) {
        self.changes
            .iter()
            .fold((self.width, self.height), |(w, h), change| match change {
                Change::Crop { width, height, .. } => (*width, *height),
                Change::Quarter => (h, w),
                Change::Upended | Change::Mirrored => (w, h),
            })
    }
}

/// A file's picture, and the small ones of it that lie beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heif {
    pub picture: Tiled,
    pub thumbnails: Vec<Tiled>,
}

type Said<T> = Result<T, ProviderError>;

fn wrong(what: &str) -> ProviderError {
    error::bad_value(&format!("HEIC: {what}"))
}

fn short() -> ProviderError {
    wrong("the file is cut short")
}

fn past(what: &str) -> ProviderError {
    wrong(&format!("the file has {what} than is read here"))
}

fn unknown(what: &str) -> ProviderError {
    error::unsupported(&format!("HEIC: {what}"))
}

/// Bytes read from their front.
#[derive(Debug, Clone, Copy)]
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, length: usize) -> Said<&'a [u8]> {
        let (taken, left) = self.0.split_at_checked(length).ok_or_else(short)?;
        self.0 = left;
        Ok(taken)
    }

    /// A number of `length` bytes, eight at most.
    fn number(&mut self, length: usize) -> Said<u64> {
        Ok(self
            .take(length)?
            .iter()
            .fold(0, |number, byte| number << 8 | u64::from(*byte)))
    }

    fn u8(&mut self) -> Said<u8> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Said<u16> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Said<u32> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// An item's number, of four bytes where the box says so.
    fn id(&mut self, long: bool) -> Said<u32> {
        if long {
            self.u32()
        } else {
            self.u16().map(u32::from)
        }
    }

    /// The version and flags a full box begins with.
    fn version(&mut self) -> Said<(u8, u32)> {
        let word = self.u32()?;
        Ok(((word >> 24) as u8, word & 0x00ff_ffff))
    }

    /// The next box: its type, what is in it, and how far in these bytes that begins.
    fn next_box(&mut self) -> Said<Option<([u8; 4], Bytes<'a>, usize)>> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let whole = self.0.len();
        let size = self.u32()?;
        let name = self.take(4)?;
        let name = [name[0], name[1], name[2], name[3]];
        let (header, size) = match size {
            0 => (8, whole as u64),
            1 => (16, self.number(8)?),
            size => (8, u64::from(size)),
        };
        let length = size
            .checked_sub(header)
            .ok_or_else(|| wrong("a box smaller than its own header"))?;
        let length = usize::try_from(length).map_err(|_| short())?;
        Ok(Some((name, Bytes(self.take(length)?), header as usize)))
    }
}

/// One thing said of items (`ipco`).
#[derive(Debug, Clone)]
enum Property {
    Size(u32, u32),
    Setup(Vec<u8>),
    Rotation(u8),
    Mirror(u8),
    /// The numbers of a `clap` box: its width, height and how far off the middle it is, each over the next.
    Aperture([u32; 8]),
    Coded(Coded),
    Profile(Vec<u8>),
    /// Known, and nothing to do with drawing: how many bits a sample has, the shape of a pixel said square.
    Aside,
    Unknown([u8; 4]),
}

/// The `meta` box, read.
#[derive(Debug, Default)]
struct Meta {
    primary: Option<u32>,
    kinds: BTreeMap<u32, [u8; 4]>,
    places: BTreeMap<u32, Vec<(u64, u64)>>,
    derived: BTreeMap<u32, Vec<u32>>,
    /// Each small picture, and those it is one of.
    small: Vec<(u32, Vec<u32>)>,
    properties: Vec<Property>,
    of_items: BTreeMap<u32, Vec<(bool, usize)>>,
}

/// Where the `meta` box of a file of `length` bytes is; the data may come before it.
fn find_meta(from: &mut (impl Read + Seek), length: u64) -> Said<(u64, u64)> {
    let mut at = 0;
    for _ in 0..TOP_BOXES {
        if at == length {
            return Err(wrong("the file says nothing of its picture"));
        }
        let mut head = [0; 16];
        let there = (length - at).min(16) as usize;
        from.seek(SeekFrom::Start(at))
            .and_then(|_| from.read_exact(&mut head[..there]))
            .map_err(|e| from_io(&e))?;
        let mut bytes = Bytes(&head[..there]);
        let size = bytes.u32()?;
        let name = bytes.take(4)?;
        let (header, size) = match size {
            0 => (8, length - at),
            1 => (16, bytes.number(8)?),
            size => (8, u64::from(size)),
        };
        if size < header {
            return Err(wrong("a box smaller than its own header"));
        }
        let end = at
            .checked_add(size)
            .filter(|end| *end <= length)
            .ok_or_else(short)?;
        if name == b"meta" {
            return Ok((at + header, size - header));
        }
        at = end;
    }
    Err(past("more boxes"))
}

/// Reads the picture `from` holds.
///
/// # Errors
///
/// `bad_value` for a file that is cut short, makes no sense or is past a limit; `unsupported` for a picture put
/// together in a way this does not draw; what reading answers.
pub(crate) fn read(from: &mut (impl Read + Seek)) -> Said<Heif> {
    let length = from.seek(SeekFrom::End(0)).map_err(|e| from_io(&e))?;
    let (at, size) = find_meta(from, length)?;
    if size > META {
        return Err(past("a larger description"));
    }
    let mut bytes = vec![0; size as usize];
    from.seek(SeekFrom::Start(at))
        .and_then(|_| from.read_exact(&mut bytes))
        .map_err(|e| from_io(&e))?;
    let meta = meta(&bytes, at, length)?;
    let primary = meta
        .primary
        .ok_or_else(|| wrong("no picture is said to be the main one"))?;
    let picture = meta.tiled(from, primary)?;
    // A small one that cannot be drawn is as good as none.
    let thumbnails = meta
        .small
        .iter()
        .filter(|(_, of)| of.contains(&primary))
        .filter(|(small, _)| meta.kinds.get(small) == Some(b"hvc1"))
        .filter_map(|(small, _)| meta.tiled(from, *small).ok())
        .collect();
    Ok(Heif {
        picture,
        thumbnails,
    })
}

/// Reads a `meta` box's `bytes`, which begin at `at` of a file of `length` bytes.
fn meta(bytes: &[u8], at: u64, length: u64) -> Said<Meta> {
    let mut meta = Meta::default();
    let mut rest = Bytes(bytes);
    rest.version()?;
    let mut places = None;
    let mut inside = None;
    loop {
        let begins = bytes.len() - rest.0.len();
        let Some((name, mut body, header)) = rest.next_box()? else {
            break;
        };
        match &name {
            b"pitm" => {
                let (version, _) = body.version()?;
                meta.primary = Some(body.id(version > 0)?);
            }
            b"iinf" => meta.items(body)?,
            b"iloc" => places = Some(body),
            b"iref" => meta.references(body)?,
            b"iprp" => meta.described(body)?,
            b"idat" => inside = Some((at + (begins + header) as u64, body.0.len() as u64)),
            _ => {}
        }
    }
    if let Some(places) = places {
        meta.located(places, inside, length)?;
    }
    Ok(meta)
}

impl Meta {
    /// `iinf`: the items, by their kinds.
    fn items(&mut self, mut body: Bytes<'_>) -> Said<()> {
        let (version, _) = body.version()?;
        body.id(version > 0)?;
        while let Some((name, mut entry, _)) = body.next_box()? {
            if &name != b"infe" {
                continue;
            }
            let (version, _) = entry.version()?;
            // Older ones name no kind.
            if version < 2 {
                continue;
            }
            let id = entry.id(version > 2)?;
            entry.u16()?;
            let kind = entry.take(4)?;
            if self.kinds.len() >= ITEMS {
                return Err(past("more items"));
            }
            self.kinds.insert(id, [kind[0], kind[1], kind[2], kind[3]]);
        }
        Ok(())
    }

    /// `iref`: which pictures one is made of, and which a small one is of.
    fn references(&mut self, mut body: Bytes<'_>) -> Said<()> {
        let (version, _) = body.version()?;
        let mut read = 0;
        while let Some((name, mut entry, _)) = body.next_box()? {
            if !matches!(&name, b"dimg" | b"thmb") {
                continue;
            }
            let from = entry.id(version > 0)?;
            let count = entry.u16()?;
            read += usize::from(count) + 1;
            if read > REFERENCES {
                return Err(past("more references"));
            }
            let to = (0..count)
                .map(|_| entry.id(version > 0))
                .collect::<Said<Vec<_>>>()?;
            if &name == b"dimg" {
                self.derived.insert(from, to);
            } else {
                self.small.push((from, to));
            }
        }
        Ok(())
    }

    /// `iprp`: what is said of items, and of which.
    fn described(&mut self, mut body: Bytes<'_>) -> Said<()> {
        let mut read = 0;
        while let Some((name, mut inner, _)) = body.next_box()? {
            match &name {
                b"ipco" => {
                    while let Some((name, body, _)) = inner.next_box()? {
                        if self.properties.len() >= ITEMS {
                            return Err(past("more properties"));
                        }
                        self.properties.push(property(name, body)?);
                    }
                }
                b"ipma" => {
                    let (version, flags) = inner.version()?;
                    for _ in 0..inner.u32()? {
                        let id = inner.id(version > 0)?;
                        let count = inner.u8()?;
                        read += usize::from(count) + 1;
                        if read > ASSOCIATIONS {
                            return Err(past("more said of its items"));
                        }
                        let of_item = self.of_items.entry(id).or_default();
                        for _ in 0..count {
                            let (essential, index) = if flags & 1 == 1 {
                                let word = inner.u16()?;
                                (word >> 15 == 1, usize::from(word & 0x7fff))
                            } else {
                                let byte = inner.u8()?;
                                (byte >> 7 == 1, usize::from(byte & 0x7f))
                            };
                            of_item.push((essential, index));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `iloc`: where in the file each item's bytes are; those kept in `inside`, the `idat` box, too.
    fn located(
        &mut self,
        mut body: Bytes<'_>,
        inside: Option<(u64, u64)>,
        length: u64,
    ) -> Said<()> {
        let (version, _) = body.version()?;
        if version > 2 {
            return Err(unknown("its items are placed in a way this does not read"));
        }
        let sizes = body.u16()?;
        let size = |shift: u32| usize::from(sizes >> shift & 0xf);
        let (offset_size, length_size, base_size) = (size(12), size(8), size(4));
        let index_size = if version > 0 { size(0) } else { 0 };
        let known = |size: usize| matches!(size, 0 | 4 | 8);
        // An extent that takes no bytes to say could be said without end.
        if ![offset_size, base_size, index_size].into_iter().all(known)
            || !matches!(length_size, 4 | 8)
        {
            return Err(wrong("places of a size that is none"));
        }
        let count = body.id(version == 2)?;
        let mut read = 0;
        for _ in 0..count {
            let id = body.id(version == 2)?;
            let method = if version > 0 { body.u16()? & 0xf } else { 0 };
            let elsewhere = body.u16()? != 0;
            let base = body.number(base_size)?;
            let extents = body.u16()?;
            read += usize::from(extents) + 1;
            if read > EXTENTS {
                return Err(past("its items in more pieces"));
            }
            // Items of no concern may lie where this does not look; one that is drawn has no place then.
            let (from, room) = match (method, elsewhere, inside) {
                (0, false, _) => (Some(0), length),
                (1, false, Some((at, room))) => (Some(at), room),
                _ => (None, 0),
            };
            let mut places = Vec::with_capacity(usize::from(extents));
            let mut outside = false;
            for _ in 0..extents {
                body.number(index_size)?;
                let offset = body.number(offset_size)?;
                let size = body.number(length_size)?;
                let place = base
                    .checked_add(offset)
                    .filter(|begins| begins.checked_add(size).is_some_and(|end| end <= room));
                match place.zip(from) {
                    Some((begins, from)) if size > 0 => places.push((from + begins, size)),
                    _ => outside = true,
                }
            }
            if !outside && !places.is_empty() {
                self.places.insert(id, places);
            }
        }
        Ok(())
    }

    /// Where item `id` is.
    fn place(&self, id: u32) -> Said<&Vec<(u64, u64)>> {
        let places = self.places.get(&id).ok_or_else(short)?;
        let size = places
            .iter()
            .fold(0u64, |sum, (_, size)| sum.saturating_add(*size));
        if size > CODED_BYTES {
            return Err(past("a longer picture"));
        }
        Ok(places)
    }

    /// What is said of item `id`, in order.
    fn said_of(&self, id: u32) -> Said<Vec<&Property>> {
        let of_item = self.of_items.get(&id).map_or(&[][..], Vec::as_slice);
        let mut said = Vec::with_capacity(of_item.len());
        for (essential, index) in of_item {
            // 0 is none.
            let Some(at) = index.checked_sub(1) else {
                continue;
            };
            let property = self
                .properties
                .get(at)
                .ok_or_else(|| wrong("something is said of its picture that is not there"))?;
            match property {
                Property::Unknown(name) if *essential => {
                    return Err(unknown(&format!(
                        "it cannot be drawn without \"{}\", which this does not read",
                        String::from_utf8_lossy(name).escape_default()
                    )));
                }
                property => said.push(property),
            }
        }
        Ok(said)
    }

    /// The picture item `id` is, coded whole or as a grid.
    fn tiled(&self, from: &mut (impl Read + Seek), id: u32) -> Said<Tiled> {
        let said = self.said_of(id)?;
        let mut colours = colours_of(&said);
        let (width, height, columns, ids) = match self.kinds.get(&id) {
            Some(b"hvc1") => {
                let (width, height) = size_of(&said)?;
                (width, height, 1, vec![id])
            }
            Some(b"grid") => {
                let (rows, columns, width, height) = self.grid(from, id)?;
                let tiles = rows * columns;
                if tiles > TILES {
                    return Err(past("more tiles"));
                }
                let ids = self
                    .derived
                    .get(&id)
                    .filter(|ids| ids.len() == tiles as usize);
                let ids = ids.ok_or_else(|| wrong("its tiles are not as many as its grid says"))?;
                (width, height, columns, ids.clone())
            }
            Some(kind) => {
                return Err(unknown(&format!(
                    "its picture is of the kind \"{}\", which is not drawn here",
                    String::from_utf8_lossy(kind).escape_default()
                )));
            }
            None => return Err(wrong("its main picture is not there")),
        };
        if width == 0 || height == 0 {
            return Err(wrong("a picture of no size"));
        }
        if u64::from(width) * u64::from(height) > PIXELS {
            return Err(past("a picture of more pixels"));
        }
        let grid = ids != [id];
        let mut tile = None;
        let mut tiles = Vec::with_capacity(ids.len());
        let mut setups: Vec<Vec<u8>> = Vec::new();
        for of in ids {
            // One of another kind, a grid among them, is no tile: so nothing refers to itself.
            if self.kinds.get(&of) != Some(b"hvc1") {
                return Err(unknown("its grid is of more than coded tiles"));
            }
            let said = self.said_of(of)?;
            let size = size_of(&said)?;
            if u64::from(size.0) * u64::from(size.1) > CODED_PIXELS {
                return Err(past("more pixels coded as one"));
            }
            if *tile.get_or_insert(size) != size {
                return Err(wrong("tiles of more than one size"));
            }
            if grid && said.iter().any(|p| changes(p)) {
                return Err(unknown("its tiles are each turned or cropped"));
            }
            if grid && tiles.is_empty() {
                let of_tile = colours_of(&said);
                colours.coded = colours.coded.or(of_tile.coded);
                colours.profile = colours.profile.or(of_tile.profile);
            }
            let setup = said.iter().find_map(|property| match property {
                Property::Setup(setup) => Some(setup),
                _ => None,
            });
            let setup = setup.ok_or_else(|| wrong("a tile without what decodes it"))?;
            if setups.last() != Some(setup) {
                if setups.len() == SETUPS {
                    return Err(past("tiles coded in more ways"));
                }
                setups.push(setup.clone());
            }
            tiles.push(Tile {
                places: self.place(of)?.clone(),
                setup: setups.len() - 1,
            });
        }
        let tile = tile.ok_or_else(|| wrong("a picture of no tiles"))?;
        let rows = tiles.len() as u64 / u64::from(columns);
        if u64::from(tile.0) * u64::from(columns) < u64::from(width)
            || u64::from(tile.1) * rows < u64::from(height)
        {
            return Err(wrong("its tiles do not cover its picture"));
        }
        let mut tiled = Tiled {
            width,
            height,
            tile,
            columns,
            tiles,
            setups,
            changes: Vec::new(),
            colours,
        };
        for property in said {
            let shown = tiled.shown();
            tiled.changes.extend(changes_of(property, shown)?);
        }
        Ok(tiled)
    }

    /// The rows and columns of grid `id`, and the size of its picture.
    fn grid(&self, from: &mut (impl Read + Seek), id: u32) -> Said<(u32, u32, u32, u32)> {
        let mut bytes = Vec::new();
        for (at, size) in self.place(id)? {
            from.seek(SeekFrom::Start(*at))
                .and_then(|_| from.by_ref().take((*size).min(16)).read_to_end(&mut bytes))
                .map_err(|e| from_io(&e))?;
            if bytes.len() >= 12 {
                break;
            }
        }
        let mut bytes = Bytes(&bytes);
        if bytes.u8()? != 0 {
            return Err(unknown("a grid of a later version"));
        }
        let long = bytes.u8()? & 1 == 1;
        let rows = u32::from(bytes.u8()?) + 1;
        let columns = u32::from(bytes.u8()?) + 1;
        Ok((rows, columns, bytes.id(long)?, bytes.id(long)?))
    }
}

/// Reads one box of `ipco`.
fn property(name: [u8; 4], mut body: Bytes<'_>) -> Said<Property> {
    Ok(match &name {
        b"ispe" => {
            body.version()?;
            Property::Size(body.u32()?, body.u32()?)
        }
        b"hvcC" => {
            // What is read of it by itself: the first byte is its version, the 22nd ends in the size of a length.
            if body.0.len() < 23 || body.0.len() > SETUP || body.0[0] != 1 {
                return Err(wrong("what sets its decoder up makes no sense"));
            }
            Property::Setup(body.0.to_vec())
        }
        b"irot" => Property::Rotation(body.u8()? & 3),
        b"imir" => Property::Mirror(body.u8()? & 1),
        b"clap" => {
            let mut numbers = [0; 8];
            for number in &mut numbers {
                *number = body.u32()?;
            }
            Property::Aperture(numbers)
        }
        b"colr" => match body.take(4)? {
            b"nclx" => Property::Coded(Coded {
                primaries: body.u16()?,
                transfer: body.u16()?,
                matrix: body.u16()?,
                full: body.u8()? >> 7 == 1,
            }),
            b"prof" | b"rICC" => Property::Profile(body.0.to_vec()),
            _ => Property::Aside,
        },
        b"pixi" | b"pasp" | b"auxC" => Property::Aside,
        _ => Property::Unknown(name),
    })
}

fn size_of(said: &[&Property]) -> Said<(u32, u32)> {
    said.iter()
        .find_map(|property| match property {
            Property::Size(width, height) if *width > 0 && *height > 0 => Some((*width, *height)),
            _ => None,
        })
        .ok_or_else(|| wrong("a picture that says no size"))
}

fn colours_of(said: &[&Property]) -> Colours {
    let mut colours = Colours::default();
    for property in said {
        match property {
            Property::Coded(coded) => {
                colours.coded.get_or_insert(*coded);
            }
            Property::Profile(profile) => {
                colours.profile.get_or_insert_with(|| profile.clone());
            }
            _ => {}
        }
    }
    colours
}

fn changes(property: &Property) -> bool {
    match property {
        Property::Rotation(quarters) => *quarters != 0,
        Property::Mirror(_) | Property::Aperture(_) => true,
        _ => false,
    }
}

/// What `property` does to a picture that is `width` by `height` until then.
fn changes_of(property: &Property, (width, height): (u32, u32)) -> Said<Vec<Change>> {
    Ok(match property {
        Property::Rotation(quarters) => vec![Change::Quarter; usize::from(*quarters)],
        Property::Mirror(0) => vec![Change::Upended],
        Property::Mirror(_) => vec![Change::Mirrored],
        Property::Aperture(numbers) => {
            let crop = crop(numbers, width, height);
            vec![crop.ok_or_else(|| wrong("it is cropped to what is outside it"))?]
        }
        _ => Vec::new(),
    })
}

/// The part of a picture of `width` by `height` a `clap` box shows (ISO/IEC 14496-12, 12.1.4).
fn crop(numbers: &[u32; 8], width: u32, height: u32) -> Option<Change> {
    let over = |at: usize, signed: bool| {
        let under = f64::from(numbers[at + 1]);
        let number = if signed {
            f64::from(numbers[at].cast_signed())
        } else {
            f64::from(numbers[at])
        };
        (under > 0.0).then(|| number / under)
    };
    let side = |size: f64, off: f64, whole: u32| {
        let size = size.round();
        let begins = ((f64::from(whole) - size) / 2.0 + off).round();
        let fits = size >= 1.0 && begins >= 0.0 && begins + size <= f64::from(whole);
        // Both are within a `u32` once they fit.
        fits.then_some((begins as u32, size as u32))
    };
    let (left, width) = side(over(0, false)?, over(4, true)?, width)?;
    let (top, height) = side(over(2, false)?, over(6, true)?, height)?;
    Some(Change::Crop {
        left,
        top,
        width,
        height,
    })
}
