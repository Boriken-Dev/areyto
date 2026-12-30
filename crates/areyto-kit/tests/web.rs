//! The web client against servers in this process: a pinned certificate is accepted for exactly its bytes and
//! another is refused, as is one no trusted authority issued; a service asking to wait is waited for as long as it
//! says; nothing a request carries (a header, a query) shows in an error or in `Debug`; a redirect is not followed.
#![cfg(feature = "web")]

extern crate alloc;

use alloc::sync::Arc;
use std::io::{BufRead as _, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::Mutex;
use std::thread;

use areyto_kit::web::{Client, Failure, REDIRECTS, Trust, certificate_fingerprint, fingerprint_of};
use coqui_peer_tls::Identity;

const SECRET: &str = "s3cr3t-key-never-shown";

/// What the server answers: a status line's code, extra headers and a body.
#[derive(Clone)]
struct Canned {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: &'static str,
}

fn ok(body: &'static str) -> Canned {
    Canned {
        status: 200,
        headers: vec![("Content-Type", "application/json".to_string())],
        body,
    }
}

/// Reads one request's head, keeps its first line, and answers `canned`.
fn serve<S: Read + Write>(stream: S, canned: &Canned, seen: &Mutex<Vec<String>>) {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    if reader.read_line(&mut first).is_err() {
        return;
    }
    let (mut keyed, mut kind, mut length) = ("", String::new(), 0);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line == "\r\n" => break,
            Ok(_) if line.contains(SECRET) => keyed = " with the key",
            Ok(_) => {
                let (name, value) = line.split_once(':').unwrap_or_default();
                match name.to_ascii_lowercase().as_str() {
                    "content-type" => kind = value.trim().to_string(),
                    "content-length" => length = value.trim().parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
    }
    let mut asked = vec![0; length];
    if reader.read_exact(&mut asked).is_err() {
        return;
    }
    let asked = match length {
        0 => String::new(),
        _ => format!(" {kind}: {}", String::from_utf8_lossy(&asked)),
    };
    seen.lock()
        .expect("seen")
        .push(format!("{}{keyed}{asked}", first.trim()));
    let mut head = format!(
        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        canned.status,
        canned.body.len()
    );
    for (name, value) in &canned.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let stream = reader.get_mut();
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(canned.body.as_bytes());
    let _ = stream.flush();
}

/// A plain HTTP server answering `canned` to every request: its address and the request lines it saw.
fn plain(canned: Canned) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            serve(stream, &canned, &kept);
        }
    });
    (address, seen)
}

/// An HTTPS server presenting `identity`'s certificate: its address.
fn tls(identity: &Identity) -> String {
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(identity.certificate_chain(), identity.private_key_der())
        .expect("a server config");
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = format!("https://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let Ok(connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                continue;
            };
            let tls = rustls::StreamOwned::new(connection, stream);
            serve(tls, &ok("{\"ok\":true}"), &seen);
        }
    });
    address
}

fn identity() -> Identity {
    Identity::generate().expect("an identity")
}

fn pinned(identity: &Identity) -> Trust {
    Trust::Pinned(certificate_fingerprint(identity.certificate_der()))
}

#[test]
fn a_pinned_certificate_is_accepted_whatever_its_name() {
    let server = identity();
    let address = tls(&server);
    let client = Client::new(&address, &pinned(&server), Vec::new()).expect("a client");
    let answer = client.get("/Items", 1024).expect("an answer");
    assert_eq!(answer.body, b"{\"ok\":true}");
}

#[test]
fn a_pinned_certificate_and_an_address_without_tls_are_refused_together() {
    let (address, seen) = plain(ok("{}"));
    let refused = Client::new(&address, &pinned(&identity()), Vec::new()).expect_err("refused");
    assert!(refused.to_string().contains("https://"), "{refused}");
    assert!(seen.lock().unwrap().is_empty(), "nothing was sent");
    assert!(Client::new(&address, &Trust::System, Vec::new()).is_ok());
}

#[test]
fn another_certificate_is_refused_in_place_of_the_pinned_one() {
    let (server, other) = (identity(), identity());
    let address = tls(&server);
    let client = Client::new(&address, &pinned(&other), Vec::new()).expect("a client");
    let failure = client.get("/Items", 1024).expect_err("refused");
    assert!(matches!(failure, Failure::Other(_)), "{failure:?}");
}

#[test]
fn a_self_signed_certificate_is_refused_by_the_systems_trust_and_another_authority() {
    let (server, other) = (identity(), identity());
    let address = tls(&server);
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    assert!(client.get("/Items", 1024).is_err());

    let dir = std::env::temp_dir().join(format!("areyto-kit-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let ca = dir.join("ca.pem");
    std::fs::write(&ca, other.to_pem().expect("pem")).expect("written");
    let client = Client::new(&address, &Trust::Authorities(ca), Vec::new()).expect("a client");
    assert!(client.get("/Items", 1024).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_service_asking_to_wait_is_waited_for_as_it_says() {
    let (address, _) = plain(Canned {
        status: 429,
        headers: vec![("Retry-After", "7".to_string())],
        body: "",
    });
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    assert!(matches!(client.get("/x", 10), Err(Failure::Wait(7, _))));

    let (address, _) = plain(Canned {
        status: 503,
        headers: Vec::new(),
        body: "",
    });
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    assert!(matches!(
        client.get("/x", 10),
        Err(Failure::Wait(areyto_kit::web::WAIT_UNSAID, _))
    ));
}

#[test]
fn a_key_never_shows_in_an_error_or_debug() {
    let headers = vec![("X-Emby-Token".to_string(), SECRET.to_string())];
    let (address, _) = plain(Canned {
        status: 500,
        headers: Vec::new(),
        body: "",
    });
    let client = Client::new(&address, &Trust::System, headers.clone()).expect("a client");
    assert!(!format!("{client:?}").contains(SECRET));
    let failure = client
        .get(&format!("/Items?api_key={SECRET}"), 10)
        .expect_err("a failure");
    assert!(!failure.to_string().contains(SECRET), "{failure}");
    assert!(!format!("{failure:?}").contains(SECRET), "{failure:?}");

    // Nobody listening: the connection's failure says so without the key either.
    let gone = Client::new("http://127.0.0.1:9", &Trust::System, headers).expect("a client");
    let failure = gone
        .get(&format!("/x?api_key={SECRET}"), 10)
        .expect_err("refused");
    assert!(!failure.to_string().contains(SECRET), "{failure}");
}

#[test]
fn a_redirect_is_not_followed_and_only_gets_are_sent() {
    let (address, seen) = plain(Canned {
        status: 302,
        headers: vec![("Location", "http://127.0.0.1:9/elsewhere".to_string())],
        body: "",
    });
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    assert!(matches!(client.get("/x", 10), Err(Failure::Other(_))));
    let seen = seen.lock().expect("seen");
    assert_eq!(seen.as_slice(), ["GET /x HTTP/1.1"]);
}

#[test]
fn a_question_goes_as_a_body_to_the_service_alone() {
    let headers = vec![("X-Key".to_string(), SECRET.to_string())];
    let (address, seen) = plain(ok("[1,2]"));
    let client = Client::new(&address, &Trust::System, headers.clone()).expect("a client");
    let ask = |client: &Client, limit| {
        client.look_up(
            "/search?page=1",
            "application/json",
            b"{\"q\":\"private\"}",
            limit,
        )
    };
    let found = ask(&client, 10).expect("an answer");
    assert_eq!(found.body, b"[1,2]");
    assert_eq!(found.mime.as_deref(), Some("application/json"));
    assert_eq!(
        seen.lock().expect("seen").as_slice(),
        ["POST /search?page=1 HTTP/1.1 with the key application/json: {\"q\":\"private\"}"]
    );
    assert!(ask(&client, 4).is_err(), "past the bound");

    // A redirect takes it nowhere, not even where a picture may be fetched from.
    let (there, elsewhere) = plain(ok("moved"));
    for status in [302, 307, 308] {
        let (address, _) = plain(Canned {
            status,
            headers: vec![("Location", format!("{there}/search"))],
            body: "",
        });
        let client = Client::new(&address, &Trust::System, headers.clone())
            .expect("a client")
            .following(core::slice::from_ref(&there));
        let failure = ask(&client, 10).expect_err("not followed").to_string();
        assert!(
            !failure.contains("private") && !failure.contains("page"),
            "{failure}"
        );
    }
    assert!(elsewhere.lock().expect("seen").is_empty());

    let (busy, _) = plain(Canned {
        status: 429,
        headers: vec![("Retry-After", "7".to_string())],
        body: "",
    });
    let client = Client::new(&busy, &Trust::System, Vec::new()).expect("a client");
    assert!(matches!(ask(&client, 10), Err(Failure::Wait(7, _))));
}

#[test]
fn a_redirect_is_followed_only_where_said_and_the_key_stays_home() {
    let (there, seen) = plain(ok("moved"));
    let (address, _) = plain(Canned {
        status: 301,
        headers: vec![("Location", format!("{there}/picture"))],
        body: "",
    });
    let headers = vec![("X-Key".to_string(), SECRET.to_string())];
    let client = Client::new(&address, &Trust::System, headers).expect("a client");
    let followed = client.clone().following(core::slice::from_ref(&there));
    assert_eq!(followed.get("/x", 10).expect("an answer").body, b"moved");
    let seen = seen.lock().expect("seen").clone();
    assert_eq!(seen, ["GET /picture HTTP/1.1"], "and no key with it");
    // An address that only starts like the one allowed is another server.
    let near = there
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string();
    for other in ["http://127.0.0.1".to_string(), near] {
        let client = client.clone().following(&[other]);
        assert!(matches!(client.get("/x", 10), Err(Failure::Other(_))));
    }
    // One that goes round in its own address is given up on.
    let (round, seen) = plain(Canned {
        status: 302,
        headers: vec![("Location", "/again".to_string())],
        body: "",
    });
    let client = Client::new(&round, &Trust::System, Vec::new())
        .expect("a client")
        .following(core::slice::from_ref(&there));
    assert!(matches!(client.get("/x", 10), Err(Failure::Other(_))));
    assert_eq!(seen.lock().expect("seen").len(), REDIRECTS + 1);
}

#[test]
fn a_fingerprint_is_read_with_or_without_colons() {
    let hex = "AB".repeat(32);
    let colons = vec!["ab"; 32].join(":");
    assert_eq!(fingerprint_of(&hex).expect("hex"), [0xab; 32]);
    assert_eq!(fingerprint_of(&colons).expect("colons"), [0xab; 32]);
    assert!(fingerprint_of("abcd").is_err());
    assert!(
        Trust::of("ca.pem", &hex).is_err(),
        "a CA file or a fingerprint, not both"
    );
}

#[cfg(unix)]
#[test]
fn a_key_file_others_may_read_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("areyto-kit-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let key = dir.join("key");
    std::fs::write(&key, format!("{SECRET}\n")).expect("written");
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).expect("mode");
    let refused = areyto_kit::web::read_private(&key).expect_err("refused");
    assert!(!refused.to_string().contains(SECRET));
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).expect("mode");
    assert_eq!(areyto_kit::web::read_private(&key).expect("read"), SECRET);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ask_answers_any_status_with_its_headers_and_sends_its_extra_headers() {
    let (address, seen) = plain(Canned {
        status: 304,
        headers: vec![
            ("ETag", "\"v2\"".to_string()),
            ("Cache-Control", "max-age=60".to_string()),
        ],
        body: "",
    });
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    let reply = client
        .ask("/0/0/0.png", &[("If-None-Match", SECRET)], 10)
        .expect("an answer");
    assert_eq!(reply.status, 304);
    assert_eq!(reply.header("etag"), Some("\"v2\""));
    assert_eq!(reply.header("CACHE-CONTROL"), Some("max-age=60"));
    assert!(reply.body.is_empty());
    // The extra header went with the request, the secret standing in for it.
    assert_eq!(
        seen.lock().expect("seen").as_slice(),
        ["GET /0/0/0.png HTTP/1.1 with the key"]
    );

    let (address, _) = plain(Canned {
        status: 200,
        headers: Vec::new(),
        body: "far too long a body",
    });
    let client = Client::new(&address, &Trust::System, Vec::new()).expect("a client");
    assert!(matches!(
        client.ask("/big", &[], 4),
        Err(Failure::TooLarge(_))
    ));
}

fn reply(headers: &[(&str, &str)]) -> areyto_kit::web::Reply {
    areyto_kit::web::Reply {
        status: 200,
        headers: headers
            .iter()
            .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
            .collect(),
        body: Vec::new(),
    }
}

#[test]
fn how_long_an_answer_stays_fresh_is_read_from_its_headers() {
    assert_eq!(reply(&[]).fresh_s(), None);
    assert_eq!(
        reply(&[("Cache-Control", "public, max-age=604800")]).fresh_s(),
        Some(604_800)
    );
    assert_eq!(reply(&[("Cache-Control", "no-cache")]).fresh_s(), Some(0));
    assert_eq!(
        reply(&[("Cache-Control", "max-age=60, no-store")]).fresh_s(),
        Some(0)
    );
    // `max-age` wins over `Expires`.
    assert_eq!(
        reply(&[
            ("Cache-Control", "max-age=30"),
            ("Expires", "Thu, 01 Jan 1970 00:00:00 GMT"),
        ])
        .fresh_s(),
        Some(30)
    );
    assert_eq!(
        reply(&[
            ("Date", "Wed, 21 Oct 2026 07:28:00 GMT"),
            ("Expires", "Wed, 21 Oct 2026 08:28:00 GMT"),
        ])
        .fresh_s(),
        Some(3600)
    );
    assert_eq!(
        reply(&[
            ("Date", "Wed, 21 Oct 2026 07:28:00 GMT"),
            ("Expires", "Tue, 20 Oct 2026 07:28:00 GMT"),
        ])
        .fresh_s(),
        Some(0)
    );
    assert_eq!(reply(&[("Expires", "0")]).fresh_s(), Some(0));
}
