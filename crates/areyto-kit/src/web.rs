//! HTTP to a service a provider reads from: an address, the trust its certificate is checked against, headers that
//! carry its key, and answers read whole up to a limit.
//!
//! The key lives in a file of its own ([`read_private`]), refused on Unix when others than its owner may open it, and
//! is sent only as a header: never in an address, so neither an error nor a log can show it. A redirect is
//! followed only where [`Client::following`] says, and a header meant for one server is never sent to another. Only `GET` is sent: a provider that reads
//! changes nothing where it reads.
//!
//! Requests go out as [`crate::http`] says, but for a pinned certificate ([`Trust::Pinned`]): such a service is one
//! of the owner's own, and is reached straight, through no proxy.

use alloc::sync::Arc;
use core::fmt;
use core::time::Duration;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{
    Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, TcpConnector,
    Transport, TransportAdapter,
};

use crate::hex;
use crate::http::{self, plain};

/// What a service's certificate is checked against.
#[derive(Clone, PartialEq, Eq)]
pub enum Trust {
    /// The system's trust store, the name and dates checked.
    System,
    /// The authorities of a PEM file in place of the system's, the name and dates checked.
    Authorities(PathBuf),
    /// Exactly the certificate whose DER bytes have this SHA-256, and no other; its name and dates are not asked. The
    /// server still proves it holds that certificate's key in the handshake.
    Pinned([u8; 32]),
}

impl fmt::Debug for Trust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Trust::System => f.write_str("System"),
            Trust::Authorities(path) => f.debug_tuple("Authorities").field(path).finish(),
            Trust::Pinned(digest) => f.debug_tuple("Pinned").field(&hex(digest)).finish(),
        }
    }
}

impl Trust {
    /// The trust a provider's settings name: a pinned fingerprint when one is given, else a CA file when one is given,
    /// else the system's. A fingerprint is 64 hexadecimal digits, `:` between pairs allowed (as a browser shows it).
    ///
    /// # Errors
    ///
    /// When both are given, or the fingerprint is not a SHA-256.
    pub fn of(ca_file: &str, fingerprint: &str) -> io::Result<Trust> {
        let (ca_file, fingerprint) = (ca_file.trim(), fingerprint.trim());
        match (ca_file.is_empty(), fingerprint.is_empty()) {
            (true, true) => Ok(Trust::System),
            (false, true) => Ok(Trust::Authorities(PathBuf::from(ca_file))),
            (true, false) => Ok(Trust::Pinned(fingerprint_of(fingerprint)?)),
            (false, false) => Err(invalid(
                "give a CA file or a certificate's fingerprint, not both",
            )),
        }
    }
}

fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, text.to_string())
}

/// A SHA-256 fingerprint read from text: 64 hexadecimal digits, with or without `:` between pairs.
///
/// # Errors
///
/// When the text is not one.
pub fn fingerprint_of(text: &str) -> io::Result<[u8; 32]> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| *b != b':')
        .map(|b| match b {
            b'0'..=b'9' => Ok(b - b'0'),
            b'a'..=b'f' => Ok(b - b'a' + 10),
            b'A'..=b'F' => Ok(b - b'A' + 10),
            _ => Err(invalid("a fingerprint is hexadecimal digits")),
        })
        .collect::<io::Result<_>>()?;
    if digits.len() != 64 {
        return Err(invalid("a SHA-256 fingerprint is 64 hexadecimal digits"));
    }
    let mut digest = [0u8; 32];
    for (i, pair) in digits.chunks(2).enumerate() {
        digest[i] = pair[0] << 4 | pair[1];
    }
    Ok(digest)
}

/// The SHA-256 of a certificate's DER bytes, as [`Trust::Pinned`] compares it.
pub fn certificate_fingerprint(der: &[u8]) -> [u8; 32] {
    Sha256::digest(der).into()
}

/// The text of a file holding a secret, trimmed, refused on Unix when its group or others may open it. Windows has no
/// such mode bits: there the folder's permissions are the operator's to set.
///
/// # Errors
///
/// Why, naming the file, never its contents.
pub fn read_private(path: &Path) -> io::Result<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "{}: others than its owner can open it (mode {:03o}); make it 600",
                    path.display(),
                    mode & 0o777
                ),
            ));
        }
    }
    std::fs::read_to_string(path)
        .map(|text| text.trim().to_string())
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}

/// Why a request got no answer to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The service asked to wait this many seconds (`429` or `503`, with or without `Retry-After`).
    Wait(u64, String),
    /// It answered `404`.
    NotFound(String),
    /// It answered [`Client::ask`] with more than was allowed.
    TooLarge(String),
    /// Anything else: another status, a refused certificate, a connection that failed, an answer too large.
    Other(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Wait(s, text) => write!(f, "{text} (wait {s} s)"),
            Failure::NotFound(text) | Failure::TooLarge(text) | Failure::Other(text) => {
                f.write_str(text)
            }
        }
    }
}

impl From<Failure> for ProviderError {
    fn from(failure: Failure) -> ProviderError {
        match failure {
            Failure::Wait(seconds, text) => error::busy_for(seconds, &text),
            Failure::NotFound(text) => error::not_found(&text),
            Failure::TooLarge(text) | Failure::Other(text) => error::internal(&text),
        }
    }
}

/// How many redirects in a row a client told to follow them follows.
pub const REDIRECTS: usize = 3;

/// How long to wait when a service says "not now" without saying how long, in seconds.
pub const WAIT_UNSAID: u64 = 60;

/// One service: its address, the trust it is checked against, and the headers each request carries.
#[derive(Clone)]
pub struct Client {
    agent: ureq::Agent,
    base: String,
    headers: Vec<(String, String)>,
    follow: Vec<String>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The headers carry the key: only their names are shown.
        let names: Vec<&str> = self.headers.iter().map(|(n, _)| n.as_str()).collect();
        f.debug_struct("Client")
            .field("base", &self.base)
            .field("headers", &names)
            .finish_non_exhaustive()
    }
}

/// How long a request may take, whole.
pub const TIMEOUT: Duration = Duration::from_secs(60);

/// `path` as a failure names it: without its query, which may hold a key.
fn shown(path: &str) -> &str {
    path.split_once('?').map_or(path, |(p, _)| p)
}

impl Client {
    /// A client of the service at `base` (`https://emby.lan:8920`, no slash after it), checked against `trust`,
    /// sending `headers` with every request.
    ///
    /// # Errors
    ///
    /// When the address is not `http` or `https`, or the CA file cannot be read or holds no certificate.
    pub fn new(base: &str, trust: &Trust, headers: Vec<(String, String)>) -> io::Result<Client> {
        let base = base.trim().trim_end_matches('/').to_string();
        if !(base.starts_with("https://") || base.starts_with("http://")) {
            return Err(invalid("an address starts with https:// or http://"));
        }
        // Without TLS there is no certificate to check, and the key would go out unprotected.
        if *trust != Trust::System && !base.starts_with("https://") {
            return Err(invalid(
                "a fingerprint or a CA file is for an https:// address",
            ));
        }
        // ureq's own reading of the proxy variables is off: it sends loopback addresses to the proxy too.
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .proxy(None)
            .build();
        let agent = match trust {
            Trust::System => http::agent(config)?,
            Trust::Authorities(path) => {
                let pem = std::fs::read(path)
                    .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
                let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(&pem)
                    .filter_map(Result::ok)
                    .collect();
                if certs.is_empty() {
                    return Err(invalid(&format!(
                        "{}: no certificate in it",
                        path.display()
                    )));
                }
                http::agent_with(
                    config,
                    coqui_syshttp::tls::Trust::Roots(certs),
                    coqui_syshttp::Resolver::system(),
                )?
            }
            Trust::Pinned(digest) => {
                // ring, as the rest of the workspace builds: it has no post-quantum key exchange, which the services
                // read from do not ask for.
                #[allow(deprecated)]
                let provider = Arc::new(rustls::crypto::ring::default_provider());
                let verifier = PinnedCertificate {
                    digest: *digest,
                    algorithms: provider.signature_verification_algorithms,
                };
                let tls_config = ClientConfig::builder_with_provider(provider)
                    .with_safe_default_protocol_versions()
                    .map_err(|e| io::Error::other(e.to_string()))?
                    .dangerous()
                    .with_custom_certificate_verifier(Arc::new(verifier))
                    .with_no_client_auth();
                let connector = ().chain(TcpConnector::default()).chain(PinnedTls {
                    config: Arc::new(tls_config),
                });
                ureq::Agent::with_parts(config, connector, DefaultResolver::default())
            }
        };
        Ok(Client {
            agent,
            base,
            headers,
            follow: Vec::new(),
        })
    }

    /// This client, also following a redirect to one of `addresses` (`https://pictures.example`) or within its own,
    /// at most [`REDIRECTS`] in a row. The headers, and so a key, never go to another address.
    #[must_use]
    pub fn following(mut self, addresses: &[String]) -> Client {
        self.follow = addresses
            .iter()
            .map(|a| a.trim().trim_end_matches('/').to_string())
            .collect();
        self
    }

    /// Where a redirect from `url` to `location` goes, when it may.
    fn followed(&self, url: &str, location: &str) -> Option<String> {
        let within = |address: &str, target: &str| {
            target
                .strip_prefix(address)
                .is_some_and(|rest| rest.starts_with('/'))
        };
        if self.follow.is_empty() {
            return None;
        }
        let target = if location.starts_with('/') && !location.starts_with("//") {
            let host = url.find("://")? + 3;
            let end = url[host..].find('/').map_or(url.len(), |n| host + n);
            format!("{}{location}", &url[..end])
        } else {
            location.to_string()
        };
        (within(&self.base, &target) || self.follow.iter().any(|a| within(a, &target)))
            .then_some(target)
    }

    /// Its address.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Sends `GET {base}{path}` with this client's headers and `extra` (to `base` alone), following redirects where
    /// [`Client::following`] says: the last answer and its status, its body not read yet.
    fn send(
        &self,
        path: &str,
        extra: &[(&str, &str)],
    ) -> Result<(ureq::http::Response<ureq::Body>, u16), Failure> {
        let shown = shown(path);
        let mut url = format!("{}{path}", self.base);
        let mut left = REDIRECTS;
        loop {
            let mut request = self.agent.get(&url);
            if url.starts_with(&format!("{}/", self.base)) {
                for (name, value) in &self.headers {
                    request = request.header(name.as_str(), value.as_str());
                }
                for (name, value) in extra {
                    request = request.header(*name, *value);
                }
            }
            let response = request
                .call()
                .map_err(|e| Failure::Other(format!("{shown}: {}", plain(&e))))?;
            let status = response.status().as_u16();
            let next = response
                .headers()
                .get("location")
                .filter(|_| (300..400).contains(&status) && left > 0)
                .and_then(|v| v.to_str().ok())
                .and_then(|location| self.followed(&url, location));
            match next {
                Some(next) => {
                    left -= 1;
                    url = next;
                }
                None => break Ok((response, status)),
            }
        }
    }

    /// The body of a `GET` of `path` (with its query) on this service, read whole up to `limit` bytes.
    ///
    /// # Errors
    ///
    /// [`Failure`]: naming the path without its query, never a header.
    pub fn get(&self, path: &str, limit: u64) -> Result<Answer, Failure> {
        let (response, status) = self.send(path, &[])?;
        Client::read(shown(path), response, status, limit)
    }

    /// What this service finds for a question too long or too shaped for an address: `question`, of type `mime`
    /// (`application/json`), sent as the body of a `POST` to `path`. Only to ask with, as a search is; never to change
    /// anything there. No redirect is followed, wherever it leads: the question goes to this address alone.
    ///
    /// # Errors
    ///
    /// As [`Client::get`]'s; the question is in none of them.
    pub fn look_up(
        &self,
        path: &str,
        mime: &str,
        question: &[u8],
        limit: u64,
    ) -> Result<Answer, Failure> {
        let mut request = self.agent.post(format!("{}{path}", self.base));
        for (name, value) in &self.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let response = request
            .content_type(mime)
            .send(question)
            .map_err(|e| Failure::Other(format!("{}: {}", shown(path), plain(&e))))?;
        let status = response.status().as_u16();
        Client::read(shown(path), response, status, limit)
    }

    /// The body of an answer that is one, up to `limit`; else what its status says. `shown` names what was asked.
    fn read(
        shown: &str,
        mut response: ureq::http::Response<ureq::Body>,
        status: u16,
        limit: u64,
    ) -> Result<Answer, Failure> {
        if status == 429 || status == 503 {
            let wait = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(WAIT_UNSAID);
            return Err(Failure::Wait(wait, format!("{shown}: {status}")));
        }
        if status == 404 {
            return Err(Failure::NotFound(format!("{shown}: 404")));
        }
        if !(200..300).contains(&status) {
            return Err(Failure::Other(format!("{shown}: {status}")));
        }
        let mime = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .map(|v| v.split(';').next().unwrap_or_default().trim().to_string());
        let mut body = Vec::new();
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .reader()
            .read_to_end(&mut body)
            .map_err(|e| Failure::Other(format!("{shown}: {e}")))?;
        Ok(Answer { mime, body })
    }

    /// A `GET` of `path` answered whatever its status, with its headers and its body read whole up to `limit` bytes:
    /// for a caller that reads the status itself, as a cache does with `304`. `extra` headers (`If-None-Match`) go
    /// with this request alone, and to this service's address alone.
    ///
    /// # Errors
    ///
    /// [`Failure::TooLarge`] when its body is past `limit`, [`Failure::Other`] when no answer came, or not all of it;
    /// each names the path without its query.
    pub fn ask(&self, path: &str, extra: &[(&str, &str)], limit: u64) -> Result<Reply, Failure> {
        let shown = shown(path);
        let (mut response, status) = self.send(path, extra)?;
        let headers = response
            .headers()
            .iter()
            .filter_map(|(name, value)| {
                value
                    .to_str()
                    .ok()
                    .map(|v| (name.as_str().to_string(), v.trim().to_string()))
            })
            .collect();
        let mut body = Vec::new();
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .reader()
            .read_to_end(&mut body)
            .map_err(|e| match ureq::Error::from(e) {
                e @ ureq::Error::BodyExceedsLimit(_) => Failure::TooLarge(format!("{shown}: {e}")),
                e => Failure::Other(format!("{shown}: {e}")),
            })?;
        Ok(Reply {
            status,
            headers,
            body,
        })
    }
}

/// What a `GET` answered, whatever its status ([`Client::ask`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// Its status.
    pub status: u16,
    /// Its headers, names in lower case, in the order they came; a value that is not text is left out.
    pub headers: Vec<(String, String)>,
    /// Its body.
    pub body: Vec<u8>,
}

impl Reply {
    /// The first value of the header `name`, matched without regard to case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// For how many seconds from its `Date` (else from now) the answer may be used without asking again, read as a
    /// client's own cache reads it (RFC 9111): `Some(0)` under `no-store` or `no-cache`; else `max-age`; else
    /// `Expires` (one that is no date is past); `None` when it says none of these.
    pub fn fresh_s(&self) -> Option<u64> {
        let control = self.header("cache-control").unwrap_or_default();
        let mut max_age = None;
        for directive in control.split(',') {
            let (name, value) = directive.split_once('=').unwrap_or((directive, ""));
            match name.trim().to_ascii_lowercase().as_str() {
                "no-store" | "no-cache" => return Some(0),
                "max-age" => {
                    max_age =
                        max_age.or_else(|| value.trim().trim_matches('"').parse::<u64>().ok());
                }
                _ => {}
            }
        }
        if let Some(seconds) = max_age {
            return Some(seconds);
        }
        let expires = self.header("expires")?;
        let Ok(expires) = httpdate::parse_http_date(expires) else {
            return Some(0);
        };
        let date = self
            .header("date")
            .and_then(|d| httpdate::parse_http_date(d).ok())
            .unwrap_or_else(SystemTime::now);
        Some(expires.duration_since(date).map_or(0, |d| d.as_secs()))
    }
}

/// What a `GET` answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Its `Content-Type`, less its parameters.
    pub mime: Option<String>,
    /// Its body.
    pub body: Vec<u8>,
}

/// Accepts exactly one certificate, by the SHA-256 of its DER bytes, whatever names or dates it carries; the
/// handshake's signature is still checked against its key, so only the holder of that key is accepted.
#[derive(Debug)]
struct PinnedCertificate {
    digest: [u8; 32],
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedCertificate {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if certificate_fingerprint(end_entity.as_ref()) == self.digest {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// TLS over the connection a [`TcpConnector`] made, with a configuration of its own: ureq's own TLS takes no verifier.
#[derive(Debug)]
struct PinnedTls {
    config: Arc<ClientConfig>,
}

impl<In: Transport> Connector<In> for PinnedTls {
    type Out = Either<In, PinnedTransport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        chained: Option<In>,
    ) -> Result<Option<Self::Out>, ureq::Error> {
        let Some(transport) = chained else {
            return Ok(None);
        };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details
            .uri
            .host()
            .unwrap_or_default()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_string();
        let name = ServerName::try_from(host).map_err(|_| ureq::Error::Tls("not a server name"))?;
        let mut conn = ClientConnection::new(Arc::clone(&self.config), name)
            .map_err(|e| ureq::Error::Io(io::Error::other(e)))?;
        let mut sock = TransportAdapter::new(transport.boxed(), details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        Ok(Some(Either::B(PinnedTransport {
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
            stream: StreamOwned { conn, sock },
        })))
    }
}

/// The connection [`PinnedTls`] made.
struct PinnedTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl fmt::Debug for PinnedTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PinnedTransport").finish_non_exhaustive()
    }
}

impl Transport for PinnedTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let output = &self.buffers.output()[..amount];
        self.stream.write_all(output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, ureq::Error> {
        self.stream.get_mut().set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.get_mut().get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}

/// The text of `value` with `%`, `&`, `=`, `+`, `#`, `?`, spaces and anything outside printable ASCII escaped, for a
/// query's value.
pub fn query_value(value: &str) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
