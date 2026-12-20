//! Where a capture's hosts are, from DB-IP's IP to City Lite database: each public host a point,
//! and the capture `source` and `destination` places for the hosts that opened and answered its
//! flows, most bytes first.
//!
//! [`Database`] is the database read from its CSV form into two sorted range tables, one per
//! address family. [`GeoIp`] is the enricher: it walks the capture once through the capture reader
//! of `areyto-content-pcap`, and looks up only public addresses (see [`is_public`]), each once.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::net::IpAddr;
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Provider, Schema, ToValue};
use areyto_api::kinds::enricher::{Applies, EnrichInput, Enricher, EnricherInfo, Enrichment, Job};
use areyto_api::models::Notice;
use areyto_api::place::{Geometry, PlaceName, PlaceValue, Point};
use areyto_api::{ByteStream, error, names};
use areyto_content_pcap::flow::{self, FlowKey};
use areyto_content_pcap::walk::{self, Stop};
use areyto_kit::Reader;

/// The enricher's id.
pub const ID: &str = "geoip";

/// The database's name in `via`: `geoip:dbip-lite@2026-12`.
pub const DATABASE: &str = "dbip-lite";

/// The country DB-IP gives a range it cannot place, at latitude and longitude 0: such rows are
/// left out, so their addresses are not found rather than placed off Africa.
pub const UNKNOWN: &str = "ZZ";

/// The most hosts the capture is given `source` or `destination` places for, each; every located
/// host still gets its own `host` place.
pub const TOP: usize = 10;

/// The most flows and hosts followed in one capture.
pub const MAX_FLOWS: usize = 100_000;

/// Whether an address is one a database can place: not private, loopback, link-local, shared,
/// multicast, documentation, benchmarking or otherwise reserved. An IPv6 address is public only in
/// global unicast space (`2000::/3`), less documentation (`2001:db8::/32`); an IPv4 address mapped
/// into IPv6 is judged as IPv4.
pub fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => {
            let [o0, o1, o2, _] = a.octets();
            !(a.is_unspecified()
                || a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_broadcast()
                || a.is_documentation()
                || a.is_multicast()
                || o0 == 0
                || o0 >= 240
                || (o0 == 100 && (o1 & 0xc0) == 64)
                || (o0 == 192 && o1 == 0 && o2 == 0)
                || (o0 == 198 && (o1 & 0xfe) == 18))
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            (s[0] & 0xe000) == 0x2000 && !(s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

/// The month a DB-IP file is of, from its name: `dbip-city-lite-2026-12.csv.gz` is `2026-12`.
pub fn date_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    name.as_bytes()
        .windows(7)
        .position(|w| {
            w[..4].iter().all(u8::is_ascii_digit)
                && w[4] == b'-'
                && w[5..].iter().all(u8::is_ascii_digit)
                && matches!((w[5] - b'0') * 10 + (w[6] - b'0'), 1..=12)
        })
        .map(|i| name[i..i + 7].to_string())
}

/// Where an address is, as the database says.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    /// The point.
    pub point: Point,
    /// The country, as an ISO 3166 code.
    pub country: String,
    /// The state or province.
    pub region: String,
    /// The city.
    pub city: String,
}

impl Location {
    /// Its name: the city, region and country, with a label joining those that are known.
    pub fn name(&self) -> PlaceName {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let mut parts: Vec<&str> = Vec::new();
        for part in [&self.city, &self.region, &self.country] {
            if !part.is_empty() && !parts.contains(&part.as_str()) {
                parts.push(part);
            }
        }
        PlaceName {
            country: some(&self.country),
            region: some(&self.region),
            locality: some(&self.city),
            label: (!parts.is_empty()).then(|| parts.join(", ")),
        }
    }
}

/// DB-IP's IP to City Lite database, read from its CSV form.
#[derive(Debug, Clone, Default)]
pub struct Database {
    v4: Vec<(u32, u32, u32)>,
    v6: Vec<(u128, u128, u32)>,
    spots: Vec<Spot>,
    names: Vec<Box<str>>,
    date: String,
    skipped: usize,
}

/// A location as kept: its point, and its country, region and city as indexes into the names, so
/// the millions of ranges share a few hundred thousand of them.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    lat: f64,
    lon: f64,
    country: u32,
    region: u32,
    city: u32,
}

/// Interns names while a database is read.
#[derive(Default)]
struct Names {
    list: Vec<Box<str>>,
    seen: HashMap<Box<str>, u32>,
}

impl Names {
    fn index(&mut self, name: &str) -> u32 {
        if let Some(i) = self.seen.get(name) {
            return *i;
        }
        let i = self.list.len() as u32;
        self.list.push(name.into());
        self.seen.insert(name.into(), i);
        i
    }
}

fn find_in<T: Ord + Copy>(table: &[(T, T, u32)], ip: T) -> Option<u32> {
    let i = table.partition_point(|r| r.0 <= ip);
    let r = table.get(i.checked_sub(1)?)?;
    (ip <= r.1).then_some(r.2)
}

impl Database {
    /// Reads the CSV form (`start,end,continent,country,region,city,latitude,longitude`, no
    /// header), of the month `date` (`2026-12`). Rows of country [`UNKNOWN`] are left out; rows
    /// that do not read are skipped and counted.
    pub fn read(csv: impl Read, date: &str) -> Result<Database, ProviderError> {
        let mut db = Database {
            date: date.trim().to_string(),
            ..Database::default()
        };
        if db.date.is_empty() {
            return Err(error::bad_value("the database's date is not known"));
        }
        let mut names = Names::default();
        let mut spots: HashMap<(u64, u64, u32, u32, u32), u32> = HashMap::new();
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(csv);
        let mut row = csv::StringRecord::new();
        loop {
            match reader.read_record(&mut row) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    return Err(match e.into_kind() {
                        csv::ErrorKind::Io(io) => areyto_kit::from_io(&io),
                        other => error::bad_value(&format!("not DB-IP's CSV: {other:?}")),
                    });
                }
            }
            let field = |i: usize| row.get(i).map(str::trim).unwrap_or("");
            if field(3) == UNKNOWN {
                continue;
            }
            let Some((start, end, lat, lon)) = Database::row(&row) else {
                db.skipped += 1;
                continue;
            };
            let spot = Spot {
                lat,
                lon,
                country: names.index(field(3)),
                region: names.index(field(4)),
                city: names.index(field(5)),
            };
            let key = (
                lat.to_bits(),
                lon.to_bits(),
                spot.country,
                spot.region,
                spot.city,
            );
            let index = *spots.entry(key).or_insert_with(|| {
                db.spots.push(spot);
                (db.spots.len() - 1) as u32
            });
            match (start, end) {
                (IpAddr::V4(s), IpAddr::V4(e)) if s <= e => db.v4.push((s.into(), e.into(), index)),
                (IpAddr::V6(s), IpAddr::V6(e)) if s <= e => db.v6.push((s.into(), e.into(), index)),
                _ => db.skipped += 1,
            }
        }
        db.names = names.list;
        if db.v4.is_empty() && db.v6.is_empty() {
            return Err(error::bad_value("no address range in the database"));
        }
        db.v4.sort_unstable();
        db.v6.sort_unstable();
        // The tables grow by doubling while read; what is kept is what was read.
        db.v4.shrink_to_fit();
        db.v6.shrink_to_fit();
        db.spots.shrink_to_fit();
        db.names.shrink_to_fit();
        Ok(db)
    }

    fn row(row: &csv::StringRecord) -> Option<(IpAddr, IpAddr, f64, f64)> {
        let field = |i: usize| row.get(i).map(str::trim);
        let start: IpAddr = field(0)?.parse().ok()?;
        let end: IpAddr = field(1)?.parse().ok()?;
        let lat: f64 = field(6)?.parse().ok()?;
        let lon: f64 = field(7)?.parse().ok()?;
        ((-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon))
            .then_some((start, end, lat, lon))
    }

    /// Opens a database file, compressed with gzip when its name ends `.gz`, of the month `date`;
    /// empty takes the month from the file's name ([`date_of`]).
    pub fn open(path: &Path, date: &str) -> Result<Database, ProviderError> {
        let date = match date.trim() {
            "" => date_of(path).ok_or_else(|| {
                error::bad_value(&format!(
                    "{}: the file's name has no month; name it in `date` (2026-12)",
                    path.display()
                ))
            })?,
            given => given.to_string(),
        };
        let file = BufReader::new(File::open(path).map_err(|e| areyto_kit::from_io(&e))?);
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("gz"))
        {
            Database::read(flate2::read::MultiGzDecoder::new(file), &date)
        } else {
            Database::read(file, &date)
        }
    }

    /// Where an address is, when the database knows; private and reserved addresses are looked up
    /// like any other here, so callers check [`is_public`] first.
    pub fn find(&self, ip: IpAddr) -> Option<Location> {
        let index = match ip.to_canonical() {
            IpAddr::V4(a) => find_in(&self.v4, u32::from(a))?,
            IpAddr::V6(a) => find_in(&self.v6, u128::from(a))?,
        };
        let spot = self.spots.get(index as usize)?;
        let name = |i: u32| {
            self.names
                .get(i as usize)
                .map_or_else(String::new, |n| n.to_string())
        };
        Some(Location {
            point: Point {
                lat: spot.lat,
                lon: spot.lon,
                alt: None,
            },
            country: name(spot.country),
            region: name(spot.region),
            city: name(spot.city),
        })
    }

    /// The address ranges it holds.
    pub fn ranges(&self) -> usize {
        self.v4.len() + self.v6.len()
    }

    /// Rows that did not read.
    pub fn skipped(&self) -> usize {
        self.skipped
    }

    /// Its month.
    pub fn date(&self) -> &str {
        &self.date
    }

    /// The `via` of the places it gives: `geoip:dbip-lite@2026-12`.
    pub fn via(&self) -> String {
        format!("{ID}:{DATABASE}@{}", self.date)
    }
}

/// How a GeoIP enricher is set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct GeoIpConfig {
    /// The database file: DB-IP's IP to City Lite CSV, or the same compressed with gzip (`.gz`).
    pub database: String,
    /// The database's month (`2026-12`); empty takes it from the file's name.
    #[map(default)]
    pub date: String,
}

/// The GeoIP enricher.
#[derive(Debug, Clone, Provider)]
#[provider(Enricher, crate = ::areyto_api::guatiao, id = "areyto_enricher_geoip", name = "GeoIP", config = GeoIpConfig)]
pub struct GeoIp {
    database: Arc<Database>,
    lookups: Arc<AtomicU64>,
}

impl TryFrom<GeoIpConfig> for GeoIp {
    type Error = ProviderError;

    fn try_from(config: GeoIpConfig) -> Result<GeoIp, ProviderError> {
        Ok(GeoIp::new(Database::open(
            Path::new(config.database.trim()),
            &config.date,
        )?))
    }
}

impl GeoIp {
    /// The enricher over a database.
    pub fn new(database: Database) -> GeoIp {
        GeoIp {
            database: Arc::new(database),
            lookups: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Its database.
    pub fn database(&self) -> &Database {
        &self.database
    }

    /// How many addresses it has looked up, over every capture, shared by clones.
    pub fn lookups(&self) -> u64 {
        self.lookups.load(Ordering::Relaxed)
    }
}

/// What a walk over a capture found: bytes by host, and each flow's client, server and bytes.
#[derive(Debug, Default)]
struct Traffic {
    frames: u64,
    hosts: BTreeMap<IpAddr, u64>,
    flows: BTreeMap<FlowKey, (IpAddr, IpAddr, u64)>,
    unfollowed: u64,
}

impl Traffic {
    fn frame(&mut self, frame: &walk::Frame<'_>) {
        self.frames += 1;
        let Some(packet) = flow::slice(frame.link, frame.data) else {
            return;
        };
        let Some((source, destination)) = flow::addresses(&packet) else {
            return;
        };
        let bytes = u64::from(frame.original);
        for host in [source, destination] {
            if self.hosts.len() < MAX_FLOWS || self.hosts.contains_key(&host) {
                *self.hosts.entry(host).or_default() += bytes;
            }
        }
        let Some((transport, a, b)) = flow::endpoints(&packet) else {
            return;
        };
        let key = FlowKey::new(transport, a, b);
        if let Some(found) = self.flows.get_mut(&key) {
            found.2 += bytes;
        } else if self.flows.len() < MAX_FLOWS {
            let (client, server) = flow::orient(a, b, flow::syn(&packet));
            self.flows.insert(key, (client.ip(), server.ip(), bytes));
        } else {
            self.unfollowed += 1;
        }
    }
}

/// Counts the bytes read, for progress; the count is shared with the walk's visitor.
struct Counted<R> {
    inner: R,
    read: Arc<AtomicU64>,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn stop_error(stop: &Stop) -> ProviderError {
    match stop {
        Stop::NotCapture => error::bad_value("not a capture"),
        Stop::TooLarge => error::refused(&format!("a block larger than {} bytes", walk::BUFFER)),
        Stop::Malformed(what) => error::bad_value(&format!("malformed: {what}")),
        Stop::Read => error::internal("the capture could not be read"),
    }
}

impl GeoIp {
    fn place(&self, reason: &str, ip: IpAddr, at: &Location) -> PlaceValue {
        PlaceValue {
            geometry: Geometry {
                kind: names::geometry::POINT.to_string(),
                point: Some(at.point.clone()),
                ..Geometry::default()
            },
            reason: reason.to_string(),
            accuracy_m: None,
            name: Some(at.name()),
            via: self.database.via(),
            entity: Some(ip.to_string()),
        }
    }

    fn enrichment(&self, traffic: Traffic, mut notices: Vec<Notice>) -> Enrichment {
        let mut located: BTreeMap<IpAddr, Location> = BTreeMap::new();
        let mut unknown = 0;
        for &ip in traffic.hosts.keys().filter(|ip| is_public(**ip)) {
            self.lookups.fetch_add(1, Ordering::Relaxed);
            match self.database.find(ip) {
                Some(at) => {
                    located.insert(ip, at);
                }
                None => unknown += 1,
            }
        }
        let mut places: Vec<PlaceValue> = located
            .iter()
            .map(|(ip, at)| self.place(names::place_reason::HOST, *ip, at))
            .collect();
        let mut sources: BTreeMap<IpAddr, u64> = BTreeMap::new();
        let mut destinations: BTreeMap<IpAddr, u64> = BTreeMap::new();
        for (client, server, bytes) in traffic.flows.values() {
            *sources.entry(*client).or_default() += bytes;
            *destinations.entry(*server).or_default() += bytes;
        }
        for (reason, ends) in [
            (names::place_reason::SOURCE, sources),
            (names::place_reason::DESTINATION, destinations),
        ] {
            let mut ends: Vec<(IpAddr, u64)> = ends
                .into_iter()
                .filter(|(ip, _)| located.contains_key(ip))
                .collect();
            ends.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            places.extend(
                ends.iter()
                    .take(TOP)
                    .map(|(ip, _)| self.place(reason, *ip, &located[ip])),
            );
        }
        if unknown > 0 {
            notices.push(Notice {
                level: names::level::INFO.to_string(),
                subject: Some("hosts".to_string()),
                text: format!(
                    "{unknown} public addresses are not in {}",
                    self.database.via()
                ),
            });
        }
        if traffic.unfollowed > 0 {
            notices.push(Notice::warning(
                "flows",
                format!(
                    "{} frames were past the first {MAX_FLOWS} flows and are not counted for source and destination",
                    traffic.unfollowed
                ),
            ));
        }
        Enrichment {
            places,
            notices,
            ..Enrichment::default()
        }
    }
}

impl Enricher for GeoIp {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            records: Vec::new(),
            id: ID.to_string(),
            title: "GeoIP".to_string(),
            applies_to: vec![Applies {
                content_types: vec![areyto_content_pcap::ID.to_string()],
                item_kinds: vec![areyto_content_pcap::kind::CAPTURE.to_string()],
                ..Applies::default()
            }],
            produces: Vec::new(),
            requires: Vec::new(),
            input: names::input::BYTES.to_string(),
            compute: vec![names::compute::CPU.to_string()],
            sends_content: false,
            model: None,
            when: names::when::INGEST.to_string(),
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let _ = job;
        let mut stream = input.open(0)?;
        let total = ByteStream::size(&mut *stream)
            .ok()
            .filter(|s| *s > 0)
            .map(|s| s as f64);
        let read = Arc::new(AtomicU64::new(0));
        let reader = Counted {
            inner: Reader::new(&mut *stream),
            read: Arc::clone(&read),
        };
        let mut traffic = Traffic::default();
        let mut cancelled = false;
        let mut failed = None;
        let walked = walk::frames(reader, |frame| {
            traffic.frame(&frame);
            if traffic.frames.is_multiple_of(4096) {
                let done =
                    total.map_or(0.0, |t| (read.load(Ordering::Relaxed) as f64 / t).min(1.0));
                match input.progress(done) {
                    Ok(true) => {}
                    Ok(false) => cancelled = true,
                    Err(e) => failed = Some(e),
                }
            }
            !cancelled && failed.is_none()
        });
        if cancelled {
            return Err(error::gone("the job was cancelled"));
        }
        if let Some(e) = failed {
            return Err(e);
        }
        let mut notices = Vec::new();
        if let Err(stop) = walked {
            if traffic.frames == 0 {
                return Err(stop_error(&stop));
            }
            notices.push(Notice::warning(
                "capture",
                format!(
                    "the capture ends after {} frames: {}",
                    traffic.frames,
                    stop_error(&stop).message()
                ),
            ));
        }
        let _ = input.progress(1.0);
        Ok(self.enrichment(traffic, notices))
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
