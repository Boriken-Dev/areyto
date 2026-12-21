//! TLS on the server's own listener: a client that trusts its certificate reaches it, one that speaks plain HTTP does
//! not, the node's play targets read streams on loopback, and a wrong, unreadable or open key file is a
//! configuration error naming it.

mod support;

use alloc::sync::Arc;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use areyto_core::{Settings, SqliteStore};
use areyto_server::access::Access;
use areyto_server::api::Running;
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use areyto_server::tls::Tls;
use coqui_peer_tls::{ClientBuilder, Identity, Pins, Trust, dial};

extern crate alloc;

/// `identity`'s certificate and key as two PEM files, the key its owner's alone.
fn files(folder: &support::Folder, identity: &Identity) -> (PathBuf, PathBuf) {
    let pem = identity.to_pem().expect("PEM");
    let at = pem
        .find("-----BEGIN PRIVATE KEY-----")
        .expect("a key after the certificate");
    let certificate = folder.file("server.pem", &pem.as_bytes()[..at]);
    let key = folder.file("server.key", &pem.as_bytes()[at..]);
    mode(&key, 0o600);
    (certificate, key)
}

fn mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("a mode");
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// `GET path` from `address` by a client that trusts `identity`'s certificate alone; the whole answer.
fn get(address: &str, identity: &Identity, path: &str) -> String {
    let config = ClientBuilder::new()
        .server(Trust::Pinned(Pins::fixed([identity.fingerprint()])))
        .build()
        .expect("a client")
        .config;
    let socket = TcpStream::connect(address).expect("a connection");
    let (mut stream, peer) = dial(Arc::new(config), socket).expect("a handshake");
    assert_eq!(peer.fingerprint, identity.fingerprint());
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: media.example.org\r\nConnection: close\r\n\r\n"
    )
    .expect("a request");
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn a_tls_client_reaches_the_server_and_a_plain_one_does_not() {
    let folder = support::Folder::new("tls");
    let identity = Identity::generate().expect("a certificate");
    let (certificate, key) = files(&folder, &identity);
    let tls = Tls::read(&certificate, &key).expect("a listener's certificate");
    let node = Arc::new(Node::new(
        SqliteStore::in_memory(Settings::default()).expect("a catalog"),
        PluginHost::scan(&[]),
        Access::in_memory(),
    ));
    let server = Running::start_tls(Arc::clone(&node), "127.0.0.1:0", &tls).expect("a server");
    let address = server.addr().to_string();
    assert_eq!(server.url(), format!("https://{address}"));

    // A client that never says a word holds up nobody.
    let _silent = TcpStream::connect(&address).expect("a connection");
    let answer = get(&address, &identity, "/healthz");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(answer.contains("\"ok\""), "{answer}");

    let mut plain = TcpStream::connect(&address).expect("a connection");
    plain
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .expect("a request");
    let mut heard = Vec::new();
    let _ = plain.read_to_end(&mut heard);
    assert!(!heard.starts_with(b"HTTP/"), "no plain HTTP on it");

    assert_eq!(node.public_base(), format!("https://{address}"));
    let own = node.base();
    assert!(own.starts_with("http://127.0.0.1:"), "{own}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let status = |path: &str| {
        agent
            .get(&format!("{own}{path}"))
            .call()
            .expect("an answer")
            .status()
            .as_u16()
    };
    assert_eq!(status("/healthz"), 404, "loopback serves streams alone");
    assert_eq!(status("/api/v1/libraries"), 404);
    assert_eq!(status("/api/v1/items/eA/stream?ticket=none"), 401);
}

#[test]
fn a_certificate_that_is_not_the_keys_is_refused_naming_both() {
    let folder = support::Folder::new("tls-mismatch");
    let (certificate, _) = files(&folder, &Identity::generate().expect("a certificate"));
    let other = support::Folder::new("tls-mismatch-other");
    let (_, key) = files(&other, &Identity::generate().expect("another"));
    let why = Tls::read(&certificate, &key).expect_err("refused");
    assert!(
        why.contains("server.pem") && why.contains("server.key"),
        "{why}"
    );
}

/// `areyto` with a configuration whose `[server]` says `tls`.
fn areyto(folder: &support::Folder, tls: &str) -> Command {
    let config = folder.file(
        "areyto.cfg",
        format!("[server]\nlisten = \"127.0.0.1:0\"\nstate_dir = \"state\"\ntls = {tls}\n")
            .as_bytes(),
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
    command
        .arg("--config")
        .arg(config)
        .env_remove("AREYTO_CONFIG");
    command
}

fn refusal(folder: &support::Folder, tls: &str, command: &str) -> String {
    let done = areyto(folder, tls).arg(command).output().expect("areyto");
    assert!(!done.status.success(), "{command} is refused");
    String::from_utf8_lossy(&done.stderr).into_owned()
}

#[test]
fn a_wrong_key_path_or_a_key_others_can_read_is_a_configuration_error_naming_it() {
    let folder = support::Folder::new("tls-config");
    let (_, key) = files(&folder, &Identity::generate().expect("a certificate"));
    for command in ["check", "serve"] {
        let why = refusal(
            &folder,
            "{ certificate = \"server.pem\", key = \"nowhere.key\" }",
            command,
        );
        assert!(
            why.contains("[server] tls") && why.contains("nowhere.key"),
            "{why}"
        );
    }
    let why = refusal(&folder, "{ certificate = \"server.pem\" }", "check");
    assert!(why.contains("key"), "{why}");
    if cfg!(unix) {
        mode(&key, 0o640);
        let why = refusal(
            &folder,
            "{ certificate = \"server.pem\", key = \"server.key\" }",
            "check",
        );
        assert!(
            why.contains("server.key") && why.contains("600") && !why.contains("BEGIN"),
            "{why}"
        );
    }
}

/// Kills the server when the test ends, however it ends.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_binary_serves_tls_from_files_beside_its_configuration() {
    let folder = support::Folder::new("tls-serve");
    let identity = Identity::generate().expect("a certificate");
    files(&folder, &identity);
    let mut child = Child(
        areyto(
            &folder,
            "{ certificate = \"server.pem\", key = \"server.key\" }",
        )
        .arg("serve")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("areyto serve"),
    );
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().expect("its output"))
        .read_line(&mut line)
        .expect("a line");
    let address = line
        .trim()
        .strip_prefix("listening on https://")
        .unwrap_or_else(|| panic!("an https URL: {line}"));
    let answer = get(address, &identity, "/healthz");
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
}
