//! Fetches GeoNames' cities of 15,000 people or more, its region names and its country names into
//! `$AREYTO_DATA/geonames/` (GeoNames, CC BY 4.0), then names San Juan with them.
//!
//! GeoNames regenerates these files daily, so no digest can pin them: each download's SHA-256 and
//! size are printed, and written to `SOURCES.txt` beside them, to record which version is in use.
//!
//! `cargo run -p areyto-geocoder-geonames --example fetch`

use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use areyto_api::Geocoder;
use areyto_api::place::Point;
use areyto_geocoder_geonames::{ADMIN1_FILE, COUNTRIES_FILE, GeoNames, GeoNamesConfig, MAX_KM};
use areyto_kit::fetch::{Latest, fetch_latest};

const BASE: &str = "https://download.geonames.org/export/dump/";

/// Each file, and the most bytes it may have: several times its size today.
const FILES: &[(&str, u64)] = &[
    ("cities15000.zip", 32 << 20),
    (ADMIN1_FILE, 8 << 20),
    (COUNTRIES_FILE, 4 << 20),
];

fn unzip_cities(zip_path: &PathBuf, into: &PathBuf) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(zip_path)?).map_err(io::Error::other)?;
    let mut entry = zip.by_name("cities15000.txt").map_err(io::Error::other)?;
    let part = into.with_extension("txt.part");
    io::copy(&mut entry, &mut File::create(&part)?)?;
    fs::rename(&part, into)
}

fn run() -> Result<(), String> {
    let data = std::env::var_os("AREYTO_DATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("AREYTO_DATA is not set: name the folder data sets are kept in")?;
    let dir = data.join("geonames");
    let mut record = String::from("# GeoNames (CC BY 4.0), as fetched: file, bytes, SHA-256\n");
    for (name, max_size) in FILES {
        let url = format!("{BASE}{name}");
        let (digest, size) = fetch_latest(
            &Latest {
                url: &url,
                max_size: *max_size,
            },
            &dir.join(name),
        )
        .map_err(|e| e.to_string())?;
        println!("{name}: {size} bytes, SHA-256 {digest}");
        record.push_str(&format!("{name}\t{size}\t{digest}\n"));
    }
    fs::write(dir.join("SOURCES.txt"), record).map_err(|e| e.to_string())?;
    let cities = dir.join("cities15000.txt");
    unzip_cities(&dir.join("cities15000.zip"), &cities).map_err(|e| e.to_string())?;
    let geonames = GeoNames::try_from(GeoNamesConfig {
        cities: cities.display().to_string(),
        max_km: MAX_KM,
        ..GeoNamesConfig::default()
    })
    .map_err(|e| e.message().to_string())?;
    println!(
        "{} cities, {} lines skipped",
        geonames.cities(),
        geonames.skipped()
    );
    let named = geonames
        .reverse(vec![Point {
            lat: 18.4655,
            lon: -66.1057,
            alt: None,
        }])
        .map_err(|e| e.message().to_string())?;
    println!(
        "(18.4655, -66.1057) is {}",
        named[0].label.as_deref().unwrap_or("unnamed")
    );
    println!("settings: cities = {:?}", cities.display().to_string());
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
