//! The games content type: names, platforms from extensions, archives and folders, headers, and the suite.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{Cursor, Write};

use areyto_api::Memory;

use areyto_api::ContentType;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, List, Map};
use areyto_api::kinds::content_type::{ContentTypeInfo, Probe, Probed, Recognition};
use areyto_api::testing::mocks::MemorySource;
use areyto_api::testing::suites;
use areyto_content_games::{
    FILE_RECORD, GameFile, Games, PLATFORMS, facet, kind, parse, read_header, zip_entries,
};
use areyto_core::library::Library;
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Store};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        w.start_file(*name, SimpleFileOptions::default())
            .expect("an entry");
        w.write_all(bytes).expect("its bytes");
    }
    w.finish().expect("an archive").into_inner()
}

/// A Game Boy image: Nintendo's logo, a title, and a colour flag when `color`.
fn game_boy(title: &str, color: bool) -> Vec<u8> {
    let mut rom = vec![0u8; 0x8000];
    rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
    rom[0x134..0x134 + title.len()].copy_from_slice(title.as_bytes());
    if color {
        rom[0x13F..0x143].copy_from_slice(b"AXVE");
        rom[0x143] = 0x80;
    }
    rom
}

fn advance(title: &str, code: &str) -> Vec<u8> {
    let mut rom = vec![0u8; 0x200];
    rom[0x04..0x0C].copy_from_slice(&[0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21]);
    rom[0xA0..0xA0 + title.len()].copy_from_slice(title.as_bytes());
    rom[0xAC..0xB0].copy_from_slice(code.as_bytes());
    rom[0xB0..0xB2].copy_from_slice(b"01");
    rom
}

fn probe(key: &str, head: Option<&[u8]>, siblings: &[&str]) -> Probe {
    Probe {
        name: key.rsplit('/').next().unwrap_or(key).to_string(),
        key: key.to_string(),
        head: head.map(|h| Bytes::from(h[..h.len().min(65536)].to_vec())),
        siblings: siblings.iter().map(|s| s.to_string()).collect(),
        ..Probe::default()
    }
}

fn recognise(key: &str, head: Option<&[u8]>, siblings: &[&str]) -> Recognition {
    Games
        .recognise(probe(key, head, siblings))
        .expect("a recognition")
}

fn text(hints: &Map, key: &str) -> Option<String> {
    hints.get(key).and_then(|v| String::from_value(v).ok())
}

fn number(hints: &Map, key: &str) -> Option<i64> {
    hints.get(key).and_then(|v| i64::from_value(v).ok())
}

fn words(hints: &Map, key: &str) -> Vec<String> {
    hints
        .get(key)
        .and_then(|v| List::from_value(v).ok())
        .map(|l| {
            l.iter()
                .filter_map(|v| String::from_value(v).ok())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn passes_the_content_type_suite() {
    let rom = game_boy("TETRIS", false);
    let probes = [
        probe("gb/Tetris (W) [!].gb", Some(&rom), &[]),
        probe("psx/Game (USA).cue", None, &["Game (USA) (Track 01).bin"]),
        probe("Movies/Film (2010).mkv", None, &[]),
    ];
    suites::content_type(&Games, &probes).assert_ok();
}

#[test]
fn goodtools_names_say_title_regions_and_flags() {
    let name = parse("Addams Family, The (U) [!]");
    assert_eq!(name.title, "The Addams Family");
    assert_eq!(name.regions, ["usa"]);
    assert_eq!(name.flags, ["verified"]);

    let name = parse("1636 - Pokemon Fire Red (U)(Squirrels)");
    assert_eq!(name.release, Some(1636));
    assert_eq!(name.title, "Pokemon Fire Red");
    assert_eq!(name.regions, ["usa"]);
    assert!(name.flags.is_empty(), "a group's name is no flag: {name:?}");

    let name = parse("Zelda no Densetsu (J) [T+Eng1.0_DD] [b2]");
    assert_eq!(name.regions, ["japan"]);
    assert_eq!(name.languages, ["en"]);
    assert_eq!(name.flags, ["translation", "bad"]);

    let name = parse("007 - The World is Not Enough (U) (C)");
    assert_eq!(name.title, "007 - The World is Not Enough");
    assert_eq!(name.release, None);
    assert_eq!(name.flags, ["color"]);
}

#[test]
fn no_intro_names_say_regions_languages_revision_and_disc() {
    let name = parse("Diddy Kong Racing (USA) (En,Fr)");
    assert_eq!(name.title, "Diddy Kong Racing");
    assert_eq!(name.regions, ["usa"]);
    assert_eq!(name.languages, ["en", "fr"]);

    let name = parse("Legend of Zelda, The - A Link to the Past (USA, Europe) (Rev 1)");
    assert_eq!(name.title, "The Legend of Zelda - A Link to the Past");
    assert_eq!(name.regions, ["usa", "europe"]);
    assert_eq!(name.revision.as_deref(), Some("1"));

    let name = parse("Final Fantasy VII (USA) (Disc 2)");
    assert_eq!(name.disc, Some(2));
    let name = parse("Some Game (Japan) (Beta) (Proto)");
    assert_eq!(name.flags, ["beta", "prototype"]);
    // A title that only starts with digits keeps them.
    assert_eq!(parse("10-Pin Bowling (U) (C)").title, "10-Pin Bowling");
    assert_eq!(parse("1942 (J)").title, "1942");
}

#[test]
fn a_platforms_own_extension_files_the_game_under_it() {
    let r = recognise("roms/Banjo-Kazooie (USA).n64", None, &[]);
    assert_eq!(r.item_kind, "n64");
    assert_eq!(r.confidence, 80);
    let group = r.group.expect("a platform");
    assert_eq!(
        (group.kind.as_str(), group.key.as_str()),
        (kind::PLATFORM, "n64")
    );
    assert_eq!(group.title, "Nintendo 64");
    assert_eq!(text(&r.hints, "title").as_deref(), Some("Banjo-Kazooie"));
    assert_eq!(
        text(&r.hints, facet::PLATFORM).as_deref(),
        Some("nintendo/n64")
    );
    assert_eq!(number(&r.hints, facet::GENERATION), Some(5));
    assert_eq!(number(&r.hints, facet::LAUNCHED), Some(1996));
    assert_eq!(words(&r.hints, facet::REGION), ["usa"]);
}

#[test]
fn a_zip_is_filed_by_the_entry_inside_then_by_its_folder() {
    let archive = zip(&[
        ("readme.txt", b"hi"),
        ("Wario Land 3 (J).gbc", &game_boy("WARIO", true)),
    ]);
    assert_eq!(
        zip_entries(&archive),
        ["readme.txt", "Wario Land 3 (J).gbc"]
    );
    let r = recognise("anything/Wario Land 3 (J).zip", Some(&archive), &[]);
    assert_eq!(r.confidence, 75);
    assert_eq!(r.group.expect("a platform").key, "gbc");

    // The inside says nothing; the folder does.
    let unknown = zip(&[("game.dat", b"x")]);
    let r = recognise(
        "public/games/gamegear/Aah! Harimanada (J).zip",
        Some(&unknown),
        &[],
    );
    assert_eq!(r.confidence, 60);
    assert_eq!(r.group.expect("a platform").key, "gg");

    // Neither does: not a game.
    assert_eq!(
        recognise("Documents/taxes.zip", Some(&unknown), &[]).confidence,
        0
    );
}

#[test]
fn disc_images_need_their_folder_and_claim_their_tracks() {
    let siblings = [
        "Game (USA) (Track 01).bin",
        "Game (USA) (Track 02).bin",
        "Other.bin",
        "cover.jpg",
    ];
    let r = recognise("PSX/Game (USA).cue", None, &siblings);
    assert_eq!(r.group.expect("a platform").key, "ps1");
    assert_eq!(
        r.parts,
        ["Game (USA) (Track 01).bin", "Game (USA) (Track 02).bin"]
    );
    // A track is its sheet's, not a game of its own.
    let track = recognise("PSX/Game (USA) (Track 01).bin", None, &["Game (USA).cue"]);
    assert_eq!(track.confidence, 0);
    // An ISO outside a platform's folder may be anything.
    assert_eq!(recognise("Downloads/linux.iso", None, &[]).confidence, 0);
    // A folder of something else counts only below the platform's.
    assert_eq!(
        recognise("config/psx/Game (USA).chd", None, &[]).confidence,
        65
    );
    assert_eq!(
        recognise("ps2/Game (Europe).iso", None, &[])
            .group
            .expect("ps2")
            .key,
        "ps2"
    );
}

#[test]
fn the_first_disc_claims_the_later_ones() {
    let siblings = [
        "FF7 (USA) (Disc 2).chd",
        "FF7 (USA) (Disc 3).chd",
        "Other (USA) (Disc 2).chd",
    ];
    let first = recognise("psx/FF7 (USA) (Disc 1).chd", None, &siblings);
    assert_eq!(
        first.parts,
        ["FF7 (USA) (Disc 2).chd", "FF7 (USA) (Disc 3).chd"]
    );
    assert_eq!(number(&first.hints, facet::DISC), Some(1));
    let second = recognise(
        "psx/FF7 (USA) (Disc 2).chd",
        None,
        &["FF7 (USA) (Disc 1).chd"],
    );
    assert_eq!(second.confidence, 50);
}

#[test]
fn saves_collections_and_other_files_are_not_games() {
    for key in [
        "gba/1636 - Pokemon Fire Red (U)(Squirrels).srm",
        "nes/NES Complete Romset.rar",
        "nes/NES Box Art/NES Box Art.part1.rar",
        "wii/apps/boot.dol",
        "wii/backup/apps/wiiflow/bins/loader.bin",
        "wii/backup/config/TitlesCache.bin",
        "Movies/Film (2010).mkv",
        "gbc/readme",
    ] {
        assert_eq!(recognise(key, None, &[]).confidence, 0, "{key}");
    }
}

/// The first bytes of a disc image, `magic` at `offset`.
fn disc(magic: [u8; 4], offset: usize) -> Vec<u8> {
    let mut out = vec![0u8; 0x100];
    out[..6].copy_from_slice(b"RABE01");
    out[offset..offset + 4].copy_from_slice(&magic);
    out[0x20..0x30].copy_from_slice(b"A Disc: Its Game");
    out
}

#[test]
fn a_disc_image_outside_its_console_s_folder_is_told_by_its_header() {
    let wii = disc([0x5D, 0x1C, 0x9E, 0xA3], 0x18);
    let found = recognise("backup/game.iso", Some(&wii), &[]);
    assert_eq!(found.group.expect("a platform").key, "wii");
    let other = recognise("backup/linux.iso", Some(&[0; 0x100]), &[]);
    assert_eq!(other.confidence, 0);
}

#[test]
fn headers_say_platform_title_and_code() {
    let gb = read_header(&game_boy("TETRIS", false)).expect("a Game Boy header");
    assert_eq!((gb.platform, gb.title.as_deref()), ("gb", Some("TETRIS")));
    let gbc = read_header(&game_boy("POKEMON", true)).expect("a colour header");
    assert_eq!((gbc.platform, gbc.code.as_deref()), ("gbc", Some("AXVE")));
    let gba = read_header(&advance("POKEMON FIRE", "BPRE")).expect("an Advance header");
    assert_eq!(
        (gba.platform, gba.title.as_deref(), gba.code.as_deref()),
        ("gba", Some("POKEMON FIRE"), Some("BPRE"))
    );

    let mut nes = vec![0u8; 16];
    nes[..4].copy_from_slice(b"NES\x1a");
    nes[6] = 0x10;
    nes[7] = 0x20;
    let nes = read_header(&nes).expect("an iNES header");
    assert_eq!((nes.platform, nes.mapper), ("nes", Some(0x21)));

    // A Nintendo 64 image in each byte order reads the same title.
    let mut z64 = vec![0u8; 0x40];
    z64[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    z64[0x20..0x2D].copy_from_slice(b"BANJO KAZOOIE");
    z64[0x3B..0x3F].copy_from_slice(b"NBKE");
    let v64: Vec<u8> = z64.chunks(2).flat_map(|c| [c[1], c[0]]).collect();
    let n64: Vec<u8> = z64
        .chunks(4)
        .flat_map(|c| [c[3], c[2], c[1], c[0]])
        .collect();
    for image in [&z64, &v64, &n64] {
        let h = read_header(image).expect("an N64 header");
        assert_eq!(
            (h.title.as_deref(), h.code.as_deref()),
            (Some("BANJO KAZOOIE"), Some("NBKE"))
        );
    }

    // A Wii disc as it is, a GameCube one, and a Wii disc in a WBFS file of 512-byte sectors.
    let wii = disc([0x5D, 0x1C, 0x9E, 0xA3], 0x18);
    let gamecube = disc([0xC2, 0x33, 0x9F, 0x3D], 0x1C);
    let mut wbfs = b"WBFS\0\0\x10\0\x09".to_vec();
    wbfs.resize(0x200, 0);
    wbfs.extend_from_slice(&wii);
    for (image, format, platform) in [
        (&wii, "wii", "wii"),
        (&gamecube, "gc", "gc"),
        (&wbfs, "wbfs", "wii"),
    ] {
        let h = read_header(image).expect(format);
        assert_eq!((h.format, h.platform), (format, platform));
        assert_eq!(
            (h.title.as_deref(), h.code.as_deref(), h.maker.as_deref()),
            (Some("A Disc: Its Game"), Some("RABE"), Some("01"))
        );
    }
    // A sector past what is read, or past any size there is, says nothing.
    for power in [15, 64, 255] {
        wbfs[8] = power;
        assert!(read_header(&wbfs).is_none(), "{power}");
    }

    let mut gg = vec![0u8; 0x8000];
    gg[0x7FF0..0x7FF8].copy_from_slice(b"TMR SEGA");
    gg[0x7FFF] = 0x6C;
    assert_eq!(read_header(&gg).expect("a Sega header").platform, "gg");
    gg[0x7FFF] = 0x4C;
    assert_eq!(read_header(&gg).expect("a Sega header").platform, "sms");

    assert!(read_header(b"not a cartridge").is_none());
}

#[test]
fn probing_reads_the_header_inside_a_zip() {
    let archive = zip(&[
        ("info.txt", b"x"),
        ("Pokemon (U).gba", &advance("POKEMON FIRE", "BPRE")),
    ]);
    let probed = Games.probe(&mut Memory::new(archive)).expect("probed");
    assert!(
        probed.facts.is_empty() && probed.facets.is_empty(),
        "the archive and the header are the file row's"
    );
    assert_eq!(
        file_row(&probed),
        GameFile {
            archive: Some("zip".to_string()),
            entry: Some("Pokemon (U).gba".to_string()),
            size: Some(0x200),
            format: Some("gba".to_string()),
            maker: Some("01".to_string()),
            mapper: None,
            platform: Some("nintendo/gba".to_string()),
            internal_title: Some("POKEMON FIRE".to_string()),
            code: Some("BPRE".to_string()),
        }
    );

    let probed = Games
        .probe(&mut Memory::new(game_boy("TETRIS", false)))
        .expect("probed");
    let file = file_row(&probed);
    assert_eq!(file.internal_title.as_deref(), Some("TETRIS"));
    assert_eq!((file.archive, file.entry), (None, None));
    // An image with no header this knows is still probed, with no row.
    let bare = Games
        .probe(&mut Memory::new(b"homebrew".to_vec()))
        .expect("probed");
    assert!(bare.facts.is_empty() && bare.facets.is_empty() && bare.own.is_empty());
    let zipped = zip(&[("Frogs (PD).gg", b"homebrew")]);
    let file = file_row(&Games.probe(&mut Memory::new(zipped)).expect("probed"));
    assert_eq!(file.entry.as_deref(), Some("Frogs (PD).gg"));
    assert_eq!((file.format, file.platform), (None, None));
}

#[test]
fn a_zip_after_the_split_archive_marker_is_read_inside() {
    // An archive written as one segment of a split set opens with the data descriptor signature as a
    // marker (APPNOTE 8.5.4); its offsets count the marker's four bytes.
    let mut marked = Cursor::new(b"PK\x07\x08".to_vec());
    marked.set_position(4);
    let mut w = ZipWriter::new(marked);
    w.start_file("Wario Land 3 (J).gbc", SimpleFileOptions::default())
        .expect("an entry");
    w.write_all(&game_boy("WARIO", true)).expect("its bytes");
    let archive = w.finish().expect("an archive").into_inner();
    assert!(archive.starts_with(b"PK\x07\x08PK\x03\x04"));

    assert_eq!(zip_entries(&archive), ["Wario Land 3 (J).gbc"]);
    let r = recognise("anything/Wario Land 3 (J).zip", Some(&archive), &[]);
    assert_eq!(r.confidence, 75);
    let file = file_row(&Games.probe(&mut Memory::new(archive)).expect("probed"));
    assert_eq!(file.archive.as_deref(), Some("zip"));
    assert_eq!(file.entry.as_deref(), Some("Wario Land 3 (J).gbc"));
    assert_eq!(file.internal_title.as_deref(), Some("WARIO"));
}

/// The probe's one row of the file table.
fn file_row(probed: &Probed) -> GameFile {
    assert_eq!(probed.own.len(), 1);
    assert_eq!(probed.own[0].record, FILE_RECORD);
    let rows = probed.own[0].read::<GameFile>().expect("a file row");
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn the_content_type_declares_the_file_table() {
    let info = Games.describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [FILE_RECORD]);
    let decl = &info.records[0];
    assert!(decl.key.is_empty(), "one row an image");
    assert_eq!(decl.version, 1);
    let schema = decl.schema.to_string();
    for facet in [facet::PLATFORM, facet::INTERNAL_TITLE, facet::CODE] {
        assert!(
            schema.contains(&format!("\"{facet}\"")),
            "{facet} in {schema}"
        );
    }
}

#[test]
fn a_scanned_game_s_row_reads_back_from_its_table_each_value_kept_once() {
    let archive = zip(&[("Pokemon (U).gba", &advance("POKEMON FIRE", "BPRE"))]);
    let source = MemorySource::with_files([("gba/Pokemon (U).zip", archive.as_slice())]);
    let mut providers = Providers::default();
    providers
        .add_source("disk", Arc::new(source))
        .expect("the source");
    providers
        .add_content_type(Arc::new(Games), 0)
        .expect("the type");
    let mut store = DbStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    areyto_core::scan::scan(&mut store, &providers, &Library::new("games", &["disk"]))
        .expect("a scan");
    let item = store
        .query(&areyto_core::query::Query::default())
        .expect("a query")
        .ids
        .into_iter()
        .find(|i| i.ends_with("Pokemon (U).zip"))
        .expect("the game");
    let table = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .find(|t| t.name == "areyto:type:games/file")
        .expect("the file table");
    assert_eq!((table.layer.as_str(), table.key.len()), ("type:games", 0));
    let record = store
        .record(&item, "type:games")
        .expect("a read")
        .expect("the type's record");
    for facet in [facet::PLATFORM, facet::INTERNAL_TITLE, facet::CODE] {
        assert!(
            record.fields.get(facet).is_none(),
            "{facet} is the header's, not a field of the layer too"
        );
    }
    let rows = record
        .own
        .iter()
        .find(|o| o.record == FILE_RECORD)
        .expect("the file rows")
        .read::<GameFile>()
        .expect("file rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].entry.as_deref(), Some("Pokemon (U).gba"));
    assert_eq!(rows[0].code.as_deref(), Some("BPRE"));
    let mut values: Vec<(String, String)> = store
        .values(&item)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "type:games")
        .map(|v| (v.facet, v.value.to_string().replace('"', "")))
        .collect();
    values.sort();
    assert_eq!(
        values,
        [
            ("code", "BPRE"),
            ("generation", "6"),
            ("internal_title", "POKEMON FIRE"),
            ("launched", "2001"),
            ("platform", "nintendo/gba"),
            ("region", "usa"),
            ("title", "Pokemon"),
        ]
        .map(|(f, v)| (f.to_string(), v.to_string())),
        "the header's facets and the name's once each, the header's other fields columns"
    );
}

#[test]
fn every_platform_is_a_kind_with_its_name_and_the_shape_of_its_boxes() {
    let info = Games.describe().expect("a description");
    for platform in PLATFORMS {
        let kind = info
            .item_kinds
            .iter()
            .find(|k| k.id == platform.id)
            .expect("the platform's kind");
        assert_eq!(kind.title, platform.title);
        assert_eq!(kind.card.as_deref(), Some(platform.card));
        assert_eq!(kind.parent.as_deref(), Some(kind::PLATFORM));
    }
    assert_eq!(info.item_kinds.len(), PLATFORMS.len() + 1);
    let mut ids: Vec<&str> = info.item_kinds.iter().map(|k| k.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), info.item_kinds.len(), "each kind once");
}

#[test]
fn every_platform_and_its_maker_has_a_name_to_show() {
    let info = Games.describe().expect("described");
    let named = info
        .terms
        .iter()
        .find(|t| t.facet == facet::PLATFORM)
        .expect("the platforms' names");
    let label = |id: &str| {
        named
            .terms
            .iter()
            .find(|t| t.id == id)
            .map(|t| t.label.as_str())
    };
    for platform in PLATFORMS {
        assert_eq!(label(&platform.term()), Some(platform.title));
        assert!(label(platform.maker).is_some(), "{}", platform.maker);
    }
    assert_eq!(label("nintendo"), Some("Nintendo"));
}

/// Games as a reader of an earlier version told them: every one of the kind `game`.
#[derive(Debug, Default, areyto_api::guatiao::Provider)]
#[provider(ContentType, crate = ::areyto_api::guatiao, id = "games_before", name = "Games")]
struct Before;

impl ContentType for Before {
    fn describe(&self) -> Result<ContentTypeInfo, ProviderError> {
        let mut info = Games.describe()?;
        info.item_kinds[0].id = "game".to_string();
        info.reader_version = Some(4);
        Ok(info)
    }

    fn recognise(&self, probe: Probe) -> Result<Recognition, ProviderError> {
        let mut found = Games.recognise(probe)?;
        if found.confidence > 0 {
            found.item_kind = "game".to_string();
        }
        Ok(found)
    }
}

#[test]
fn a_rescan_gives_a_game_its_platform_s_kind_and_keeps_its_id() {
    let mut store = DbStore::in_memory(areyto_core::Settings::default()).expect("a store");
    let mut scanned = |content: Arc<dyn ContentType>| {
        let source = MemorySource::with_files([("psx/Some Game (U).iso", b"disc".as_slice())]);
        let mut providers = Providers::default();
        providers
            .add_source("disk", Arc::new(source))
            .expect("the source");
        providers.add_content_type(content, 0).expect("the type");
        areyto_core::records::register(&mut store, &providers).expect("the tables");
        areyto_core::scan::scan(&mut store, &providers, &Library::new("games", &["disk"]))
            .expect("a scan");
        let id = store
            .query(&areyto_core::query::Query::default())
            .expect("a query")
            .ids
            .into_iter()
            .find(|i| i.ends_with("Some Game (U).iso"))
            .expect("the game");
        let kind = store
            .item(&id)
            .expect("a read")
            .expect("the item")
            .item_kind;
        (id, kind)
    };
    let (before, old) = scanned(Arc::new(Before));
    let (after, new) = scanned(Arc::new(Games));
    assert_eq!((old.as_str(), new.as_str()), ("game", "ps1"));
    assert_eq!(before, after);
}
