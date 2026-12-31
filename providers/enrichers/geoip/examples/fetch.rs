//! Fetches DB-IP's IP to City Lite database for December 2026 into `$AREYTO_DATA/geoip/`
//! (DB-IP.com, CC BY 4.0), checked against its pinned SHA-256, then reads it and places 8.8.8.8.
//!
//! DB-IP publishes a new file each month under a new name; to move to it, pin that file's address,
//! digest and size here.
//!
//! `cargo run --release -p areyto-enricher-geoip --example fetch`

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use areyto_enricher_geoip::Database;
use areyto_kit::fetch::{Fetched, Pinned, fetch};

const FILE: &str = "dbip-city-lite-2026-12.csv.gz";

const PIN: Pinned<'static> = Pinned {
    url: "https://download.db-ip.com/free/dbip-city-lite-2026-12.csv.gz",
    sha256: "2abbd3e236894e0ac2e4c618da9a9eb107409a9a672dc6cdb23537bb08882584",
    size: 84_542_583,
};

fn run() -> Result<(), String> {
    let data = std::env::var_os("AREYTO_DATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or("AREYTO_DATA is not set: name the folder data sets are kept in")?;
    let path = data.join("geoip").join(FILE);
    let how = match fetch(&PIN, &path).map_err(|e| e.to_string())? {
        Fetched::Kept => "already there, checked",
        Fetched::Downloaded => "downloaded and checked",
    };
    println!("{} ({how})", path.display());
    let started = Instant::now();
    let db = Database::open(&path, None).map_err(|e| e.message().to_string())?;
    println!(
        "{}: {} ranges, {} rows skipped, read in {:.1} s",
        db.via(),
        db.ranges(),
        db.skipped(),
        started.elapsed().as_secs_f64()
    );
    for ip in ["8.8.8.8", "2001:4860:4860::8888", "1.1.1.1"] {
        let found = db.find(ip.parse().map_err(|e| format!("{ip}: {e}"))?);
        let label = found.and_then(|l| l.name().label);
        println!(
            "{ip}: {}",
            label.as_deref().unwrap_or("not in the database")
        );
    }
    println!("settings: database = {:?}", path.display().to_string());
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
