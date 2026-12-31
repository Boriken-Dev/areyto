# `areyto-server` — API header

Header-file-style reference for the `areyto-server` crate and its `areyto` binary: every public item with its
signature, contract and gotchas, and every HTTP route, so the server can be used without reading its source. It ships
inside the package and is self-contained. Development documentation lives with the source at
<https://github.com/Boriken-Dev/areyto>.

No features: the catalog's database is the one its location names. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-core`, `areyto-kit` (its `receiver`, `http` and `thumbnail`), Guatiao (with its loader),
`guatiao-serde`, `guatiao-intake`, coqui-access (`coqui-access`, `-acl`, `-claims`, `-key`, `-kit`,
`-ldap`, `-mtls`, `-password`, `-signin`), coqui-peer-tls and tokio-rustls (the listener), anycfg, axum 0.8,
tokio, clap, serde (query strings), serde_json (JSON through guatiao-serde's bridge, the worker's client) and
base64. No `unsafe`.

## The binary

```text
areyto [--config PATH] check                 # prints the file read, listen, tls, ldap (yes|no), state, catalog (password hidden),
                                             # roles; reads the TLS and directory files, asks the directory nothing
areyto [--config PATH] serve                 # `web`: prints `listening on http://ADDR` (https with TLS), then serves;
                                             # else prints `working on CATALOG as ID` and runs jobs until stopped
areyto [--config PATH] worker                # prints `working for URL as ID`, then claims and runs jobs until stopped
areyto [--config PATH] key NAME [--group G]  # makes a bearer key (`ck_…`) for a new account in the catalog; prints it once
areyto [--config PATH] key --rotate NAME     # a new key for the account NAME, its groups kept; prints it once
areyto [--config PATH] key --remove NAME     # removes the account NAME's key (and the account); prints nothing
areyto [--config PATH] accounts              # `NAME\tKIND\tGROUPS\tSTATE` a line: KIND key, password or certificate
                                             # (pins that cannot be used); STATE enabled, disabled or `cannot be used: WHY`
areyto [--config PATH] grant SUBJECT RIGHT…  # in the catalog; SUBJECT: group:<g> | account:<name> | person:<id> | any
areyto [--config PATH] password NAME [--group G]  # a password account; the password is one line of standard input
areyto [--config PATH] password --remove NAME     # removes the account NAME (a key's or a password's) and its sign-ins
areyto [--config PATH] certificate NAME --pin sha256:HEX   # pins a client certificate to an account of any kind
areyto [--config PATH] certificate --list [NAME]           # `NAME\tsha256:HEX`, one a line
areyto [--config PATH] certificate --waiting               # presented, pinned by nobody: `sha256:HEX\tADDRESS|unknown`
areyto [--config PATH] certificate --remove NAME [sha256:HEX]   # one pin, or all; ends the sign-ins made with it
areyto [--config PATH] records check         # the catalog's own tables as this build keeps them, else what is not and 1
areyto [--config PATH] records list          # providers' tables: `TABLE\tNAME\tVERSION\tGENERATION`, one a line
areyto [--config PATH] records drop TABLE    # by its name in the database or its record schema's name
```

Exit 0 on success, 1 with `areyto: <why>` on standard error. `key` and `grant` open the configured catalog (making
the state directory and a catalog file's folder) and write there; a name taken already is refused (`... is taken`),
`--rotate` and `--remove` of a name with no key (a password account's included) are refused ("there is no key named
`NAME`"), `--group` with either is refused by the parser, and `grant` is refused while `[access] grants` sets the
grants. `password` reads the password from standard input, never an argument (other users see those), ends it at
the line's end (`\n` or `\r\n`), refuses an empty one and a taken name, and prints nothing; `--remove` of an unknown
name is refused ("there is no account named `NAME`"). `certificate` takes exactly one of its four flags; it refuses an
unknown account, a pin another account holds, a fifth pin and a removal of what is not pinned. `records drop` of a table the catalog does not keep is refused
("there is no record table `TABLE`"); its rows and facet values go at once, the table when the catalog is next
opened. A rotated or removed key is refused by every process on the catalog from its next request. A fresh catalog
grants `group:admin` → `full`. The server writes no file but the catalog, `serve`'s lock beside a catalog file, and the
caches of the pictures and segments it made.
`serve` on a database that cannot be shared by several processes (`DbStore::listens()` false) holds `<file>.lock`
beside a catalog file, else `catalog.lock` in the state directory, while it runs; a second `serve` exits 1 with
"another areyto serves this catalog (...); its database does not support several processes at once". In-process
connections are not locked out. Where
the database listens `serve` opens one connection for the node, one for people and rights, one for the leader lease, one to
write events, and with `web` one to read them (plus a listener) and with `worker` one to run jobs. `docs/deploying.md` has the layouts.

## Configuration (`config`)

```rust
pub const FILE: &str = "areyto/areyto.cfg";   pub const VARIABLE: &str = "AREYTO_CONFIG";
pub const EXTENSIONS: [&str; 3] = ["cfg", "toml", "json"];
pub const LISTEN: &str = "127.0.0.1:8650";    pub const CATALOG: &str = "catalog.db";
pub struct Config { pub database: Database, pub server: Server, pub plugins: Plugins, pub convert: Convert, pub node: Node,
                    pub worker: Worker, pub access: Access }
pub struct Database { pub path: Option<String> /* in the state directory */, pub location: Option<String>,
                      pub password_file: Option<String> }
pub struct Server { pub listen: String, pub state_dir: Option<String>, pub public_url: Option<String>,
                    pub roles: Vec<String> /* ["web", "worker"] */, pub site: Option<String>,
                    pub tls: Option<Tls>, pub plays_days: u32 /* 365; 0 keeps no log of plays */ }
pub struct Tls { pub certificate: String, pub key: String }      // PEM files beside the configuration file
pub struct Access { pub grants: Option<Vec<access::Grant>>,     // `[access]`; `[[access.grants]]` subject, rights
                    pub sign_in_s: Option<u64>,                  // the most a sign-in lasts from when it is made
                    pub sign_in_idle_s: Option<u64>,             // it ends when unused for so long
                    pub trusted_proxies: Vec<String>, pub client_address_header: Option<String>,
                    pub certificate_header: Option<String>, pub certificate_verified: bool,
                    pub certificate_match: Vec<CertificateRule>,   // CertificateRule(pub MatchRule)
                    pub sign_in_rules: Option<Vec<gate::Rule>>,
                    pub throttle: Throttle,
                    pub ldap: Option<Map> }   // coqui-access-ldap's settings, read by `directory::open`
impl Access { pub fn sign_in_lasting(&self) -> signins::Lasting;   // { most: sign_in_s, idle: sign_in_idle_s }
              pub fn matcher(&self) -> Result<Option<Matcher>, String>; }   // `certificate_match` compiled; None: no rules
pub struct Throttle(pub coqui_access_kit::ThrottleLimits);       // `[access.throttle]`; ToValue, FromValue, Schema
impl Config { pub fn check(&self) -> Result<(), String>; }   // parse runs it
pub struct Plugins { pub path: Vec<String>, pub receivers: Vec<ReceiverAddresses> }
pub struct ReceiverAddresses { pub provider: String, pub addresses: Vec<String> }   // `[[plugins.receivers]]`
pub struct Convert { pub enabled: bool, pub at_once: Option<u32>, pub cache_mb: u64 }
pub struct Node { pub id: String /* default_node_id() */, pub devices: Vec<DeviceLimit>, pub interfaces: Vec<Interface>,
                  pub networks: Vec<String>, pub converters: Vec<String>, pub lease_s: u64 /* 60 */,
                  pub sources: Vec<NodeSource> }   // a worker's own; a server's are its catalog's
pub struct NodeSource { pub id: String, pub provider: String, pub settings: Value }
pub struct Worker { pub server: Option<String>, pub key_file: Option<String>, pub idle_s: Option<u64> /* 5 */ }
impl Node { pub fn identity(&self) -> areyto_core::nodes::Node; pub fn lease(&self) -> Duration /* >= 1 s */; }
pub fn default_node_id() -> String;   // /etc/hostname, HOSTNAME or COMPUTERNAME, lowercased; else "local"
pub struct Loaded { pub file: Option<PathBuf>, pub config: Config }
impl Loaded { pub fn state_dir(&self) -> PathBuf; pub fn database(&self) -> PathBuf;
              pub fn catalog(&self) -> Result<Location, ConfigError>; pub fn database_password(&self) -> Result<Option<String>, ConfigError>;
              pub fn tls(&self) -> Result<Option<tls::Tls>, ConfigError>;      // reads the files
              pub fn ldap(&self) -> Result<Option<LdapAccounts>, ConfigError>;   // reads the files, asks nothing
              pub fn worker_key_file(&self) -> Option<PathBuf>;
              pub fn site(&self) -> Option<PathBuf>;                              // `[server] site`, resolved
              pub fn plugin_path(&self, exe: &Path) -> Vec<PathBuf>; }
pub fn find(explicit: Option<&Path>) -> Result<Option<PathBuf>, ConfigError>;
pub fn load(explicit: Option<&Path>) -> Result<Loaded, ConfigError>;
pub fn parse(path: &Path, text: &str) -> Result<Config, ConfigError>;
pub fn said(path: &Path) -> Result<Value, ConfigError>;   // the file's document as written, before it is a `Config`
pub fn default_state_dir() -> PathBuf;
```

- Search: `explicit`, then `AREYTO_CONFIG` (set but empty is unset), then the user's file, then the system's; a named
  file that is missing is an error naming it; none found is `Loaded::default()`. The working directory is never
  searched.
- `.cfg` is TOML unless its first line is `#!json`; `.toml`/`.json` by extension; others refused listing
  `EXTENSIONS`. Every section and `Config` deny unknown keys; a refusal names the key or position, never a value.
- `public_url`: what the stream URLs handed to clients start with (behind a proxy, the proxy's); default the
  address it listens on.
- `plays_days`: how long each person's log of plays is kept; 0 keeps none, and the leader removes what there is.
  Every process sharing a catalog is given the same.
- `site`: a folder of static files (a web build of the app) served at every path outside `/api/`, its `index.html`
  answering a path it lacks; relative to the file's folder (`Loaded::site()`). Its answers carry a
  `Content-Security-Policy` that lets a page load only the node's own files and API (WebAssembly and inline styles
  allowed, for Flutter's engine, frames and media from the node itself, `blob:` media too); the API's carry none,
  but a book's section or member, which carries `api::units::POLICY`. Without it only the API answers.
- `[database]`: `path` (a file in the state directory; `database()`) or `location` (a coqui-db location; a relative
  file is taken from the configuration file's folder), never both (refused naming both); `catalog() ->
  Result<Location, ConfigError>` is `Location::file(database())` without a location, else the location read and made
  relative to the file's folder (a location that does not parse is a `ConfigError`). `password_file` (relative to the
  file's folder) is read and trimmed by `database_password()` and passed to the connection when the location names no
  password; an unreadable file is an error naming it. A location is shown only through `Location::redacted`.
- `[server] roles`: any of `roles::ALL` (`web`, `worker`); an unknown one is refused naming it and the known ones;
  none is refused.
- `[access] grants`: absent, the grants are the catalog's; present (an empty list too), they are the grants, and
  `Access::grant` and `areyto grant` refuse. `Config::check` refuses an unknown right or alias, a bad subject or a
  grant naming no right, by name; an unknown key in a grant is refused like any other.
- `[access] sign_in_s` and `sign_in_idle_s`: how long a sign-in lasts from when it is made, and unused; with both,
  whichever comes first; with neither, `signins::SIGN_IN_LASTS` (12 h) from when it is made; 0 is refused ("at least
  1"). A lower `sign_in_s` shortens the sign-ins already given out too.
- Schema marks, for a host that shows settings with their secrets hidden: `Database::location`, `Worker::server` and
  `NodeSource::provider` (and `node::SourceSetting::provider`) are `x-destination`, `Database::password_file` and
  `Worker::key_file` `x-secret-name`, and `NodeSource::id` `x-identity`, since a source's settings may hold a secret.
- `[server] tls`: HTTPS on `listen`, which then answers no plain HTTP. A key file others than its owner can open is
  refused on Unix (Windows modes are not checked); an error names `[server] tls` and the file. Read once, at the start.
- `[access] trusted_proxies` (addresses, networks; everyone is refused), `client_address_header` (`x-forwarded-for`),
  `certificate_header` (none: nobody signs in with a certificate; the proxy must delete it from what clients send),
  `certificate_verified` (false: whether the proxy checks the certificate against an authority; a certificate matched
  by a name in it needs it, a pinned fingerprint does not). They are coqui-access-claims' `ProxyTrust` (`trusted`,
  `address_header`, `certificate_header`, `certificate_verified`) under areyto's names, and a refusal names areyto's.
- `[[access.certificate_match]]` (none): coqui-access-kit's `MatchRule`s (`by` `name`, `id` or `filter`; `template`,
  `domain`, `issuer`) matching a certificate no account has pinned to one of the directory's accounts. Refused without
  `certificate_header`, `certificate_verified = true` and `[access.ldap]`, by `email` (the directory answers none), and by
  `filter` without `allow_filter_lookups`. `Access::with_certificate_match(Matcher)`; judged `Judged::Named(Who)`, a
  sign-in of `Proof::Named(fingerprint)`, which ends when no rules are configured any more.
- `[[access.sign_in_rules]]`: `allow` (`password`, `certificate`, each alone), `networks`, `subjects`, `purposes`; see
  `gate`. `[access.throttle]`: coqui-access-kit's `ThrottleLimits`, every key optional and taking the kit's default
  (`window_s` 900, `per_account` 5, `per_address` 10, `per_network` 50, `per_account_all` 100, `per_device` 5,
  `per_unknown` 100, `slow_after` 4, `slow_s` 2, `slow_most_s` 30, `refusal_s` 2, `per_person` 5, `per_person_day` 20,
  `day_s` 86400, `held_most` 64, `records_most` 10000); a key it lacks is refused by name. `Config::check` refuses what
  either will not take, naming the key.
- `[access.ldap]`: a directory asked about names no account in the catalog has; its keys are coqui-access-ldap's
  `LdapAccountsConfig` (`url`, `base`, `bind`, `bind_method`, `user_filter`, `nested_groups`, `timeout_seconds`, ...),
  and a key it lacks is refused by name. Its `ca_file`, `client_cert` and `client_key` are taken from the file's
  folder. The search account's password is never written there: `bind_password_file` names a file holding it, refused
  like a key file when others can open it, and `bind_password` is refused. `bind_method = "gssapi"` (Kerberos as the
  process: `KRB5_CLIENT_KTNAME`, `KRB5CCNAME`) needs a build with `--features coqui-access-ldap/gssapi`; without it
  the provider refuses it. `ldap://` is refused without `start_tls` unless the host is this machine.
- Relative paths are taken from the file's folder. `plugin_path` with none configured: `exe`'s folder, and its
  `plugins` folder when it exists. Default state directory: `$XDG_DATA_HOME`/`~/.local/share` or `%LOCALAPPDATA%`,
  then `areyto`.

## Plugins (`plugins`)

```rust
pub const KIND_PREFIXES: [&str; 3] = ["areyto_", "coqui_", "cibucan_"];
pub struct PluginHost;
impl PluginHost {
    pub fn scan(path: &[PathBuf]) -> PluginHost;
    pub fn with_receiver_addresses(self, addresses: Vec<config::ReceiverAddresses>) -> Self;
    pub fn summary(&self) -> &ScanSummary;              // searched, loaded, skipped, failed (FileOutcome { file, detail })
    pub fn providers(&self) -> Vec<PluginProvider>;     // { id, name, library, kinds, unavailable, off, configured }
    pub fn provider_schema(&self, id: &str) -> Option<(Option<Value>, Option<Map>)>;
    pub fn build<K: ?Sized + Kind>(&self, id: &str, settings: Option<&Value>) -> Result<Arc<K>, PluginError>;
    pub fn assemble(&self, settings: &BTreeMap<String, Value>) -> Assembled;
    pub fn refused(&self, id: &str, settings: &Value) -> Option<String>;   // why `assemble` would not build it
    pub fn register_local(&mut self, name: &str,
                          library: fn(Host) -> Option<LibraryParts>) -> Result<(), String>;   // `local_providers!`'s
}
pub enum PluginError { NotFound(String), WrongKind(String), Unavailable(String), Off(String) }
pub struct Assembled { pub providers: Providers, pub tiles: Vec<(String, Arc<dyn Tiles>)>,
                       pub vocabularies: Vec<(String, Arc<dyn Vocabulary>)>, pub notices: Vec<String>,
                       pub off: BTreeMap<String, String>, pub engines: Vec<BuiltEngine>,
                       pub outputs: Vec<(OutputInfo, Arc<dyn Output>)>,      // `areyto_output`, described when built
                       pub outlets: Vec<(OutletInfo, Arc<dyn cibucan::Outlet>)> }   // `cibucan_outlet`, likewise
pub struct BuiltEngine { pub id: String, pub settings: Option<Value>, pub step: Arc<dyn cibucan::Step> }
```

- One registry for the life of the process; a library is mapped only when it declares a kind starting with one of
  `KIND_PREFIXES`; libraries are never unmapped. A copy of a loaded library under another name is in `skipped`.
- `build`: a provider with a settings type is built from `settings` (an empty map when `None`), else its own instance.
  One that refuses its settings with `areyto_api::error::off` (`enabled = false`) is `Off`, not `Unavailable`.
- `assemble` builds content types, metadata, enrichers, the geocoder, play targets, converters, tiles and
  vocabularies (not sources); a provider that cannot be built is a notice `<id>: <why>`, one turned off by its
  settings goes in `off` with no notice (so `Node::kept_provider` takes such settings). `refused(id, settings)` is that
  notice for one provider, building no other. The core files each under
  the id it describes (`pcap`, `replay`), not its provider id (`areyto_content_pcap`). `tiles` are ordered: those
  built from a settings record first, then those whose `describe` says `offline`, each group in registry order; the
  app draws the first, so a file someone set up comes before a service that works with no settings.
- `engines` are the `cibucan_converter` providers, built and not yet asked what they do (that may take seconds).
- `outputs` and `outlets` are built with the rest; each is asked to describe itself once, then. Outputs are lent the
  engines' steps (`cibucan_step`) and the outlets' descriptions. The node logs each output that needs an outlet
  when none is loaded. Engines are probed when the making service is enabled, whatever the roles: a person plays through
  the web role, a job asks its forms through the worker's.

## Bytes for provider outputs

The node lends opened streams, seeks and reopens sources through the read-ahead reader, and
keeps provider data and pieces in bounded caches. Providers decide what they offer and how
to make their pieces using the loaded engines and outlets.


## Who asks, and how they may sign in (`tls`, `caller`, `gate`, `directory`)

```rust
pub mod tls { pub struct Tls; impl Tls { pub fn read(certificate: &Path, key: &Path) -> Result<Tls, String>; }
              pub fn read_private(&Path) -> Result<String, String>;   // refused when others can open it (Unix)
              pub const HANDSHAKE: Duration /* 10 s */; pub const HANDSHAKES: usize /* 512 at once */; }
pub mod caller {
    pub struct Peer(pub SocketAddr);                      // the TCP peer, as `ConnectInfo`
    pub use coqui_access_claims::forwarded::{Forwarded, Presented, Proxies};
    pub fn proxies(trusted: &[String], address_header: Option<&str>, certificate_header: Option<&str>,
                   certificate_verified: bool) -> Result<Proxies, String>;
    pub fn nobody() -> Proxies;                           // trusting no peer
    pub fn caller(proxies: &Proxies, peer: Option<IpAddr>, headers: &HeaderMap) -> Caller;
    pub struct Caller { pub address: Option<IpAddr>, pub certificate: Forwarded }   // an extractor
    pub const ADDRESS_HEADER: &str;                       // "x-forwarded-for"
}
pub mod gate {
    pub const INSIDE: [&str; 3] = ["10.0.0.0/8", "127.0.0.0/8", "::1"];   pub const METHODS: [&str; 2];
    pub struct Rule { pub allow: Vec<String>, pub networks: Vec<String>, pub subjects: Vec<String>,
                      pub purposes: Option<Vec<String>> }
    pub const DEVICE_LASTS: Duration;   // 90 days: a known device's mark
    pub struct Gate;   // Default: no proxy, the default rules and limits, counted in process under no key
    impl Gate { pub fn new(&config::Access) -> Result<Gate, String>; pub fn proxies(&self) -> &Proxies;
                pub fn over(self, names: &[u8], devices: &[u8], tries: Option<Arc<dyn Table<Tries>>>)
                    -> Result<Gate, String>;                     // keys of 32 bytes or more
                pub fn throttle(&self) -> &coqui_access_kit::Throttle;
                pub fn known(&self, mark: &str, name: &str, generation: u64) -> Option<Device>;
                pub fn mark(&self, name: &str, generation: u64) -> Option<String>;   // None before `over`
                pub fn offered(&self, purpose: &str, address: Option<IpAddr>)
                    -> coqui_access_signin::Offered;             // the first step, nobody named yet
                pub fn offers(&self, purpose: &str, address: Option<IpAddr>) -> Vec<String>;   // its methods
                pub fn allows(&self, purpose: &str, method: &str, address: Option<IpAddr>, who: &Who) -> bool; }
}
pub mod directory { pub const PASSWORD_FILE: &str;   // "bind_password_file"
                    pub fn open(settings: &Map, resolve: impl Fn(&str) -> PathBuf)
                        -> Result<LdapAccounts, String>; }   // `[access.ldap]`; asks the directory nothing
```

- The headers are read by coqui-access-claims' `forwarded`, each value as its bytes. A peer that is no trusted proxy is
  the client, its headers ignored. Behind one, the client is the last hop that is no trusted proxy, a port after it
  left out; a list missing, malformed or all proxies is an unknown address (`None`), which is in no network. With
  `address_header` `forwarded` the hops are the RFC 7239 header's `for`. The certificate header holds base64
  DER (comma separated, the client's first) or PEM, plain, folded or percent-encoded (nginx's
  `$ssl_client_escaped_cert`), told apart by its content; the chain is `Unreadable` past eight certificates or 16 KiB,
  when any certificate in it does not parse, or when the header came twice. `Presented::verified` is
  `certificate_verified`.
- Rules without `[[access.sign_in_rules]]`: inside `INSIDE` a password or a certificate, elsewhere a certificate, and
  `enrol` with a password inside. The first rule that applies decides; none is nobody. `certificate` is never offered or
  allowed while no proxy forwards one.
- The throttle is coqui-access-kit's, asked before any account or directory: a password try is `Subject::Account`
  (the name typed), a certificate's `Subject::Certificate`, counted apart. A try counts as a failure until the judge
  answers; one that could not find out (`unavailable`) is `not_judged` and counts nothing. `Node::set_gate` calls
  `over` with two keys derived from the catalog's ticket key (`Tickets::derived`, domains `areyto/throttle` and
  `areyto/devices`), so names are kept as keyed digests and marks are the catalog's, and with `Access::tries()`: where
  the catalog's database lets several processes share it (`DbStore::listens`) they count on its table (kind
  `throttle`), else each process counts its own. A bearer key is no sign-in and is never counted.
- **Known devices.** A full sign-in (password or certificate) answers `device`, a mark of the device it came from for
  the account at its generation, and with `?cookie=true` sets it as the cookie `__Host-areyto-device` (`Secure;
  HttpOnly; SameSite=Strict; Path=/`, 90 days). A later password sign-in presenting it (the body's `device`, else the
  cookie) counts against `per_device` alone, so guessers elsewhere that hold the account (`per_account_all`) lock it
  from nobody who signed in there before. A mark of another account, of an older generation, or past 90 days is
  nobody's.

## Roles (`roles`)

```rust
pub const WEB: &str = "web";   pub const WORKER: &str = "worker";   pub const ALL: [&str; 2];
pub fn check(roles: &[String]) -> Result<(), String>;
pub fn has(roles: &[String], role: &str) -> bool;
pub fn work(node: Arc<Node>, store: DbStore, idle: Duration) -> Result<(), String>;             // thread `areyto-worker`
pub fn look_up(node: Arc<Node>, store: DbStore, idle: Duration) -> Result<(), String>;          // thread `areyto-lookups`
pub fn follow_settings(node: Arc<Node>, every: Duration) -> Result<(), String>;                  // thread `areyto-settings`
```

- `work`: on its own connection, `node.refresh()`, then `node.scheduler().run(store, providers, idle_hours)`, the
  last true in the compute profile's idle hours (UTC), then sleeps the `idle` argument (`[worker] idle_s`,
  default 5 s); forever. Errors are logged.
- `follow_settings`: `node.refresh()` every `every`; `serve` runs it (every 2 s) in a `web` process on a database that listens.
- `schedule::scan_due(&Node) -> Result<Vec<String>, ApiError>` scans, on the calling thread and as tasks, each library whose
  `scan_every_s` has passed since its last scan ended (setting `family::SCANNED`, seconds, whoever asked for the scan),
  while the node leads; one with no scan on record is counted from that look. `keep_scanning(node, every)` does so on a
  thread; `serve` looks every minute.
- A process without `worker` still scans: items are entered and jobs queued, none run (`Node::works`).

## Events across processes (`events`)

```rust
pub const KEPT: Duration;          // 1 h: events older are pruned
pub const PRUNED_EVERY: Duration;  // 10 min
pub fn audience_text(&Audience) -> String;   // "everyone" | "managers" | "owner:<person>"
pub fn audience_of(&str) -> Option<Audience>;
pub struct Feed;   // a connection of its own that keeps events
impl Feed { pub fn new(store: DbStore) -> Feed;
            pub fn publish(&self, audience: &Audience, event: &Happening) -> Result<i64, String>; }
pub fn share(node: &Arc<Node>, writer: DbStore, reader: Option<DbStore>) -> Result<(), String>;
```

- `serve` calls `share` where the database listens only (`reader` with `web`): `Node::send` then keeps each event through the feed
  (`DbStore::put_event`, the event in the wire encoding, which announces `areyto_events` with the id in the same
  transaction) and delivers nothing itself. The reader's thread (`areyto-events`) listens first, reads the last id,
  then delivers each announced row's value once, in the order heard, with `seq` = the row's id; on `Reconnected`/`Lagged` it reads every row above the last
  it delivered. Ids from other schemas on the channel are read and ignored. It prunes rows older than `KEPT`.
- Where the database does not listen nothing is shared: events are numbered from 1 in process, as before.

## People and rights (`access`)

```rust
pub mod rights { LIST, VIEW, VIEW_SENSITIVE, PLAY, CAST, STREAM, SHARE, REPLAY, EXPORT, DOWNLOAD, EDIT_METADATA,
                 CLASSIFY, REPLICATE, MANAGE, NODE_WORK: &str; READ ("list, view, play"), FULL: &str;
                 ALL: [&str; 15];
                 pub fn schema() -> &'static RightsSchema; }
pub struct Who { pub person: String, pub name: String, pub groups: Vec<String> }
pub struct Grant { pub subject: String, pub rights: Vec<String> }   // ToValue, FromValue, Schema; deny unknown keys
pub struct AccessError(pub String);
pub struct Account { pub name: String, pub kind: String, pub groups: Vec<String>, pub disabled: bool,
                     pub unreadable_reason: Option<String> }   // ToValue
pub mod kinds { KEY = "key", PASSWORD = "password", CERTIFICATE = "certificate",
                CERTIFICATE_WAITING = "certificate_waiting", GRANT = "grant", GENERATION = "generation",
                TRIES = "throttle", SIGN_IN = "sign_in", SIGN_IN_NOTE = "sign_in_note": &str; }
pub fn check_grants(grants: &[Grant]) -> Result<(), String>;
pub struct Access;   // Send + Sync; Debug shows no secret
impl Access {
    pub fn open(store: DbStore, configured: Option<&[Grant]>) -> Result<Access, AccessError>;
    pub fn in_memory() -> Access;   // its own catalog in memory
    pub fn with_directory(self, LdapAccounts) -> Access;   // asked about names no account here has
    pub fn add_key(&self, name: &str, groups: &[&str]) -> Result<String, AccessError>;   // the key, once
    pub fn add_password(&self, name: &str, password: &str, groups: &[&str]) -> Result<(), AccessError>;
    pub fn remove(&self, name: &str) -> Result<bool, AccessError>;   // a key's or a password account's
    pub fn remove_key(&self, name: &str) -> Result<bool, AccessError>;   // a key's account only
    pub fn accounts(&self) -> Result<Vec<Account>, AccessError>;   // key and password accounts, and unusable pins
    pub fn generation(&self, name: &str) -> Result<Option<u64>, AccessError>;
    pub fn generation_made(&self, name: &str) -> Result<u64, AccessError>;   // a random first one when none
    pub fn end_sign_ins(&self, name: &str) -> Result<(), AccessError>;      // raises it; keys untouched
    pub fn sign_in_tables(&self) -> (DbTable<SessionRecord>, DbTable<signins::Note>);   // kinds SIGN_IN, SIGN_IN_NOTE
    pub fn of_directory(person: &str) -> bool;                              // a distinguished name: the directory's
    pub fn tries(&self) -> Option<Arc<dyn Table<Tries>>>;   // Some where several processes share the catalog
    pub fn rotate_key(&self, name: &str) -> Result<Option<String>, AccessError>;   // the new key, once; None: no key
    pub fn by_key(&self, key: &str) -> Result<Option<Who>, AccessError>;
    pub fn by_password(&self, name: &str, password: &str) -> Result<Option<Who>, AccessError>;
    pub fn by_person(&self, person: &str) -> Result<Option<Who>, AccessError>;   // any account by id; None once
                                                                                 // removed or disabled
    pub fn by_name(&self, name: &str) -> Result<Option<Who>, AccessError>;
    pub fn by_certificate(&self, &Presented, address: Option<IpAddr>) -> Result<Judged, AccessError>;
    pub fn pin(&self, name: &str, fingerprint: &str) -> Result<Pinned, PinError>;   // pin_to(&Who, ..) when known
    pub fn unpin(&self, name: &str, fingerprint: Option<&str>) -> Result<bool, PinError>;   // unpin_own(person, ..)
    pub fn pins(&self, name: Option<&str>) -> Result<Vec<Pinned>, AccessError>;   // pins_of(person): fingerprints
    pub fn holds_certificate(&self, person: &str, fingerprint: &str) -> Result<bool, AccessError>;
    pub fn waiting(&self) -> Result<Vec<coqui_access::Waiting>, AccessError>;   // { shown, peer, seen_unix }
    pub fn grants_configured(&self) -> bool;
    pub fn grant(&self, subject: &str, rights: &[&str]) -> Result<(), AccessError>;   // merges per subject
    pub fn grants(&self) -> Vec<Grant>;   // the configured ones in order, else the catalog's by subject
    pub fn rights(&self, who: &Who) -> Vec<String>;   // in ALL order; empty when the check fails
    pub fn allows(&self, who: &Who, right: &str) -> bool;
    pub fn with_certificate_match(self, Matcher) -> Access;   // judges a certificate no account pinned
    pub fn matches_certificates(&self) -> bool;               // whether any rule is set
    pub fn account_kept(&self, name: &str) -> Result<Option<(&'static str, String)>, AccessError>;   // (kind, id) of a key's or a password account
    pub fn change(&self, name: &str, change: &Change<'_>) -> Result<bool, AccessError>;   // whether there was one
    pub fn set_grant(&self, subject: &str, rights: &[&str]) -> Result<(), AccessError>;   // in place of the grant; none ends it
    pub fn allows_with(&self, who: &Who, right: &str, subject: &str, rights: &[&str]) -> Result<bool, AccessError>;   // as if `subject`'s grant were `rights`
    pub fn rights_said() -> impl Iterator<Item = (&'static str, &'static str)>;   // each right of ALL with ABOUT's words
}
pub struct Change<'a> { pub groups: Option<&'a [String]>, pub disabled: Option<bool>, pub password: Option<&'a str> }   // Default; what is not said stays
pub const ABOUT: [&str; 15];   // what each right of `rights::ALL` allows, in that order
```

- `Judged::{Expired, Unpinned, Account(Who)}`; `Pinned { name, fingerprint }`; `PinError::{NoAccount, NotAFingerprint,
  Refused, Failed}`. A pin record carries its account's id: an account removed takes its pins with it, and one made again
  under the name inherits none even when a record was left behind. Four pins an account, one account a certificate;
  outside its dates a certificate is `Expired` before any pin is looked for. An unpinned one waits: 16 places, one per
  address, a week (`WAITS`), the full list taking no more.
- A directory's person has their distinguished name as id. A name a key or password account here holds is never asked of
  the directory, and a directory's person of that name is refused. `by_person` asks it again (lookups are kept 5 s).
- `open` keeps everything in the catalog `store` connects to, on that connection alone (`DbStore::into_people`), in
  coqui-access-kit's tables (`coqui_access_kit::db`): coqui-access-key's `KeyRecord`s under kind `key`,
  coqui-access-password's `AccountRecord`s under `password`, both keyed by account name, the pins under `certificate`,
  and grants under `grant`, keyed by subject; each is its Guatiao value, with whose it is (`account`). Each use asks
  the kind's revision (one small read) and rereads the records only when it moved, so a key, a removal or a grant made
  by any process on the catalog counts at once. Every change is one write transaction of the kit's.
- A name is one account across keys and passwords: `add_key` and `add_password` put with `PutIntent::Create`, and are
  refused ("the account name `<name>` is taken") inside the transaction that would write the account when either kind
  holds the name (the tables are `apart_from` each other), so of processes making one name at once exactly one
  succeeds and an existing account is never re-keyed or given a new password.
- `remove` and `remove_key` take everything of the account at once (`AccessTables::remove_account` with its name and
  id): its key or password, its pins, its sign-ins and their notes, the grants naming it (`account:<name>`,
  `person:<id>`), and its sign-in generation. One made again under the name holds nothing of it.
- **Certificate pins name their owner** (the account's id). `Access::open` first claims every pin that names none for
  its own record's id (`accounts()`, then `put { name, owner, claim: true }`; a gone or already claimed one is passed
  over, so a second process opening at once changes nothing), then a pin that names none opens nothing (`owned_only`),
  and `by_certificate` takes the pin's account only when the owner its verdict names is that account's id. `pin_to`
  writes the owner.
- **Sign-in generations.** Each account's, kept under its name trimmed and lower-cased (as a device's mark compares
  it; `Ana` and `ana` share one), starts at random the first time it is asked for (`generation_made`), and rises by
  `end_sign_ins`: what signing out everywhere does, and what a password change will. Every device's mark names the
  generation it was made for: once it rises, the mark is nobody's, in every process
  on the catalog. Signing out everywhere also ends the account's sessions (`SignIns::end_all`). Removing an account removes it; one made again starts at another random one.
- Without `configured`, a catalog's grants start with `group:admin` → `full`, written only while its grants were
  never written (so once per catalog, whoever opens first). With it, those are the grants: `grant` is refused
  ("the grants are set by `[access] grants` in areyto.cfg; change them there") and the catalog's are neither read nor seeded.
- `rotate_key` is coqui-access-key's `put` of the name alone with `PutIntent::Change` (another key, the id, groups,
  `disabled` and expiry kept), refused inside its transaction when the kind holds no such key, so it never makes an
  account; `remove_key` is `false` for a name with no key.
  A password account of the name is left alone by `rotate_key`, and by `remove_key` except where the two share it,
  which closes both.
- An unknown right or subject is refused by name. An account that cannot be used is there and refused, never absent:
  one whose record is damaged, one sharing an id, a key or a pin with another of its kind (coqui-access sets both
  aside), and a key account and a password account sharing a name or an id (areyto closes both; only writing past
  `add_key` and `add_password` makes such a pair). Its name is taken, never asked of the directory, and `by_password`
  and `by_key` of it are `Ok(None)`; `by_key`, `by_person`, `by_certificate` and `holds_certificate` refuse while such
  a record of their kind is held and none that can be used answers (any of them may be it), and `by_name` of it is an
  error. Each such refusal is logged.
- `accounts` lists, by name then kind, every key and password account and every certificate pin that cannot be used,
  with why (`unreadable_reason`, never a secret; no groups for a damaged record). A directory's are not listed.
  `remove` and `remove_key` take both records of a shared name.
  A table that cannot be read at all is an error ("could not find out"), never a refusal. Grants that cannot be read
  grant nothing. No error or `Debug` holds a key, password or hash.

## The node, tickets and errors (`node`, `tickets`, `error`, `forms`)

- `Node::new(store, host, access)` builds the providers at once; `rebuild() -> Result<(), ApiError>` again after
  settings change, one at a time; a read failure keeps the providers last built. Sources come from
  `family::SOURCE` records (`SourceSetting { provider, settings, values }`, `values` a list of
  `areyto_core::library::SourceValue { facet, value }`, empty when absent, put in `Providers::said`), provider
  settings from `family::PROVIDER`.
  Families: `LIBRARY`, `SOURCE`, `PROVIDER`, `PLAY_PROFILE` (by account id; else `PlayProfile::default()`), `SCANNED`, `REPORT`.
- `kept_source(id, given)` answers the setting to store: a secret left as `settings::HIDDEN` (`"[redacted]"`) is the
  stored one's, and it refuses one nothing is stored for or whose destination (the provider too) changed, an unknown
  provider, a key or a value its schema does not take, and settings it will not build. `kept_provider(id, given)` the
  same for a provider's own settings (`NotFound` for an unknown one). `shown_sources()` and `shown_provider(id)` are the
  stored ones with every secret hidden, and whatever no schema describes. `check_library` refuses an unknown source or
  content type; `libraries_using(source)`. `store()` locks the node's
  catalog connection; `set_scan_store(DbStore)` gives scans one of their own, as `serve` does, so requests are
  answered while one runs.
- `set_roles(&[String])` / `roles()` (default both) and `works()` (holds `worker`): a scan runs its jobs only when the
  process works. `refresh() -> Result<bool, ApiError>` rebuilds the providers only when the provider and source
  records differ from those last built from (another process changed them); `rebuild()` always.
- `set_identity(node, lease)` / `identity()`: this node as the catalog records it (from `[node]`, default the host's name, 60 s);
  `scheduler()` a `Scheduler` with the compute profile, that identity and lease, as every scan's jobs run, its forms
  made by this node (below). Each time the providers are built, blocked jobs are queued again (`jobs::reconsider`).
  `set_leader(until)`/`is_leader()`: whether it holds the `leader` lease, true only until two thirds of the lease
  after the try that won it; `serve` keeps it on a connection of its own, tried every third of the lease, and while it
  holds it forgets or hides the `temporary` items whose end passed (`areyto_core::visibility::sweep`). `try_store()` the catalog unless someone holds it now. `serve` records the node
  (`put_node`) before it listens.
- `base()` is where the node reaches itself (loopback for a wildcard bind): play targets' inputs. `public_base()`
  is `set_public_url`'s, else `set_served`'s, else `base()`: the URLs handed to clients.
- `send(Audience, &Happening)` numbers an event (`seq`, from 1) and sends it; `Audience::{Everyone, Owner(person),
  Managers}`, `hears(person, rights)`: an owner's events reach the owner and `manage` holders. After
  `share_events(Feed)` (once) it keeps the event in the catalog instead, and every web process delivers it with its
  catalog id as `seq`; a failure to keep it is logged. `Happening` (`ToValue`, tagged by `type`): `ItemAdded { item }`
  (`item.added`), `ItemChanged { item }`, `ItemLeft { item }` (`item.left`, only as the relay says an `item.changed`
  to one who does not see the item), `TaskDone { task, state }`, `PlayState { session, item, state, age_ms }`,
  `PlayProgress { session, item, done, of }`, `PlayEnded { session, item }`, `PlayFailed { session, item, reason }`,
  `Lagged { missed }`. An event reaches the listeners as `Event { seq, audience, text, item, left }`, `text` its JSON
  rendered once with `seq` for every client, `left` the `item.left` an `item.changed` becomes; the node holds 4096 for
  its listeners.
- Sessions are `Kept { owner, item, grants, session }` under a random id (`new_id()`, 32 hex digits).
  `session_states(person, manages)` answers the ones the person may see and forgets an ended or failed one after
  answering it; `stop_session(id, person, manages)` sends `cancel`, drops it and revokes its ticket.
- Tasks: `task_started(id, kind, about: Map)`, `task_finished(id, Ok(report: Value) | Err(why))` (sends
  `task.done` to managers), `task(id) -> Option<Task>`; `Task { task, kind, state, about (flattened), report, error }`
  (`ToValue`); the last `TASKS_KEPT` (256) finished ones are kept. `scanning()` holds scans to one; a scan reads its library
  again once it holds it, so one that waited while the library went, or lost a source, scans none of it back, and
  says each source's values again as it ends when the providers were rebuilt meanwhile. `scan_running(library)`: a
  scan of it started here and not ended, waiting included.
- `Tickets` (`node.tickets`): coqui-access-kit's signed tickets (`ticket::Tickets`, domain `areyto/ticket`), whose scope
  is the item (a job's form: `form:<digest of the item and the format>`, which opens that alone) and whose holder is `Holder::Session(id)` (`s:<id>`) or, for one asked with a key, `Holder::Person(id)`
  (`p:<id>`), readable by whoever has the ticket. The key is 64 random hex digits, the text itself the key, in the setting
  `tickets::SECRET`/`tickets::KEY` (`secret`/`tickets`), made by the first `issue` on the catalog (`Store::add_setting`:
  the first writer wins, everyone rereads) and never answered by a route or logged. `issue(&mut dyn Store, item, &Holder,
  lasts) -> Result<String, String>`; `check(&dyn Store, ticket, item) -> Option<(Holder, until_ms)>` answers only one
  signed for that item, unexpired by this host's clock (or `set_clock`'s) and not revoked; `revoke(&mut dyn Store, ticket,
  item) -> Result<(), String>` records its name and expiry in the family `tickets::REVOKED` (`ticket_revoked`), which
  every process checks, and forgets those of expired tickets; `lasts()`/`set_lasts` (`tickets::LASTS`, an hour).
  `Node::issue_ticket(item, person, Option<&SignIn>, running: Option<Duration>) -> Result<(String, Duration), ApiError>`
  lasts `node::ticket_lasts(base, running, sign_in, now)`: the running time twice over and `base` (`Tickets::lasts()`)
  more, `base` alone for an item with none, never past `SignIn::until`; under a sign-in its session holds it.
  `check_ticket(ticket, item) -> Result<Option<Ticket { item, person, session, until_ms }>, ApiError>` also wants the
  session to stand (`SignIns::standing`, the node's own word), whose account `person` is, and counts the read as the
  session's use; one issued without a sign-in ends with the account (`Access::by_person`); `tickets.left(&Ticket) -> Duration`. `revoke_ticket(ticket, item)` logs a failure. All lock the node's
  catalog for them.
- Sign-ins are sessions (`signins`, `node.sign_ins: SignIns`): coqui-access-kit's `Sessions` over the people's
  records (kind `sign_in`), a token `<id>.<secret>` of which the catalog keeps the id and a digest. `SignIns::new(Arc<Access>)`;
  `set_lasting(Lasting { most, idle })` (`serve` sets `[access]`'s; neither is `SIGN_IN_LASTS`, 12 h, from when it is
  made); `set_clock(Clock)`/`clock()` (`Clock = Arc<dyn Fn() -> i64 + Send + Sync>`, seconds; `Node::set_clock` sets
  the tickets' too, `Node::now()`). `make(&Made { who, proof, certificate_until, page, agent, from }) -> Result<(token,
  SignIn), ApiError>` issues one (`page`: a browser's, counted apart from programs, 20 each a person) and its `Note
  { session, person, made_from, used_from, used_unix, certificate_until }` (kind `sign_in_note`); `check(token)` and
  `standing(id)` (only for an id the node itself signed) read, never write: `Option<(StandingSession, Option<Note>)>`,
  the note read for a certificate's alone; `sign_in(&standing, note) -> Option<SignIn { person, proof, session, left,
  until }>`, `None` past the certificate's end; `used(&standing, from)` leaves its `touch` (when `is_due`) and its
  address (every `USE_NOTED`, 5 min) to the node's thread; `settle()` waits for that thread. `end(token)`,
  `end_id(person, id)`, `end_all(person, keep: Option<&str>)`, `list(person) -> Vec<Listed { id, device, made_from,
  used_from, made_unix, used_unix, by, ends_unix }>` (latest used first). `who(person) -> Result<Option<Who>,
  ApiError>`: an account here read each time; the directory's asked again by its id at most every `RECHECK` (15 min),
  off the request once this process holds an answer, standing on it for `SILENT_MOST` (24 h) since it last answered,
  then 503 `unavailable`; disabled or gone, every session of it ends. `answered(&Who)` keeps a sign-in's fresh answer.
  `device_of(Option<&str>) -> String` names a `User-Agent` in words of its own list ("Chrome on Windows", "Unknown
  device"). `Proof::{Password, Certificate(fingerprint), Named(fingerprint)}` (`node` re-exports `Proof`, `SignIn`, `SIGN_IN_LASTS`).
- `Tickets::derived(store, domain) -> Result<[u8; 32], String>` is a key of the domain's own under the
  catalog's.
- `set_output_dir(state: &Path, &config::Convert) -> io::Result<()>`: where what outputs make and remember is kept,
  and how many makings run at once; the first call wins, and builds the providers again so that the
  engines are asked. A node without it offers nothing in pieces and keeps nothing an output
  remembers. `serve` calls it with the `web` or the `worker` role.
- `set_artwork_dir(&Path)`/`artwork_dir() -> Option<PathBuf>`: where items' pictures are kept (the first set wins;
  `serve` sets `<state>/artwork`).
- `set_gate(Gate) -> Result<(), String>`/`gate()`: how requests are judged; `set_gate` keys the gate (`Gate::over`). `set_served(url)`: a TLS listener's URL. `public_origin()`:
  `set_public_url`'s scheme, host and port, as an `Origin` header has them.
- `Node::with_session(id, person, manages, |&mut dyn PlaySession| ..) -> Option<R>`: the session, its owner's or
  any with `manage`, used under the sessions' lock; `None` when there is none the person may use.
- `ApiError::{BadRequest, Unauthorized, Forbidden(right), NotFound, NotAcceptable, Conflict,
  UnsupportedMediaType(media), Provider, Busy(seconds), Unavailable, Internal}` → 400, 401, 403, 404, 406, 409, 415, 502, 503, 503, 500,
  answered as a
  `Refusal { error, code, right, supported }` (`ToValue`; `right` on 403, `supported` (the media types) on 406 and
  415; `WWW-Authenticate: Bearer` on 401) in the negotiated format; `code()` is `bad_request`, `unauthorized`,
  `forbidden`, `not_found`, `not_acceptable`, `conflict`, `unsupported_media_type`, `provider_failed`, `busy` (with
  `Retry-After`), `unavailable`, `internal`. `Unavailable` is "could not find out": the accounts, the pins or the directory could not be asked while
  judging who asks (a sign-in, a key, a sign-in's token), logged; it is never a refusal and counts no try.
  Of signing in: `NoCertificate`, `Unpinned`, `Expired` (401 `no_certificate`, `unpinned`, `expired`),
  `NotOffered(method)`, `ForeignOrigin` (403 `not_offered`, `foreign_origin`), `TooManyTries(u64)` (429
  `too_many_tries`; the seconds to wait, the whole window where fewer would tell of other people's tries). The three
  routes that sign in answer these as `SignInReply::Refused`, in coqui-access's words (`api::sign_in`); every other route answers
  the code here, and not the seconds.
  `Refusal::of(&ApiError)`, `Refusal::of_status(status, text)` (a refusal no route made). From
  `areyto_core::Error`: `Invalid` 400, `NotFound` 404, `Provider` 502.
- `forms::Group { section, fields }` is `ToValue`.
- `records::{kept(&dyn Store), find(&dyn Store, named), drop(&mut dyn Store, named)}`: providers' own tables as a
  person names one, by `RecordTable::table` (`r_type_pcap_flows`) or `RecordTable::name`
  (`areyto:type:pcap/flows`); `kept` leaves out dropped ones; `drop` answers the table dropped, `None` when none is
  kept by that name. The API's `DELETE /api/v1/records/{table}` and `areyto records` use them.
- `forms::provider(host, id)` and `forms::of_family(name)` answer a form and its schema; `forms::layout` the groups.

## HTTP (`api`)

`api::router(Arc<Node>) -> Router` (`router_with_site(node, Option<PathBuf>)` adds a site's files);
`api::Running::start(node, listen) -> io::Result<Running>` serves on its own thread (`addr()`, `url()`, `wait()`;
dropping it stops the server) and sets the node's base URL. `Running::start_with_site(node, listen, site)` adds a
site's files; `Running::start_tls(node, listen, &Tls)` serves HTTPS there, and item streams alone over HTTP on a free
loopback port, which is then `base()`; `Running::serve(node, listen, Option<&Tls>, site)` does either or both.
`api::MOST_PIXELS` (4096 × 4096) bounds a rendered page and `api::PIXELS` (`bgrx`) names its pixels.
`api::EDGES` (`[64, 128, 256, 512, 1024, 2048]`), `api::DEFAULT_EDGE` (512) and `api::edge(Option<u32>) -> u32` (the
edge a picture is made at for one asked) and `api::KEPT_FOR` (86400 s, its `Cache-Control` max-age; a browser checks again by the `ETag`): an item's pictures.
`api::item_ref(id)` is an item's ref (base64url of its id, no padding), the only form a path names an item by;
`item_id(ref)` reverses it; `Referenced { item (flattened), reference ("ref") }` (`ToValue`, `From<Item>`) is an
item or part as answered. `escape(text)` escapes a query value; `scrub(text)` replaces every `ticket=` value with
`…`; `to_json<T: Walk>(&T) -> serde_json::Value` and `from_json(&serde_json::Value) -> Result<Value, ApiError>` are
one-step bridges for a client built on `serde_json` (the worker), not used by the routes.

### Formats (`negotiate`)

Every answer is a model (a `ToValue` type or a Guatiao value) rendered once, and every body a model read once:

| Media type | Format |
| --- | --- |
| `application/json` | JSON; the default |
| `application/vnd.guatiao.wire` | Guatiao's wire encoding, as the catalog keeps models (`areyto_core::wire`) |
| `application/yaml` | YAML (guatiao-serde) |

- Answers by `Accept`: the highest `q` wins, the first named among equals; `*/*`, `application/*` and no `Accept`
  are JSON; `q=0` excludes. One naming only other types is 406 (a `Refusal` in JSON, `supported` listing the three)
  before a model route runs; the byte routes (a stream, a tile, the event stream) answer bytes whatever it says, and
  a refusal of theirs falls back to JSON. A rendered answer has `Content-Type` and `Vary: Accept, Accept-Encoding`, and is gzip when `Accept-Encoding` takes it and it is 256 bytes or more (`negotiate::{compression, Compressible, COMPRESSED}`); bytes (a stream, a range, a picture, a unit, a tile, the event stream) never are.
- Bodies by `Content-Type` (parameters ignored): none means JSON; another type is 415 with `supported`; a body that
  is not the route's model is 400 naming why.
- TOML is not offered: a TOML document is a table and has no null, and answers hold nulls.
- JSON numbers are written as before: an integer exactly, anything else as the nearest `f64` (serde_json's
  spelling). A map's keys come in the model's order, not sorted.
- `negotiate::{Format::{Json, Wire, Yaml}, Format::ALL, media_type(), named(media), supported(), render(&T: Walk),
  read::<T: FromWalk>(bytes)}`, `chosen(&HeaderMap) -> Option<Format>`, `answer(model)`, `answer_with(status,
  model)`, the extractor `Model<T: FromWalk>(pub T)` (as `Option<Model<T>>`, an empty body is `None`), and the
  middleware `acceptable` (406 before a route) and `render` (writes the model).

`GET /healthz` answers 200 `{"status": "ok"}` while the process answers. `GET /readyz` answers 200 `{status:
"ready", node, roles, leader, busy}` when the catalog reads (`busy` while a scan holds it), else 503 `{status:
"unavailable", node, roles}` with the reason in the log. Neither needs a key or says anything of the catalog's contents
(`health::{healthz, readyz, routes}`).

Every other route needs `Authorization: Bearer <token>` (the scheme in any case), except a stream, a unit or a
member with the item's ticket, and signing in. The token is a key, held to no sign-in rule, or a sign-in's; a
sign-in's account, certificate and rules are asked again on each request, so an account removed or disabled, a pin
removed or a use from where the rules do not allow it ends it, and a change of groups counts at once. With no
`Authorization`, a sign-in's token is taken from the cookie `__Host-areyto`; anything but a GET, HEAD or OPTIONS, and
any upgrade to a WebSocket, then needs an `Origin` equal to `[server] public_url`'s, else 403 `foreign_origin`. The
right each needs is in brackets. `{ref}` is an item's ref. Every refusal, axum's own included and an unknown route,
is a `Refusal` `{"error", "code"}` in the negotiated format; every answer has `X-Content-Type-Options: nosniff`,
`Referrer-Policy: no-referrer` and `Cache-Control: no-store` unless the route sets its own.

| Route | Answer |
| --- | --- |
| `GET /api/v1/plugins` [manage] | `{scan, providers, notices}`; a provider is `{id, name, library, kinds, unavailable, off, configured}`, `unavailable` why it cannot run here and `off` why it is not in use although it can |
| `PUT /api/v1/providers/{id}/settings` [manage] | 204, checked like a source's; the providers are rebuilt. A secret sent back as it was shown (`"[redacted]"`) keeps the stored one; 400 naming it when where it is sent to changed |
| `GET /api/v1/providers/{id}/form` [manage] | `{form, schema, layout, settings}`; `form` null when it takes none; the secrets in `settings` are `"[redacted]"` |
| `GET /api/v1/forms/{library,source,play_profile}` [manage] | `{form, schema, layout}` |
| `GET /api/v1/sources`, `PUT`/`DELETE /api/v1/sources/{id}` [manage] | `{sources, notices}`; 204; 409 while a library names it. A `PUT` checks its `values` (400 naming a facet no loaded provider fills) and gives them to the items already read from it, and the containers above them, from the catalog alone (`library::say`) |
| `GET /api/v1/libraries` [list], `GET`/`PUT`/`DELETE /api/v1/libraries/{id}` [list/manage/manage] | a `Library` value; 204; 204. A `PUT` that no longer names a source first takes that source's items and the containers left empty (`library::forget` with `Gone::Sources`), then writes the setting. `DELETE` takes every item, then the entries of the sources no other library names (another library's are cleared for its next scan), then the setting: 404 when unknown, 409 while a scan of it runs here (as for a `PUT` that drops a source), scans held until it ends. Sources and files stay |
| `GET /api/v1/accounts` [manage] | `{accounts: [{name, kind, groups, disabled, unreadable_reason}]}`: those `Access::accounts` answers, then the directory's signed in now (`kind` `directory`); `unreadable_reason` null for one that can be used |
| `POST /api/v1/accounts` [manage] | `{name, kind, password, groups}`, `kind` `password` or `key`: 201 `{key}`, the key of one made with a key, once; 409 for a taken name, 400 naming the field (`` `name`: ``, `` `password`: ``) |
| `PATCH /api/v1/accounts/{name}` [manage] | `{groups, disabled, password}`, what is not said kept: 204. A new password ends the account's sign-ins; a key account takes none |
| `DELETE /api/v1/accounts/{name}` [manage] | 204: the account, its grants and its sign-ins; 404 for none kept here |
| `DELETE /api/v1/accounts/{name}/sign-ins` [manage] | 204: every sign-in of the account ended; its key and password stay |
| `GET /api/v1/grants` [manage] | `{configured, grants: [{subject, rights}], rights: [{name, about}]}`; `configured` when areyto.cfg sets them |
| `PUT`, `DELETE /api/v1/grants/{subject}` [manage] | `{rights}`, the grant of `group:G`, `account:N` or `any`, or its end: 204; 409 when areyto.cfg sets the grants |
| `POST /api/v1/keys/{name}/rotate` [manage] | `{key}`, the account's new key, once (its groups kept); 404 when it has no key |
| `GET /api/v1/server` [manage] | `{version, uptime_s, nodes: [{id, leader, this, seen}], catalog: {kind, location, version, size}, jobs, failed: [{id, item, title, task, reason}], disks: [{path, free, total}], config: {file, says}}`: `jobs` a count per state, `failed` the first 100; `size` null for a database server; `says` is areyto.cfg with its secrets `"[redacted]"`; `catalog` and `config` null and `disks` empty for a node not started by `serve` |
| `POST /api/v1/jobs/retry` [manage] | `{id}`, or `{}` for every failed job: `{queued}`; 404 for a job that has not failed |
| the `[manage]` account and grant routes | 409 for a change that takes away the caller's own last way to `manage`: disabling or removing themself, groups or a grant without which they no longer hold it |
| `POST /api/v1/libraries/{id}/scans` [manage] | body: a `ScanOptions` (`{"full": true}` reads every entry again, unchanged ones too, their items reported `changed` and their `ingest` jobs queued again), or none for its defaults; an unknown key is 400. 202 `{task}` (the task's `about`: `library`, `full`), `Location: /api/v1/tasks/{task}`; scans run one at a time, with their enrichers when the process has `worker` |
| `GET /api/v1/libraries/{id}/scans` [manage] | `{scanning, last}`: whether a scan of it runs on this process, and what the last one to end reported, null when none has: `{at, error, new, changed, unchanged, gone, unrecognised, notice_count, notices, jobs: {queued, done, failed, blocked}}`, counts where a task's report has refs, `notices` the first 100 (setting `family::REPORT`); 404 for no such library |
| `GET`/`DELETE /api/v1/libraries/{id}/missing` [manage] | `{count, items: [{ref, title, source, key, gone}]}`, the items whose file a scan found gone, or that no extension reads any more (`gone`: when, Unix seconds), the first 100 named; `DELETE` takes them all out of the catalog (`library::forget` with `Gone::Missing`): 204, 409 while a scan of it runs here. An item's own answer has a warning in `notices` while it is one of them |
| `GET /api/v1/tasks/{task}` [manage] | `{task, kind, state: running\|done\|failed, report \| error, ...}`; a scan's report: `{new, changed, unchanged, gone, unrecognised, notices, jobs: {queued, done, failed, blocked}}`, items as refs (`queued`: the jobs the scan added to the queue, those `waiting` for another task of their item included); only on the process that runs the scan |
| `GET /api/v1/items?q=&offset=&limit=&sort=&full=&counts=` [list] | `{total, items, counts: [{facet, value, count}], views}`; each item with its `ref`, `art`, `values` (its values of the facets its kind lists as columns, none for a kind with none) and `state` (the asking person's, null when none); at most 100 a page. A listed item leaves out its chapters (`shape.toc`) and its stream's tracks unless `full=true`. `counts`, the values to filter the result by, is empty unless `counts=true`: by facet, the commonest first, at most 200 of a facet and none over 120 characters. `sort`: `id` (the default) or `played` (the asking person's latest played first, the rest by id); another is 400. `q`'s `state:` term (`going`, `played`, `favourite`, `rated`) asks the asking person's own state. An item's `source` is answered only to one with `edit_metadata` or `manage`, here and in every route answering items. Every route that gathers items (this, `map`, `timeline`, `graph`, `parts`, an item's `parts`, the events) answers only those in the asking person's view, unless `q` names `visibility` (`visibility:hidden`, `visibility:any`, `visibility:mine`); an item opened by its ref answers as the rights allow, out of view or not |
| `GET /api/v1/items/{ref}` [view] | `{item, values, chapters: [{title, selector: {kind, value}}], chapter_art, parts: [{id, ref}], media}`; `chapters` are navigation inside the item, in order (`time` slices for video and audio, `units` ranges for books and comics, `Chapter <n>` for an untitled one), empty when it has none; `chapter_art` whether they may have pictures (`artwork/thumb?chapter=N`); `item` with its `ref` and `art`; `parts` are a container's members or a whole's parts; `media` what its file is made of: `{file: {library, name, folder, format, format_name, size, modified, bit_rate}, video: [{codec, codec_name, width, height, resolution, profile, level, frame_rate, bit_depth, interlaced, hdr, bit_rate, language, name, default}], audio: [{language, name, codec, codec_name, channels, layout, sample_rate, bit_depth, bit_rate, default}], subtitles: [{language, name, codec, codec_name, forced, default, external}], pages, width, height, badges}` (`file` null for an item with no bytes of its own; `folder` only to one with `edit_metadata` or `manage`; `size` and `modified` from the source's `stat`, null where it has none; `bit_rate` the size over the length; names from `areyto_api::codecs`; subtitles in files beside it, those its content type pairs with it from the names the last scan saw in its folder (as a scan does) in a subtitle format, follow those inside it with `external: true`, the language, `forced` and `default` read from the name, `Film.en.forced.srt`) |
| `GET /api/v1/items/{ref}/parts?q=` [list] | `{parts}`, a container's members or a whole's parts in the asking person's view (`q` as `items`' says otherwise), each with its `ref` and `art`, chapters and tracks left out unless `full=true` |
| `POST /api/v1/items/{ref}/parts` [edit_metadata] | a person's part, an entry of the catalog: body `{title, first, last}` (chapter positions from 0, both included; the part's selector spans them) or `{title, selector: {kind, value}}`, and optionally `item_kind` (default the whole's); unknown keys, an empty title, positions out of range or only one, both ways at once or neither, a selector its kind is not cut by, a kind its type lacks: 400. 201, the new item as `GET /api/v1/items/{ref}` answers it |
| `PATCH`/`DELETE /api/v1/items/{ref}` [edit_metadata] | on a part the asking person made: `PATCH` body `{title?, first?, last?, selector?}` (as above; what is not said stays), 200 the item; `DELETE` 204. A part another person or a provider made: 409; an item that is not a part: 400 |
| `GET /api/v1/items/{ref}/artwork/{role}?edge=&chapter=` [view, or ticket scoped to that role] | the picture of `role` (`names::art`), or with `role` `thumb` that of the item's chapter `chapter`, from 0, `image/jpeg`, or `image/png` when it has transparency, no larger than the edge on its longer side; `ETag`, `Cache-Control: private, max-age=86400`; `If-None-Match` naming it → 304; 404 when the item has none in that role or it cannot be made. Below |
| `PUT /api/v1/items/{ref}/artwork/thumb?chapter=N` [edit_metadata] | `{position_ms}`: the chapter's picture is drawn from that time of the item, for everyone, in place of any set before; 204. 400 for another role, no `chapter`, a chapter that is not a time, or a time past the item's end; 404 for a chapter it lacks |
| `DELETE /api/v1/items/{ref}/artwork/thumb?chapter=N` [edit_metadata] | takes the set picture back; 204 |
| `POST /api/v1/items/{ref}/ticket` [play.stream] | `{ticket, seconds, url, path}`; `url` starts with the public URL |
| `GET /api/v1/items/{ref}/stream` [ticket, or play.stream] | the bytes; a part's are its slice; `Range` → 206, past the end → 416; `Accept-Ranges` only with a known size |
| `GET /api/v1/items/{ref}/form?format=&ticket=` [a form's ticket] | the item in `format`, for a job's worker; the other parameters are its options, named as `/content`'s (`limit.max_edge`, `output`, `unit`). Sent as it is made, `Content-Length` only with a known size; 400 for what an output does not take, 404 when nothing gives the form, 503 `busy` with `Retry-After` |
| `GET /api/v1/items/{ref}/units/{n}?edge=&format=&ticket=` [ticket, or play.stream] | unit `n` of a sequence in its own `Content-Type`: a page as it is, or fitted to `edge` pixels (`format`, else `Accept`'s picture types, says which it may be); a reflowable book's section is 303 to its member's path (the ticket in the path when given). `ETag` and `Cache-Control: private, max-age=3600`, `If-None-Match` → 304; 400 for an edge of 0 or past the most; 404 past the last |
| `GET /api/v1/items/{ref}/files/{path}`, `GET /api/v1/items/{ref}/tickets/{ticket}/files/{path}` [play.stream, or that ticket] | a member of a reflowable book, its manifest's alone, in its own type, under `api::units::POLICY` (a sandbox: no script runs); a path with `..`, an empty or absolute part or past `api::units::MAX_PATH` is 400; a script's type is refused. Relative links from a section keep the path's ticket |
| `GET /api/v1/items/{ref}/outputs` [play.stream] | `{original: {format, path, judgements: [{provider, played, differs, measures}]}, offers: [{provider, ...the Offer, outlet, path}], outputs: [OutputInfo], why}`. `original` is null for an item with no bytes; `outlet` is the description of the outlet that hands out an offer in pieces; an output that fails is named in `why` and the rest answer. An output that `accompanies` is listed like any other (each offer's `path` is asked with the caller's own sign-in) and judges nothing of the original |
| `GET /api/v1/items/{ref}/content` [play.stream, or `?ticket=` of the item's] | the original by default (no `format`, or one it matches best: `*/*` too), with `ETag` and byte ranges. A range with `If-Range` is honored when its validator is the matching strong tag. `format=` wins over `Accept`, whose weights hold and whose `q=0` excludes. `output=` names a provider, or `provider:key` for one offer exactly; `unit=` counts from 0; `limit.<name>=`, `track.<name>=` and an output's options narrow the choice. `format`, `output`, `unit` and `ticket` are the node's own names, never an option's. A name nobody declares is 400; nothing that fits is 406 with the list of `/outputs` and `error`, `code: not_acceptable`. An offer in pieces is a 303 to its outlet's entry. An output that `accompanies` is chosen only when `output=` names it: with no name it answers nothing, whatever the format. A unit that needs an engine may answer 503, code `busy`, with `Retry-After` (below). `Vary: Accept`; `Content-Security-Policy` sandboxes what is opened by itself |
| `GET /api/v1/items/{ref}/content/{ticket}/{provider}/{key}/{*name}` [that address's ticket] | what the outlet resolves the name to: a list, or a rendition's start or piece, waited for while it is made (up to 60 s). Only the outlet reads the name. 400 for an address or name of a shape none has; 404 for a name the outlet does not know; 401 when the ticket, its session or the right ended; 502 when the provider failed; 503 with `Retry-After` and code `busy` when no making has a place, or one is slow |
| `POST /api/v1/items/{ref}/playback` [play.stream] | `{item: {format, structure, tracks, units, duration_ms}, choices: [{how, format, piece_format, takes, changes, limits, seek, url, path}], why}`. Takes an `areyto_api::kinds::output::OutputAsk`, including the established playback request fields. Provider offers follow the existing choices, and each path carries a ticket. Where an output offers the item unit by unit, its offers take the place of the node's choice of units. An output that `accompanies` is not asked: none of its offers is a choice. |
| `GET /api/v1/conversions` [play] | `{conversions: [{from, to, limits, devices, node}]}`: what the node's converters and converter engines say they make |
| `GET /api/v1/items/{ref}/targets` [play] | `{targets: [Offer]}`, with the result of choosing what each destination takes. A device of a `cast` target that cannot take the item is listed too: its `fit` has no `ask`, and `reason` says why |
| `POST /api/v1/items/{ref}/play` [play and the target's right] | 201 `{session}`, on a `cast` target before the device answers: the session is `starting` until it does, `failed` with why if it does not; body `{target, destination, options?, start?: {ms?, unit?}, paused?}`; `paused` loads it on a `cast` target to stand at its start until told to play, 400 for another target |
| `GET /api/v1/sessions`, `DELETE /api/v1/sessions/{id}` [play] | the person's own (every one with manage): `{sessions: [{session, item, target, destination: Destination, yours, state, age_ms}]}`, `age_ms` how long ago the state's position was so, `state.away` that the device stopped answering and the rest is what it said last; 204, else 404 |
| `POST /api/v1/sessions/{id}/commands` [play; owner or manage] | body `Command {name, value?}`; 204 when applied, 409 with the reason when unavailable, 404 when the session is absent or belongs to someone else |
| `GET /api/v1/map?q=&zoom=&box=w,s,e,n` [list] | `{zoom, clusters: [{x, y, count, lat, lon}], lines: [{from, to, from_point: {lat, lon}, to_point, bytes, items}]}`; lines between placed hosts of the query's items, the same query as the clusters (a box keeps an item with any place in it) |
| `GET /api/v1/types` [list] | `{types: [ContentTypeInfo]}` by id: item kinds (card, shape, list columns), facets (titles), formats |
| `GET /api/v1/timeline?q=&unit=&reason=` [list] | `{unit, buckets: [{label, count}]}`; `unit` year (default), month or day; an item counts once in each bucket its times touch; 400 for another unit |
| `GET /api/v1/graph?q=` [list] | `{nodes: [Entity], edges: [Relation]}`: the relations of the query's items and the entities they name |
| `GET /api/v1/items/{ref}/matches` [view] | `{matches: [MetaLink], may_choose}`: each lookup provider's link of the item with its candidates, best first; `may_choose` whether the caller holds `edit_metadata` |
| `POST /api/v1/items/{ref}/matches` [edit_metadata] | body `{provider, key}` (a candidate's), `{provider, none: true}` or `{provider, again: true}`, exactly one of the three, else 400: the `MetaLink` as it is now |
| `GET /api/v1/items/{ref}/matches/{provider}/candidates/{n}/picture?edge=` [view] | the first picture of the `n`th candidate, fetched through `provider` and fitted to the edge; not kept; 404 for one it has none of |
| `GET /api/v1/notices` [view] | `{notices: [{provider, level, subject, text}]}`: what the loaded metadata providers' terms ask to be shown |
| `PUT /api/v1/items/{ref}/visibility` [edit_metadata] | body `{visibility, until?}`: `shown`, `hidden` or `temporary` (with an optional end); an unknown word, `until` with another word or an unknown key: 400; 200 the item as `GET /api/v1/items/{ref}` answers it, its `visibility` `{word, by, at, until}` and `out_of_view` |
| `PUT /api/v1/visibility` [edit_metadata] | body `{items: [ref], visibility, until?}`, all or none (an unknown ref: 404, none set); 200 `{items}` |
| `GET`/`PUT /api/v1/items/{ref}/state` [view] | the asking person's own `UserState` `{person, item, position_ms, unit, played, last_played, favourite, rating, hidden}` (`person` is `person:<id>`; empty when none); `PUT` body the same without `person` and `item`, unknown keys and a rating outside 1 to 5 refused with 400; it replaces the whole state |
| `PUT /api/v1/items/{ref}/state/hidden` [view] | `{hidden}`: the item out of the asking person's own view, or back in it, the rest of their state as it was; answers the state as kept |
| `PUT /api/v1/items/{ref}/state/place` [view] | `{position_ms?, unit?, finished?}`: where the asking person has got to, or with `finished` (no `position_ms` or `unit`: else 400) once more played to the end and no place; nothing else changes, `last_played` is the node's clock; the person's log of plays is written with it; answers the state as kept |
| `GET /api/v1/plays?offset=&limit=` [view] | `{total, plays: [{id, item, ref, began, heard, position_ms, unit, finished, target}]}`: the asking person's own sittings, the latest heard of first, at most 100 |
| `DELETE /api/v1/plays/{id}` [view] | 204; 404 for a number their log has not |
| `DELETE /api/v1/plays` [view] | 204: their whole log |
| `GET /api/v1/items/{ref}/records` [view] | `{records: [{layer, record: Record}]}`: the item's record as each layer wrote it, own rows included |
| `GET /api/v1/records` [list] | `{tables: [RecordTable]}`: providers' tables the catalog keeps, loaded or not, not the dropped |
| `DELETE /api/v1/records/{table}` [manage] | 204, else 404; `{table}` is its name in the database or its record schema's name (escaped); its rows and their facet values go at once |
| `GET /api/v1/sessions/{id}/rows?offset=&count=` [play] | `{offset, rows: [map]}`: a `records` target's rows as it gives them, 100 at most (the default); fewer, or none, at the end so far; a live item's grow |
| `GET /api/v1/sessions/{id}/pages/{unit}?width=&height=` [play] | `{unit, width, height, format: "bgrx", pixels: bytes}`: a `pages` target's unit rendered, rows from the top; 1 to `api::MOST_PIXELS` (4096 × 4096) pixels, else 400; a JSON answer carries the bytes as a data URI |
| `GET /api/v1/sign-in` [none] | coqui-access's `SignInReply`, as the two routes below. `{kind: "more", methods, next: false, certificate}`: the methods offered from where the caller is (`password`, `certificate`), and whether a client certificate came with the request. Somebody whose bearer or cookie still stands: `{kind: "done", data: {seconds, name, rights}}`, `seconds` null for a key, and no token; with the cookie, it is set again for those seconds, as `GET /api/v1/account` does |
| `POST /api/v1/sign-in?cookie=` [none] | `{kind: "done", data: {token, seconds, name, rights, device}}`; body `{name, password, device?}`: a password account's, else the directory's; `device` a mark an earlier sign-in answered (else the `__Host-areyto-device` cookie). A refusal is `{kind: "refused", reason, ended: false, again_in_s?}` with its status: 403 `not_offered` before the body is read or anyone is asked, `foreign_origin`; 429 `too_many_attempts` past the limits (no sooner than `refusal_s`), `again_in_s` and `Retry-After` the same seconds: until the limit lets a try through where it counted the visitor's own tries alone, else the whole `window_s`; 503 `unavailable` when the accounts or the directory cannot be asked; a wrong password, an unknown name, a disabled account and one the rules want more of alike are 401 `failed`; 400, 406 and 415 as every route's codes. `cookie=true` (from `public_url`'s `Origin` alone) also sets `__Host-areyto` and `__Host-areyto-device` (`Secure; HttpOnly; SameSite=Strict; Path=/`) |
| `POST /api/v1/sign-in/certificate?cookie=` [none] | the same answer, by the certificate a trusted proxy forwarded, lasting no longer than it; no body; 401 `no_certificate`, `certificate_expired` or `certificate_not_enrolled`; the rest as above |
| `GET /api/v1/account` [signed in, or a key] | `{name, rights, may, groups, kind, by, seconds}`: who the key, the sign-in's bearer or the cookie names, every right they hold, what each allows in words (`may`), their groups, where the account is kept (`kind`: `password` or `key` here, or `directory`), what it was proved with (`password`, `certificate`, or `key`) and the seconds the sign-in has left now unless used again (none for a key); 401 for nobody. A page asks it first, to know whether its cookie still signs it in; with the cookie the answer sets it again for those seconds. |
| `GET /api/v1/account/sessions` [signed in, or a key] | `{sessions: [{id, device, made_from, used_from, made_unix, used_unix, by, ends_unix, current}]}`: the account's sign-ins, the latest used first; `id` ends one and opens nothing; `device` a few words from its `User-Agent`; `current` the one the request came with. |
| `DELETE /api/v1/account/sessions/{id}` [signed in, or a key] | 204, the cookie cleared when it was this one's; 404 for one not the account's own |
| `PUT /api/v1/account/password` [signed in] | `{password, new_password}`, the present one asked for, a try the throttle counts: 204, the account's other sign-ins ended; 400 naming the field (`` `password`: ``, `` `new_password`: ``); 409 for an account with no password kept here |
| `POST /api/v1/account/key` [signed in, or a key] | `{key}`, the caller's new key, once; the old one is refused from then on. 409 for an account that does not sign in with a key |
| `GET`, `PUT /api/v1/account/settings` [signed in, or a key] | the caller's own record, a map the server keeps by account and reads nothing of: `GET` answers it, `{}` when never put; `PUT` replaces it whole, 204; 400 for a body that is no map |
| `GET /api/v1/account/certificates` [signed in] | `{taken, certificates: [{fingerprint, presented}]}`: the caller's own; `taken` whether a certificate signs anybody in from where the caller is |
| `PUT /api/v1/account/certificates` [signed in] | `{fingerprint, presented}`: pins the certificate the request came with; body `{password}`, the caller's again; 403 `not_offered` where the rules allow no `enrol`; 409 when it is another account's or four are held |
| `DELETE /api/v1/account/certificates/{fingerprint}` [signed in] | 204, else 404; the caller's own alone |
| `GET /api/v1/certificates/waiting` [manage] | `{waiting: [{fingerprint, address, seen_unix}]}`: presented, pinned by nobody |
| `DELETE /api/v1/sign-in` [a sign-in] | 204: the sign-in ends for every process, and the cookie is cleared when it came in one; a key is 400 (rotate or remove it instead) |
| `POST /api/v1/sign-out?everywhere=&others=` [a sign-in, or a key with either] | 204: as `DELETE /api/v1/sign-in`; `others=true` ends every other sign-in of the account and keeps this one (and its cookie); `everywhere=true` ends every one and raises the account's generation, making every device's mark nobody's (`end_sign_ins`); both is 400; its keys are untouched |
| `GET /api/v1/tiles` [list] | `{sets: [{set, id, title, format, min_zoom, max_zoom, attribution, copyright, offline}]}`, in `Assembled::tiles`' order (set up first, then offline); a set whose `describe` failed is `{set, error}` |
| `GET /api/v1/tiles/{set}/{z}/{x}/{y}` [list] | that set's tile (`fresh_tile`), `Cache-Control: private, max-age=<fresh_s>` as long as the set says it stays good, `private, no-cache` when it says nothing or 0; no such set or tile 404, coordinates outside its zooms 400, a service that asks to wait 503, one that failed or cannot be reached 502 |
| `GET /api/v1/events` [list] | a WebSocket of JSON text events (whatever `Accept` says), each with `seq`: `item.added`, `item.changed` (`item` a ref; to a person who has the item out of view, an `item.changed` is `item.left` `{item, seq}` and an `item.added` is not sent; what waits for a listener, up to 256 events, is told apart with one query); to managers `task.done`; to a session's owner and managers `play.state`, `play.progress`, `play.ended`, `play.failed` (`session`, `item`); `lagged` `{missed}` to one that fell behind; pinged every 30 s, when who asked is judged again and a sign-in that ended closes it |

**An item's details.** `GET /api/v1/items/{ref}` includes `page: {badges, sections: [{title, lines: [{label, text}]}]}`
from its content type. If the type gives no sections, the node shows the kind's detail facets and their units.

**What outputs keep.** `output-data` in the state directory holds what providers remember: 256 MiB in all, 4 MiB an
entry, under the provider, the stamp of the item's bytes and the name. `output-pieces` holds the pieces made, under
the same stamp, provider, offer key and rendition, within `[convert] cache_mb` (at least 256 MiB). Interchangeable pieces (`varies: false`)
are found by any viewer, after a restart too, even if a new making would produce different bytes. Each cache drops the
longest unused first. The named route keeps item input facts and resolved listings for five seconds, with at most 128
of each, and drops them at once when the item changes, the providers are rebuilt or this process changes a library;
what another process changes is seen within the five seconds. It checks the ticket and rights on every request.

**Makings.** At most `[convert] at_once` run, a quarter of the processors and at least 2 when unset. A making runs 30 s ahead of the furthest piece asked, serves every viewer of the same
rendition, ends 30 s after the last ask, and is left at once by a viewer who jumps, opens another item's playlist, or moves to
another rendition not played with it. A viewer is a sign-in's session, else a ticket; who
begins another item is a session, else an account. With no place free the answer is 503, code `busy`, with
`Retry-After`. A request has 60 s in all to wait for a place and its piece. A slow or silent making gives 503 with
`Retry-After`; one silent for 30 s or more when a request's time ends is ended. A provider that panics, errs, gives
more than 256 MiB at once or gives pieces out of order ends that making with a 502. A making ended for silence or
failure leaves one line in the log (item, way, piece, reason; no ticket). `[convert] enabled = false` offers nothing
in pieces.

**A job's forms.** An enricher whose input is a format asks its item in it (`EnrichInput::convert`), and the node
chooses as `/content` does, judging each offer by the format it makes: the item as it is where that is the format and
no option is given, else the best output's, given whole, as one unit, or in pieces read as they are made. Options are
`/content`'s. A format nothing gives of the item leaves its job `blocked` with the reason, looked at again when the
providers are built; one that cannot be made now leaves it `queued` for later, not failed. A job comes after people: it
takes a making's place, an engine's place or a turn at a unit only when no person's request wants it, waits 20 s, and
a person who finds every making's place taken ends one that only jobs watch. Nothing is kept for jobs beyond what the
outputs keep.

**Units read by an engine.** An output given by unit takes a place each time it runs an engine (`Lent::run`) and
gives it back when the run ends, fails, is cancelled or is dropped. There are as many places as makings
(`[convert] at_once`), counted apart, so neither takes the other's. With none free the request waits up to 20 s, then
answers 503, code `busy`, with `Retry-After: 2`; a caller that has gone gives up its wait. What an output kept is
answered without a place. The same unit asked by several at once may be made by each, within the bound.

**An item's pictures.** Each item answered (a page's, `GET /api/v1/items/{ref}`'s, a part list's) carries `art`, the
roles it has pictures in, so a client asks for no other: `Item::art` (the roles its metadata layers name, set when it is
paired), and `thumb` when its content type makes thumbnails of its format (`ContentTypeInfo::thumbnails`, `thumbnail_formats`), it has bytes of its own
(neither a container nor a part), and its type has not failed to make one from the entry as it is now. The picture of a
role is the most preferred metadata layer's naming one, fetched by its provider's `artwork`; for `thumb` with none,
the type's `thumbnail` of the item's bytes, a container's being that of the first member able (at most four
are tried, JPEG and PNG first). A type that answers `unsupported` leaves it to the item's outputs, asked for a JPEG or
PNG given as one unit, with the node's converters lent; `max_edge` is then the edge or 512, whichever is less, so that
no card needs a large picture decoded. A chapter's picture is the first of: one a person set (drawn by the outputs from
their time of the item), one the item's metadata names of the chapter's selector (`ArtRef::slice`), and one the outputs
draw of the chapter itself; outputs are those that say they give a slice of its selector's kind
(`OutputInfo::selectors`), at 512 at most too. A set one is kept in the person's own layer, so a changed file makes it
anew from the same time; it stays with the chapter whose selector it was set on. A set or taken-back picture sends
`item_changed`; a client may keep the one it has for a day. `edge` (default `api::DEFAULT_EDGE`, 512) is rounded up to one of `api::EDGES`
(64, 128, 256, 512, 1024, 2048; past the last is the last), and a picture is never enlarged; a JPEG that already fits is
answered as it was fetched. At most four are made at once, those of a converter among them. Each picture made is kept under `<state>/artwork/<k>/<key>.jpg` (or `.png`),
`<k>` the key's first two characters, the key a digest of the item's id, the role, the edge, its source stamp and what
the picture came from (the metadata provider and its key for it, or the content type); the `ETag` is the key, quoted. A
changed entry has a new key and its picture is made again; a kept one missing is made again; nothing is pruned. A
thumbnail that cannot be made (an MP3 without a cover, a PDF) leaves `<key>.none` under a key without the edge: the
item lists no `thumb` and the route answers 404 until the entry changes. One answered `busy` or `unsupported`, or whose asker
left while it waited, leaves none, since a converter may be free or installed later. One chapter's picture is made at a
time. A node without an artwork folder
(`Node::set_artwork_dir`; `serve` sets `<state>/artwork`) makes every picture again and keeps no mark.

Worker routes, each [node.work]. A job's answer is taken only from the node holding its claim; any other gets 409 and
the next holder's answer stands.

| Route | Answer |
| --- | --- |
| `POST /api/v1/nodes/{id}/checkin` | 204; body a node record (`areyto_core::nodes::Node`) whose `id` is the path's |
| `POST /api/v1/nodes/{id}/claim` | `{jobs: [{work, path, form}]}`; body `{limit, lease_s, idle}`; `work` a `jobs::Work`; `path` a ticketed stream of `work.bytes` when the node did not name `work.source`, else null; `form`, for an enricher that reads a format, the ticketed path its item is asked at (`&format=` and the options added), else null; 404 before it checks in. The node is taken to reach every source the server has, through that stream |
| `POST /api/v1/jobs/{id}/renew` | 204, 409; body `{node, lease_s}` |
| `POST /api/v1/jobs/{id}/result` | 204, 409; body `{node, enrichment, model_version}`, `{node, hash}`, `{node, blocked}` (why nothing can do it) or `{node, later, wait_s}` (why not now; queued again after `wait_s`, 60 when absent); new parts get their jobs |
| `POST /api/v1/jobs/{id}/fail` | 204, 409; body `{node, reason}` |

A `node.work` key may act as any node id.

## A worker (`worker`)

```rust
pub fn providers(host: &PluginHost, sources: &[NodeSource]) -> (Providers, Vec<String>);   // default settings
pub struct Worker;
impl Worker {
    pub fn new(server: &str, key: String, node: areyto_core::nodes::Node, lease: Duration,
               profile: ComputeProfile, providers: Arc<Providers>) -> Result<Worker, WorkerError>;
               // node's devices: the profile's if none; Unprepared: no client can be made
    pub fn node(&self) -> &areyto_core::nodes::Node;
    pub fn check_in(&self) -> Result<(), WorkerError>;
    pub fn work_once(&self) -> Result<usize, WorkerError>;          // jobs claimed; 0 when none it can run is left
    pub fn run_until(&self, stop: &AtomicBool, idle: Duration) -> Result<(), WorkerError>;   // checks in first
}
pub enum WorkerError { Unprepared(String), Unreachable(String), Refused { status: u16, error: String } }   // never holds the key
```

- A batch is at most the node's total concurrency; each device's jobs run on as many threads as its concurrency;
  claims are renewed every third of the lease while they run; a job whose claim lapsed is not answered.
- Bytes come from a source in `[[node.sources]]`, built from its own settings, else through the stream `path` with
  its ticket (ranges; a seek asks again). A job it cannot run (enricher not loaded, no device) is sent back failed.
- A worker makes no form itself: it asks the node at the claim's `form` path. One the node has not is sent back
  `blocked`, a busy one or an unreachable node `later`. A form that breaks off says no reason: the job is left for later
  until it has been claimed five times, then fails.

## Gotchas

- Play sessions and scan tasks live in the process that started them: with several frontends, a client keeps
  talking to that one for `/api/v1/sessions`, `/api/v1/items/{ref}/play` and `/api/v1/tasks/{task}`. Keys, accounts
  and grants are catalog records, shared like the rest.
- The core is synchronous and the catalog one connection: requests run on blocking threads and take turns on it; a
  scan, on its own thread, holds it until its enrichers finish.
- A play target's input is the node's own stream URL with a ticket, so `Running::start` (or `set_base`) must run
  before a session starts. A part's input is its slice; the request's selector is information.
- A target's reasons are scrubbed of tickets before any client sees them.
- A session's rows and pages answer its owner and `manage` holders only; anyone else gets 404, as for a session
  that is not there.
- Sign-in tries are counted per process where the catalog's database lets one process alone open it, and on the
  catalog where several share it.
- The rules hold a 192.168.0.0/16 client to certificates unless `[[access.sign_in_rules]]` name its network, and a node
  with no trusted proxy offers it nothing. An account made in a directory again under the same distinguished name keeps
  the pins of the first.
- A worker trusts the authorities its machine trusts and goes through the proxy it names (`areyto_kit::http`); a
  loopback server is reached straight. A private authority is added to that machine, and the worker restarted.


The plugin host adapts each `cibucan_receivers` provider to one cast target. The target id is the provider id and its
destinations are the devices it reports. `[[plugins.receivers]]` takes the provider id and device addresses to add at
startup. Casting needs the right `play.cast` and a profile allowing `net.connect`, as the default does. Session grants cover the item's
selected input, alternate choices and artwork. Ticketed bytes answer cross-origin reads and Range preflights.
