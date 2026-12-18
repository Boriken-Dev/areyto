# `areyto-geocoder-geonames` — API header

Header-file-style reference for the `areyto-geocoder-geonames` crate: every public item with its signature, contract
and gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit` and `rstar` 0.14. No `unsafe`. `plugin/`
beside it is the `cdylib` areyto loads: `areyto_api::guatiao::providers!(areyto_geocoder_geonames::GeoNames)`.

## Items

```rust
pub const ID: &str = "geonames";
pub const MAX_KM: f64 = 50.0;
pub const SEARCH_LIMIT: usize = 20;
pub const ADMIN1_FILE: &str = "admin1CodesASCII.txt";
pub const COUNTRIES_FILE: &str = "countryInfo.txt";

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
pub struct GeoNamesConfig {
    pub cities: String,
    #[map(default)] pub admin1: String,      // empty: ADMIN1_FILE beside `cities`, if it exists
    #[map(default)] pub countries: String,   // empty: COUNTRIES_FILE beside `cities`, if it exists
    #[map(default = MAX_KM)] pub max_km: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct City { pub name: String, pub ascii: String, pub alternates: Vec<String>, pub point: Point,
                  pub country: String, pub admin1: String, pub population: u64 }
pub fn parse_city(line: &str) -> Option<City>;
pub fn distance_km(a: &Point, b: &Point) -> f64;

#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_geocoder_geonames`, kind Geocoder, config GeoNamesConfig
pub struct GeoNames;                // the index, shared by clones
impl TryFrom<GeoNamesConfig> for GeoNames { type Error = ProviderError; }
impl GeoNames {
    pub fn open(cities: &Path, admin1: Option<&Path>, countries: Option<&Path>, max_km: f64) -> Result<GeoNames, ProviderError>;
    pub fn from_text(cities: &str, regions: BTreeMap<String, String>, countries: BTreeMap<String, String>, max_km: f64)
        -> Result<GeoNames, ProviderError>;
    pub fn cities(&self) -> usize;
    pub fn skipped(&self) -> usize;
    pub fn nearest(&self, point: &Point) -> Option<(&City, f64)>;   // the city, kilometres away
    pub fn name_of(&self, city: &City) -> PlaceName;
}
```

- `parse_city`: GeoNames' tab-separated columns (at least 15): name (1), ASCII name (2), alternate names, comma
  separated (3), latitude (4), longitude (5), country code (8), admin1 code (10), population (14, 0 if unreadable).
  `None` for fewer columns, an empty name, or a latitude or longitude unreadable or out of range.
- `distance_km`: haversine on a sphere of 6371.0088 km.
- `open`: reads the files; a missing one is the `from_io` error. Region names are column 1 of the admin file keyed by
  column 0 (`PR.127`); country names column 4 of the country file keyed by column 0, `#` lines skipped.
- `from_text`: `bad_value` when `max_km` is not a positive finite number or no line is a city; other lines are
  skipped and counted by `skipped`.
- `name_of`: `locality` the city's name; `region` the admin file's name for `<country>.<admin1>`, if any; `country` the
  country file's name, else the country code; `label` the locality, region and country joined by `, `, each once.

## `GeoNames` as a `Geocoder`

- `describe`: id `geonames`, title `GeoNames`, offline, sends no coordinates, levels `country`, `region`, `locality`.
- `reverse`: one name per point, in order: `name_of` the nearest city when it is within `max_km` (great-circle),
  else an empty `PlaceName`. The nearest city is found by chord distance on the unit sphere, which orders as
  great-circle distance does.
- `search`: cities whose name, ASCII name or an alternate name equals `text` (trimmed, any case), most populous
  first, ties by name, at most `SEARCH_LIMIT`, `bbox` none. Empty `text` finds nothing.

## Gotchas

- The whole cities file is held in memory: `cities15000` (about 34,000 cities) is a few megabytes; `allCountries`
  is not a cities file and should not be given.
- GeoNames' files change daily; the settings name the files, so a refresh takes effect when the geocoder is made
  again.
