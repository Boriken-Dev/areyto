//! The launch configuration, `areyto.cfg`: where the catalog is, where to listen, where plugins
//! are, what this host's devices are and, optionally, the grants. Libraries, profiles, people and
//! every other setting are records in the catalog.
//!
//! The file is found by [`find`]: a path given on the command line, then the one
//! [`VARIABLE`] names, then the user's `areyto/areyto.cfg` (`$XDG_CONFIG_HOME` or
//! `~/.config`; `%APPDATA%` on Windows), then the system's (`/etc`; `%PROGRAMDATA%`). The
//! working directory is never searched. No file is a single node with every default.
//!
//! A `.cfg` file is TOML unless its first line names JSON (`#!json`); a `.toml` or `.json` file
//! is read by its extension, and any other extension is refused. A refusal names the key or the
//! position and never quotes the document, which may hold a secret.

use core::fmt;
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::access::Grant;
use anycfg::{Formats, Options, Search};
use areyto_api::guatiao::schema::{KindBuilder, SchemaRef};
use areyto_api::guatiao::{Alloc, FromValue, Map, MapError, Schema, ToValue, Value, ValueError};
use areyto_core::nodes::Interface;
use areyto_core::profile::DeviceLimit;
use areyto_core::store::Location;
use coqui_access_kit::ThrottleLimits;
use coqui_access_kit::matcher::{MatchRule, Matcher, MatcherConfig};
use guatiao_builder::Described;
use guatiao_serde::{Presentation, text};

/// The file searched for beneath the user's and the system's configuration directories.
pub const FILE: &str = "areyto/areyto.cfg";
/// The environment variable that may name the file.
pub const VARIABLE: &str = "AREYTO_CONFIG";
/// The extensions a configuration file may have.
pub const EXTENSIONS: [&str; 3] = ["cfg", "toml", "json"];
/// The address the server listens on when the file names none.
pub const LISTEN: &str = "127.0.0.1:8650";
/// The catalog's file name in the state directory when the file names none.
pub const CATALOG: &str = "catalog.db";

/// `areyto.cfg`: what launching needs, and nothing else.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Config {
    /// Where the catalog is.
    pub database: Database,
    /// Where the API listens and where state is kept.
    pub server: Server,
    /// Where plugin libraries are found.
    pub plugins: Plugins,
    /// What this host offers to jobs.
    pub node: Node,
    /// For `areyto worker`: the server it works for.
    pub worker: Worker,
    /// The node's bounds on what providers make.
    pub convert: Convert,
    /// Who may do what.
    pub access: Access,
}

/// `[convert]`: bounds on what providers make on demand.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Convert {
    /// Whether anything is converted. Default true.
    pub enabled: bool,
    /// How many makings run at once. Default: a quarter of the processors, at least 2.
    pub at_once: Option<u32>,
    /// The most the segments made are kept in, in mebibytes, those unused longest going first. Default 2048.
    pub cache_mb: u64,
}

impl Default for Convert {
    fn default() -> Convert {
        Convert {
            enabled: true,
            at_once: None,
            cache_mb: 2048,
        }
    }
}

impl Convert {
    /// [`Convert::at_once`], or its default on this machine.
    pub fn at_once(&self) -> usize {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        self.at_once
            .map_or(processors / 4, |most| most as usize)
            .max(1)
    }
}

/// `[access]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Access {
    /// The catalog-wide grants (`[[access.grants]]`, each `subject` and `rights`). When given, they are the grants
    /// and nothing changes them but this file; absent, the grants are the catalog's.
    pub grants: Option<Vec<Grant>>,
    /// The longest a sign-in lasts from when it is made, in seconds. Absent with `sign_in_idle_s` absent too: twelve
    /// hours; absent with it given: no fixed end.
    pub sign_in_s: Option<u64>,
    /// A sign-in ends when it is not used for so long, in seconds; each use moves its end. With `sign_in_s`, whichever
    /// comes first. Absent: no end for want of use.
    pub sign_in_idle_s: Option<u64>,
    /// The addresses and networks of the proxies whose headers are believed; none when absent.
    pub trusted_proxies: Vec<String>,
    /// The header those proxies report the client's address in; `x-forwarded-for` when absent.
    pub client_address_header: Option<String>,
    /// The header those proxies forward the client's certificate in (base64 DER, comma separated, the client's
    /// first; or PEM, plain or percent-encoded), which they must remove from what clients send. Absent, nobody signs
    /// in with a certificate.
    pub certificate_header: Option<String>,
    /// Whether those proxies check the certificate against an authority, not only that the client holds its key;
    /// false when absent. A certificate matched by a name in it needs this; a pinned fingerprint does not.
    pub certificate_verified: bool,
    /// How a certificate nobody pinned is matched to an account of `ldap` by what it says
    /// (`[[access.certificate_match]]`): coqui-access-kit's `MatchRule`s, tried in order; none matches when absent.
    /// Needs `certificate_verified`.
    pub certificate_match: Vec<CertificateRule>,
    /// Which methods sign in from where (`[[access.sign_in_rules]]`), tried in order; when absent, a password or a
    /// certificate from 10.0.0.0/8 and this machine, a certificate from anywhere else ([`crate::gate`]).
    pub sign_in_rules: Option<Vec<crate::gate::Rule>>,
    /// How often a sign-in may be tried: coqui-access-kit's `ThrottleLimits`, every key optional.
    pub throttle: Throttle,
    /// A directory whose people sign in with their name and password there; none when absent. Its keys are
    /// coqui-access-ldap's settings ([`crate::directory::open`] reads them).
    pub ldap: Option<Map>,
}

impl Access {
    /// The rules of `certificate_match`, compiled; `None` when there are none.
    ///
    /// # Errors
    ///
    /// Why, naming the key: a rule that is not one, or rules without what they need.
    pub fn matcher(&self) -> Result<Option<Matcher>, String> {
        if self.certificate_match.is_empty() {
            return Ok(None);
        }
        if !self.certificate_verified || self.certificate_header.is_none() {
            return Err(
                "`certificate_match` needs `certificate_header`, and `certificate_verified = true`: without an \
                 authority's check anyone can make a certificate with any name in it"
                    .to_owned(),
            );
        }
        let Some(ldap) = &self.ldap else {
            return Err("`certificate_match` needs a directory, `[access.ldap]`".to_owned());
        };
        let filters = ldap
            .get("allow_filter_lookups")
            .is_some_and(|value| bool::from_value(value) == Ok(true));
        for rule in &self.certificate_match {
            match rule.0.by.as_str() {
                "email" => {
                    return Err(
                        "`certificate_match`: the directory is asked by `name`, `id` or `filter`; for an email \
                         address, a filter such as `(mail={san.email})`"
                            .to_owned(),
                    );
                }
                "filter" if !filters => {
                    return Err(
                        "`certificate_match`: a rule by `filter` needs `allow_filter_lookups = true` in \
                         `[access.ldap]`"
                            .to_owned(),
                    );
                }
                _ => {}
            }
        }
        let mut rules = MatcherConfig::default();
        rules.rule = self.certificate_match.iter().map(|r| r.0.clone()).collect();
        Matcher::new(rules)
            .map(Some)
            .map_err(|e| format!("`certificate_match`: {e}"))
    }

    /// How long a sign-in lasts: `sign_in_s` and `sign_in_idle_s`; neither given is [`crate::node::SIGN_IN_LASTS`]
    /// from when it is made.
    pub fn sign_in_lasting(&self) -> crate::signins::Lasting {
        crate::signins::Lasting {
            most: self.sign_in_s.map(Duration::from_secs),
            idle: self.sign_in_idle_s.map(Duration::from_secs),
        }
    }
}

/// One `[[access.certificate_match]]`: a coqui-access-kit `MatchRule`, a key it lacks refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateRule(pub MatchRule);

impl FromValue for CertificateRule {
    fn from_value(value: &Value) -> Result<CertificateRule, MapError> {
        Described::<MatchRule>::from_value(value).map(|rule| CertificateRule(rule.0))
    }
}

impl ToValue for CertificateRule {
    fn to_value_in(&self, alloc: Alloc) -> Result<Value, ValueError> {
        Described(self.0.clone()).to_value_in(alloc)
    }
}

impl Schema for CertificateRule {
    fn kind(alloc: Alloc) -> KindBuilder {
        <Described<MatchRule> as Schema>::kind(alloc)
    }
}

/// `[access.throttle]`: coqui-access-kit's limits (`ThrottleLimits`), each key absent taking the kit's default; a key
/// it lacks is refused by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Throttle(pub ThrottleLimits);

impl FromValue for Throttle {
    fn from_value(value: &Value) -> Result<Throttle, MapError> {
        // The kit's reader drops a key it does not know; its schema names every key it takes.
        let map = <&Map>::try_from(value)?;
        let schema = <Described<ThrottleLimits> as Schema>::schema()
            .map_err(|_| MapError::bad_value("the limits' schema"))?;
        let known: Vec<&str> = SchemaRef::new(&schema)
            .map(|schema| schema.fields().map(|field| field.key()).collect())
            .unwrap_or_default();
        if let Some(key) = map.keys().find(|key| !known.contains(key)) {
            return Err(MapError::under(
                MapError::bad_value("a declared field"),
                key,
            ));
        }
        Described::<ThrottleLimits>::from_value(value).map(|limits| Throttle(limits.0))
    }
}

impl ToValue for Throttle {
    fn to_value_in(&self, alloc: Alloc) -> Result<Value, ValueError> {
        Described(self.0).to_value_in(alloc)
    }
}

impl Schema for Throttle {
    fn kind(alloc: Alloc) -> KindBuilder {
        <Described<ThrottleLimits> as Schema>::kind(alloc)
    }
}

/// `[database]`: a catalog file (`path`), or any coqui-db location (`location`); not both.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Database {
    /// The catalog's file; relative to the state directory. Default `catalog.db`.
    pub path: Option<String>,
    /// Where the catalog is, as a coqui-db location, a relative file taken from the configuration file's folder. Which
    /// database holds it is the location's to say; several processes share a catalog only where the database
    /// announces changes to them.
    #[schema(destination)]
    pub location: Option<String>,
    /// A file holding the database password, read and trimmed; relative to the configuration file's folder. Used
    /// when the location names none.
    #[schema(secret_name)]
    pub password_file: Option<String>,
}

/// `[server]`.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Server {
    /// `address:port`; port 0 takes any free one.
    pub listen: String,
    /// Where the catalog, artwork and caches live; relative to the configuration file's folder.
    /// Default: the user's data directory's `areyto`.
    pub state_dir: Option<String>,
    /// The URL clients reach the server at (`https://media.example.org`), which the stream URLs
    /// it hands out start with; behind a proxy, the proxy's. Default: the address it listens on.
    pub public_url: Option<String>,
    /// What `areyto serve` does ([`crate::roles`]): `web` serves the API, `worker` runs queued jobs. Default both.
    pub roles: Vec<String>,
    /// A folder of static files served at every path outside `/api/` (a web build of the app),
    /// `index.html` answering any path it lacks; relative to the configuration file's folder.
    /// Default: none, and only the API answers.
    pub site: Option<String>,
    /// TLS on `listen`; plain HTTP when absent.
    pub tls: Option<Tls>,
    /// How many days each person's log of plays is kept; 0 keeps none and removes what there is. Default 365. Give
    /// every process sharing a catalog the same.
    pub plays_days: u32,
}

/// `[server] tls`: PEM files, relative to the configuration file's folder.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct Tls {
    /// The server's certificate, then its intermediates.
    pub certificate: String,
    /// Its private key, which only its owner may read.
    pub key: String,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: LISTEN.to_string(),
            state_dir: None,
            public_url: None,
            roles: crate::roles::ALL.iter().map(ToString::to_string).collect(),
            site: None,
            tls: None,
            plays_days: areyto_core::Settings::PLAYS_DAYS,
        }
    }
}

/// `[plugins]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Plugins {
    /// Folders searched for plugin libraries, in order; relative to the configuration file's
    /// folder. Empty: the executable's folder and its `plugins` folder.
    pub path: Vec<String>,
    /// Devices to add without discovery, grouped by receiver provider.
    pub receivers: Vec<ReceiverAddresses>,
}

/// One provider and its manually added device addresses.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
pub struct ReceiverAddresses {
    /// The id of the loaded receivers provider.
    pub provider: String,
    /// The addresses to ask for a device.
    pub addresses: Vec<String>,
}

/// `[node]`: this server as a node of its catalog.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Node {
    /// Its id among the catalog's nodes; unique per catalog. Default: the host's name ([`default_node_id`]).
    pub id: String,
    /// The devices jobs may run on, with how many at once. Empty: one job at a time on the CPU.
    pub devices: Vec<DeviceLimit>,
    /// The network interfaces it can send on, with the networks each reaches.
    pub interfaces: Vec<Interface>,
    /// Networks it reaches other than through a named interface.
    pub networks: Vec<String>,
    /// The converters it has.
    pub converters: Vec<String>,
    /// How long a job's claim, and the leader lease, last unless renewed, in seconds; renewed every third of it.
    /// Default 60.
    pub lease_s: u64,
    /// For `areyto worker`: the catalog's sources it reads directly (a shared mount), each built here from its own
    /// settings. A source not named is read through the server's stream API. A server's sources are its catalog's.
    pub sources: Vec<NodeSource>,
}

/// `[[node.sources]]`: a source of the catalog, as this worker reaches it.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct NodeSource {
    /// The catalog's id for it.
    #[schema(identity)]
    pub id: String,
    /// The provider that reads it (`areyto_source_fs`).
    #[schema(destination)]
    pub provider: String,
    /// That provider's settings, as here (`{ root = "/mnt/media" }`).
    pub settings: Value,
}

/// `[worker]`: the server `areyto worker` claims jobs from.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Worker {
    /// The server's URL (`http://media.lan:8650`).
    #[schema(destination)]
    pub server: Option<String>,
    /// A file holding a bearer key with the right `node.work`; relative to the configuration file's folder.
    #[schema(secret_name)]
    pub key_file: Option<String>,
    /// How long it waits before asking again when no job is left, in seconds. Default 5.
    pub idle_s: Option<u64>,
}

impl Default for Node {
    fn default() -> Node {
        Node {
            id: default_node_id(),
            devices: Vec::new(),
            interfaces: Vec::new(),
            networks: Vec::new(),
            converters: Vec::new(),
            lease_s: 60,
            sources: Vec::new(),
        }
    }
}

/// The host's name (`/etc/hostname`, else `HOSTNAME` or `COMPUTERNAME`), lowercased; `local` when there is none.
/// Two servers sharing a catalog must not share an id: each would renew the other's claims and leases.
pub fn default_node_id() -> String {
    let file = std::fs::read_to_string("/etc/hostname").ok();
    file.or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .map(|h| h.trim().to_lowercase())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| areyto_core::jobs::LOCAL.to_string())
}

impl Node {
    /// This node as the catalog records it; its sources are added as it claims.
    pub fn identity(&self) -> areyto_core::nodes::Node {
        areyto_core::nodes::Node {
            id: self.id.clone(),
            devices: self.devices.clone(),
            interfaces: self.interfaces.clone(),
            networks: self.networks.clone(),
            converters: self.converters.clone(),
            sources: self.sources.iter().map(|s| s.id.clone()).collect(),
            ..areyto_core::nodes::Node::default()
        }
    }

    /// How long a claim or the leader lease lasts; at least one second.
    pub fn lease(&self) -> core::time::Duration {
        core::time::Duration::from_secs(self.lease_s.max(1))
    }
}

/// A configuration that could not be found or read. It names the path, the key or the
/// position, never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl core::error::Error for ConfigError {}

/// The configuration as found: the file it came from, if any, and its folder for relative paths.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    /// The file read; `None` when none was found.
    pub file: Option<PathBuf>,
    /// What it says.
    pub config: Config,
}

impl Loaded {
    /// The folder relative paths in the file are taken from: the file's own.
    fn beside(&self) -> Option<&Path> {
        self.file.as_deref().and_then(Path::parent)
    }

    fn resolve(&self, path: &str) -> PathBuf {
        let path = PathBuf::from(path);
        match self.beside() {
            Some(beside) if path.is_relative() => beside.join(path),
            _ => path,
        }
    }

    /// The worker's key file, resolved.
    pub fn worker_key_file(&self) -> Option<PathBuf> {
        self.config
            .worker
            .key_file
            .as_deref()
            .map(|f| self.resolve(f))
    }

    /// The folder of the web app's files, when `[server] site` names one.
    pub fn site(&self) -> Option<PathBuf> {
        self.config
            .server
            .site
            .as_deref()
            .map(|dir| self.resolve(dir))
    }

    /// What the listener presents, read from the files `[server] tls` names; `None` for plain HTTP.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] naming the key and the file ([`crate::tls::Tls::read`]).
    pub fn tls(&self) -> Result<Option<crate::tls::Tls>, ConfigError> {
        self.config
            .server
            .tls
            .as_ref()
            .map(|tls| {
                crate::tls::Tls::read(&self.resolve(&tls.certificate), &self.resolve(&tls.key))
                    .map_err(|why| ConfigError(format!("`[server] tls`: {why}")))
            })
            .transpose()
    }

    /// The directory `[access.ldap]` names, not yet asked anything; `None` when it names none.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] naming the key or the file, never a password.
    pub fn ldap(&self) -> Result<Option<coqui_access_ldap::LdapAccounts>, ConfigError> {
        let Some(settings) = &self.config.access.ldap else {
            return Ok(None);
        };
        crate::directory::open(settings, |file| self.resolve(file))
            .map(Some)
            .map_err(|why| ConfigError(format!("`[access.ldap]`: {why}")))
    }

    /// The state directory: the file's, else the user's data directory's `areyto`.
    pub fn state_dir(&self) -> PathBuf {
        self.config
            .server
            .state_dir
            .as_deref()
            .map_or_else(default_state_dir, |dir| self.resolve(dir))
    }

    /// The file `[database] path` names (default [`CATALOG`]), in the state directory.
    pub fn database(&self) -> PathBuf {
        let state = self.state_dir();
        let name = self.config.database.path.as_deref().unwrap_or(CATALOG);
        state.join(name)
    }

    /// Where the catalog is: `[database] location`, read as a coqui-db location, a relative file taken from the
    /// configuration file's folder; else the file [`Loaded::database`] names.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] when the location is not one; never its password.
    pub fn catalog(&self) -> Result<Location, ConfigError> {
        let Some(text) = self.config.database.location.as_deref() else {
            return Ok(Location::file(&self.database()));
        };
        let location = Location::parse(text)
            .map_err(|e| ConfigError(format!("`[database] location`: {e}")))?;
        Ok(match self.beside() {
            Some(beside) => location.relative_to(beside),
            None => location,
        })
    }

    /// The database password from `[database] password_file`, trimmed; `None` when none is named.
    ///
    /// # Errors
    ///
    /// A [`ConfigError`] naming the file when it cannot be read; never its contents.
    pub fn database_password(&self) -> Result<Option<String>, ConfigError> {
        let Some(file) = self.config.database.password_file.as_deref() else {
            return Ok(None);
        };
        let file = self.resolve(file);
        std::fs::read_to_string(&file)
            .map(|text| Some(text.trim().to_string()))
            .map_err(|e| ConfigError(format!("{}: {e}", file.display())))
    }

    /// The folders searched for plugins: the file's, else `exe`'s folder and its `plugins`.
    pub fn plugin_path(&self, exe: &Path) -> Vec<PathBuf> {
        if !self.config.plugins.path.is_empty() {
            return self
                .config
                .plugins
                .path
                .iter()
                .map(|p| self.resolve(p))
                .collect();
        }
        let Some(folder) = exe.parent() else {
            return Vec::new();
        };
        let mut path = vec![folder.to_path_buf()];
        let plugins = folder.join("plugins");
        if plugins.is_dir() {
            path.push(plugins);
        }
        path
    }
}

/// The user's data directory's `areyto`: `$XDG_DATA_HOME` or `~/.local/share`; `%LOCALAPPDATA%`
/// on Windows. The working directory's `areyto-state` when neither is known.
pub fn default_state_dir() -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| std::env::home_dir().map(|h| h.join(".local/share")))
    };
    base.map_or_else(|| PathBuf::from("areyto-state"), |b| b.join("areyto"))
}

/// The file to read: `explicit`, else [`VARIABLE`]'s, else the user's, else the system's.
///
/// # Errors
///
/// A [`ConfigError`] naming the path when `explicit` or the variable's path is not a file.
pub fn find(explicit: Option<&Path>) -> Result<Option<PathBuf>, ConfigError> {
    Search::new(FILE)
        .explicit(explicit)
        .variable(VARIABLE)
        .find()
        .map_err(|e| ConfigError(e.to_string()))
}

/// Finds ([`find`]) and reads ([`parse`]) the configuration; every default when there is none.
///
/// # Errors
///
/// As [`find`] and [`parse`], and a [`ConfigError`] naming the file when it cannot be read.
pub fn load(explicit: Option<&Path>) -> Result<Loaded, ConfigError> {
    let Some(file) = find(explicit)? else {
        return Ok(Loaded::default());
    };
    let text = std::fs::read_to_string(&file)
        .map_err(|e| ConfigError(format!("{}: {e}", file.display())))?;
    let config = parse(&file, &text)?;
    Ok(Loaded {
        file: Some(file),
        config,
    })
}

/// Reads `text`, the document of a file named `path`, as a [`Config`].
///
/// # Errors
///
/// A [`ConfigError`] naming the path and the accepted extensions, the position of a syntax
/// error, or the first key [`Config`] refuses (an unknown key, a value of the wrong kind).
pub fn parse(path: &Path, text: &str) -> Result<Config, ConfigError> {
    let at = |message: String| ConfigError(format!("{}: {message}", path.display()));
    let config = Config::from_value(&document(path, text)?).map_err(|e| at(e.to_string()))?;
    config.check().map_err(at)?;
    Ok(config)
}

/// The document of the file at `path`, as it is written, before it is a [`Config`].
///
/// # Errors
///
/// As [`load`], for a file that cannot be read or is not a document.
pub fn said(path: &Path) -> Result<Value, ConfigError> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("{}: {e}", path.display())))?;
    document(path, &text)
}

fn document(path: &Path, text: &str) -> Result<Value, ConfigError> {
    let at = |message: String| ConfigError(format!("{}: {message}", path.display()));
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !EXTENSIONS.contains(&extension.as_str()) {
        return Err(at(format!(
            "the extension must be one of {}",
            EXTENSIONS.join(", ")
        )));
    }
    let name = format!("areyto.{extension}");
    let value = formats()
        .map_err(|e| at(e.clone()))?
        .from_str(text, Options::new().name(&name))
        .map_err(|e| at(e.to_string()))?;
    Ok(value)
}

impl Config {
    /// Refuses what each section accepts alone but not together: `[database] path` with `location`, an unknown role
    /// or none, and a grant naming an unknown right or subject.
    ///
    /// # Errors
    ///
    /// Why, naming the keys or the role.
    pub fn check(&self) -> Result<(), String> {
        if self.database.path.is_some() && self.database.location.is_some() {
            return Err(
                "`[database] path` and `location` both name the catalog; keep one".to_string(),
            );
        }
        crate::roles::check(&self.server.roles)?;
        if self.access.sign_in_s == Some(0) {
            return Err("`[access] sign_in_s` is at least 1".to_string());
        }
        if self.access.sign_in_idle_s == Some(0) {
            return Err("`[access] sign_in_idle_s` is at least 1".to_string());
        }
        crate::gate::Gate::new(&self.access).map_err(|why| format!("`[access]` {why}"))?;
        self.access
            .matcher()
            .map_err(|why| format!("`[access]` {why}"))?;
        match &self.access.grants {
            Some(grants) => crate::access::check_grants(grants)
                .map_err(|why| format!("`[access] grants`: {why}")),
            None => Ok(()),
        }
    }
}

/// TOML and JSON over one value, `.cfg` choosing by its first line and then TOML.
fn formats() -> Result<&'static Formats<Value>, &'static String> {
    static FORMATS: OnceLock<Result<Formats<Value>, String>> = OnceLock::new();
    FORMATS
        .get_or_init(|| {
            let mut formats = Formats::new();
            guatiao_serde::anycfg::register(&mut formats, Presentation::default())
                .and_then(|()| formats.register_auto(["cfg"], text::toml::NAME))
                .map(|()| formats)
                .map_err(|e| e.to_string())
        })
        .as_ref()
}
