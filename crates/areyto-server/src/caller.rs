//! Who is at the other end of a request: the client's address, and the certificate a trusted proxy says it proved.
//!
//! A header is believed only when the TCP peer is one of `[access] trusted_proxies`. The client's address is then the
//! first hop from the right of the address header that is not such a proxy, and unknown (`None`) when there is none:
//! never the proxy's own, which would put every client on the proxy's network.

extern crate alloc;

use alloc::sync::Arc;
use core::convert::Infallible;
use core::net::{IpAddr, SocketAddr};

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName};
use axum::serve::IncomingStream;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use coqui_net_acl::IpNet;
use coqui_peer_tls::CertificateFields;
use tokio::net::TcpListener;

use crate::node::Node;
use crate::tls::TlsListener;

/// The header a proxy reports the client's address in unless `[access] client_address_header` names another.
pub const ADDRESS_HEADER: &str = "x-forwarded-for";
/// The most certificates a forwarded chain may hold, the client's included.
pub const MAX_CHAIN: usize = 8;
/// The most bytes the certificate header may hold.
pub const MAX_HEADER: usize = 16 * 1024;

/// The TCP peer of a request's connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Peer(pub SocketAddr);

impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Peer(*stream.remote_addr())
    }
}

impl Connected<IncomingStream<'_, TlsListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TlsListener>) -> Self {
        Peer(*stream.remote_addr())
    }
}

/// A client certificate a trusted proxy forwarded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Presented {
    /// The chain as DER, the client's certificate first.
    pub chain: Vec<Vec<u8>>,
    /// The client's certificate's fields.
    pub leaf: CertificateFields,
}

impl Presented {
    /// `sha256:<hex>` of the client's certificate.
    pub fn fingerprint(&self) -> String {
        self.leaf.fingerprint.canonical()
    }

    /// Whether `now` (seconds since the Unix epoch) is outside the certificate's dates.
    pub fn expired(&self, now: i64) -> bool {
        now < self.leaf.not_before || now > self.leaf.not_after
    }
}

/// What a request said of a client certificate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Forwarded {
    /// None was forwarded, or none is believed: the peer is no trusted proxy, or no header is configured.
    #[default]
    Absent,
    /// The header is there and is not one chain of certificates within [`MAX_CHAIN`] and [`MAX_HEADER`].
    Unreadable,
    /// A certificate.
    Certificate(Box<Presented>),
}

/// Who a request comes from, as far as it can be told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    /// The client's address; `None` when it is not known.
    pub address: Option<IpAddr>,
    /// The client certificate forwarded with the request.
    pub certificate: Forwarded,
}

/// The proxies whose headers are believed, and which headers those are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proxies {
    trusted: Vec<IpNet>,
    address_header: HeaderName,
    certificate_header: Option<HeaderName>,
}

impl Default for Proxies {
    fn default() -> Self {
        Proxies {
            trusted: Vec::new(),
            address_header: HeaderName::from_static(ADDRESS_HEADER),
            certificate_header: None,
        }
    }
}

impl Proxies {
    /// The proxies `trusted` (addresses or networks), the header they report the client's address in and the one they
    /// forward its certificate in, if they do.
    ///
    /// # Errors
    ///
    /// Why, naming the key and the entry: one that is no address or network, one that is every address, or a name no
    /// header has.
    pub fn new(
        trusted: &[String],
        address_header: Option<&str>,
        certificate_header: Option<&str>,
    ) -> Result<Proxies, String> {
        let trusted = trusted
            .iter()
            .map(|entry| match entry.parse::<IpNet>() {
                Ok(IpNet::Any | IpNet::V4(_, 0) | IpNet::V6(_, 0)) => {
                    Err(format!("`trusted_proxies`: `{entry}` would trust everyone"))
                }
                Ok(network) => Ok(network),
                Err(why) => Err(format!("`trusted_proxies`: `{entry}`: {why}")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let header = |key: &str, name: &str| {
            name.parse::<HeaderName>()
                .map_err(|_| format!("`{key}`: `{name}` is not a header's name"))
        };
        Ok(Proxies {
            trusted,
            address_header: header(
                "client_address_header",
                address_header.unwrap_or(ADDRESS_HEADER),
            )?,
            certificate_header: certificate_header
                .map(|name| header("certificate_header", name))
                .transpose()?,
        })
    }

    /// Whether a proxy may forward certificates at all.
    pub fn forwards_certificates(&self) -> bool {
        self.certificate_header.is_some() && !self.trusted.is_empty()
    }

    fn trusts(&self, address: IpAddr) -> bool {
        self.trusted.iter().any(|network| network.contains(address))
    }

    /// Who sent a request with `headers` over a connection from `peer`.
    pub fn caller(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Caller {
        let Some(peer) = peer.map(|address| address.to_canonical()) else {
            return Caller::default();
        };
        if !self.trusts(peer) {
            return Caller {
                address: Some(peer),
                certificate: Forwarded::Absent,
            };
        }
        Caller {
            address: self.client_address(headers),
            certificate: self.certificate(headers),
        }
    }

    /// The last hop that is not a trusted proxy. A header sent twice is one list, in order; what stands before that
    /// hop is the client's own word and is not read.
    fn client_address(&self, headers: &HeaderMap) -> Option<IpAddr> {
        let values: Vec<_> = headers.get_all(&self.address_header).iter().collect();
        for value in values.into_iter().rev() {
            for hop in value.to_str().ok()?.rsplit(',') {
                let hop = hop.trim().parse::<IpAddr>().ok()?.to_canonical();
                if !self.trusts(hop) {
                    return Some(hop);
                }
            }
        }
        None
    }

    /// The chain in the one certificate header: base64 DER, comma separated, the client's certificate first. An empty
    /// header is what a proxy sends for a client with no certificate.
    fn certificate(&self, headers: &HeaderMap) -> Forwarded {
        let Some(name) = &self.certificate_header else {
            return Forwarded::Absent;
        };
        let mut values = headers.get_all(name).iter();
        let Some(value) = values.next() else {
            return Forwarded::Absent;
        };
        if values.next().is_some() || value.len() > MAX_HEADER {
            return Forwarded::Unreadable;
        }
        if value.is_empty() {
            return Forwarded::Absent;
        }
        value
            .to_str()
            .ok()
            .and_then(presented)
            .map_or(Forwarded::Unreadable, |certificate| {
                Forwarded::Certificate(Box::new(certificate))
            })
    }
}

fn presented(text: &str) -> Option<Presented> {
    let mut chain = Vec::new();
    for part in text.split(',') {
        if chain.len() == MAX_CHAIN {
            return None;
        }
        chain.push(STANDARD.decode(part.trim()).ok()?);
    }
    // Every certificate parses, not the client's alone: a chain with garbage in it is not one a proxy forwarded.
    let leaf = CertificateFields::parse(chain.first()?).ok()?;
    chain
        .iter()
        .skip(1)
        .all(|der| CertificateFields::parse(der).is_ok())
        .then_some(Presented { chain, leaf })
}

impl FromRequestParts<Arc<Node>> for Caller {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, node: &Arc<Node>) -> Result<Self, Infallible> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<Peer>>()
            .map(|ConnectInfo(Peer(peer))| peer.ip());
        Ok(node.gate().proxies().caller(peer, &parts.headers))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use coqui_peer_tls::Identity;

    use super::*;

    const PROXY: &str = "10.0.0.1";

    fn proxies() -> Proxies {
        Proxies::new(
            &[PROXY.to_owned(), "192.0.2.0/28".to_owned()],
            None,
            Some("X-Client-Cert"),
        )
        .expect("proxies")
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.append(*name, HeaderValue::from_str(value).expect("a value"));
        }
        headers
    }

    fn address(text: &str) -> Option<IpAddr> {
        Some(text.parse().expect("an address"))
    }

    fn base64(identity: &Identity) -> String {
        STANDARD.encode(identity.certificate_der())
    }

    #[test]
    fn an_untrusted_peers_headers_are_ignored() {
        let identity = Identity::generate().expect("a certificate");
        let sent = headers(&[
            ("x-forwarded-for", "10.1.1.1"),
            ("x-client-cert", &base64(&identity)),
        ]);
        let caller = proxies().caller(address("203.0.113.9"), &sent);
        assert_eq!(caller.address, address("203.0.113.9"));
        assert_eq!(caller.certificate, Forwarded::Absent);
        assert_eq!(proxies().caller(None, &sent), Caller::default());
    }

    #[test]
    fn the_client_is_the_first_untrusted_hop_from_the_right() {
        let seen = |pairs: &[(&'static str, &str)]| {
            proxies().caller(address(PROXY), &headers(pairs)).address
        };
        assert_eq!(
            seen(&[("x-forwarded-for", "10.1.1.1, 203.0.113.9")]),
            address("203.0.113.9"),
            "what the client wrote itself is to the left"
        );
        assert_eq!(
            seen(&[("x-forwarded-for", "10.1.1.1, 203.0.113.9, 192.0.2.3")]),
            address("203.0.113.9"),
            "a trusted proxy is passed over"
        );
        assert_eq!(
            seen(&[
                ("x-forwarded-for", "10.1.1.1"),
                ("x-forwarded-for", "203.0.113.9")
            ]),
            address("203.0.113.9"),
            "a proxy that adds a header of its own adds it last"
        );
        assert_eq!(
            seen(&[("x-forwarded-for", "::ffff:203.0.113.9")]),
            address("203.0.113.9")
        );
        assert_eq!(
            proxies()
                .caller(
                    address("::ffff:10.0.0.1"),
                    &headers(&[("x-forwarded-for", "203.0.113.9")])
                )
                .address,
            address("203.0.113.9"),
            "a dual-stack socket's spelling of the proxy"
        );
    }

    #[test]
    fn a_missing_malformed_or_all_trusted_list_is_an_unknown_address() {
        for pairs in [
            &[][..],
            &[("x-forwarded-for", "")],
            &[("x-forwarded-for", "192.0.2.3, 10.0.0.1")],
            &[("x-forwarded-for", "10.1.1.1, unknown")],
            &[("x-forwarded-for", "10.1.1.1, 203.0.113.9:443")],
            &[("x-forwarded-for", "10.1.1.1,")],
        ] {
            let caller = proxies().caller(address(PROXY), &headers(pairs));
            assert_eq!(caller.address, None, "{pairs:?}");
        }
    }

    #[test]
    fn a_forwarded_chain_is_read_leaf_first_and_anything_else_is_unreadable() {
        let leaf = Identity::generate().expect("a certificate");
        let issuer = Identity::generate().expect("a certificate");
        let read = |value: &str| {
            proxies()
                .caller(address(PROXY), &headers(&[("x-client-cert", value)]))
                .certificate
        };
        let Forwarded::Certificate(presented) =
            read(&format!("{}, {}", base64(&leaf), base64(&issuer)))
        else {
            panic!("a chain of two is read");
        };
        assert_eq!(presented.chain.len(), 2);
        assert_eq!(presented.fingerprint(), leaf.fingerprint().canonical());
        assert_eq!(read(""), Forwarded::Absent);
        let nine = vec![base64(&leaf); MAX_CHAIN + 1].join(",");
        assert!(nine.len() <= MAX_HEADER, "refused for its count");
        let long = "A".repeat(MAX_HEADER + 4);
        for bad in [
            "not base64!",
            "AAAA",
            &format!("{},", base64(&leaf)),
            &format!("{},AAAA", base64(&leaf)),
            &nine,
            &long,
        ] {
            assert_eq!(read(bad), Forwarded::Unreadable);
        }
        let twice = headers(&[
            ("x-client-cert", &base64(&leaf)),
            ("x-client-cert", &base64(&issuer)),
        ]);
        assert_eq!(
            proxies().caller(address(PROXY), &twice).certificate,
            Forwarded::Unreadable
        );
    }

    #[test]
    fn a_proxy_that_is_everyone_or_no_address_is_refused_by_name() {
        for bad in ["any", "0.0.0.0/0", "::/0", "proxy.lan"] {
            let why = Proxies::new(&[bad.to_owned()], None, None).expect_err("refused");
            assert!(
                why.contains(bad) && why.contains("trusted_proxies"),
                "{why}"
            );
        }
        let why = Proxies::new(&[], None, Some("no header")).expect_err("refused");
        assert!(why.contains("certificate_header"), "{why}");
    }
}
