//! HEIF files put together box by box.
#![allow(dead_code, reason = "each test file uses its own of these")]

/// A box of `name` holding `parts`.
pub fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    let mut out = u32::try_from(body.len() + 8)
        .expect("small")
        .to_be_bytes()
        .to_vec();
    out.extend(name);
    out.extend(body);
    out
}

fn long(v: usize) -> [u8; 4] {
    u32::try_from(v).expect("small").to_be_bytes()
}

fn short(v: usize) -> [u8; 2] {
    u16::try_from(v).expect("small").to_be_bytes()
}

pub fn irot(quarters: u8) -> Vec<u8> {
    boxed(b"irot", &[&[quarters]])
}

pub fn imir(axis: u8) -> Vec<u8> {
    boxed(b"imir", &[&[axis]])
}

/// Only `width` by `height` of it, `right` and `down` of the middle.
pub fn clap(width: u32, height: u32, right: i32, down: i32) -> Vec<u8> {
    let one = 1u32.to_be_bytes();
    boxed(
        b"clap",
        &[
            &width.to_be_bytes(),
            &one,
            &height.to_be_bytes(),
            &one,
            &right.to_be_bytes(),
            &one,
            &down.to_be_bytes(),
            &one,
        ],
    )
}

/// Colours by their numbers: primaries, transfer and matrix, in full range.
pub fn nclx(primaries: u16, transfer: u16, matrix: u16) -> Vec<u8> {
    let numbers = [primaries, transfer, matrix].map(u16::to_be_bytes).concat();
    boxed(b"colr", &[b"nclx", &numbers, &[0x80]])
}

pub fn icc(profile: &[u8]) -> Vec<u8> {
    boxed(b"colr", &[b"prof", profile])
}

/// What the stand-in decoder is set up with, made to look like an `hvcC` whose lengths are of four bytes.
pub fn setup() -> Vec<u8> {
    let mut setup = vec![1; 23];
    setup[21] = 0xff;
    setup
}

/// A tile the stand-in decodes to one colour.
pub fn tile([r, g, b]: [u8; 3]) -> Vec<u8> {
    vec![0, 0, 0, 3, r, g, b]
}

/// One HEIF file.
#[derive(Clone)]
pub struct Heif {
    /// Rows and columns; `None` for a picture coded whole, the first of `tiles`.
    pub grid: Option<(u8, u8)>,
    pub size: (u16, u16),
    pub tile: (u32, u32),
    pub tiles: Vec<Vec<u8>>,
    pub setup: Vec<u8>,
    /// Another setup, for the tiles from this one on.
    pub later: Option<(usize, Vec<u8>)>,
    /// What is done to the picture and said of it, each a whole box.
    pub said: Vec<Vec<u8>>,
    /// What is said of each tile and of the thumbnail, and not of the picture.
    pub said_of_tiles: Vec<Vec<u8>>,
    /// The orientation an `Exif` item beside the picture says.
    pub exif: Option<u8>,
    pub thumbnail: Option<((u32, u32), Vec<u8>)>,
    /// Whether `meta` lies after the pictures, and what the grid says in `mdat` instead of `idat`.
    pub meta_last: bool,
    pub grid_in_data: bool,
    /// The items the grid refers to, in place of its tiles.
    pub refers: Option<Vec<u16>>,
    /// How much further into the file its items are said to be than they are.
    pub off: usize,
}

const GRID: usize = 1;
const THUMBNAIL: usize = 2;
const EXIF: usize = 3;
const TILE: usize = 10;

impl Heif {
    /// A grid of `rows` by `columns` tiles of 64 by 64, each of its colour.
    pub fn grid(rows: u8, columns: u8, colours: &[[u8; 3]]) -> Heif {
        Heif {
            grid: Some((rows, columns)),
            size: (u16::from(columns) * 64, u16::from(rows) * 64),
            tile: (64, 64),
            tiles: colours.iter().map(|colour| tile(*colour)).collect(),
            setup: setup(),
            later: None,
            said: Vec::new(),
            said_of_tiles: Vec::new(),
            exif: None,
            thumbnail: None,
            meta_last: false,
            grid_in_data: false,
            refers: None,
            off: 0,
        }
    }

    fn items(&self) -> Vec<(usize, &'static [u8; 4], Vec<u8>)> {
        let mut items = Vec::new();
        if let Some((rows, columns)) = self.grid {
            let grid = [
                &[0, 0, rows - 1, columns - 1][..],
                &self.size.0.to_be_bytes(),
                &self.size.1.to_be_bytes(),
            ];
            items.push((GRID, b"grid", grid.concat()));
        }
        if let Some((_, bytes)) = &self.thumbnail {
            items.push((THUMBNAIL, b"hvc1", bytes.clone()));
        }
        if let Some(turn) = self.exif {
            let mut tiff = b"\0\0\0\0MM\0*\0\0\0\x08\0\x01".to_vec();
            tiff.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, turn, 0, 0, 0, 0, 0, 0]);
            items.push((EXIF, b"Exif", tiff));
        }
        for (at, bytes) in self.tiles.iter().enumerate() {
            items.push((TILE + at, b"hvc1", bytes.clone()));
        }
        items
    }

    fn primary(&self) -> usize {
        if self.grid.is_some() { GRID } else { TILE }
    }

    /// `meta`, when the pictures' data begins at `data` of the file.
    fn meta(&self, data: usize) -> Vec<u8> {
        let items = self.items();
        let mut infos = short(items.len()).to_vec();
        let mut places = short(items.len()).to_vec();
        let mut inside = Vec::new();
        let mut at = data;
        for (id, kind, bytes) in &items {
            infos.extend(boxed(
                b"infe",
                &[&[2, 0, 0, 0], &short(*id), &[0, 0], *kind, &[0]],
            ));
            let idat = *id == GRID && !self.grid_in_data;
            places.extend(short(*id));
            places.extend(short(usize::from(idat)));
            places.extend([0, 0, 0, 1]);
            places.extend(long(if idat { inside.len() } else { at + self.off }));
            places.extend(long(bytes.len()));
            if idat {
                inside.extend(bytes);
            } else {
                at += bytes.len();
            }
        }
        let size =
            |(w, h): (u32, u32)| boxed(b"ispe", &[&[0; 4], &w.to_be_bytes(), &h.to_be_bytes()]);
        let whole = (u32::from(self.size.0), u32::from(self.size.1));
        let small = self.thumbnail.as_ref().map_or((1, 1), |(size, _)| *size);
        let mut properties = vec![
            size(whole),
            size(self.tile),
            size(small),
            boxed(b"hvcC", &[&self.setup]),
            boxed(
                b"hvcC",
                &[self.later.as_ref().map_or(&self.setup, |(_, setup)| setup)],
            ),
        ];
        let first = properties.len() + 1;
        properties.extend(self.said.iter().cloned());
        let said: Vec<u8> = (first..=properties.len())
            .map(|at| 0x80 | at as u8)
            .collect();
        let first = properties.len() + 1;
        properties.extend(self.said_of_tiles.iter().cloned());
        let of_tiles: Vec<u8> = (first..=properties.len()).map(|at| at as u8).collect();
        let mut of_items = long(items.len()).to_vec();
        for (id, kind, _) in &items {
            let mut of: Vec<u8> = match *id {
                GRID => vec![1],
                THUMBNAIL => vec![3],
                EXIF => Vec::new(),
                _ if self.grid.is_none() => vec![1],
                _ => vec![2],
            };
            if *kind == b"hvc1" {
                let later = self
                    .later
                    .as_ref()
                    .is_some_and(|(from, _)| *id >= TILE + from);
                of.push(if later { 0x85 } else { 0x84 });
                of.extend(&of_tiles);
            }
            if *id == self.primary() || *id == THUMBNAIL {
                of.extend(&said);
            }
            of_items.extend(short(*id));
            of_items.push(of.len() as u8);
            of_items.extend(of);
        }
        let mut references = Vec::new();
        if self.grid.is_some() {
            let tiles = (0..self.tiles.len()).map(|at| (TILE + at) as u16).collect();
            let to: Vec<u16> = self.refers.clone().unwrap_or(tiles);
            let to_bytes: Vec<u8> = to.iter().flat_map(|id| id.to_be_bytes()).collect();
            references.extend(boxed(b"dimg", &[&short(GRID), &short(to.len()), &to_bytes]));
        }
        if self.thumbnail.is_some() {
            let to = short(self.primary());
            references.extend(boxed(b"thmb", &[&short(THUMBNAIL), &[0, 1], &to]));
        }
        if self.exif.is_some() {
            let to = short(self.primary());
            references.extend(boxed(b"cdsc", &[&short(EXIF), &[0, 1], &to]));
        }
        boxed(
            b"meta",
            &[
                &[0; 4],
                &boxed(b"hdlr", &[&[0; 8], b"pict", &[0; 13]]),
                &boxed(b"pitm", &[&[0; 4], &short(self.primary())]),
                &boxed(b"iinf", &[&[0; 4], &infos]),
                &boxed(b"iref", &[&[0; 4], &references]),
                &boxed(
                    b"iprp",
                    &[
                        &boxed(b"ipco", &[&properties.concat()]),
                        &boxed(b"ipma", &[&[0; 4], &of_items]),
                    ],
                ),
                &boxed(b"iloc", &[&[1, 0, 0, 0], &[0x44, 0], &places]),
                &boxed(b"idat", &[&inside]),
            ],
        )
    }

    pub fn bytes(&self) -> Vec<u8> {
        let kind = boxed(b"ftyp", &[b"heic", &[0; 4], b"mif1heic"]);
        let data: Vec<u8> = self
            .items()
            .into_iter()
            .filter(|(id, _, _)| *id != GRID || self.grid_in_data)
            .flat_map(|(_, _, bytes)| bytes)
            .collect();
        let data = boxed(b"mdat", &[&data]);
        if self.meta_last {
            let meta = self.meta(kind.len() + 8);
            return [kind, data, meta].concat();
        }
        let length = self.meta(0).len();
        let meta = self.meta(kind.len() + length + 8);
        [kind, meta, data].concat()
    }
}
