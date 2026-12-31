//! The names networks are described by: the services file's, and the vocabularies they are terms of.

use alloc::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use areyto_api::kinds::vocabulary::Term;

/// The vocabulary of service names, a term's aliases its ports as `443/tcp`.
pub const SERVICES: &str = "iana.services";

/// The vocabulary of protocols, a term's id the path of names down to it: `eth/ipv4/tcp/tls`.
pub const PROTOCOLS: &str = "protocol";

/// The services file this system keeps: `/etc/services`, or Windows' copy under `SystemRoot`.
pub fn system_services() -> PathBuf {
    if cfg!(windows) {
        let root = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        root.join(r"System32\drivers\etc\services")
    } else {
        PathBuf::from("/etc/services")
    }
}

/// One service of a services file while it is gathered.
struct Service {
    lowest: u16,
    label: String,
    ports: Vec<String>,
    aliases: Vec<String>,
}

/// The terms of a services file (`name port/transport [alias...] [# comment]` a line): one term a
/// name, ordered by lowest port then name; its label the first comment given, else its name; its
/// aliases its ports as `443/tcp`, then its other names.
pub fn parse_services(text: &str) -> Vec<Term> {
    let mut by_name: BTreeMap<String, Service> = BTreeMap::new();
    for line in text.lines() {
        let (entry, comment) = line.split_once('#').unwrap_or((line, ""));
        let mut words = entry.split_whitespace();
        let (Some(name), Some(port)) = (words.next(), words.next()) else {
            continue;
        };
        let Some((number, transport)) = port.split_once('/') else {
            continue;
        };
        let Ok(number) = number.parse::<u16>() else {
            continue;
        };
        let service = by_name
            .entry(name.to_lowercase())
            .or_insert_with(|| Service {
                lowest: number,
                label: String::new(),
                ports: Vec::new(),
                aliases: Vec::new(),
            });
        service.lowest = service.lowest.min(number);
        if service.label.is_empty() {
            service.label = comment.trim().to_string();
        }
        let port = format!("{number}/{}", transport.to_lowercase());
        if !service.ports.contains(&port) {
            service.ports.push(port);
        }
        for alias in words {
            if !service
                .aliases
                .iter()
                .any(|a| a.eq_ignore_ascii_case(alias))
            {
                service.aliases.push(alias.to_string());
            }
        }
    }
    let mut services: Vec<(String, Service)> = by_name.into_iter().collect();
    services.sort_by(|(a, x), (b, y)| x.lowest.cmp(&y.lowest).then_with(|| a.cmp(b)));
    services
        .into_iter()
        .map(|(name, service)| {
            let label = if service.label.is_empty() {
                name.clone()
            } else {
                service.label
            };
            let mut aliases = service.ports;
            aliases.extend(service.aliases);
            Term {
                id: name,
                label,
                parent: None,
                aliases,
            }
        })
        .collect()
}

/// The terms of the services file at `path`, read once a path; a file that cannot be read gives
/// none, and the vocabulary, being open, still keeps a capture's bare `443/tcp`.
pub fn services(path: &Path) -> &'static [Term] {
    static READ: OnceLock<Mutex<HashMap<PathBuf, &'static [Term]>>> = OnceLock::new();
    let mut read = READ
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(terms) = read.get(path) {
        return terms;
    }
    let terms = std::fs::read_to_string(path)
        .map(|text| parse_services(&text))
        .unwrap_or_default();
    // A process reads a handful of paths at most, so each table lives as long as the process.
    let terms: &'static [Term] = Box::leak(terms.into_boxed_slice());
    read.insert(path.to_path_buf(), terms);
    terms
}

/// The name this system's services file gives `port` over `transport` (`tcp`, `udp`).
pub fn service(port: u16, transport: &str) -> Option<&'static str> {
    find(services(&system_services()), &format!("{port}/{transport}"))
        .next()
        .map(|t| t.id.as_str())
}

/// The terms whose id, label or an alias is `text`, trimmed and in any case.
pub fn find<'t>(terms: &'t [Term], text: &str) -> impl Iterator<Item = &'t Term> + use<'t> {
    let text = text.trim().to_lowercase();
    terms.iter().filter(move |t| {
        core::iter::once(&t.id)
            .chain([&t.label])
            .chain(&t.aliases)
            .any(|name| name.to_lowercase() == text)
    })
}
