//! The vocabularies areyto starts with: film genres, IANA's service names, and the tree of network
//! protocols a capture's packets are classified under.
//!
//! [`Basic`] is one vocabulary provider with three vocabularies. `genre.film` is a flat, open list
//! of film genres with the spellings they are found under. `iana.services` is IANA's service name
//! registry, each service found by its name or its ports (`443/tcp`). `protocol` is a tree whose
//! term ids are paths, `eth/ipv4/tcp/tls`, so a value is under every prefix of its path.

#![forbid(unsafe_code)]

use std::sync::OnceLock;

use areyto_api::Vocabulary;
use areyto_api::error;
use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::kinds::vocabulary::{Term, TermPage, VocabularyInfo};

/// Film genres.
pub const GENRE_FILM: &str = "genre.film";
/// IANA's service names.
pub const IANA_SERVICES: &str = "iana.services";
/// Network protocols, as a tree of paths.
pub const PROTOCOL: &str = "protocol";

/// Terms in one page.
pub const PAGE: usize = 500;

/// IANA's registry, as `refresh_iana.py` writes it.
const IANA_TEXT: &str = include_str!("../data/iana-services.txt");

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

fn services() -> Vec<Term> {
    IANA_TEXT
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.splitn(3, '\t');
            let (name, ports, description) =
                (fields.next()?, fields.next()?, fields.next().unwrap_or(""));
            let label = if description.is_empty() {
                name
            } else {
                description
            };
            // Found by its name through its id, and by each of its ports.
            let aliases = ports
                .split(' ')
                .filter(|p| !p.is_empty())
                .map(String::from)
                .collect();
            Some(term(name, label, None, aliases))
        })
        .collect()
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

fn vocabulary(id: &str) -> Result<&'static [Term], ProviderError> {
    static GENRE: OnceLock<Vec<Term>> = OnceLock::new();
    static SERVICES: OnceLock<Vec<Term>> = OnceLock::new();
    static TREE: OnceLock<Vec<Term>> = OnceLock::new();
    Ok(match id {
        GENRE_FILM => GENRE.get_or_init(genres),
        IANA_SERVICES => SERVICES.get_or_init(services),
        PROTOCOL => TREE.get_or_init(protocols),
        other => return Err(error::not_found(&format!("no vocabulary {other}"))),
    })
}

/// Film genres, IANA's service names and the protocol tree, as a vocabulary provider.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Vocabulary, crate = ::areyto_api::guatiao, id = "areyto_vocabularies_basic", name = "Basic vocabularies")]
pub struct Basic;

impl Vocabulary for Basic {
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError> {
        let info =
            |id: &str, title: &str, hierarchical: bool| -> Result<VocabularyInfo, ProviderError> {
                Ok(VocabularyInfo {
                    id: id.to_string(),
                    title: title.to_string(),
                    hierarchical,
                    open: true,
                    size: Some(vocabulary(id)?.len() as u64),
                })
            };
        Ok(vec![
            info(GENRE_FILM, "Film genres", false)?,
            info(IANA_SERVICES, "IANA service names", false)?,
            info(PROTOCOL, "Network protocols", true)?,
        ])
    }

    fn terms(&self, id: &str, cursor: &str) -> Result<TermPage, ProviderError> {
        let terms = vocabulary(id)?;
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
        Ok(vocabulary(id)?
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
