//! Map tiles from a tile server on the network, addressed by a `{z}/{x}/{y}` template: OpenStreetMap's standard map
//! unless the settings name another service.
//!
//! [`Xyz`] is the tile set. It asks the service for a tile only when the map in front of a person asks for it, never
//! ahead and never in bulk; it sends one fixed `User-Agent` ([`USER_AGENT`]) and nothing of who asked; it keeps each
//! tile on disk for as long as the service's `Cache-Control` or `Expires` says (a week when it says nothing), then asks
//! again by the tile's `ETag` or date. A tile asked by several at once is fetched once, at most [`AT_ONCE`] requests
//! go at a time, and a service that refuses (`403`, `429`) is asked nothing for a while, longer each time. A kept tile
//! past its time is still answered while the service cannot be reached.

#![forbid(unsafe_code)]

extern crate alloc;

mod kept;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::fmt;
use core::time::Duration;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, FromValue, Provider, Schema, Status, ToValue};
use areyto_api::kinds::tiles::{Tile, Tiles, TilesInfo};
use areyto_api::models::Image;
use areyto_kit::web::{Client, Failure, Reply, Trust};

use kept::{Kept, KeptTile, Key};

/// The tile set's id.
pub const ID: &str = "xyz";

/// OpenStreetMap's standard map: the address used unless the settings name another.
pub const OSM_ADDRESS: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

/// What the default map is called.
pub const OSM_TITLE: &str = "OpenStreetMap";

/// The credit OpenStreetMap asks for.
pub const OSM_ATTRIBUTION: &str = "© OpenStreetMap contributors";

/// Where OpenStreetMap's credit is spelled out.
pub const OSM_COPYRIGHT: &str = "https://www.openstreetmap.org/copyright";

/// The highest zoom OpenStreetMap's standard map has.
pub const OSM_MAX_ZOOM: u8 = 19;

/// The one `User-Agent` every request carries: the app and where it is published, as tile services ask.
pub const USER_AGENT: &str = concat!(
    "areyto/",
    env!("CARGO_PKG_VERSION"),
    " (map tiles; +https://github.com/Boriken-Dev/areyto)"
);

/// The most requests to the service at once.
pub const AT_ONCE: usize = 2;

/// How long a tile is used without asking again when the service says nothing of it, in seconds: a week.
pub const FRESH_UNSAID_S: u64 = 7 * 24 * 60 * 60;

/// The largest tile taken, in bytes; a larger answer is refused and not kept.
pub const MAX_TILE: u64 = 1024 * 1024;

/// How long the first pause after a refusal lasts; each pause after it, until a tile is answered, lasts twice the one
/// before, up to [`PAUSE_MOST`].
pub const PAUSE_FIRST: Duration = Duration::from_secs(60);

/// The longest pause after a refusal.
pub const PAUSE_MOST: Duration = Duration::from_secs(24 * 60 * 60);

/// How long a service that could not be reached is asked nothing, unless [`PAUSE_FIRST`] is shorter: without it, each
/// tile of a map would wait out the connection's own limit in turn.
pub const UNREACHED: Duration = Duration::from_secs(30);

/// How much kept tiles may take, in MiB, unless the settings say.
pub const KEPT_MB: u64 = 256;

/// How the tile service is reached and its tiles kept.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct XyzConfig {
    /// Whether the map asks the service for tiles. Off, it asks nothing and the map has no tiles from it.
    #[map(default = true)]
    pub enabled: bool,
    /// The address of a tile, `{z}`, `{x}` and `{y}` standing for its zoom, column and row; `https://`, or `http://`
    /// to this machine only.
    #[map(default = String::from(OSM_ADDRESS))]
    pub address: String,
    /// What the map is called.
    #[map(default = String::from(OSM_TITLE))]
    pub title: String,
    /// The credit the map shows over the tiles, as the service asks for it.
    #[map(default = String::from(OSM_ATTRIBUTION))]
    pub attribution: String,
    /// An address spelling the credit out, linked from the map; empty for none.
    #[map(default = String::from(OSM_COPYRIGHT))]
    pub copyright: String,
    /// The lowest zoom the service has.
    #[map(default)]
    pub min_zoom: u8,
    /// The highest zoom the service has.
    #[map(default = OSM_MAX_ZOOM)]
    pub max_zoom: u8,
    /// The folder kept tiles go in; empty: `areyto/tiles/<service>` in the cache folder, the user's or, for a service
    /// with no home, the system's.
    #[map(default)]
    pub kept_in: String,
    /// How much kept tiles may take, in MiB; 0 keeps none.
    #[map(default = KEPT_MB)]
    pub kept_mb: u64,
}

impl Default for XyzConfig {
    fn default() -> XyzConfig {
        XyzConfig {
            enabled: true,
            address: OSM_ADDRESS.to_string(),
            title: OSM_TITLE.to_string(),
            attribution: OSM_ATTRIBUTION.to_string(),
            copyright: OSM_COPYRIGHT.to_string(),
            min_zoom: 0,
            max_zoom: OSM_MAX_ZOOM,
            kept_in: String::new(),
            kept_mb: KEPT_MB,
        }
    }
}

/// A tile service on the network, as a tile set.
#[derive(Clone, Provider)]
#[provider(Tiles, crate = ::areyto_api::guatiao, id = "areyto_tiles_xyz", name = "Online map", config = XyzConfig)]
pub struct Xyz {
    inner: Arc<Inner>,
}

impl fmt::Debug for Xyz {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Xyz")
            .field("info", &self.inner.info)
            .field("address", &self.inner.address)
            .finish_non_exhaustive()
    }
}

struct Inner {
    info: TilesInfo,
    /// The whole template, as set.
    address: String,
    /// The template after the service's address: `/{z}/{x}/{y}.png`.
    path: String,
    /// The service's host, for the log.
    host: String,
    client: Client,
    kept: Option<Kept>,
    flights: Mutex<BTreeMap<Key, Arc<Flight>>>,
    slots: Slots,
    pause: Mutex<Pause>,
    pause_first: Duration,
}

impl TryFrom<XyzConfig> for Xyz {
    type Error = ProviderError;

    fn try_from(config: XyzConfig) -> Result<Xyz, ProviderError> {
        Xyz::open(config, PAUSE_FIRST)
    }
}

/// Seconds since 1970, now.
fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether `host` (as an address writes it, a port allowed) is this machine.
fn this_machine(host: &str) -> bool {
    let name = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        host.rsplit_once(':').map_or(host, |(name, _)| name)
    };
    name.eq_ignore_ascii_case("localhost")
        || name
            .parse::<core::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// The service's address (`https://tile.openstreetmap.org`), its host, and the template after it.
fn split_address(address: &str) -> Result<(String, String, String), ProviderError> {
    let address = address.trim();
    let (scheme, rest) = address
        .split_once("://")
        .ok_or_else(|| error::bad_value("`address` starts with https://"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    if host.is_empty() || host.contains('{') {
        return Err(error::bad_value(
            "`address` names its host plainly, with no `{...}` in it",
        ));
    }
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if this_machine(host) => {}
        "http" => {
            return Err(error::bad_value(
                "`address` is https:// unless the service is on this machine",
            ));
        }
        _ => return Err(error::bad_value("`address` starts with https://")),
    }
    for needed in ["{z}", "{x}", "{y}"] {
        if !path.contains(needed) {
            return Err(error::bad_value(&format!("`address` has no {needed}")));
        }
    }
    let unknown = path
        .replace("{z}", "")
        .replace("{x}", "")
        .replace("{y}", "")
        .contains(['{', '}']);
    if unknown {
        return Err(error::bad_value(
            "`address` holds a `{...}` other than {z}, {x} and {y}",
        ));
    }
    Ok((
        format!("{scheme}://{host}"),
        host.to_string(),
        path.to_string(),
    ))
}

/// The format a template's tiles are in, by its extension; PNG when it has none known.
fn format_of(path: &str) -> &'static str {
    let path = path
        .split('?')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if path.ends_with(".jpg") || path.ends_with(".jpeg") {
        "image/jpeg"
    } else if path.ends_with(".webp") {
        "image/webp"
    } else {
        "image/png"
    }
}

/// The picture format `bytes` are in, by their first bytes; `None` when they are no picture a map draws.
fn picture(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The cache folder, by the environment `var` reads: the one a service manager gave (`CACHE_DIRECTORY`), else the
/// user's, else, for a service with no home, the system's.
fn cache_folder(var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty());
    let given = set("CACHE_DIRECTORY").and_then(|v| std::env::split_paths(&v).next());
    given
        .or_else(|| set("XDG_CACHE_HOME").map(PathBuf::from))
        .or_else(|| set("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .or_else(|| cfg!(unix).then(|| PathBuf::from("/var/cache")))
}

/// Where kept tiles go when the settings do not say: `areyto/tiles/<service>` in the cache folder.
fn default_folder(base: &str, path: &str) -> Option<PathBuf> {
    let cache = cache_folder(|name| std::env::var_os(name))?;
    // One folder a service: its host and what comes before the first placeholder, made a plain name.
    let before = path.split('{').next().unwrap_or_default();
    let name: String = format!(
        "{}{before}",
        base.split_once("://").map_or(base, |(_, h)| h)
    )
    .chars()
    .map(|c| {
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
            c
        } else {
            '_'
        }
    })
    .collect();
    Some(
        cache
            .join("areyto")
            .join("tiles")
            .join(name.trim_matches('_')),
    )
}

impl Xyz {
    /// The service `config` names, the first pause after a refusal lasting `pause_first`.
    ///
    /// # Errors
    ///
    /// `refused` when `enabled` is off; `bad_value` for an address that is not a template [`XyzConfig::address`]
    /// takes, or zooms out of order or past 30.
    pub fn open(config: XyzConfig, pause_first: Duration) -> Result<Xyz, ProviderError> {
        if !config.enabled {
            return Err(error::off(
                "the map asks no tile service (set `enabled` to ask one)",
            ));
        }
        if config.min_zoom > config.max_zoom || config.max_zoom > 30 {
            return Err(error::bad_value(
                "`min_zoom` is at most `max_zoom`, and `max_zoom` at most 30",
            ));
        }
        let (base, host, path) = split_address(&config.address)?;
        let client = Client::new(
            &base,
            &Trust::System,
            vec![("User-Agent".to_string(), USER_AGENT.to_string())],
        )
        .map_err(|e| error::bad_value(&e.to_string()))?;
        let folder = if config.kept_in.trim().is_empty() {
            default_folder(&base, &path)
        } else {
            Some(PathBuf::from(config.kept_in.trim()))
        };
        let kept = folder
            .filter(|_| config.kept_mb > 0)
            .map(|folder| Kept::new(folder, config.kept_mb.saturating_mul(1024 * 1024)));
        let info = TilesInfo {
            id: ID.to_string(),
            title: config.title.trim().to_string(),
            format: format_of(&path).to_string(),
            min_zoom: config.min_zoom,
            max_zoom: config.max_zoom,
            attribution: config.attribution.trim().to_string(),
            copyright: config.copyright.trim().to_string(),
            offline: false,
        };
        Ok(Xyz {
            inner: Arc::new(Inner {
                info,
                address: config.address.trim().to_string(),
                path,
                host,
                client,
                kept,
                flights: Mutex::new(BTreeMap::new()),
                slots: Slots::new(AT_ONCE),
                pause: Mutex::new(Pause {
                    until: None,
                    next: pause_first,
                    pauses: 0,
                }),
                pause_first,
            }),
        })
    }

    /// How much longer the service is asked nothing, after it refused; `None` when it is asked.
    pub fn paused_for(&self) -> Option<Duration> {
        self.inner.paused_for()
    }

    /// How many times the service has refused and been left alone for a while: one each pause, however many tiles
    /// were asked during it.
    pub fn pauses(&self) -> u64 {
        locked(&self.inner.pause).pauses
    }
}

/// The service's refusals: until when it is asked nothing, how long the next pause lasts, how many there were.
#[derive(Debug)]
struct Pause {
    until: Option<Instant>,
    next: Duration,
    pauses: u64,
}

/// At most so many requests at once.
#[derive(Debug)]
struct Slots {
    free: Mutex<usize>,
    freed: Condvar,
}

impl Slots {
    fn new(count: usize) -> Slots {
        Slots {
            free: Mutex::new(count),
            freed: Condvar::new(),
        }
    }

    fn take(&self) -> SlotTaken<'_> {
        let mut free = locked(&self.free);
        while *free == 0 {
            free = self
                .freed
                .wait(free)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *free -= 1;
        SlotTaken(self)
    }
}

struct SlotTaken<'a>(&'a Slots);

impl Drop for SlotTaken<'_> {
    fn drop(&mut self) {
        *locked(&self.0.free) += 1;
        self.0.freed.notify_one();
    }
}

/// What one fetch of a tile answered, for everyone who asked for it while it ran.
type Outcome = Result<Tile, (Status, String)>;

#[derive(Debug, Default)]
struct Flight {
    outcome: Mutex<Option<Outcome>>,
    done: Condvar,
}

fn returned(outcome: Outcome) -> Result<Tile, ProviderError> {
    outcome.map_err(|(status, message)| ProviderError::new(status, &message))
}

impl KeptTile {
    /// The tile, fresh for what is left of its time at `now`.
    fn answer(&self, now: u64) -> Tile {
        Tile {
            image: Image {
                mime: self.mime.clone(),
                bytes: self.bytes.clone(),
            },
            fresh_s: Some(self.fresh_until.saturating_sub(now)),
        }
    }

    /// The tile past its time: shown, and asked again next time.
    fn stale(&self) -> Tile {
        Tile {
            image: Image {
                mime: self.mime.clone(),
                bytes: self.bytes.clone(),
            },
            fresh_s: Some(0),
        }
    }
}

impl Inner {
    fn paused_for(&self) -> Option<Duration> {
        let until = locked(&self.pause).until?;
        until
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
    }

    /// The service refused: it is asked nothing for the next pause, or as long as it said if longer. One line in the
    /// log for the pause, however many tiles were refused at once.
    fn refused(&self, status: u16, retry_after: Option<u64>) {
        let mut pause = locked(&self.pause);
        let now = Instant::now();
        if pause.until.is_some_and(|until| until > now) {
            return;
        }
        let wait = pause
            .next
            .max(Duration::from_secs(retry_after.unwrap_or_default()));
        pause.until = Some(now + wait);
        pause.next = (pause.next * 2).min(PAUSE_MOST);
        pause.pauses += 1;
        eprintln!(
            "areyto_tiles_xyz: {} refused a tile ({status}); it is asked nothing for {} s",
            self.host,
            wait.as_secs()
        );
    }

    /// The service could not be reached: it is asked nothing for a moment, always the same one.
    fn unreached(&self) {
        let mut pause = locked(&self.pause);
        let now = Instant::now();
        if pause.until.is_none_or(|until| until <= now) {
            pause.until = Some(now + self.pause_first.min(UNREACHED));
        }
    }

    /// The service is being left alone: what a tile asked meanwhile is told.
    fn waited_out(&self, left: Duration) -> (Status, String) {
        let e = error::busy_for(
            left.as_secs().max(1),
            &format!(
                "{} refused or did not answer; it is not asked for now",
                self.host
            ),
        );
        (e.status, e.message().to_string())
    }

    /// A tile was answered: the next refusal starts the pauses again from the first.
    fn answered(&self) {
        locked(&self.pause).next = self.pause_first;
    }

    fn check(&self, z: u8, x: u32, y: u32) -> Result<(), ProviderError> {
        if z < self.info.min_zoom || z > self.info.max_zoom {
            return Err(error::bad_value(&format!(
                "no tile {z}/{x}/{y}: the map has zooms {} to {}",
                self.info.min_zoom, self.info.max_zoom
            )));
        }
        let side = 1u64 << z;
        if u64::from(x) >= side || u64::from(y) >= side {
            return Err(error::bad_value(&format!(
                "no tile {z}/{x}/{y}: past the edge of its zoom"
            )));
        }
        Ok(())
    }

    /// Runs `fetch` once for `key` however many ask at the same time; the others wait for its outcome.
    fn once(&self, key: Key, fetch: impl FnOnce() -> Outcome) -> Outcome {
        let (flight, leads) = {
            let mut flights = locked(&self.flights);
            match flights.get(&key) {
                Some(flight) => (Arc::clone(flight), false),
                None => {
                    let flight = Arc::new(Flight::default());
                    flights.insert(key, Arc::clone(&flight));
                    (flight, true)
                }
            }
        };
        if !leads {
            let mut outcome = locked(&flight.outcome);
            loop {
                if let Some(outcome) = outcome.as_ref() {
                    return outcome.clone();
                }
                outcome = flight
                    .done
                    .wait(outcome)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
        let outcome = fetch();
        locked(&self.flights).remove(&key);
        *locked(&flight.outcome) = Some(outcome.clone());
        flight.done.notify_all();
        outcome
    }

    /// Asks the service for `key`, by the kept tile's `ETag` and date when there is one, and keeps what it answers.
    fn fetch(&self, key: Key, kept: Option<KeptTile>) -> Outcome {
        let (z, x, y) = key;
        let stale_or = |status: Status, message: String| -> Outcome {
            kept.as_ref().map(KeptTile::stale).ok_or((status, message))
        };
        let paused = || {
            self.paused_for().map(|left| {
                let (status, message) = self.waited_out(left);
                stale_or(status, message)
            })
        };
        if let Some(outcome) = paused() {
            return outcome;
        }
        let path = self
            .path
            .replace("{z}", &z.to_string())
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string());
        let mut extra = Vec::new();
        if let Some(kept) = kept.as_ref() {
            if !kept.etag.is_empty() {
                extra.push(("If-None-Match", kept.etag.as_str()));
            }
            if !kept.last_modified.is_empty() {
                extra.push(("If-Modified-Since", kept.last_modified.as_str()));
            }
        }
        let asked = {
            let _slot = self.slots.take();
            // While this one waited its turn, the service may have refused another.
            if let Some(outcome) = paused() {
                return outcome;
            }
            self.client.ask(&path, &extra, MAX_TILE)
        };
        let reply = match asked {
            Ok(reply) => reply,
            Err(failure) => {
                if !matches!(failure, Failure::TooLarge(_)) {
                    self.unreached();
                }
                return stale_or(
                    Status::GUATIAO_ERR_INTERNAL,
                    format!("{} could not be reached: {failure}", self.host),
                );
            }
        };
        let now = unix_now();
        match reply.status {
            200..=299 => {
                let named = reply.header("content-type").unwrap_or("image/");
                let Some(mime) = picture(&reply.body).filter(|_| named.starts_with("image/"))
                else {
                    return stale_or(
                        Status::GUATIAO_ERR_INTERNAL,
                        format!("{} answered tile {z}/{x}/{y} with no picture", self.host),
                    );
                };
                self.answered();
                let tile = KeptTile {
                    mime: mime.to_string(),
                    etag: reply.header("etag").unwrap_or_default().to_string(),
                    last_modified: reply
                        .header("last-modified")
                        .unwrap_or_default()
                        .to_string(),
                    fresh_until: now + reply.fresh_s().unwrap_or(FRESH_UNSAID_S),
                    bytes: Bytes::from(reply.body.clone()),
                };
                self.keep(key, &tile, &reply);
                Ok(tile.answer(now))
            }
            304 if kept.is_some() => {
                self.answered();
                let mut tile = kept.clone().unwrap_or_default();
                tile.fresh_until = now + reply.fresh_s().unwrap_or(FRESH_UNSAID_S);
                if let Some(etag) = reply.header("etag") {
                    tile.etag = etag.to_string();
                }
                if let Some(date) = reply.header("last-modified") {
                    tile.last_modified = date.to_string();
                }
                self.keep(key, &tile, &reply);
                Ok(tile.answer(now))
            }
            404 => Err((
                Status::GUATIAO_ERR_NOT_FOUND,
                format!("{} has no tile {z}/{x}/{y}", self.host),
            )),
            403 | 429 => {
                let retry = reply
                    .header("retry-after")
                    .and_then(|v| v.trim().parse::<u64>().ok());
                self.refused(reply.status, retry);
                let left = self.paused_for().map_or(1, |d| d.as_secs().max(1));
                stale_or(
                    Status::GUATIAO_ERR_BUSY,
                    error::busy_for(
                        left,
                        &format!("{} refused tile {z}/{x}/{y} ({})", self.host, reply.status),
                    )
                    .message()
                    .to_string(),
                )
            }
            other => stale_or(
                Status::GUATIAO_ERR_INTERNAL,
                format!("{} answered tile {z}/{x}/{y} with {other}", self.host),
            ),
        }
    }

    /// Keeps `tile` unless the service said not to store it.
    fn keep(&self, key: Key, tile: &KeptTile, reply: &Reply) {
        let no_store = reply
            .header("cache-control")
            .is_some_and(|c| c.to_ascii_lowercase().contains("no-store"));
        if let Some(kept) = self.kept.as_ref()
            && !no_store
        {
            kept.write(key, tile);
        }
    }
}

impl Tiles for Xyz {
    fn describe(&self) -> Result<TilesInfo, ProviderError> {
        Ok(self.inner.info.clone())
    }

    fn tile(&self, z: u8, x: u32, y: u32) -> Result<Image, ProviderError> {
        self.fresh_tile(z, x, y).map(|tile| tile.image)
    }

    fn fresh_tile(&self, z: u8, x: u32, y: u32) -> Result<Tile, ProviderError> {
        let inner = &self.inner;
        inner.check(z, x, y)?;
        let key = (z, x, y);
        let kept = inner.kept.as_ref().and_then(|k| k.read(key));
        let now = unix_now();
        if let Some(tile) = kept.as_ref().filter(|t| t.fresh_until > now) {
            return Ok(tile.answer(now));
        }
        returned(inner.once(key, || inner.fetch(key, kept)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(set: &[(&str, &str)]) -> Option<PathBuf> {
        cache_folder(|name| {
            set.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| OsString::from(v))
        })
    }

    #[test]
    fn the_cache_folder_is_the_service_managers_then_the_users_then_the_systems() {
        let all = [
            ("CACHE_DIRECTORY", "given"),
            ("XDG_CACHE_HOME", "xdg"),
            ("LOCALAPPDATA", "local"),
            ("HOME", "home"),
        ];
        assert_eq!(folder(&all), Some(PathBuf::from("given")));
        assert_eq!(folder(&all[1..]), Some(PathBuf::from("xdg")));
        assert_eq!(folder(&all[2..]), Some(PathBuf::from("local")));
        assert_eq!(
            folder(&all[3..]),
            Some(PathBuf::from("home").join(".cache"))
        );
        let with_none = cfg!(unix).then(|| PathBuf::from("/var/cache"));
        assert_eq!(folder(&[]), with_none);
        assert_eq!(folder(&[("HOME", "")]), with_none, "an empty one is none");
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
