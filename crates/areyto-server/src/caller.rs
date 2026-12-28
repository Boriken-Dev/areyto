//! Who is at the other end of a request: the client's address, and the certificate a trusted proxy says it proved, as
//! coqui-access-claims' `forwarded` reads them.
//!
//! A header is believed only when the TCP peer is one of `[access] trusted_proxies`. The client's address is then the
//! first hop from the right of the address header that is not such a proxy, and unknown (`None`) when there is none:
//! never the proxy's own, which would put every client on the proxy's network. The certificate header holds base64 DER
//! (comma separated, the client's first) or PEM, plain or percent-encoded, told apart by its content.

extern crate alloc;

use alloc::sync::Arc;
use core::convert::Infallible;
use core::net::{IpAddr, SocketAddr};

use axum::extract::connect_info::Connected;
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::HeaderMap;
use axum::http::request::Parts;
use axum::serve::IncomingStream;
pub use coqui_access_claims::forwarded::{Forwarded, Presented, Proxies};
use coqui_access_claims::forwarded::{PeerTrust, ProxyTrust, TrustError};
use tokio::net::TcpListener;

use crate::node::Node;
use crate::tls::TlsListener;

/// The header a proxy reports the client's address in unless `[access] client_address_header` names another.
pub const ADDRESS_HEADER: &str = coqui_access_claims::forwarded::DEFAULT_ADDRESS_HEADER;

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

/// Who a request comes from, as far as it can be told.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Caller {
    /// The client's address; `None` when it is not known.
    pub address: Option<IpAddr>,
    /// The client certificate forwarded with the request.
    pub certificate: Forwarded,
}

/// The proxies `trusted` (addresses or networks), the header they report the client's address in, the one they forward
/// its certificate in, if they do, and whether they check that certificate against an authority (a match by a name in
/// it needs that; a pinned fingerprint does not).
///
/// # Errors
///
/// Why, naming areyto's key and the entry: one that is no address or network, one that is every address, or a name no
/// header has.
pub fn proxies(
    trusted: &[String],
    address_header: Option<&str>,
    certificate_header: Option<&str>,
    certificate_verified: bool,
) -> Result<Proxies, String> {
    let mut trust = ProxyTrust::default();
    trust.trusted = trusted.to_vec();
    if let Some(header) = address_header {
        header.clone_into(&mut trust.address_header);
    }
    trust.certificate_header = certificate_header.map(str::to_owned);
    trust.certificate_verified = certificate_verified;
    Proxies::new(&trust, &[]).map_err(|e| refused(&e))
}

/// The proxies of nobody: every peer is the client.
pub fn nobody() -> Proxies {
    proxies(&[], None, None, false).expect("trusting nobody is no mistake")
}

/// A refusal under areyto's own key.
fn refused(e: &TrustError) -> String {
    let key = match e.key() {
        "trusted" => "trusted_proxies",
        "address_header" => "client_address_header",
        other => other,
    };
    match e.entry() {
        Some(entry) => format!("`{key}`: `{entry}`: {}", e.reason()),
        None => format!("`{key}`: {}", e.reason()),
    }
}

/// Who sent a request with `headers` over a connection from `peer`, as `proxies` believe it. Values are read as the
/// bytes they are.
pub fn caller(proxies: &Proxies, peer: Option<IpAddr>, headers: &HeaderMap) -> Caller {
    let peer = peer.map_or(PeerTrust::Untrusted, PeerTrust::Address);
    let pairs: Vec<(&str, &[u8])> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_bytes()))
        .collect();
    let read = proxies.read(peer, &pairs);
    Caller {
        address: read.address,
        certificate: read.certificate,
    }
}

impl FromRequestParts<Arc<Node>> for Caller {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, node: &Arc<Node>) -> Result<Self, Infallible> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<Peer>>()
            .map(|ConnectInfo(Peer(peer))| peer.ip());
        Ok(caller(node.gate().proxies(), peer, &parts.headers))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use coqui_peer_tls::Identity;

    use super::*;

    const PROXY: &str = "10.0.0.1";
    /// The most certificates a forwarded chain may hold, the client's included.
    const MAX_CHAIN: usize = 8;
    /// The most bytes the certificate header may hold.
    const MAX_HEADER: usize = 16 * 1024;

    /// The proxies of these tests, as `[access]` names them.
    struct Named(Proxies);

    impl Named {
        fn caller(&self, peer: Option<IpAddr>, headers: &HeaderMap) -> Caller {
            caller(&self.0, peer, headers)
        }
    }

    fn proxies() -> Named {
        Named(
            super::proxies(
                &[PROXY.to_owned(), "192.0.2.0/28".to_owned()],
                None,
                Some("X-Client-Cert"),
                false,
            )
            .expect("proxies"),
        )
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
    fn a_port_after_a_hop_is_left_out() {
        for (hop, client) in [
            ("203.0.113.9:443", "203.0.113.9"),
            ("[2001:db8::1]:4711", "2001:db8::1"),
        ] {
            let chain = format!("10.1.1.1, {hop}");
            let caller = proxies().caller(address(PROXY), &headers(&[("x-forwarded-for", &chain)]));
            assert_eq!(caller.address, address(client), "{hop}");
        }
    }

    #[test]
    fn a_missing_malformed_or_all_trusted_list_is_an_unknown_address() {
        for pairs in [
            &[][..],
            &[("x-forwarded-for", "")],
            &[("x-forwarded-for", "192.0.2.3, 10.0.0.1")],
            &[("x-forwarded-for", "10.1.1.1, unknown")],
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
            let why = super::proxies(&[bad.to_owned()], None, None, false).expect_err("refused");
            assert!(
                why.contains(bad) && why.contains("trusted_proxies"),
                "{why}"
            );
        }
        let why = super::proxies(&[], None, Some("no header"), false).expect_err("refused");
        assert!(why.contains("certificate_header"), "{why}");
    }

    /// `der` as PEM, percent-encoded as nginx's `$ssl_client_escaped_cert` writes it.
    fn escaped_pem(der: &[u8]) -> String {
        let body = STANDARD.encode(der);
        let lines: Vec<&str> = body
            .as_bytes()
            .chunks(64)
            .map(|line| core::str::from_utf8(line).expect("base64"))
            .collect();
        let pem = format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            lines.join("\n")
        );
        pem.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    char::from(b).to_string()
                }
                other => format!("%{other:02X}"),
            })
            .collect()
    }

    #[test]
    fn a_certificate_in_percent_encoded_pem_is_read_and_is_verified_only_when_the_proxy_says_so() {
        let leaf = Identity::generate().expect("a certificate");
        let sent = headers(&[("x-client-cert", &escaped_pem(leaf.certificate_der()))]);
        let Forwarded::Certificate(read) = proxies().caller(address(PROXY), &sent).certificate
        else {
            panic!("percent-encoded PEM is read");
        };
        assert_eq!(read.fingerprint(), leaf.fingerprint().canonical());
        assert!(
            !read.verified,
            "unless the proxy checks it against an authority"
        );
        let verifying = super::proxies(&[PROXY.to_owned()], None, Some("X-Client-Cert"), true)
            .expect("proxies");
        let Forwarded::Certificate(read) = caller(&verifying, address(PROXY), &sent).certificate
        else {
            panic!("read");
        };
        assert!(read.verified);
    }

    #[test]
    fn a_header_that_is_not_text_is_read_as_its_bytes() {
        let mut sent = HeaderMap::new();
        sent.append(
            "x-client-cert",
            HeaderValue::from_bytes(b"\xff\xfe").expect("a value"),
        );
        sent.append(
            "x-forwarded-for",
            HeaderValue::from_bytes(b"203.0.113.9").expect("a value"),
        );
        let read = proxies().caller(address(PROXY), &sent);
        assert_eq!(read.certificate, Forwarded::Unreadable);
        assert_eq!(read.address, address("203.0.113.9"));
    }
}
