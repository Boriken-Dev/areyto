//! Fetches a small world map into `$AREYTO_DATA/pmtiles/`, checked against its pinned SHA-256,
//! then opens it and prints what it describes: the PMTiles specification's sample of Stamen Toner,
//! raster tiles at zooms 0 to 3 (Stamen Design, CC BY 3.0; data © OpenStreetMap, ODbL).
//!
//! `cargo run -p areyto-tiles-pmtiles --example fetch`

use std::path::PathBuf;
use std::process::ExitCode;

use areyto_api::Tiles;
use areyto_kit::fetch::{Fetched, Pinned, fetch};
use areyto_tiles_pmtiles::PmTiles;

const SAMPLE: Pinned<'static> = Pinned {
    url: "https://raw.githubusercontent.com/protomaps/PMTiles/2a924423ca7db9a17157e5b17cb50437ac2c5f62/spec/v3/stamen_toner(raster)CC-BY%2BODbL_z3.pmtiles",
    sha256: "b96efe3ea10b98632c0c0dc229d000b604ebdad6b2f1321ea11d9de931df1ce5",
    size: 716_052,
};

/// The attribution its licences ask for, used when the archive names none.
const ATTRIBUTION: &str =
    "Map tiles by Stamen Design, under CC BY 3.0. Data by OpenStreetMap, under ODbL.";

fn run() -> Result<(), String> {
    let data = std::env::var_os("AREYTO_DATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("AREYTO_DATA is not set: name the folder data sets are kept in")?;
    let path = data.join("pmtiles").join("stamen-toner-z3.pmtiles");
    let fetched = fetch(&SAMPLE, &path).map_err(|e| e.to_string())?;
    let how = if fetched == Fetched::Kept {
        "already there"
    } else {
        "downloaded and checked"
    };
    println!("{} ({how})", path.display());
    let tiles = PmTiles::open(&path, None, None).map_err(|e| e.message().to_string())?;
    let mut info = tiles.describe().map_err(|e| e.message().to_string())?;
    if info.attribution.is_empty() {
        info.attribution = ATTRIBUTION.to_string();
    }
    println!(
        "{}: {}, zooms {} to {}; attribution: {}",
        info.title, info.format, info.min_zoom, info.max_zoom, info.attribution
    );
    let tile = tiles.tile(0, 0, 0).map_err(|e| e.message().to_string())?;
    println!(
        "tile 0/0/0: {} bytes of {}",
        tile.bytes.as_ref().len(),
        tile.mime
    );
    println!(
        "settings: path = {:?}, attribution = {:?}",
        path.display().to_string(),
        info.attribution
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fetch: {e}");
            ExitCode::FAILURE
        }
    }
}
