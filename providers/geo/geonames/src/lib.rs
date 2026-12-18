//! Place names for coordinates from GeoNames, offline: the nearest city of its tab-separated
//! cities file, named with its region and country from the admin and country files.
//!
//! [`GeoNames`] is the geocoder. Cities are kept in an R*-tree over points on the unit sphere, so
//! the nearest city is found by straight-line distance on the sphere, with no edge at the
//! antimeridian or the poles; a city farther than `max_km` names nothing.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::fmt;
use std::path::{Path, PathBuf};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Provider, Schema, ToValue};
use areyto_api::kinds::geocoder::{Geocoder, GeocoderInfo, PlaceHit};
use areyto_api::place::{PlaceName, Point};
use rstar::RTree;
use rstar::primitives::GeomWithData;

/// The geocoder's id.
pub const ID: &str = "geonames";

/// How far a point may be from the nearest city and still be named by it, unless set.
pub const MAX_KM: f64 = 50.0;

/// The most places one search answers.
pub const SEARCH_LIMIT: usize = 20;

/// The admin file's name, looked for beside the cities file when the settings name none.
pub const ADMIN1_FILE: &str = "admin1CodesASCII.txt";

/// The country file's name, looked for beside the cities file when the settings name none.
pub const COUNTRIES_FILE: &str = "countryInfo.txt";

/// The Earth's mean radius, in kilometres.
const EARTH_KM: f64 = 6371.0088;

/// How a GeoNames geocoder is set up.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct GeoNamesConfig {
    /// The cities file (`cities15000.txt` or another of GeoNames' cities files).
    pub cities: String,
    /// The admin file; empty looks for `admin1CodesASCII.txt` beside the cities file.
    #[map(default)]
    pub admin1: String,
    /// The country file; empty looks for `countryInfo.txt` beside the cities file.
    #[map(default)]
    pub countries: String,
    /// How far, in kilometres, a point may be from a city and be named by it.
    #[map(default = MAX_KM)]
    pub max_km: f64,
}

/// One city of the cities file.
#[derive(Debug, Clone, PartialEq)]
pub struct City {
    /// Its name, as GeoNames writes it.
    pub name: String,
    /// Its name in ASCII.
    pub ascii: String,
    /// Its other names.
    pub alternates: Vec<String>,
    /// Where it is.
    pub point: Point,
    /// Its country, as an ISO 3166 code.
    pub country: String,
    /// Its first-level division, as GeoNames codes it within the country.
    pub admin1: String,
    /// How many live there.
    pub population: u64,
}

/// A line of the cities file as a city, when it is one: 19 tab-separated columns.
pub fn parse_city(line: &str) -> Option<City> {
    let cols: Vec<&str> = line.split('\t').collect();
    if cols.len() < 15 {
        return None;
    }
    let lat: f64 = cols[4].parse().ok()?;
    let lon: f64 = cols[5].parse().ok()?;
    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) || cols[1].is_empty() {
        return None;
    }
    Some(City {
        name: cols[1].to_string(),
        ascii: cols[2].to_string(),
        alternates: cols[3]
            .split(',')
            .filter(|a| !a.is_empty())
            .map(String::from)
            .collect(),
        point: Point {
            lat,
            lon,
            alt: None,
        },
        country: cols[8].to_string(),
        admin1: cols[10].to_string(),
        population: cols[14].parse().unwrap_or(0),
    })
}

/// A point on the unit sphere.
fn unit(point: &Point) -> [f64; 3] {
    let (lat, lon) = (point.lat.to_radians(), point.lon.to_radians());
    [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
}

/// The great-circle distance between two points, in kilometres.
pub fn distance_km(a: &Point, b: &Point) -> f64 {
    let (la, lb) = (a.lat.to_radians(), b.lat.to_radians());
    let (dlat, dlon) = (lb - la, (b.lon - a.lon).to_radians());
    let h = (dlat / 2.0).sin().powi(2) + la.cos() * lb.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * EARTH_KM * h.sqrt().min(1.0).asin()
}

/// `(code, name)` pairs from a tab-separated file: `code` from column `key`, the name from
/// column `name`; lines starting with `#` are comments.
fn names(text: &str, key: usize, name: usize) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let cols: Vec<&str> = l.split('\t').collect();
            Some((cols.get(key)?.to_string(), cols.get(name)?.to_string()))
        })
        .filter(|(k, n)| !k.is_empty() && !n.is_empty())
        .collect()
}

fn read(path: &Path) -> Result<String, ProviderError> {
    std::fs::read_to_string(path).map_err(|e| areyto_kit::from_io(&e))
}

/// The file named, or the one called `file` beside `beside` when none is named and it exists.
fn beside(named: &str, beside: &Path, file: &str) -> Option<PathBuf> {
    if !named.trim().is_empty() {
        return Some(PathBuf::from(named.trim()));
    }
    let found = beside.parent()?.join(file);
    found.is_file().then_some(found)
}

struct Index {
    cities: Vec<City>,
    tree: RTree<GeomWithData<[f64; 3], usize>>,
    regions: BTreeMap<String, String>,
    countries: BTreeMap<String, String>,
    max_km: f64,
    skipped: usize,
}

/// GeoNames' cities, as a geocoder.
#[derive(Clone, Provider)]
#[provider(Geocoder, crate = ::areyto_api::guatiao, id = "areyto_geocoder_geonames", name = "GeoNames", config = GeoNamesConfig)]
pub struct GeoNames {
    index: Arc<Index>,
}

impl fmt::Debug for GeoNames {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeoNames")
            .field("cities", &self.index.cities.len())
            .field("max_km", &self.index.max_km)
            .finish_non_exhaustive()
    }
}

impl TryFrom<GeoNamesConfig> for GeoNames {
    type Error = ProviderError;

    fn try_from(config: GeoNamesConfig) -> Result<GeoNames, ProviderError> {
        let cities = PathBuf::from(&config.cities);
        let admin1 = beside(&config.admin1, &cities, ADMIN1_FILE);
        let countries = beside(&config.countries, &cities, COUNTRIES_FILE);
        GeoNames::open(
            &cities,
            admin1.as_deref(),
            countries.as_deref(),
            config.max_km,
        )
    }
}

impl GeoNames {
    /// The cities of `cities`, named with the regions of `admin1` and the countries of
    /// `countries` when given; `max_km` must be positive.
    pub fn open(
        cities: &Path,
        admin1: Option<&Path>,
        countries: Option<&Path>,
        max_km: f64,
    ) -> Result<GeoNames, ProviderError> {
        let regions = admin1
            .map(read)
            .transpose()?
            .map(|t| names(&t, 0, 1))
            .unwrap_or_default();
        let countries = countries
            .map(read)
            .transpose()?
            .map(|t| names(&t, 0, 4))
            .unwrap_or_default();
        GeoNames::from_text(&read(cities)?, regions, countries, max_km)
    }

    /// The same from text already read: the cities file's, and region and country names by code
    /// (`PR.127` → `San Juan`, `PR` → `Puerto Rico`).
    pub fn from_text(
        cities: &str,
        regions: BTreeMap<String, String>,
        countries: BTreeMap<String, String>,
        max_km: f64,
    ) -> Result<GeoNames, ProviderError> {
        if !(max_km > 0.0 && max_km.is_finite()) {
            return Err(error::bad_value(&format!(
                "max_km must be a positive distance, not {max_km}"
            )));
        }
        let mut skipped = 0;
        let mut list = Vec::new();
        for line in cities.lines().filter(|l| !l.trim().is_empty()) {
            match parse_city(line) {
                Some(city) => list.push(city),
                None => skipped += 1,
            }
        }
        if list.is_empty() {
            return Err(error::bad_value("no city in the cities file"));
        }
        let tree = RTree::bulk_load(
            list.iter()
                .enumerate()
                .map(|(i, c)| GeomWithData::new(unit(&c.point), i))
                .collect(),
        );
        Ok(GeoNames {
            index: Arc::new(Index {
                cities: list,
                tree,
                regions,
                countries,
                max_km,
                skipped,
            }),
        })
    }

    /// How many cities it knows.
    pub fn cities(&self) -> usize {
        self.index.cities.len()
    }

    /// Lines of the cities file that were not cities.
    pub fn skipped(&self) -> usize {
        self.index.skipped
    }

    /// The city nearest `point`, and how far it is, in kilometres.
    pub fn nearest(&self, point: &Point) -> Option<(&City, f64)> {
        let found = self.index.tree.nearest_neighbor(unit(point))?;
        let city = &self.index.cities[found.data];
        Some((city, distance_km(point, &city.point)))
    }

    /// A city's name: its own, its region's and its country's, with a label joining them.
    pub fn name_of(&self, city: &City) -> PlaceName {
        let region = self
            .index
            .regions
            .get(&format!("{}.{}", city.country, city.admin1))
            .cloned();
        let country = self
            .index
            .countries
            .get(&city.country)
            .cloned()
            .or_else(|| (!city.country.is_empty()).then(|| city.country.clone()));
        let mut parts: Vec<&str> = vec![city.name.as_str()];
        for part in [region.as_deref(), country.as_deref()]
            .into_iter()
            .flatten()
        {
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        let label = parts.join(", ");
        PlaceName {
            country,
            region,
            locality: Some(city.name.clone()),
            label: Some(label),
        }
    }
}

impl Geocoder for GeoNames {
    fn describe(&self) -> Result<GeocoderInfo, ProviderError> {
        Ok(GeocoderInfo {
            id: ID.to_string(),
            title: "GeoNames".to_string(),
            offline: true,
            sends_coordinates: false,
            levels: vec![
                "country".to_string(),
                "region".to_string(),
                "locality".to_string(),
            ],
        })
    }

    fn reverse(&self, points: Vec<Point>) -> Result<Vec<PlaceName>, ProviderError> {
        Ok(points
            .iter()
            .map(|point| match self.nearest(point) {
                Some((city, km)) if km <= self.index.max_km => self.name_of(city),
                _ => PlaceName::default(),
            })
            .collect())
    }

    fn search(&self, text: &str) -> Result<Vec<PlaceHit>, ProviderError> {
        let wanted = text.trim().to_lowercase();
        if wanted.is_empty() {
            return Ok(Vec::new());
        }
        let mut found: Vec<&City> = self
            .index
            .cities
            .iter()
            .filter(|c| {
                c.name.to_lowercase() == wanted
                    || c.ascii.to_lowercase() == wanted
                    || c.alternates.iter().any(|a| a.to_lowercase() == wanted)
            })
            .collect();
        found.sort_by(|a, b| {
            b.population
                .cmp(&a.population)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(found
            .into_iter()
            .take(SEARCH_LIMIT)
            .map(|c| PlaceHit {
                name: self.name_of(c),
                point: c.point.clone(),
                bbox: None,
            })
            .collect())
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
