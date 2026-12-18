//! Applications told by their content: DNS by its message, TLS by its record and ClientHello,
//! HTTP by its request or status line, FTP by its commands. Each reads only the one payload it is
//! given; nothing is reassembled across frames.

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use simple_dns::Packet;
use simple_dns::rdata::RData;
use tls_parser::{
    SNIType, TlsExtension, TlsMessage, TlsMessageHandshake, parse_tls_client_hello_extensions,
    parse_tls_plaintext,
};

/// What a payload says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// The application: `dns`, `mdns`, `tls`, `http`, `ftp`.
    pub app: &'static str,
    /// Names of the server asked for: a TLS server name, an HTTP host, a DNS question.
    pub server_names: Vec<String>,
    /// Addresses a DNS answer gave for a name.
    pub answers: Vec<(String, IpAddr)>,
    /// Credentials seen in the clear: `http_basic`, `ftp_pass`.
    pub credentials: Option<&'static str>,
}

fn seen(app: &'static str) -> Seen {
    Seen {
        app,
        ..Seen::default()
    }
}

/// A DNS message, on port 53 (or 5353, multicast DNS); over TCP after its two-byte length.
fn dns(payload: &[u8], tcp: bool, mdns: bool) -> Option<Seen> {
    let message = if tcp { payload.get(2..)? } else { payload };
    let packet = Packet::parse(message).ok()?;
    let mut found = seen(if mdns { "mdns" } else { "dns" });
    for question in &packet.questions {
        found.server_names.push(question.qname.to_string());
    }
    for answer in &packet.answers {
        let address: IpAddr = match &answer.rdata {
            RData::A(a) => Ipv4Addr::from(a.address).into(),
            RData::AAAA(a) => Ipv6Addr::from(a.address).into(),
            _ => continue,
        };
        found.answers.push((answer.name.to_string(), address));
    }
    Some(found)
}

/// A TLS record; a ClientHello's server name when it has one.
fn tls(payload: &[u8]) -> Option<Seen> {
    // A record of handshake (22), alert, change cipher spec or application data, version 3.x.
    if payload.len() < 5 || !(20..=23).contains(&payload[0]) || payload[1] != 3 {
        return None;
    }
    let mut found = seen("tls");
    if let Ok((_, record)) = parse_tls_plaintext(payload) {
        for message in &record.msg {
            if let TlsMessage::Handshake(TlsMessageHandshake::ClientHello(hello)) = message
                && let Some(Ok((_, extensions))) = hello.ext.map(parse_tls_client_hello_extensions)
            {
                for extension in extensions {
                    if let TlsExtension::SNI(names) = extension {
                        found.server_names.extend(
                            names
                                .iter()
                                .filter(|(kind, _)| *kind == SNIType::HostName)
                                .filter_map(|(_, name)| core::str::from_utf8(name).ok())
                                .map(str::to_ascii_lowercase),
                        );
                    }
                }
            }
        }
    }
    Some(found)
}

/// An HTTP/1 request (its Host, and Basic credentials) or a response's status line.
fn http(payload: &[u8]) -> Option<Seen> {
    if payload.starts_with(b"HTTP/1.") {
        return Some(seen("http"));
    }
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut request = httparse::Request::new(&mut headers);
    request.parse(payload).ok()?;
    request.method?;
    let mut found = seen("http");
    for header in request.headers.iter().filter(|h| !h.name.is_empty()) {
        let value = String::from_utf8_lossy(header.value);
        if header.name.eq_ignore_ascii_case("host") {
            // The host without its port.
            let host = value.trim();
            let host = host
                .rsplit_once(':')
                .filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit()))
                .map_or(host, |(h, _)| h);
            found.server_names.push(host.to_ascii_lowercase());
        }
        if header.name.eq_ignore_ascii_case("authorization")
            && value
                .trim_start()
                .get(..6)
                .is_some_and(|s| s.eq_ignore_ascii_case("basic "))
        {
            found.credentials = Some("http_basic");
        }
    }
    Some(found)
}

/// FTP's control channel, on port 21: its commands and replies.
fn ftp(payload: &[u8]) -> Option<Seen> {
    let line = payload.split(|b| *b == b'\n').next()?;
    let word: Vec<u8> = line
        .iter()
        .take_while(|b| b.is_ascii_alphanumeric())
        .map(u8::to_ascii_uppercase)
        .collect();
    let mut found = seen("ftp");
    match word.as_slice() {
        b"PASS" => found.credentials = Some("ftp_pass"),
        b"USER" | b"QUIT" | b"LIST" | b"RETR" | b"STOR" | b"CWD" | b"PWD" | b"TYPE" | b"PASV"
        | b"EPSV" | b"PORT" => {}
        // A reply: three digits.
        w if w.len() == 3 && w.iter().all(u8::is_ascii_digit) => {}
        _ => return None,
    }
    Some(found)
}

/// What a TCP or UDP payload between two ports says, when it says anything this knows.
pub fn inspect(transport: &str, ports: (u16, u16), payload: &[u8]) -> Option<Seen> {
    if payload.is_empty() {
        return None;
    }
    let on = |port: u16| ports.0 == port || ports.1 == port;
    let tcp = transport == "tcp";
    if (on(53) || on(5353))
        && let Some(found) = dns(payload, tcp, on(5353))
    {
        return Some(found);
    }
    if !tcp {
        return None;
    }
    if let Some(found) = tls(payload) {
        return Some(found);
    }
    if let Some(found) = http(payload) {
        return Some(found);
    }
    if on(21) {
        return ftp(payload);
    }
    None
}
