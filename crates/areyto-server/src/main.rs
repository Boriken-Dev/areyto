//! `areyto`: the server binary.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::path::PathBuf;
use std::process::ExitCode;

use areyto_core::profile::ComputeProfile;
use areyto_core::{Settings, SqliteStore, Store as _, lease};
use areyto_server::access::Access;
use areyto_server::api::Running;
use areyto_server::config::{self, Loaded};
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use areyto_server::worker::{self, Worker};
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
    /// Serves the API until stopped; prints `listening on <url>` once it listens.
    Serve,
    /// Makes a bearer key for a new account and prints it, once.
    Key {
        /// The account's name.
        name: String,
        /// A group it belongs to; repeat for more. `admin` holds every right on a fresh node.
        #[arg(long = "group")]
        groups: Vec<String>,
    },
    /// Works for the server `[worker]` names: claims the jobs this node can run, runs them and sends back what they
    /// found, until stopped.
    Worker,
    /// Grants rights (`read`, `full`, `play.replay`, ...) to `group:<g>`, `account:<name>` or `any`.
    Grant {
        /// Who: `group:<g>`, `account:<name>`, `person:<id>` or `any`.
        subject: String,
        /// The rights or aliases.
        #[arg(required = true)]
        rights: Vec<String>,
    },
}

fn access(loaded: &Loaded) -> Result<Access, String> {
    Access::open(&loaded.state_dir().join("access")).map_err(|e| e.to_string())
}

fn serve(loaded: &Loaded) -> Result<(), String> {
    let state = loaded.state_dir();
    std::fs::create_dir_all(&state).map_err(|e| format!("{}: {e}", state.display()))?;
    let catalog = loaded.database();
    let mut store = SqliteStore::open(&catalog, Settings::default())
        .map_err(|e| format!("{}: {e}", catalog.display()))?;
    let identity = loaded.config.node.identity();
    let ttl = loaded.config.node.lease();
    store
        .put_node(&identity)
        .map_err(|e| format!("{}: {e}", catalog.display()))?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let host = PluginHost::scan(&loaded.plugin_path(&exe));
    let summary = host.summary();
    eprintln!(
        "areyto: {} plugin libraries loaded, {} skipped, {} failed",
        summary.loaded.len(),
        summary.skipped.len(),
        summary.failed.len()
    );
    let node = Node::new(store, host, access(loaded)?);
    node.set_identity(identity.clone(), ttl);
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
    let node = Arc::new(node);
    hold_leader(Arc::clone(&node), catalog, identity.id, ttl)?;
    let running = Running::start(node, &loaded.config.server.listen)
        .map_err(|e| format!("{}: {e}", loaded.config.server.listen))?;
    println!("listening on {}", running.url());
    running.wait();
    Ok(())
}

/// Holds the catalog's `leader` lease for this node on a connection of its own, so a scan holding the catalog
/// does not let it lapse: tried every third of `ttl`, taken when free or lapsed.
fn hold_leader(node: Arc<Node>, catalog: PathBuf, id: String, ttl: Duration) -> Result<(), String> {
    let mut store = SqliteStore::open(&catalog, Settings::default())
        .map_err(|e| format!("{}: {e}", catalog.display()))?;
    std::thread::Builder::new()
        .name("areyto-leader".to_string())
        .spawn(move || {
            let mut leading = false;
            loop {
                // Counted from before asking: the lease runs from when the catalog granted it, at the latest.
                let asked = std::time::Instant::now();
                let held =
                    lease::acquire(&mut store, lease::LEADER, &id, ttl).unwrap_or_else(|e| {
                        eprintln!("areyto: the leader lease: {e}");
                        false
                    });
                // Vouch for two thirds of the lease: the next try comes at one third.
                node.set_leader(held.then(|| asked + ttl * 2 / 3));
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
    );
    let idle = Duration::from_secs(loaded.config.worker.idle_s.unwrap_or(5).max(1));
    println!("working for {server} as {}", worker.node().id);
    worker
        .run_until(&AtomicBool::new(false), idle)
        .map_err(|e| e.to_string())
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
        Command::Check => {
            let file = loaded
                .file
                .as_deref()
                .map_or_else(|| "none".to_string(), |f| f.display().to_string());
            println!("config: {file}");
            println!("listen: {}", loaded.config.server.listen);
            println!("state: {}", loaded.state_dir().display());
            println!("catalog: {}", loaded.database().display());
            Ok(())
        }
        Command::Serve => serve(&loaded),
        Command::Worker => work(&loaded),
        Command::Key { name, groups } => access(&loaded).and_then(|access| {
            let groups: Vec<&str> = groups.iter().map(String::as_str).collect();
            let key = access.add_key(&name, &groups).map_err(|e| e.to_string())?;
            println!("{key}");
            Ok(())
        }),
        Command::Grant { subject, rights } => access(&loaded).and_then(|access| {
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
