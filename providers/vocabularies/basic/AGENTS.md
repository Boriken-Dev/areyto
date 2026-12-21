# `areyto-vocabulary-basic` — API header

Header-file-style reference for the `areyto-vocabulary-basic` crate: every public item with its signature,
contract and gotchas, so the crate can be used without reading its source. It ships inside the package and is
self-contained. Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api` only. No `unsafe`. `plugin/` beside it is the `cdylib`
areyto loads: `areyto_api::guatiao::providers!(areyto_vocabulary_basic::Basic)`.

## Items

```rust
pub const GENRE_FILM: &str = "genre.film";
pub const IANA_SERVICES: &str = "iana.services";
pub const PROTOCOL: &str = "protocol";
pub const PAGE: usize = 500;

#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct BasicConfig {
    #[map(default)] pub services: String,   // the services file `iana.services` reads; empty: the system's
}

#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_vocabulary_basic`, kind Vocabulary,
pub struct Basic { /* private */ }           // config BasicConfig
impl TryFrom<BasicConfig> for Basic { type Error = ProviderError; }   // a named file that is missing: not_found
impl Basic {
    pub fn with_services(path: impl Into<PathBuf>) -> Basic;
}

pub fn parse_services(text: &str) -> Vec<Term>;
```

- `Basic::default()` reads the system's services file: `/etc/services`, on Windows
  `%SystemRoot%\System32\drivers\etc\services`. Each path is read once a process and kept; a file that cannot be
  read gives no services (the vocabulary is open, so a capture's `443/tcp` is still kept).
- `parse_services`: lines `name port/transport [alias...] [# comment]`; a line without a numeric `port/transport`
  is skipped.

## `Basic` as a `Vocabulary`

- `describe`: three vocabularies, all `open`, each with its `size`: `genre.film` ("Film genres", flat),
  `iana.services` ("IANA service names", flat), `protocol` ("Network protocols", `hierarchical`).
- `terms(id, cursor)`: pages of at most `PAGE` terms in a fixed order; `cursor` is `""` to start, then each
  page's `next`, absent on the last page. Another vocabulary id is `not_found`; a cursor that is not one this
  returned (not a number, `0`, past the end) is `bad_value`.
- `lookup(id, text)`: every term whose id, label or an alias equals `text` trimmed, any case; none is an empty list.
  An unknown id is `not_found`.

## The vocabularies

- `genre.film`: 29 terms, ids lowercase with `_` (`science_fiction`, `film_noir`, `tv_movie`), labels in sentence
  case, aliases the other spellings (`Sci-Fi`, `SciFi`, `Science-Fiction`, `SF`).
- `iana.services`: one term per service name of the services file, ordered by lowest port then name; id the
  name, lowercase; label the first comment given for it (the name when there is none); aliases its ports as
  `<port>/<transport>` (`443/tcp`, `443/udp`), then its other names (`www` for `http`).
- `protocol`: term ids are paths of protocol names joined by `/`; a term's parent is its path without the last
  name. Roots are the link types `eth`, `wlan`, `sll`, `null` and, for raw IP captures, `ipv4` and `ipv6`. Below
  them: `vlan` under `eth`; `ipv4`, `ipv6` under each link and `vlan`; `arp` under `eth`, `vlan`, `wlan`, `sll`;
  `tcp`, `udp`, `sctp`, `gre`, `esp` under IP, `icmp` under `ipv4`, `icmpv6` under `ipv6`; over TCP `tls`, `http`,
  `ssh`, `dns`, `smtp`, `imap`, `pop3`, `ftp`, `telnet`, `smb`, `rdp`, `ldap`, `kerberos`, `mqtt`, `bgp`,
  `postgresql`, `mysql`, `syslog`, `sip`, `stun`; `http` over `tls`; over UDP `dns`, `mdns`, `ldap`, `kerberos`,
  `quic`, `ntp`, `dhcp` (IPv4 paths only), `dhcpv6` (IPv6 paths only), `tftp`, `snmp`, `syslog`, `ssdp`, `sip`,
  `rtp`, `stun`, `wireguard`; `http3` over `quic`. Each term's label is the protocol's name as shown (`TLS`,
  `IEEE 802.11`) and its alias the bare protocol name, so `lookup(PROTOCOL, "tls")` gives every path ending in
  `tls`.

## Gotchas

- The protocol tree lists common stacks only; the vocabulary is open, so a dissector may store a path it does not
  list (`eth/vlan/vlan/ipv4`), and "under" still works on the path's prefixes.
- What `iana.services` holds depends on the machine: a full `/etc/services` lists several hundred services,
  Windows' copy fewer, a minimal container none.
