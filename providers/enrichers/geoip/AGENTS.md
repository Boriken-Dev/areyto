# `areyto-enricher-geoip` — API header

Header-file-style reference for the `areyto-enricher-geoip` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `areyto-content-pcap` (the capture walk
and flow keys), `csv` and `flate2`. No `unsafe`. `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_enricher_geoip::GeoIp)`.

## Items

```rust
pub const ID: &str = "geoip";
pub const DATABASE: &str = "dbip-lite";
pub const UNKNOWN: &str = "ZZ";
pub const TOP: usize = 10;
pub const MAX_FLOWS: usize = 100_000;

pub fn is_public(ip: IpAddr) -> bool;
pub fn date_of(path: &Path) -> Option<String>;        // "dbip-city-lite-2026-12.csv.gz" → "2026-12"

#[derive(Debug, Clone, PartialEq)]
pub struct Location { pub point: Point, pub country: String, pub region: String, pub city: String }
impl Location { pub fn name(&self) -> PlaceName; }

#[derive(Debug, Clone, Default)]
pub struct Database;
impl Database {
    pub fn read(csv: impl Read, date: &str) -> Result<Database, ProviderError>;
    pub fn open(path: &Path, date: &str) -> Result<Database, ProviderError>;
    pub fn find(&self, ip: IpAddr) -> Option<Location>;
    pub fn ranges(&self) -> usize;
    pub fn skipped(&self) -> usize;
    pub fn date(&self) -> &str;
    pub fn via(&self) -> String;                       // "geoip:dbip-lite@2026-12"
}

#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct GeoIpConfig {
    pub database: String,                // the CSV, or the same gzipped (name ends `.gz`)
    #[map(default)] pub date: String,    // the month, `2026-12`; empty: date_of(database)
}

#[derive(Debug, Clone, Provider)]   // Guatiao provider id `areyto_enricher_geoip`, kind Enricher, config GeoIpConfig
pub struct GeoIp;                   // the database and the lookup count, shared by clones
impl TryFrom<GeoIpConfig> for GeoIp { type Error = ProviderError; }   // Database::open
impl GeoIp {
    pub fn new(database: Database) -> GeoIp;
    pub fn database(&self) -> &Database;
    pub fn lookups(&self) -> u64;   // addresses looked up, over every capture
}
```

- `is_public`: IPv4 is public unless unspecified, loopback, private, link-local, broadcast, documentation, multicast,
  `0.0.0.0/8`, `240.0.0.0/4`, shared `100.64.0.0/10`, `192.0.0.0/24` or benchmarking `198.18.0.0/15`. IPv6 is public
  only in `2000::/3`, less `2001:db8::/32`. An IPv4-mapped IPv6 address is judged as its IPv4 address.
- `date_of`: the first `YYYY-MM` in the file's own name with a month from 01 to 12; folders are not looked at.
- `Database::read`: rows `start,end,continent,country,region,city,latitude,longitude`, no header, quoted fields as CSV
  quotes them. Rows of country `UNKNOWN` are left out silently; a row whose addresses or coordinates do not read,
  whose end is below its start, whose ends are of different families, or whose latitude or longitude is out of range
  is skipped and counted by `skipped`. `bad_value` when `date` is blank, when no range is left, or when the text is not
  CSV; a read failure is the `from_io` error. Ranges are sorted; overlapping ranges are not merged.
- `Database::open`: gzip when the extension is `gz` (any case); `date` empty takes `date_of`, and `bad_value` when the
  name has no month. A missing file is the `from_io` error (`not_found`).
- `Database::find`: the range holding the address, IPv4-mapped IPv6 looked up as IPv4; `None` between ranges. It looks
  up any address: callers check `is_public` first.
- `Location::name`: `country` the ISO code, `region`, `locality` the city, each `None` when empty; `label` the city,
  region and country that are known, joined by `, `, each once.

## `GeoIp` as an `Enricher`

- `describe`: id `geoip`; applies to `areyto-content-pcap` captures; produces no facets; input bytes; CPU; runs at
  ingest; sends nothing. No table of its own: everything it answers is a place.
- `enrich`: walks the capture once. Every IP frame adds its length on the wire to both addresses; every TCP or UDP
  frame to its flow, whose client and server come from its first frame (`areyto_content_pcap::flow::orient`). Then:
  - each public address is looked up once (counted by `lookups`); one the database lacks is told in an `info` notice
    (`N public addresses are not in geoip:dbip-lite@2026-12`);
  - each located address gets a `host` place;
  - the capture gets a `source` place for each located client and a `destination` place for each located server, by
    bytes of their flows, most first, ties by address, at most `TOP` of each.
  Every place is a point with `name` from `Location::name`, `via` the database's, `entity` the address's text (the
  host entity's id, as the pcap dissector writes it), `accuracy_m` none. Progress by bytes read every 4096 frames;
  a cancel is `gone`. A capture that goes bad after its first frame keeps what was read, with a warning; before it,
  the walk's error. Past `MAX_FLOWS` hosts or flows, the rest are not counted, with a warning for flows.

## Gotchas

- The whole database is held in memory: December 2026's file (7.5 million ranges) reads in about 4 s and keeps about
  280 MB resident, measured on Linux; most of it is the IPv6 range table.
- DB-IP publishes a new file each month under a new name; `via` records the month the places came from, so a capture
  enriched again with a newer file gets new places.
- No host entities are written: places name hosts by id, and the dissector writes the entities.
