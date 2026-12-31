//! The platforms a game is known for: their makers, generations and launch years, the extensions their
//! images carry, the folder names a collection files them under and the shape of their boxes. Each is an item kind.

use areyto_api::names::card;

/// One platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    /// Its id, a lowercase word: `gbc`, `ps1`. Also the item kind of its games.
    pub id: &'static str,
    /// What to show.
    pub title: &'static str,
    /// Its maker, a lowercase word: the first level of the `platform` facet.
    pub maker: &'static str,
    /// Its console generation, by the usual count (the NES is the third).
    pub generation: u8,
    /// The year it was first sold.
    pub year: u16,
    /// Extensions only its images carry.
    pub extensions: &'static [&'static str],
    /// Folder names, lowercased, a collection files its games under.
    pub folders: &'static [&'static str],
    /// The card (`areyto_api::names::card`) nearest to the shape of its games' boxes.
    pub card: &'static str,
}

impl Platform {
    /// Its term in the hierarchical `platform` facet: `<maker>/<id>`.
    pub fn term(&self) -> String {
        format!("{}/{}", self.maker, self.id)
    }

    /// With another card than the square one.
    const fn boxed(mut self, card: &'static str) -> Self {
        self.card = card;
        self
    }
}

const fn p(
    id: &'static str,
    title: &'static str,
    maker: &'static str,
    generation: u8,
    year: u16,
    extensions: &'static [&'static str],
    folders: &'static [&'static str],
) -> Platform {
    Platform {
        id,
        title,
        maker,
        generation,
        year,
        extensions,
        folders,
        card: card::SQUARE,
    }
}

/// The makers' names, by the word [`Platform::maker`] has for each.
pub const MAKERS: &[(&str, &str)] = &[
    ("atari", "Atari"),
    ("bandai", "Bandai"),
    ("nec", "NEC"),
    ("nintendo", "Nintendo"),
    ("sega", "Sega"),
    ("snk", "SNK"),
    ("sony", "Sony"),
];

/// Every platform known, by maker then launch year.
pub const PLATFORMS: &[Platform] = &[
    p(
        "atari2600",
        "Atari 2600",
        "atari",
        2,
        1977,
        &["a26"],
        &["atari2600", "atari 2600", "2600"],
    )
    .boxed(card::PORTRAIT),
    p(
        "lynx",
        "Atari Lynx",
        "atari",
        4,
        1989,
        &["lnx"],
        &["lynx", "atari lynx"],
    )
    .boxed(card::PORTRAIT),
    p(
        "ws",
        "WonderSwan",
        "bandai",
        5,
        1999,
        &["ws", "wsc"],
        &["ws", "wsc", "wonderswan"],
    ),
    p(
        "pce",
        "PC Engine",
        "nec",
        4,
        1987,
        &["pce"],
        &["pce", "pc engine", "tg16", "turbografx", "turbografx-16"],
    ),
    p(
        "nes",
        "Nintendo Entertainment System",
        "nintendo",
        3,
        1983,
        &["nes", "fds", "unf"],
        &["nes", "famicom", "fc"],
    )
    .boxed(card::POSTER),
    p(
        "gb",
        "Game Boy",
        "nintendo",
        4,
        1989,
        &["gb"],
        &["gb", "gameboy", "game boy"],
    ),
    p(
        "snes",
        "Super Nintendo",
        "nintendo",
        4,
        1990,
        &["sfc", "smc"],
        &["snes", "sfc", "super nintendo", "super famicom"],
    ),
    p(
        "n64",
        "Nintendo 64",
        "nintendo",
        5,
        1996,
        &["n64", "z64", "v64"],
        &["n64", "nintendo 64"],
    ),
    p(
        "gbc",
        "Game Boy Color",
        "nintendo",
        5,
        1998,
        &["gbc"],
        &["gbc", "game boy color", "gameboy color"],
    ),
    p(
        "gba",
        "Game Boy Advance",
        "nintendo",
        6,
        2001,
        &["gba"],
        &["gba", "game boy advance", "gameboy advance"],
    ),
    p(
        "gc",
        "GameCube",
        "nintendo",
        6,
        2001,
        &["gcm", "gcz"],
        &["gc", "gamecube", "ngc"],
    )
    .boxed(card::POSTER),
    p(
        "nds",
        "Nintendo DS",
        "nintendo",
        7,
        2004,
        &["nds"],
        &["nds", "ds", "nintendo ds"],
    ),
    p(
        "wii",
        "Wii",
        "nintendo",
        7,
        2006,
        &["wbfs", "rvz", "wad"],
        &["wii"],
    )
    .boxed(card::POSTER),
    p(
        "n3ds",
        "Nintendo 3DS",
        "nintendo",
        8,
        2011,
        &["3ds", "cia"],
        &["3ds", "n3ds", "nintendo 3ds"],
    ),
    p(
        "sms",
        "Master System",
        "sega",
        3,
        1985,
        &["sms"],
        &["sms", "master system", "mastersystem"],
    )
    .boxed(card::POSTER),
    p(
        "md",
        "Mega Drive",
        "sega",
        4,
        1988,
        &["md", "gen", "smd"],
        &["md", "genesis", "megadrive", "mega drive"],
    )
    .boxed(card::POSTER),
    p(
        "gg",
        "Game Gear",
        "sega",
        4,
        1990,
        &["gg"],
        &["gg", "gamegear", "game gear"],
    )
    .boxed(card::POSTER),
    p(
        "saturn",
        "Saturn",
        "sega",
        5,
        1994,
        &[],
        &["saturn", "sega saturn"],
    )
    .boxed(card::POSTER),
    p(
        "dc",
        "Dreamcast",
        "sega",
        6,
        1998,
        &["gdi", "cdi"],
        &["dc", "dreamcast"],
    ),
    p(
        "ngp",
        "Neo Geo Pocket",
        "snk",
        5,
        1998,
        &["ngp", "ngc"],
        &["ngp", "ngpc", "neo geo pocket"],
    ),
    p(
        "ps1",
        "PlayStation",
        "sony",
        5,
        1994,
        &[],
        &["ps1", "psx", "playstation", "playstation 1"],
    ),
    p(
        "ps2",
        "PlayStation 2",
        "sony",
        6,
        2000,
        &[],
        &["ps2", "playstation 2"],
    )
    .boxed(card::POSTER),
    p(
        "psp",
        "PlayStation Portable",
        "sony",
        7,
        2004,
        &["cso"],
        &["psp", "playstation portable"],
    )
    .boxed(card::POSTER),
];

/// Extensions of disc images and dumps any of several platforms use: their platform comes from the folder.
pub const SHARED_EXTENSIONS: &[&str] = &[
    "iso", "cue", "chd", "bin", "img", "pbp", "ccd", "mds", "rom",
];

/// Archives a collection packs one game in: their platform comes from the entry inside, or the folder.
pub const ARCHIVE_EXTENSIONS: &[&str] = &["zip", "7z", "rar"];

/// The platform `id` names.
pub fn by_id(id: &str) -> Option<&'static Platform> {
    PLATFORMS.iter().find(|p| p.id == id)
}

/// The platform whose images alone carry `extension` (lowercase).
pub fn by_extension(extension: &str) -> Option<&'static Platform> {
    PLATFORMS.iter().find(|p| p.extensions.contains(&extension))
}

/// The platform a folder named `folder` holds, case ignored.
pub fn by_folder(folder: &str) -> Option<&'static Platform> {
    let folder = folder.trim().to_lowercase();
    PLATFORMS
        .iter()
        .find(|p| p.folders.contains(&folder.as_str()))
}

/// Folders beside a platform's games that hold something else: homebrew programs, their settings, pictures.
const OTHER_FOLDERS: &[&str] = &[
    "apps",
    "config",
    "art",
    "artwork",
    "boxart",
    "covers",
    "manuals",
    "screenshots",
];

fn holds_other(folder: &str) -> bool {
    let folder = folder.trim().to_lowercase();
    OTHER_FOLDERS.contains(&folder.as_str()) || folder.ends_with(" art")
}

/// The platform the folders of `key` (a source key, `/`-separated) name, the nearest folder first; none when a
/// nearer folder holds something other than games (`wii/apps/`, `nes/Box Art/`).
pub fn by_path(key: &str) -> Option<&'static Platform> {
    let (folders, _) = key.rsplit_once('/')?;
    folders
        .rsplit('/')
        .take_while(|f| !holds_other(f))
        .find_map(by_folder)
}
