//! The PMTiles tile set over archives written here by the `pmtiles` crate's writer.

use std::fs::File;
use std::path::{Path, PathBuf};

use areyto_api::Tiles;
use areyto_api::guatiao::Status;
use areyto_api::testing::suites;
use areyto_tiles_pmtiles::{PmTiles, PmTilesConfig};
use pmtiles::{Compression, PmTilesWriter, TileCoord, TileType};

/// A folder of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("areyto-pmtiles-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nthe world at zoom 0";

/// An archive of PNG tiles at zooms 0 and 1, with `metadata`.
fn archive(path: &Path, metadata: &str) {
    let mut writer = PmTilesWriter::new(TileType::Png)
        .min_zoom(0)
        .max_zoom(1)
        .metadata(metadata)
        .create(File::create(path).unwrap())
        .unwrap();
    writer
        .add_tile(TileCoord::new(0, 0, 0).unwrap(), PNG)
        .unwrap();
    writer
        .add_tile(
            TileCoord::new(1, 1, 1).unwrap(),
            b"\x89PNG\r\n\x1a\nzoom 1, south-east",
        )
        .unwrap();
    writer.finalize().unwrap();
}

const METADATA: &str = r#"{"name": "Test world", "attribution": "© the test"}"#;

fn open(path: &Path) -> PmTiles {
    PmTiles::try_from(PmTilesConfig {
        path: path.display().to_string(),
        ..PmTilesConfig::default()
    })
    .unwrap()
}

#[test]
fn passes_the_tiles_suite() {
    let dir = scratch("suite");
    let path = dir.join("world.pmtiles");
    archive(&path, METADATA);
    suites::tiles(&open(&path)).assert_ok();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tile_zero_is_the_bytes_written_and_an_absent_tile_is_not_found() {
    let dir = scratch("tiles");
    let path = dir.join("world.pmtiles");
    archive(&path, METADATA);
    let tiles = open(&path);
    let tile = tiles.tile(0, 0, 0).unwrap();
    assert_eq!(
        (tile.mime.as_str(), tile.bytes.as_ref()),
        ("image/png", PNG)
    );
    assert_eq!(
        tiles.tile(1, 1, 1).unwrap().bytes.as_ref(),
        b"\x89PNG\r\n\x1a\nzoom 1, south-east"
    );
    assert_eq!(
        tiles.tile(1, 0, 0).unwrap_err().status,
        Status::GUATIAO_ERR_NOT_FOUND
    );
    assert_eq!(
        tiles.tile(5, 0, 0).unwrap_err().status,
        Status::GUATIAO_ERR_NOT_FOUND,
        "past its zooms"
    );
    assert_eq!(
        tiles.tile(1, 2, 0).unwrap_err().status,
        Status::GUATIAO_ERR_BAD_VALUE,
        "past the edge"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_compressed_tile_is_answered_decompressed() {
    let dir = scratch("gzip");
    let path = dir.join("roads.pmtiles");
    let mut writer = PmTilesWriter::new(TileType::Mvt)
        .tile_compression(Compression::Gzip)
        .metadata(METADATA)
        .create(File::create(&path).unwrap())
        .unwrap();
    writer
        .add_tile(TileCoord::new(0, 0, 0).unwrap(), b"a vector tile")
        .unwrap();
    writer.finalize().unwrap();
    let tile = open(&path).tile(0, 0, 0).unwrap();
    assert_eq!(tile.mime, "application/vnd.mapbox-vector-tile");
    assert_eq!(tile.bytes.as_ref(), b"a vector tile");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn describes_itself_from_its_header_and_metadata_unless_told() {
    let dir = scratch("describe");
    let path = dir.join("world.pmtiles");
    archive(&path, METADATA);
    let info = open(&path).describe().unwrap();
    assert_eq!((info.min_zoom, info.max_zoom, info.offline), (0, 1, true));
    assert_eq!(
        (info.title.as_str(), info.attribution.as_str()),
        ("Test world", "© the test")
    );
    assert_eq!(
        (info.id.as_str(), info.format.as_str()),
        ("pmtiles", "image/png")
    );

    let told = PmTiles::open(&path, "My map", "© someone")
        .unwrap()
        .describe()
        .unwrap();
    assert_eq!(
        (told.title.as_str(), told.attribution.as_str()),
        ("My map", "© someone")
    );

    let bare = dir.join("bare.pmtiles");
    archive(&bare, "{}");
    let info = open(&bare).describe().unwrap();
    assert_eq!(
        (info.title.as_str(), info.attribution.as_str()),
        ("bare", ""),
        "the file's name; no attribution"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_is_not_an_archive_is_said_so() {
    let dir = scratch("bad");
    let path = dir.join("not.pmtiles");
    std::fs::write(&path, vec![b'x'; 200]).unwrap();
    assert_eq!(
        PmTiles::open(&path, "", "").unwrap_err().status,
        Status::GUATIAO_ERR_BAD_VALUE
    );
    let missing = PmTiles::open(dir.join("missing.pmtiles"), "", "").unwrap_err();
    assert_eq!(missing.status, Status::GUATIAO_ERR_NOT_FOUND);
    let _ = std::fs::remove_dir_all(&dir);
}
