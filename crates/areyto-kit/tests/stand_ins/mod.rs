//! Servers and a proxy on 127.0.0.1 that keep what they were sent, for the tests of what leaves this machine.
#![allow(dead_code, reason = "each test uses part of them")]

use alloc::sync::Arc;
use core::net::SocketAddr;
use core::time::Duration;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Instant;

use coqui_peer_tls::Identity;

/// A key no proxy, other server or error may show.
pub const SECRET: &str = "s3cr3t-key-never-shown";

/// Every variable that names a proxy or the authorities, taken from a program before a test sets its own.
const VARIABLES: [&str; 11] = [
    "HTTP_PROXY",
    "http_proxy",
    "HTTPS_PROXY",
    "https_proxy",
    "ALL_PROXY",
    "all_proxy",
    "NO_PROXY",
    "no_proxy",
    "REQUEST_METHOD",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

type Kept = Arc<Mutex<Vec<String>>>;

/// An answer of `status` with `headers` (each ending its line) and `body`.
pub fn answer(status: u16, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len()
    )
}

/// A request's head as text, once it all came.
fn head(stream: &mut impl Read) -> Option<String> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// Reads a request, its body too (a socket closed on unread bytes loses the answer), keeps its head and answers.
fn serve(stream: &mut (impl Read + Write), answer: &str, heads: &Kept) {
    let Some(head) = head(stream) else { return };
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse().ok())
        .unwrap_or(0u64);
    let _ = std::io::copy(&mut stream.take(length), &mut std::io::sink());
    heads.lock().expect("heads").push(head);
    let _ = stream.write_all(answer.as_bytes());
    let _ = stream.flush();
}

/// A server that gives every request the same answer.
pub struct Origin {
    pub address: SocketAddr,
    heads: Kept,
}

impl Origin {
    fn start(answer: String, tls: Option<Arc<rustls::ServerConfig>>) -> Origin {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("an address");
        let heads = Kept::default();
        let kept = Arc::clone(&heads);
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                match &tls {
                    None => serve(&mut stream, &answer, &kept),
                    Some(config) => {
                        let connection =
                            rustls::ServerConnection::new(Arc::clone(config)).expect("a session");
                        let mut stream = rustls::StreamOwned::new(connection, stream);
                        serve(&mut stream, &answer, &kept);
                        stream.conn.send_close_notify();
                        let _ = stream.flush();
                    }
                }
            }
        });
        Origin { address, heads }
    }

    pub fn plain(answer: String) -> Origin {
        Self::start(answer, None)
    }

    /// One that shows `identity`'s certificate.
    pub fn tls(identity: &Identity, answer: String) -> Origin {
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_no_client_auth()
            .with_single_cert(identity.certificate_chain(), identity.private_key_der())
            .expect("a server config");
        Self::start(answer, Some(Arc::new(config)))
    }

    /// The head of every request it read.
    pub fn heads(&self) -> Vec<String> {
        self.heads.lock().expect("heads").clone()
    }
}

/// A proxy that takes every tunnel to one server, whatever address it was asked for, and keeps what it was asked and
/// what the client sent through it.
pub struct Proxy {
    pub address: SocketAddr,
    heads: Kept,
    passed: Arc<Mutex<Vec<u8>>>,
}

impl Proxy {
    /// Tunnels to `origin`; with none, refuses every request asking for a login.
    pub fn start(origin: Option<SocketAddr>) -> Proxy {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("an address");
        let heads = Kept::default();
        let passed = Arc::new(Mutex::new(Vec::new()));
        let (kept, through) = (Arc::clone(&heads), Arc::clone(&passed));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (kept, through) = (Arc::clone(&kept), Arc::clone(&through));
                thread::spawn(move || relay(stream, origin, &kept, &through));
            }
        });
        Proxy {
            address,
            heads,
            passed,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    /// The head of every request it was asked.
    pub fn heads(&self) -> Vec<String> {
        self.heads.lock().expect("heads").clone()
    }

    /// Whether `text` could be read in what the client sent through it.
    pub fn read(&self, text: &str) -> bool {
        let passed = self.passed.lock().expect("passed");
        passed.windows(text.len()).any(|w| w == text.as_bytes())
    }
}

fn relay(mut client: TcpStream, origin: Option<SocketAddr>, heads: &Kept, passed: &Mutex<Vec<u8>>) {
    let Some(head) = head(&mut client) else {
        return;
    };
    heads.lock().expect("heads").push(head);
    let Some(origin) = origin else {
        let login = answer(407, "Proxy-Authenticate: Basic realm=\"x\"\r\n", "");
        let _ = client.write_all(login.as_bytes());
        return;
    };
    let _ = client.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
    let mut server = TcpStream::connect(origin).expect("the server");
    let mut from_server = server.try_clone().expect("a clone");
    let mut to_client = client.try_clone().expect("a clone");
    thread::spawn(move || {
        let _ = std::io::copy(&mut from_server, &mut to_client);
        let _ = to_client.shutdown(Shutdown::Write);
    });
    let mut buffer = [0u8; 4096];
    while let Ok(n @ 1..) = client.read(&mut buffer) {
        passed
            .lock()
            .expect("passed")
            .extend_from_slice(&buffer[..n]);
        if server.write_all(&buffer[..n]).is_err() {
            break;
        }
    }
    let _ = server.shutdown(Shutdown::Write);
}

/// Runs `command` to its end with none of this process's proxies and authorities but `variables`: a program reads them
/// once for itself, so a test sets them on one of its own. Killed after a minute.
pub fn run(command: &mut Command, variables: &[(&str, &str)]) -> Output {
    for name in VARIABLES {
        command.env_remove(name);
    }
    let mut child = command
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a program");
    let until = Instant::now() + Duration::from_secs(60);
    while child.try_wait().expect("its state").is_none() {
        if Instant::now() > until {
            let _ = child.kill();
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("its output")
}

/// Both outputs of a program as text.
pub fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
