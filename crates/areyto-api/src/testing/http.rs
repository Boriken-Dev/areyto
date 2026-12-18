//! A small HTTP/1.1 server on loopback for a test: fixed answers by path, a bearer key checked
//! where one is set. It answers each request on a new connection, then closes it.

use alloc::sync::Arc;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

/// One path and what it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The path with its query, as the request line names it: `/api/v1/items?q=kind%3Acapture`.
    pub path: String,
    /// The bearer key a request must carry; `None` answers anyone.
    pub key: Option<String>,
    /// The body of a `200` answer.
    pub body: Vec<u8>,
}

impl Route {
    /// `path` answering `body` to anyone.
    pub fn new(path: &str, body: impl Into<Vec<u8>>) -> Route {
        Route {
            path: path.to_string(),
            key: None,
            body: body.into(),
        }
    }

    /// The same route, answering only requests with `Authorization: Bearer <key>`.
    #[must_use]
    pub fn with_key(mut self, key: &str) -> Route {
        self.key = Some(key.to_string());
        self
    }
}

/// A server running on a thread of its own until the test ends.
#[derive(Debug, Clone)]
pub struct Server {
    url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    /// Starts a server answering `routes`: `200` with the route's body, `401` when its key is
    /// missing or wrong, `404` for any other path.
    ///
    /// # Panics
    ///
    /// When no loopback port can be had.
    pub fn start(routes: Vec<Route>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let url = format!("http://{}", listener.local_addr().expect("an address"));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &routes, &seen);
            }
        });
        Server { url, requests }
    }

    /// Its address, `http://127.0.0.1:<port>`, with no slash after it.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The request lines it was sent, in order: `GET /path HTTP/1.1`.
    pub fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

fn answer(mut stream: TcpStream, routes: &[Route], seen: &Mutex<Vec<String>>) {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") && head.len() < 64 * 1024 {
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            _ => return,
        }
    }
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.split("\r\n");
    let request = lines.next().unwrap_or_default().to_string();
    let path = request.split(' ').nth(1).unwrap_or_default().to_string();
    let bearer = lines
        .filter_map(|l| l.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("authorization"))
        .and_then(|(_, value)| value.trim().strip_prefix("Bearer ").map(str::to_string));
    seen.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .push(request);
    let (status, body): (&str, &[u8]) = match routes.iter().find(|r| r.path == path) {
        None => ("404 Not Found", b"not found"),
        Some(route) if route.key.is_some() && route.key != bearer => {
            ("401 Unauthorized", b"unauthorized")
        }
        Some(route) => ("200 OK", &route.body),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}
