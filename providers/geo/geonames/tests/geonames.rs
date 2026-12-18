//! The GeoNames geocoder over files written here in GeoNames' tab-separated form.

extern crate alloc;

use alloc::collections::BTreeMap;
use std::path::PathBuf;

use areyto_api::Geocoder;
use areyto_api::guatiao::Status;
use areyto_api::place::{PlaceName, Point};
use areyto_api::testing::suites;
use areyto_geocoder_geonames::{GeoNames, GeoNamesConfig, MAX_KM, distance_km, parse_city};

/// A cities-file line: GeoNames' 19 columns, the ones read filled.
fn line(
    name: &str,
    ascii: &str,
    alternates: &str,
    (lat, lon): (f64, f64),
    cc: &str,
    admin1: &str,
    pop: u64,
) -> String {
    format!(
        "{pop}\t{name}\t{ascii}\t{alternates}\t{lat}\t{lon}\tP\tPPLA\t{cc}\t\t{admin1}\t\t\t\t{pop}\t\t10\tAmerica/Puerto_Rico\t2026-12-01"
    )
}

fn cities() -> String {
    [
        line(
            "San Juan",
            "San Juan",
            "SJU,Sant Joan",
            (18.46633, -66.10572),
            "PR",
            "127",
            418_140,
        ),
        line(
            "Bayamón",
            "Bayamon",
            "",
            (18.39856, -66.15572),
            "PR",
            "021",
            185_996,
        ),
        line("Eastside", "Eastside", "", (0.0, 179.95), "FJ", "", 10),
        line("Westside", "Westside", "", (0.0, -170.0), "WS", "", 10),
        line(
            "San Juan",
            "San Juan",
            "",
            (-31.5375, -68.53639),
            "AR",
            "18",
            447_048,
        ),
    ]
    .join("\n")
}

const ADMIN1: &str = "PR.127\tSan Juan\tSan Juan\t4568138\nPR.021\tBayamon\tBayamon\t4562508\n";
const COUNTRIES: &str = "#ISO\tISO3\tISO-Numeric\tfips\tCountry\tCapital\nPR\tPRI\t630\tRQ\tPuerto Rico\tSan Juan\nAR\tARG\t032\tAR\tArgentina\tBuenos Aires\n";

/// The three files in a folder of this test's own.
fn files(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("areyto-geonames-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("cities15000.txt"), cities()).unwrap();
    std::fs::write(dir.join("admin1CodesASCII.txt"), ADMIN1).unwrap();
    std::fs::write(dir.join("countryInfo.txt"), COUNTRIES).unwrap();
    dir
}

fn geocoder(dir: &std::path::Path) -> GeoNames {
    GeoNames::try_from(GeoNamesConfig {
        cities: dir.join("cities15000.txt").display().to_string(),
        max_km: MAX_KM,
        ..GeoNamesConfig::default()
    })
    .unwrap()
}

fn at(lat: f64, lon: f64) -> Point {
    Point {
        lat,
        lon,
        alt: None,
    }
}

#[test]
fn passes_the_geocoder_suite() {
    let dir = files("suite");
    suites::geocoder(&geocoder(&dir)).assert_ok();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reverse_names_the_nearest_city_with_its_region_and_country() {
    let dir = files("reverse");
    let names = geocoder(&dir)
        .reverse(vec![at(18.4655, -66.1057), at(18.40, -66.16)])
        .unwrap();
    assert_eq!(
        names[0],
        PlaceName {
            country: Some("Puerto Rico".to_string()),
            region: Some("San Juan".to_string()),
            locality: Some("San Juan".to_string()),
            label: Some("San Juan, Puerto Rico".to_string()),
        }
    );
    assert_eq!(names[1].locality.as_deref(), Some("Bayamón"));
    assert_eq!(
        names[1].label.as_deref(),
        Some("Bayamón, Bayamon, Puerto Rico")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_point_far_from_every_city_has_no_name() {
    let dir = files("far");
    let names = geocoder(&dir)
        .reverse(vec![at(30.0, -40.0), at(18.4655, -66.1057)])
        .unwrap();
    assert_eq!(names[0], PlaceName::default());
    assert!(names[1].locality.is_some(), "in order");
    let near = GeoNames::open(&dir.join("cities15000.txt"), None, None, 1.0).unwrap();
    assert_eq!(
        near.reverse(vec![at(18.43, -66.13)]).unwrap()[0],
        PlaceName::default(),
        "4 km from both, past 1 km"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_nearest_city_is_found_across_the_antimeridian() {
    let dir = files("antimeridian");
    let g = geocoder(&dir);
    let (city, km) = g.nearest(&at(0.0, -179.95)).unwrap();
    assert_eq!(city.name, "Eastside");
    assert!((km - 11.1).abs() < 0.2, "{km}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn search_finds_a_name_in_any_spelling_most_populous_first() {
    let dir = files("search");
    let g = geocoder(&dir);
    let hits = g.search("san juan").unwrap();
    let countries: Vec<_> = hits
        .iter()
        .map(|h| h.name.country.clone().unwrap())
        .collect();
    assert_eq!(countries, ["Argentina", "Puerto Rico"]);
    assert_eq!(
        g.search("BAYAMON").unwrap()[0].name.locality.as_deref(),
        Some("Bayamón")
    );
    assert_eq!(g.search("SJU").unwrap().len(), 1, "an alternate name");
    assert!(g.search("  ").unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn without_the_name_files_the_country_is_its_code() {
    let dir = files("bare");
    let g = GeoNames::from_text(&cities(), BTreeMap::new(), BTreeMap::new(), MAX_KM).unwrap();
    let name = &g.reverse(vec![at(18.4655, -66.1057)]).unwrap()[0];
    assert_eq!(
        (name.country.as_deref(), name.region.as_deref()),
        (Some("PR"), None)
    );
    assert_eq!(name.label.as_deref(), Some("San Juan, PR"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lines_that_are_not_cities_are_skipped_and_counted() {
    let text = format!(
        "{}\nnot a city\n1\tNowhere\tNowhere\t\t95\t0\tP\tPPL\tXX\t\t\t\t\t\t0\n",
        cities()
    );
    let g = GeoNames::from_text(&text, BTreeMap::new(), BTreeMap::new(), MAX_KM).unwrap();
    assert_eq!(
        (g.cities(), g.skipped()),
        (5, 2),
        "a latitude past 90 is not a city"
    );
    let error =
        GeoNames::from_text("nothing\n", BTreeMap::new(), BTreeMap::new(), MAX_KM).unwrap_err();
    assert_eq!(error.status, Status::GUATIAO_ERR_BAD_VALUE);
    let error = GeoNames::from_text(&cities(), BTreeMap::new(), BTreeMap::new(), 0.0).unwrap_err();
    assert_eq!(
        error.status,
        Status::GUATIAO_ERR_BAD_VALUE,
        "max_km must be positive"
    );
}

#[test]
fn distances_are_great_circle_kilometres() {
    let san_juan = parse_city(&line("a", "a", "", (18.46633, -66.10572), "PR", "", 0))
        .unwrap()
        .point;
    let bayamon = at(18.39856, -66.15572);
    let km = distance_km(&san_juan, &bayamon);
    assert!((km - 9.2).abs() < 0.2, "{km}");
    assert!((distance_km(&at(0.0, 0.0), &at(0.0, 180.0)) - 20015.1).abs() < 1.0);
}
