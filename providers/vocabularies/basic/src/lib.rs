//! The vocabularies areyto starts with: film genres, IANA's service names, and the tree of network
//! protocols a capture's packets are classified under.
//!
//! [`Basic`] is one vocabulary provider with three vocabularies. `genre.film` is a flat, open list
//! of film genres with the spellings they are found under. `iana.services` is the system's services
//! file (IANA's service names), each service found by its name, its aliases or its ports
//! (`443/tcp`). `protocol` is a tree whose term ids are paths, `eth/ipv4/tcp/tls`, so a value is
//! under every prefix of its path.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use areyto_api::Vocabulary;
use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Provider, Schema, ToValue};
use areyto_api::kinds::vocabulary::{Term, TermPage, VocabularyInfo};

/// Film genres.
pub const GENRE_FILM: &str = "genre.film";
/// IANA's service names, as the services file lists them.
pub const IANA_SERVICES: &str = "iana.services";
/// Network protocols, as a tree of paths.
pub const PROTOCOL: &str = "protocol";

/// Terms in one page.
pub const PAGE: usize = 500;

/// Film genres: id, label, other spellings.
const GENRES: &[(&str, &str, &[&str])] = &[
    ("action", "Action", &[]),
    ("adventure", "Adventure", &[]),
    ("animation", "Animation", &["Animated"]),
    ("biography", "Biography", &["Biopic", "Biographical"]),
    ("comedy", "Comedy", &[]),
    ("crime", "Crime", &[]),
    ("disaster", "Disaster", &[]),
    ("documentary", "Documentary", &[]),
    ("drama", "Drama", &[]),
    ("experimental", "Experimental", &["Avant-garde"]),
    ("family", "Family", &[]),
    ("fantasy", "Fantasy", &[]),
    ("film_noir", "Film noir", &["Film-Noir", "Noir"]),
    ("history", "History", &["Historical"]),
    ("horror", "Horror", &[]),
    ("martial_arts", "Martial arts", &["Martial-Arts", "Kung fu"]),
    ("music", "Music", &[]),
    ("musical", "Musical", &[]),
    ("mystery", "Mystery", &[]),
    ("romance", "Romance", &["Romantic"]),
    (
        "science_fiction",
        "Science fiction",
        &["Sci-Fi", "SciFi", "Science-Fiction", "SF"],
    ),
    ("short", "Short", &["Short film"]),
    ("sport", "Sport", &["Sports"]),
    ("spy", "Spy", &["Espionage"]),
    ("superhero", "Superhero", &[]),
    ("thriller", "Thriller", &["Suspense"]),
    ("tv_movie", "TV movie", &["TV-Movie", "Television film"]),
    ("war", "War", &[]),
    ("western", "Western", &[]),
];

/// Protocols: name, label, and the protocols each is carried in. A name with no carrier is a
/// root: a capture's link type, or IP itself in a raw capture.
const PROTOCOLS: &[(&str, &str, &[&str])] = &[
    ("eth", "Ethernet", &[]),
    ("wlan", "IEEE 802.11", &[]),
    ("sll", "Linux cooked capture", &[]),
    ("null", "Loopback", &[]),
    ("vlan", "IEEE 802.1Q VLAN", &["eth"]),
    ("ipv4", "IPv4", &["", "eth", "vlan", "wlan", "sll", "null"]),
    ("ipv6", "IPv6", &["", "eth", "vlan", "wlan", "sll", "null"]),
    ("arp", "ARP", &["eth", "vlan", "wlan", "sll"]),
    ("tcp", "TCP", &["ipv4", "ipv6"]),
    ("udp", "UDP", &["ipv4", "ipv6"]),
    ("sctp", "SCTP", &["ipv4", "ipv6"]),
    ("icmp", "ICMP", &["ipv4"]),
    ("icmpv6", "ICMPv6", &["ipv6"]),
    ("gre", "GRE", &["ipv4", "ipv6"]),
    ("esp", "IPsec ESP", &["ipv4", "ipv6"]),
    ("tls", "TLS", &["tcp"]),
    ("http", "HTTP", &["tcp", "tls"]),
    ("ssh", "SSH", &["tcp"]),
    ("dns", "DNS", &["tcp", "udp"]),
    ("mdns", "Multicast DNS", &["udp"]),
    ("smtp", "SMTP", &["tcp"]),
    ("imap", "IMAP", &["tcp"]),
    ("pop3", "POP3", &["tcp"]),
    ("ftp", "FTP", &["tcp"]),
    ("telnet", "Telnet", &["tcp"]),
    ("smb", "SMB", &["tcp"]),
    ("rdp", "RDP", &["tcp"]),
    ("ldap", "LDAP", &["tcp", "udp"]),
    ("kerberos", "Kerberos", &["tcp", "udp"]),
    ("mqtt", "MQTT", &["tcp"]),
    ("bgp", "BGP", &["tcp"]),
    ("postgresql", "PostgreSQL", &["tcp"]),
    ("mysql", "MySQL", &["tcp"]),
    ("quic", "QUIC", &["udp"]),
    ("http3", "HTTP/3", &["quic"]),
    ("ntp", "NTP", &["udp"]),
    ("dhcp", "DHCP", &["udp"]),
    ("dhcpv6", "DHCPv6", &["udp"]),
    ("tftp", "TFTP", &["udp"]),
    ("snmp", "SNMP", &["udp"]),
    ("syslog", "Syslog", &["udp", "tcp"]),
    ("ssdp", "SSDP", &["udp"]),
    ("sip", "SIP", &["udp", "tcp"]),
    ("rtp", "RTP", &["udp"]),
    ("stun", "STUN", &["udp", "tcp"]),
    ("wireguard", "WireGuard", &["udp"]),
];

/// Protocols that ride on one IP version only, whatever carries them.
const IP_ONLY: &[(&str, &str)] = &[("dhcp", "ipv4"), ("dhcpv6", "ipv6")];

fn term(id: &str, label: &str, parent: Option<String>, aliases: Vec<String>) -> Term {
    Term {
        id: id.to_string(),
        label: label.to_string(),
        parent,
        aliases,
    }
}

fn genres() -> Vec<Term> {
    GENRES
        .iter()
        .map(|(id, label, aliases)| {
            term(
                id,
                label,
                None,
                aliases.iter().map(|a| (*a).to_string()).collect(),
            )
        })
        .collect()
}

/// The services file this system keeps: `/etc/services`, or Windows' copy under `SystemRoot`.
fn system_services() -> PathBuf {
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
            term(&name, &label, None, aliases)
        })
        .collect()
}

/// The terms of the services file at `path`, read once a path; a file that cannot be read gives
/// none, and the vocabulary, being open, still keeps a capture's bare `443/tcp`.
fn services(path: &Path) -> &'static [Term] {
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

/// The protocol tree: every path from a root down through the carriers each protocol names.
fn protocols() -> Vec<Term> {
    let mut out: Vec<Term> = Vec::new();
    // Each pass adds the paths whose carrier path is already known; the table is acyclic, so
    // the paths stop growing after as many passes as the deepest path is long.
    let mut frontier: Vec<String> = Vec::new();
    for (name, label, carriers) in PROTOCOLS {
        if carriers.is_empty() || carriers.contains(&"") {
            out.push(term(name, label, None, vec![(*name).to_string()]));
            frontier.push((*name).to_string());
        }
    }
    while !frontier.is_empty() {
        let mut next = Vec::new();
        for parent in &frontier {
            let last = parent.rsplit('/').next().unwrap_or(parent);
            for (name, label, carriers) in PROTOCOLS {
                if !carriers.contains(&last) {
                    continue;
                }
                let ip_ok = IP_ONLY
                    .iter()
                    .all(|(only, ip)| *only != *name || parent.split('/').any(|p| p == *ip));
                if !ip_ok {
                    continue;
                }
                let path = format!("{parent}/{name}");
                out.push(term(
                    &path,
                    label,
                    Some(parent.clone()),
                    vec![(*name).to_string()],
                ));
                next.push(path);
            }
        }
        frontier = next;
    }
    out
}

/// How the basic vocabularies are set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct BasicConfig {
    /// The services file `iana.services` reads, in `/etc/services`' format; empty reads the
    /// system's own.
    #[map(default)]
    pub services: String,
}

/// Film genres, IANA's service names and the protocol tree, as a vocabulary provider.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Vocabulary, crate = ::areyto_api::guatiao, id = "areyto_vocabulary_basic", name = "Basic vocabularies", config = BasicConfig)]
pub struct Basic {
    services: Option<PathBuf>,
}

impl TryFrom<BasicConfig> for Basic {
    type Error = ProviderError;

    /// A named services file must exist when the provider is built.
    fn try_from(config: BasicConfig) -> Result<Basic, ProviderError> {
        if config.services.trim().is_empty() {
            return Ok(Basic::default());
        }
        let path = PathBuf::from(config.services.trim());
        std::fs::metadata(&path)
            .map_err(|e| error::not_found(&format!("no services file {}: {e}", path.display())))?;
        Ok(Basic::with_services(path))
    }
}

impl Basic {
    /// The vocabularies, `iana.services` read from the services file at `path` instead of the
    /// system's.
    pub fn with_services(path: impl Into<PathBuf>) -> Basic {
        Basic {
            services: Some(path.into()),
        }
    }

    fn vocabulary(&self, id: &str) -> Result<&'static [Term], ProviderError> {
        static GENRE: OnceLock<Vec<Term>> = OnceLock::new();
        static TREE: OnceLock<Vec<Term>> = OnceLock::new();
        Ok(match id {
            GENRE_FILM => GENRE.get_or_init(genres),
            IANA_SERVICES => match &self.services {
                Some(path) => services(path),
                None => services(&system_services()),
            },
            PROTOCOL => TREE.get_or_init(protocols),
            other => return Err(error::not_found(&format!("no vocabulary {other}"))),
        })
    }
}

impl Vocabulary for Basic {
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError> {
        let info =
            |id: &str, title: &str, hierarchical: bool| -> Result<VocabularyInfo, ProviderError> {
                Ok(VocabularyInfo {
                    id: id.to_string(),
                    title: title.to_string(),
                    hierarchical,
                    open: true,
                    size: Some(self.vocabulary(id)?.len() as u64),
                })
            };
        Ok(vec![
            info(GENRE_FILM, "Film genres", false)?,
            info(IANA_SERVICES, "IANA service names", false)?,
            info(PROTOCOL, "Network protocols", true)?,
        ])
    }

    fn terms(&self, id: &str, cursor: &str) -> Result<TermPage, ProviderError> {
        let terms = self.vocabulary(id)?;
        let start = if cursor.is_empty() {
            0
        } else {
            cursor
                .parse::<usize>()
                .ok()
                .filter(|n| *n > 0 && *n < terms.len())
                .ok_or_else(|| error::bad_value(&format!("not a cursor of {id}: {cursor}")))?
        };
        let end = (start + PAGE).min(terms.len());
        Ok(TermPage {
            terms: terms[start..end].to_vec(),
            next: (end < terms.len()).then(|| end.to_string()),
        })
    }

    fn lookup(&self, id: &str, text: &str) -> Result<Vec<Term>, ProviderError> {
        let text = text.trim();
        Ok(self
            .vocabulary(id)?
            .iter()
            .filter(|t| {
                t.id.eq_ignore_ascii_case(text)
                    || t.label.to_lowercase() == text.to_lowercase()
                    || t.aliases
                        .iter()
                        .any(|a| a.to_lowercase() == text.to_lowercase())
            })
            .cloned()
            .collect())
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
