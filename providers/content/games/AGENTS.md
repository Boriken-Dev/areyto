# `areyto-content-games` — API header

Header-file-style reference for the `areyto-content-games` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` and `zip` (deflate only). No `unsafe`.
`plugin/` beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_content_games::Games)`.

## Constants

```rust
pub const ID: &str = "games";
pub const HEAD: usize = 0x8000;                  // the first bytes a header is looked for in
pub const SHARED_EXTENSIONS: &[&str];            // iso cue chd bin img pbp ccd mds rom: platform from the folder, else the header
pub const ARCHIVE_EXTENSIONS: &[&str];           // zip 7z rar
pub mod kind { PLATFORM = "platform" }           // the container; a game's kind is its Platform id
pub mod facet { PLATFORM = "platform", GENERATION = "generation", LAUNCHED = "launched", REGION = "region",
                FLAGS = "flags", RELEASE = "release", REVISION = "revision", DISC = "disc",
                INTERNAL_TITLE = "internal_title", CODE = "code" }
pub const FILE_RECORD: &str = "file";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct GameFile {
    pub archive: Option<String>, pub entry: Option<String>, pub size: Option<u64>,   // the ZIP entry read
    pub format: Option<String>, pub maker: Option<String>, pub mapper: Option<u16>,  // from the header
    pub platform: Option<String>,                       // x-facet platform
    pub internal_title: Option<String>, pub code: Option<String>,   // x-facet internal_title, code
}
impl GameFile { pub fn declaration() -> Result<RecordDecl, ProviderError>; }   // table `file`, one row an image, version 1
```

## Platforms

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub id: &'static str, pub title: &'static str, pub maker: &'static str,
    pub generation: u8, pub year: u16,
    pub extensions: &'static [&'static str],     // extensions only its images carry
    pub folders: &'static [&'static str],        // lowercase folder names a collection files it under
    pub card: &'static str,                      // areyto_api::names::card nearest to its boxes' shape
}
impl Platform { pub fn term(&self) -> String; }  // "<maker>/<id>": "nintendo/gbc"
pub const MAKERS: &[(&str, &str)];             // a maker's word and its name: ("nec", "NEC")
pub const PLATFORMS: &[Platform];
pub fn by_id(id: &str) -> Option<&'static Platform>;
pub fn by_extension(extension: &str) -> Option<&'static Platform>;   // lowercase extension, no dot
pub fn by_folder(folder: &str) -> Option<&'static Platform>;         // case and surrounding space ignored
pub fn by_path(key: &str) -> Option<&'static Platform>;              // the nearest folder of a `/` key that names one;
                                             // none past apps, config, covers, manuals, screenshots or art folders
```

Ids: `atari2600`, `lynx`, `ws`, `pce`, `nes`, `gb`, `snes`, `n64`, `gbc`, `gba`, `gc`, `nds`, `wii`, `n3ds`, `sms`,
`md`, `gg`, `saturn`, `dc`, `ngp`, `ps1`, `ps2`, `psp`. Generations follow the usual count (the NES is the third,
the PlayStation the fifth). Saturn, PlayStation and PlayStation 2 have no extension of their own: only folders.

## Names

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    pub title: String,                // an article after a comma moved to the front
    pub regions: Vec<String>,         // usa japan europe world france germany spain italy korea brazil ...
    pub languages: Vec<String>,       // ISO 639-1
    pub flags: Vec<String>,           // verified bad hack translation alternate overdump fixed pirate trainer
                                      // bad_checksum beta prototype demo unlicensed color super_game_boy
                                      // virtual_console public_domain
    pub revision: Option<String>,     // `(Rev 1)` or `(v1.1)`
    pub disc: Option<u32>,            // `(Disc 2)`, `(Disk 2)`, `(CD 2)`
    pub release: Option<u32>,         // four digits then ` - ` before the title
}
pub fn parse(stem: &str) -> Name;     // a file name without its extension or folders
```

- The title is the text before the first `(` or `[`; underscores are spaces when the title has no space.
  `Title, The` and `Title, The - Subtitle` become `The Title` and `The Title - Subtitle` (The, A, An, Les, Le, La,
  Die, Der, Das, El).
- A `(…)` group is regions when every comma- or plus-separated part is a region code or word (`U`, `JU`, `USA`,
  `Europe`); languages when every part is a two-letter code; else a flag word, a revision, or a disc. Anything
  else, such as a dumping group's name, is ignored.
- A `[…]` group is `!` (verified), `T+Xxx`/`T-Xxx` (a translation, and its language), or a GoodTools letter with
  optional digits: `b a o f p t x h`, and `C`/`S` for colour and Super Game Boy.
- Only four digits are a release number: `007 - The World is Not Enough` keeps its title.

## Headers

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Header {
    pub format: &'static str,         // ines gb gba nds n64 wii gc wbfs sms md
    pub platform: &'static str,       // a Platform id
    pub title: Option<String>, pub code: Option<String>, pub maker: Option<String>,
    pub mapper: Option<u16>,          // iNES only
}
pub fn read_header(head: &[u8]) -> Option<Header>;
pub fn zip_entries(head: &[u8]) -> Vec<String>;
```

- `read_header` checks, in order: `NES\x1a`; Nintendo's logo at `0x104` (Game Boy; colour when `0x143` is `0x80` or
  `0xC0`, then an 11-byte title and a 4-character code); the ARM logo at `0x04` (Advance) or `0xC0` (DS); the
  Nintendo 64 magic in big-endian, byte-swapped or word-swapped order; the magic word of a Wii disc (`0x18`) or a
  GameCube one (`0x1C`), at the start or, in a file that starts `WBFS`, at its second sector (a 4-character code, then
  the maker's two); `SEGA` at `0x100` (Mega Drive, overseas
  title first); `TMR SEGA` at `0x7FF0`, `0x3FF0` or `0x1FF0` (Game Gear when the region nibble is 5 to 7, else
  Master System). Text is printable ASCII with runs of space collapsed.
- `zip_entries` walks local file headers from the start, past a split archive's `PK\x07\x08` marker: at most 64
  names, stopping at an entry that uses a data descriptor (its size is not in the header).

## The content type (`Games`)

```rust
#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_content_games`, kind ContentType
pub struct Games;
```

- `describe`: one kind a platform (its `id`, `title` and `card`; `static` `single`, parent `platform`) and `platform`
  (card `square`, `static` `container`); list columns `platform`, `region`, `generation`. Facets, each for every
  platform's kind: `platform` (a
  hierarchical term, whose makers and platforms `terms` names), `generation` and `launched` (numbers; filter, group, sort), `region` and `flags` (multi
  terms), `release`, `disc` (numbers), `revision`, `internal_title`, `code` (text). Name hints `*.<ext>` for every
  platform extension, shared extension and archive. `records`: the `file` table (`GameFile::declaration`); the
  catalog keeps its `x-facet` fields as those facets' values of the game and the rest as columns.
  `reader_version` 5: a game's kind is its platform; files in folders of homebrew, settings and art under a platform's are not games.
- `recognise`: not mine with no extension, or a stem naming a collection (`romset`, `rom set`, `complete set`,
  `full set`). Otherwise the platform comes from:
  - a platform's own extension (confidence 80);
  - a `.zip` whose head lists an entry with one (75);
  - a `.zip`, `.7z` or `.rar` under a platform's folder (60);
  - a shared extension under a platform's folder, else by the header in its head (65), except a `.bin`/`.img` beside a
    `.cue`, `.ccd` or `.mds` that its name starts with.

  No platform is not mine. The item kind is the platform's id. Disc 2 or later has confidence 50. The game is grouped in `{platform, <id>, <title>}`.
  Parts: a `.cue`'s `.bin`/`.img`/`.wav` siblings, a `.ccd`'s `.img`/`.sub`, an `.mds`'s `.mdf` (names starting with
  its stem, case ignored), and for disc 1 the siblings with the same extension, the same title and a later disc.
  Hints: `title` (the stem when the name gives none), `platform`, `generation`, `launched`, and when known
  `region`, `language`, `flags` (lists), `release`, `revision`, `disc`.
- `probe`: the first `HEAD` bytes. A ZIP archive (`PK\x03\x04`, or `PK\x07\x08` then `PK\x03\x04`) is opened: the
  entry with a platform's own extension, else the largest, is read (refused over 1 GiB). The answer is one `file` row in `own`: `archive`
  (`zip`), `entry` and `size`, then from a header found `format`, `maker`, `mapper`, and the `platform`,
  `internal_title` and `code` facets. No facts and no facets of its own. An image with no known header is probed
  with the archive's fields only, and a bare one with no row, never an error.
- `icon`: the symbol `controller`, for every item.
- Errors: an archive that does not open or has no files is `bad_value`; the stream's own errors as
  `areyto_kit::from_io` maps them.

## Gotchas

- A `.zip` outside a platform's folder is claimed only when its first entries are visible in the head: an archive
  written with data descriptors shows one name at most.
- Saves (`.srm`, `.sav`) and emulator states are not games and are not claimed as parts.
