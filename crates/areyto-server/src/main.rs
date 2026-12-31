//! `areyto`: the server binary.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::path::PathBuf;
use std::process::ExitCode;

use areyto_core::profile::ComputeProfile;
use areyto_core::store::Location;
use areyto_core::{DbStore, Settings, Store as _, nodes};
use areyto_server::access::Access;
use areyto_server::api::Running;
use areyto_server::config::{self, Loaded};
use areyto_server::gate::Gate;
use areyto_server::launch::Launch;
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use areyto_server::worker::{self, Worker};
use areyto_server::{events, roles, schedule};
use clap::{Parser, Subcommand};
use core::sync::atomic::AtomicBool;

/// The areyto media and capture catalog server.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Cli {
    /// The configuration file; else `AREYTO_CONFIG`, the user's and the system's
    /// `areyto/areyto.cfg`.
    #[arg(long, short, global = true)]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Reads the configuration and prints where the server would keep its state.
    Check,
    /// Serves the catalog in the roles `[server] roles` names until stopped: prints `listening on <url>` once it
    /// listens (`web`), else `working on <catalog> as <node>`.
    Serve,
    /// Makes a bearer key for a new account in the catalog and prints it, once; with `--rotate`, a new key for an
    /// account that has one, printed once; with `--remove`, removes an account's key. Every process on the catalog
    /// refuses a replaced or removed key from its next request.
    Key {
        /// The new account's name.
        #[arg(
            required_unless_present_any = ["remove", "rotate"],
            conflicts_with_all = ["remove", "rotate"]
        )]
        name: Option<String>,
        /// A group the new account belongs to; repeat for more. `admin` holds every right on a fresh node.
        #[arg(long = "group", conflicts_with_all = ["remove", "rotate"])]
        groups: Vec<String>,
        /// Removes the key of the account NAME.
        #[arg(long, value_name = "NAME", conflicts_with = "rotate")]
        remove: Option<String>,
        /// Replaces the key of the account NAME, its groups kept, and prints the new one.
        #[arg(long, value_name = "NAME")]
        rotate: Option<String>,
    },
    /// Prints the catalog's accounts, one a line: the name, `key`, `password` or `certificate` (pins that cannot be
    /// used), the groups, and `enabled`, `disabled` or `cannot be used: ` and why, separated by tabs.
    Accounts,
    /// Works for the server `[worker]` names: claims the jobs this node can run, runs them and sends back what they
    /// found, until stopped.
    Worker,
    /// Grants rights (`read`, `full`, `play.replay`, ...) to `group:<g>`, `account:<name>` or `any`, in the catalog;
    /// refused while `[access] grants` sets them.
    Grant {
        /// Who: `group:<g>`, `account:<name>`, `person:<id>` or `any`.
        subject: String,
        /// The rights or aliases.
        #[arg(required = true)]
        rights: Vec<String>,
    },
    /// Makes a password account in the catalog, its password read as one line from standard input (never an
    /// argument, which other users can see); with `--remove`, removes an account and every sign-in it holds.
    Password {
        /// The new account's name.
        #[arg(required_unless_present = "remove", conflicts_with = "remove")]
        name: Option<String>,
        /// A group the new account belongs to; repeat for more.
        #[arg(long = "group", conflicts_with = "remove")]
        groups: Vec<String>,
        /// Removes the account NAME.
        #[arg(long, value_name = "NAME")]
        remove: Option<String>,
    },
    /// Pins a client certificate to an account, which then signs in with it; or lists or removes pins. Every process on
    /// the catalog sees the change from its next request.
    #[command(group = clap::ArgGroup::new("what").required(true).args(["pin", "list", "waiting", "remove"]))]
    Certificate {
        /// The account --pin pins to, or the certificate --remove removes (`sha256:HEX`; all of them when absent).
        #[arg(value_name = "NAME", required_unless_present_any = ["list", "waiting", "remove"], conflicts_with_all = ["list", "waiting"])]
        name: Option<String>,
        /// Pins the certificate with this SHA-256 fingerprint (`sha256:HEX`) to the account.
        #[arg(long, value_name = "FINGERPRINT")]
        pin: Option<String>,
        /// Prints the pins of the account NAME, or of every account: a name and a fingerprint a line, separated by a tab.
        #[arg(long, value_name = "NAME", num_args = 0..=1)]
        list: Option<Option<String>>,
        /// Prints the certificates presented that nobody pinned: a fingerprint and the address it came from a line.
        #[arg(long)]
        waiting: bool,
        /// Removes the pins of the account NAME, or the one that follows it.
        #[arg(long, value_name = "NAME")]
        remove: Option<String>,
    },
    /// Providers' own tables in the catalog: list them, or drop one with its rows and facet values.
    Records {
        #[command(subcommand)]
        command: RecordsCommand,
    },
}

#[derive(Debug, Subcommand)]
enum RecordsCommand {
    /// Checks every table, column and index of the catalog, its providers' tables aside, against what this build keeps:
    /// one changed or dropped by hand, or a copy not restored whole, is named. It changes nothing.
    Check,
    /// Prints each table the catalog keeps, one a line: its name in the database, its record schema's name, its
    /// version and its generation, separated by tabs.
    List,
    /// Drops a table, named as `list` prints either name: its rows and their facet values go at once, the table when
    /// the catalog is next opened. A provider that declares it again starts it empty.
    Drop {
        /// The table's name in the database or its record schema's name.
        table: String,
    },
}

/// People and rights in the catalog, on a connection of their own.
fn access(loaded: &Loaded, opener: &Opener) -> Result<Access, String> {
    let directory = loaded.ldap().map_err(|e| e.to_string())?;
    let access = Access::open(opener.open()?, loaded.config.access.grants.as_deref())
        .map_err(|e| e.to_string())?;
    let access = match directory {
        Some(directory) => access.with_directory(directory),
        None => access,
    };
    Ok(match loaded.config.access.matcher()? {
        Some(matcher) => access.with_certificate_match(matcher),
        None => access,
    })
}

/// The configured catalog's opener, its state directory and a catalog file's folder made first.
fn catalog(loaded: &Loaded) -> Result<Opener, String> {
    let state = loaded.state_dir();
    std::fs::create_dir_all(&state).map_err(|e| format!("{}: {e}", state.display()))?;
    let catalog = loaded.catalog().map_err(|e| e.to_string())?;
    if let Some(path) = catalog.file_path()
        && let Some(folder) = path.parent()
    {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    Ok(Opener {
        catalog,
        password: loaded.database_password().map_err(|e| e.to_string())?,
        settings: Settings {
            keep_plays_days: loaded.config.server.plays_days,
            ..Settings::default()
        },
    })
}

/// Opens connections to the configured catalog, each its own.
struct Opener {
    catalog: Location,
    password: Option<String>,
    settings: Settings,
}

impl Opener {
    fn open(&self) -> Result<DbStore, String> {
        let store = DbStore::open_with_password(
            self.catalog.clone(),
            self.password.as_deref(),
            self.settings.clone(),
        )
        .map_err(|e| format!("{}: {e}", self.catalog.redacted()))?;
        if let Some(took) = store.upgraded() {
            eprintln!(
                "areyto: the catalog was brought up to this build's version in {} ms",
                took.as_millis()
            );
        }
        Ok(store)
    }
}

/// Holds a lock for as long as the process lives, so a second process never serves a catalog whose database cannot
/// be shared: its events and play sessions would stay in the process that made them. The lock is `<file>.lock`
/// beside a catalog file, else `catalog.lock` in the state directory.
fn hold_alone(catalog: &Location, state: &std::path::Path) -> Result<std::fs::File, String> {
    let path = match catalog.file_path() {
        Some(file) => {
            let mut name = file.as_os_str().to_owned();
            name.push(".lock");
            PathBuf::from(name)
        }
        None => state.join("catalog.lock"),
    };
    let file = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(format!(
            "another areyto serves this catalog ({}); its database does not support several processes at once",
            catalog.redacted()
        )),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

/// How often a web process on a shared catalog looks for settings another process changed.
const FOLLOW: Duration = Duration::from_secs(2);
/// How often the libraries due a scan are looked for.
const LOOK_FOR_SCANS: Duration = Duration::from_secs(60);

fn serve(loaded: &Loaded) -> Result<(), String> {
    let tls = loaded.tls().map_err(|e| e.to_string())?;
    let state = loaded.state_dir();
    let opener = catalog(loaded)?;
    let mut store = opener.open()?;
    let shared = store.listens();
    let _lock = if shared {
        None
    } else {
        Some(hold_alone(&opener.catalog, &state)?)
    };
    let identity = loaded.config.node.identity();
    let ttl = loaded.config.node.lease();
    store
        .put_node(&identity)
        .map_err(|e| format!("{}: {e}", opener.catalog.redacted()))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let host = PluginHost::scan(&loaded.plugin_path(&exe))
        .with_receiver_addresses(loaded.config.plugins.receivers.clone());
    let summary = host.summary();
    eprintln!(
        "areyto: {} plugin libraries loaded, {} skipped, {} failed",
        summary.loaded.len(),
        summary.skipped.len(),
        summary.failed.len()
    );
    let node = Node::new(store, host, access(loaded, &opener)?);
    node.set_launch(Launch::of(loaded, node.host())?);
    node.set_identity(identity.clone(), ttl);
    let served = &loaded.config.server.roles;
    node.set_roles(served);
    let devices = loaded.config.node.devices.clone();
    if !devices.is_empty() {
        node.set_compute(ComputeProfile {
            devices,
            ..ComputeProfile::default()
        });
    }
    if let Some(url) = &loaded.config.server.public_url {
        node.set_public_url(url);
    }
    node.sign_ins
        .set_lasting(loaded.config.access.sign_in_lasting());
    node.set_gate(Gate::new(&loaded.config.access)?)?;
    node.set_scan_store(opener.open()?);
    node.set_artwork_dir(&state.join("artwork"));
    if roles::has(served, roles::WEB) || roles::has(served, roles::WORKER) {
        node.set_output_dir(&state, &loaded.config.convert)
            .map_err(|e| format!("{}: {e}", state.display()))?;
    }
    let node = Arc::new(node);
    let web = roles::has(served, roles::WEB);
    if shared {
        let reader = if web { Some(opener.open()?) } else { None };
        events::share(&node, opener.open()?, reader)?;
        if web {
            roles::follow_settings(Arc::clone(&node), FOLLOW)?;
        }
    }
    hold_leader(Arc::clone(&node), opener.open()?, identity.id.clone(), ttl)?;
    schedule::keep_scanning(Arc::clone(&node), LOOK_FOR_SCANS)?;
    if roles::has(served, roles::WORKER) {
        let idle = Duration::from_secs(loaded.config.worker.idle_s.unwrap_or(5).max(1));
        roles::work(Arc::clone(&node), opener.open()?, idle)?;
        roles::look_up(Arc::clone(&node), opener.open()?, idle)?;
    }
    if !web {
        println!(
            "working on {} as {}",
            opener.catalog.redacted(),
            identity.id
        );
        loop {
            std::thread::park();
        }
    }
    let listen = &loaded.config.server.listen;
    let running = Running::serve(node, listen, tls.as_ref(), loaded.site())
        .map_err(|e| format!("{listen}: {e}"))?;
    println!("listening on {}", running.url());
    running.wait();
    Ok(())
}

/// Holds the catalog's `leader` lease for this node on a connection of its own, so a scan holding the catalog
/// does not let it lapse: tried every third of `ttl`, taken when free or lapsed. While it holds it, it ends the
/// temporary entries whose end passed ([`areyto_core::visibility::sweep`]) and removes the plays past their time.
fn hold_leader(
    node: Arc<Node>,
    mut store: DbStore,
    id: String,
    ttl: Duration,
) -> Result<(), String> {
    std::thread::Builder::new()
        .name("areyto-leader".to_string())
        .spawn(move || {
            let mut leading = false;
            loop {
                // Counted from before asking: the lease runs from when the catalog granted it, at the latest.
                let asked = std::time::Instant::now();
                let held = store
                    .leases(|leases, tx| leases.acquire(tx, nodes::LEADER, &id, ttl))
                    .map(|lease| lease.is_some())
                    .unwrap_or_else(|e| {
                        eprintln!("areyto: the leader lease: {e}");
                        false
                    });
                // Vouch for two thirds of the lease: the next try comes at one third.
                node.set_leader(held.then(|| asked + ttl * 2 / 3));
                if held {
                    let now = areyto_core::visibility::now();
                    let swept = now
                        .as_ref()
                        .map(|now| areyto_core::visibility::sweep(&mut store, *now));
                    if let Ok(Err(e)) = swept {
                        eprintln!("areyto: the temporary entries: {e}");
                    }
                    if let Err(e) = now.and_then(|now| store.prune_plays(now)) {
                        eprintln!("areyto: the log of plays: {e}");
                    }
                }
                if held != leading {
                    eprintln!(
                        "areyto: {id} {} the leader",
                        if held { "is" } else { "is no longer" }
                    );
                    leading = held;
                }
                std::thread::sleep(ttl / 3);
            }
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

fn work(loaded: &Loaded) -> Result<(), String> {
    let server = loaded
        .config
        .worker
        .server
        .clone()
        .ok_or("`[worker] server` names no server")?;
    let file = loaded
        .worker_key_file()
        .ok_or("`[worker] key_file` names no key file")?;
    let key = std::fs::read_to_string(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?
        .trim()
        .to_string();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let host = PluginHost::scan(&loaded.plugin_path(&exe));
    let (providers, notices) = worker::providers(&host, &loaded.config.node.sources);
    for notice in notices {
        eprintln!("areyto: {notice}");
    }
    let devices = loaded.config.node.devices.clone();
    let profile = if devices.is_empty() {
        ComputeProfile::default()
    } else {
        ComputeProfile {
            devices,
            ..ComputeProfile::default()
        }
    };
    let worker = Worker::new(
        &server,
        key,
        loaded.config.node.identity(),
        loaded.config.node.lease(),
        profile,
        Arc::new(providers),
    )
    .map_err(|e| e.to_string())?;
    let idle = Duration::from_secs(loaded.config.worker.idle_s.unwrap_or(5).max(1));
    println!("working for {server} as {}", worker.node().id);
    worker
        .run_until(&AtomicBool::new(false), idle)
        .map_err(|e| e.to_string())
}

/// `areyto key`: makes, rotates or removes; clap allows exactly one of `name`, `remove` and `rotate`.
fn key(
    access: &Access,
    name: Option<String>,
    groups: &[String],
    remove: Option<String>,
    rotate: Option<String>,
) -> Result<(), String> {
    if let Some(name) = remove {
        return if access.remove_key(&name).map_err(|e| e.to_string())? {
            Ok(())
        } else {
            Err(format!("there is no key named `{name}`"))
        };
    }
    let made = match (rotate, name) {
        (Some(name), _) => access
            .rotate_key(&name)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("there is no key named `{name}`"))?,
        (None, Some(name)) => {
            let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
            access.add_key(&name, &groups).map_err(|e| e.to_string())?
        }
        (None, None) => return Err("name an account".to_owned()),
    };
    println!("{made}");
    Ok(())
}

/// `areyto password`: makes or removes; clap allows exactly one of `name` and `remove`.
fn password(
    access: &Access,
    name: Option<String>,
    groups: &[String],
    remove: Option<String>,
) -> Result<(), String> {
    if let Some(name) = remove {
        return if access.remove(&name).map_err(|e| e.to_string())? {
            Ok(())
        } else {
            Err(format!("there is no account named `{name}`"))
        };
    }
    let name = name.ok_or("name an account")?;
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| format!("standard input: {e}"))?;
    let password = line.strip_suffix('\n').unwrap_or(&line);
    let password = password.strip_suffix('\r').unwrap_or(password);
    if password.is_empty() {
        return Err("no password on standard input".to_owned());
    }
    let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
    access
        .add_password(&name, password, &groups)
        .map_err(|e| e.to_string())
}

/// `areyto accounts`: the catalog's accounts, and why any of them cannot be used.
fn accounts(access: &Access) -> Result<(), String> {
    for account in access.accounts().map_err(|e| e.to_string())? {
        let state = match (&account.unreadable_reason, account.disabled) {
            (Some(why), _) => format!("cannot be used: {why}"),
            (None, true) => "disabled".to_owned(),
            (None, false) => "enabled".to_owned(),
        };
        println!(
            "{}\t{}\t{}\t{state}",
            account.name,
            account.kind,
            account.groups.join(",")
        );
    }
    Ok(())
}

/// `areyto certificate`: pins, lists or removes; clap allows exactly one of `pin`, `list`, `waiting` and `remove`.
fn certificate(
    access: &Access,
    name: Option<String>,
    pin: Option<String>,
    list: Option<Option<String>>,
    waiting: bool,
    remove: Option<String>,
) -> Result<(), String> {
    if let Some(account) = remove {
        return if access
            .unpin(&account, name.as_deref())
            .map_err(|e| e.to_string())?
        {
            Ok(())
        } else {
            Err(format!("`{account}` has no such certificate pinned"))
        };
    }
    if let Some(account) = list {
        for pinned in access.pins(account.as_deref()).map_err(|e| e.to_string())? {
            println!("{}\t{}", pinned.name, pinned.fingerprint);
        }
        return Ok(());
    }
    if waiting {
        for shown in access.waiting().map_err(|e| e.to_string())? {
            let from = shown.peer.as_deref().unwrap_or("unknown");
            println!("{}\t{from}", shown.shown);
        }
        return Ok(());
    }
    let (Some(name), Some(pin)) = (name, pin) else {
        return Err("name an account and a certificate".to_owned());
    };
    access.pin(&name, &pin).map(drop).map_err(|e| e.to_string())
}

/// `areyto records`: checks the catalog's tables, and lists or drops providers' own.
fn records(store: &mut DbStore, command: RecordsCommand) -> Result<(), String> {
    match command {
        RecordsCommand::Check => {
            store.check().map_err(|e| e.to_string())?;
            println!("every table is as this build keeps it");
            Ok(())
        }
        RecordsCommand::List => {
            for table in areyto_server::records::kept(&*store).map_err(|e| e.to_string())? {
                println!(
                    "{}\t{}\t{}\t{}",
                    table.table, table.name, table.version, table.generation
                );
            }
            Ok(())
        }
        RecordsCommand::Drop { table } => {
            match areyto_server::records::drop(store, &table).map_err(|e| e.to_string())? {
                Some(_) => Ok(()),
                None => Err(format!("there is no record table `{table}`")),
            }
        }
    }
}

/// Reads the files the configuration names; whether the listener speaks TLS and whether there is a directory.
fn checked(loaded: &Loaded) -> Result<(bool, bool), String> {
    let tls = loaded.tls().map_err(|e| e.to_string())?.is_some();
    let ldap = loaded.ldap().map_err(|e| e.to_string())?.is_some();
    Ok((tls, ldap))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let loaded = match config::load(cli.config.as_deref()) {
        Ok(loaded) => loaded,
        Err(e) => {
            eprintln!("areyto: {e}");
            return ExitCode::FAILURE;
        }
    };
    let done = match cli.command {
        Command::Check => checked(&loaded).and_then(|(tls, ldap)| {
            let file = loaded
                .file
                .as_deref()
                .map_or_else(|| "none".to_string(), |f| f.display().to_string());
            println!("config: {file}");
            println!("listen: {}", loaded.config.server.listen);
            println!("tls: {}", if tls { "yes" } else { "no" });
            println!("ldap: {}", if ldap { "yes" } else { "no" });
            println!("state: {}", loaded.state_dir().display());
            loaded.catalog().map_err(|e| e.to_string()).map(|catalog| {
                println!("catalog: {}", catalog.redacted());
                println!("roles: {}", loaded.config.server.roles.join(", "));
            })
        }),
        Command::Serve => serve(&loaded),
        Command::Accounts => catalog(&loaded)
            .and_then(|opener| access(&loaded, &opener))
            .and_then(|access| accounts(&access)),
        Command::Worker => work(&loaded),
        Command::Key {
            name,
            groups,
            remove,
            rotate,
        } => catalog(&loaded)
            .and_then(|opener| access(&loaded, &opener))
            .and_then(|access| key(&access, name, &groups, remove, rotate)),
        Command::Password {
            name,
            groups,
            remove,
        } => catalog(&loaded)
            .and_then(|opener| access(&loaded, &opener))
            .and_then(|access| password(&access, name, &groups, remove)),
        Command::Certificate {
            name,
            pin,
            list,
            waiting,
            remove,
        } => catalog(&loaded)
            .and_then(|opener| access(&loaded, &opener))
            .and_then(|access| certificate(&access, name, pin, list, waiting, remove)),
        Command::Records { command } => catalog(&loaded)
            .and_then(|opener| opener.open())
            .and_then(|mut store| records(&mut store, command)),
        Command::Grant { subject, rights } => catalog(&loaded)
            .and_then(|opener| access(&loaded, &opener))
            .and_then(|access| {
                let rights: Vec<&str> = rights.iter().map(String::as_str).collect();
                access.grant(&subject, &rights).map_err(|e| e.to_string())
            }),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("areyto: {e}");
            ExitCode::FAILURE
        }
    }
}
