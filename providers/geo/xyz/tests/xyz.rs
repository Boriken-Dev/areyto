//! The tile set against a tile service of the test's own on this machine: never the network. Each rule of a tile
//! service's use policy has its test: the one `User-Agent` and nothing of who asked, coordinates refused before any
//! request, a tile kept as long as the service says (a week when it says nothing), asked again by its `ETag` or date,
//! fetched once for many, answered past its time when the service cannot be reached, a refusal waited out longer each
//! time, the kept tiles under their limit, and an answer that is no picture or too large refused and not kept.

extern crate alloc;

use alloc::sync::Arc;
use core::time::Duration;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread;

use areyto_api::Tiles;
use areyto_api::guatiao::Status;
use areyto_api::testing::suites;
use areyto_tiles_xyz::{
    FRESH_UNSAID_S, MAX_TILE, OSM_ADDRESS, OSM_ATTRIBUTION, OSM_COPYRIGHT, USER_AGENT, Xyz,
    XyzConfig,
};

/// A request as the service saw it: its line and its headers, names in lower case.
#[derive(Debug, Clone)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// What the service answers a request: status, headers, body.
type Answer = (u16, Vec<(&'static str, String)>, Vec<u8>);

/// A tile service on this machine answering each request with `answer`: its address template and what it saw.
struct Service {
    address: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Service {
    fn start(answer: impl Fn(&Seen) -> Answer + Send + Sync + 'static) -> Service {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = format!(
            "http://{}/{{z}}/{{x}}/{{y}}.png",
            listener.local_addr().expect("address")
        );
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        let answer = Arc::new(answer);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let seen = Arc::clone(&kept);
                let answer = Arc::clone(&answer);
                thread::spawn(move || serve(stream, &*answer, &seen));
            }
        });
        Service { address, seen }
    }

    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen").clone()
    }

    fn count(&self) -> usize {
        self.seen.lock().expect("seen").len()
    }
}

fn serve(stream: TcpStream, answer: &dyn Fn(&Seen) -> Answer, seen: &Mutex<Vec<Seen>>) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        match reader.read_line(&mut header) {
            Ok(0) | Err(_) => return,
            Ok(_) if header == "\r\n" => break,
            Ok(_) => {
                if let Some((name, value)) = header.split_once(':') {
                    headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
                }
            }
        }
    }
    let request = Seen {
        line: line.trim().to_string(),
        headers,
    };
    seen.lock().expect("seen").push(request.clone());
    let (status, extra, body) = answer(&request);
    let mut head = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in extra {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let stream = reader.get_mut();
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
    let _ = stream.flush();
}

/// A PNG's signature, then `fill` bytes: a picture as far as the tile set looks.
fn png(fill: usize) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(8 + fill, b'.');
    bytes
}

fn tile(cache: &str) -> Answer {
    (
        200,
        vec![
            ("Content-Type", "image/png".to_string()),
            ("Cache-Control", cache.to_string()),
        ],
        png(16),
    )
}

/// A folder of this test's own, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("areyto-xyz-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a folder");
    dir
}

fn config(address: &str, kept_in: &Path) -> XyzConfig {
    XyzConfig {
        address: address.to_string(),
        kept_in: kept_in.display().to_string(),
        ..XyzConfig::default()
    }
}

fn open(address: &str, kept_in: &Path) -> Xyz {
    Xyz::try_from(config(address, kept_in)).expect("a tile set")
}

#[test]
fn with_no_settings_it_is_openstreetmaps_standard_map() {
    let xyz = Xyz::try_from(XyzConfig::default()).expect("built from no settings");
    let info = xyz.describe().expect("described");
    assert_eq!(XyzConfig::default().address, OSM_ADDRESS);
    assert_eq!(
        OSM_ADDRESS,
        "https://tile.openstreetmap.org/{z}/{x}/{y}.png"
    );
    assert_eq!(info.title, "OpenStreetMap");
    assert_eq!(info.attribution, OSM_ATTRIBUTION);
    assert_eq!(info.copyright, OSM_COPYRIGHT);
    assert_eq!((info.min_zoom, info.max_zoom), (0, 19));
    assert_eq!(info.format, "image/png");
    assert!(!info.offline);
    // An empty settings record is the same map.
    let from_nothing = Xyz::try_from(
        <XyzConfig as areyto_api::guatiao::FromValue>::from_value(
            &areyto_api::guatiao::Map::new().into(),
        )
        .expect("an empty record is read"),
    )
    .expect("built");
    assert_eq!(from_nothing.describe().expect("described"), info);
}

#[test]
fn off_it_is_not_built_and_asks_nothing() {
    let service = Service::start(|_| tile("max-age=60"));
    let dir = scratch("off");
    let refused = Xyz::try_from(XyzConfig {
        enabled: false,
        ..config(&service.address, &dir)
    })
    .expect_err("off");
    assert!(areyto_api::error::is_off(&refused), "{refused:?}");
    assert_eq!(service.count(), 0);
}

#[test]
fn an_address_is_https_unless_on_this_machine_and_names_z_x_and_y() {
    let dir = scratch("address");
    for refused in [
        "http://tiles.example/{z}/{x}/{y}.png",
        "ftp://tiles.example/{z}/{x}/{y}.png",
        "https://tiles.example/{z}/{x}.png",
        "https://{s}.tiles.example/{z}/{x}/{y}.png",
        "https://tiles.example/{z}/{x}/{y}.png?key={key}",
        "tiles.example/{z}/{x}/{y}.png",
    ] {
        let e = Xyz::try_from(config(refused, &dir)).expect_err(refused);
        assert_eq!(e.status, Status::GUATIAO_ERR_BAD_VALUE, "{refused}");
    }
    for taken in [
        "https://tiles.example/{z}/{x}/{y}.png",
        "http://127.0.0.1:9/{z}/{x}/{y}.png",
        "http://localhost:9/tiles/{z}/{x}/{y}.jpg",
        "http://[::1]:9/{z}/{x}/{y}.webp",
    ] {
        Xyz::try_from(config(taken, &dir)).expect(taken);
    }
}

#[test]
fn passes_the_tiles_suite() {
    let service = Service::start(|_| tile("max-age=60"));
    let dir = scratch("suite");
    suites::tiles(&open(&service.address, &dir)).assert_ok();
}

#[test]
fn every_request_carries_the_one_user_agent_and_nothing_of_who_asked() {
    let service = Service::start(|_| tile("max-age=0"));
    let dir = scratch("agent");
    let xyz = open(&service.address, &dir);
    xyz.tile(1, 1, 0).expect("a tile");
    xyz.tile(1, 1, 0).expect("asked again");
    let seen = service.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].line, "GET /1/1/0.png HTTP/1.1");
    for request in &seen {
        let agents: Vec<_> = request
            .headers
            .iter()
            .filter(|(n, _)| n == "user-agent")
            .collect();
        assert_eq!(agents.len(), 1, "{request:?}");
        assert_eq!(agents[0].1, USER_AGENT);
        assert!(USER_AGENT.starts_with("areyto/"));
        assert!(USER_AGENT.contains("https://github.com/Boriken-Dev/areyto"));
        for (name, _) in &request.headers {
            assert!(
                [
                    "host",
                    "user-agent",
                    "accept",
                    "accept-encoding",
                    "connection",
                    "if-none-match",
                    "if-modified-since",
                ]
                .contains(&name.as_str()),
                "a header the service has no need of: {name}"
            );
        }
    }
}

#[test]
fn coordinates_outside_the_zooms_are_refused_before_any_request() {
    let service = Service::start(|_| tile("max-age=60"));
    let dir = scratch("coordinates");
    let xyz = Xyz::try_from(XyzConfig {
        min_zoom: 2,
        max_zoom: 5,
        ..config(&service.address, &dir)
    })
    .expect("a tile set");
    for (z, x, y) in [(1, 0, 0), (6, 0, 0), (2, 4, 0), (2, 0, 4), (5, 32, 1)] {
        let e = xyz.tile(z, x, y).expect_err("outside");
        assert_eq!(e.status, Status::GUATIAO_ERR_BAD_VALUE, "{z}/{x}/{y}");
    }
    assert_eq!(service.count(), 0);
    xyz.tile(2, 3, 3).expect("the last tile of zoom 2");
    assert_eq!(service.count(), 1);
}

#[test]
fn a_tile_is_kept_as_long_as_the_service_says_even_across_a_restart() {
    let service = Service::start(|_| tile("public, max-age=3600"));
    let dir = scratch("kept");
    let xyz = open(&service.address, &dir);
    let first = xyz.fresh_tile(3, 1, 2).expect("a tile");
    assert_eq!(first.image.bytes.as_ref(), png(16).as_slice());
    assert_eq!(first.image.mime, "image/png");
    assert!(
        (3590..=3600).contains(&first.fresh_s.expect("said")),
        "{first:?}"
    );
    let again = xyz.fresh_tile(3, 1, 2).expect("kept");
    assert_eq!(again.image, first.image);
    assert_eq!(service.count(), 1, "a fresh tile is not asked again");
    // A new tile set on the same folder: what was kept is still fresh.
    let restarted = open(&service.address, &dir);
    restarted.tile(3, 1, 2).expect("kept on disk");
    assert_eq!(service.count(), 1);
}

#[test]
fn a_tile_the_service_says_nothing_of_is_kept_a_week() {
    let service = Service::start(|_| {
        (
            200,
            vec![("Content-Type", "image/png".to_string())],
            png(16),
        )
    });
    let dir = scratch("week");
    let xyz = open(&service.address, &dir);
    let fresh = xyz
        .fresh_tile(0, 0, 0)
        .expect("a tile")
        .fresh_s
        .expect("said");
    assert!(
        (FRESH_UNSAID_S - 10..=FRESH_UNSAID_S).contains(&fresh),
        "{fresh}"
    );
    xyz.tile(0, 0, 0).expect("kept");
    assert_eq!(service.count(), 1);
}

#[test]
fn a_tile_past_its_time_is_asked_again_by_its_etag_and_date() {
    let service = Service::start(|seen| {
        if seen.header("if-none-match") == Some("\"v1\"") {
            (
                304,
                vec![("Cache-Control", "max-age=600".to_string())],
                Vec::new(),
            )
        } else {
            (
                200,
                vec![
                    ("Content-Type", "image/png".to_string()),
                    ("Cache-Control", "max-age=0".to_string()),
                    ("ETag", "\"v1\"".to_string()),
                    ("Last-Modified", "Wed, 21 Oct 2026 07:28:00 GMT".to_string()),
                ],
                png(16),
            )
        }
    });
    let dir = scratch("etag");
    let xyz = open(&service.address, &dir);
    let first = xyz.fresh_tile(2, 1, 1).expect("a tile");
    assert_eq!(first.fresh_s, Some(0));
    let second = xyz.fresh_tile(2, 1, 1).expect("still good");
    assert_eq!(second.image, first.image);
    assert!((590..=600).contains(&second.fresh_s.expect("said")));
    let seen = service.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].header("if-none-match"), None);
    assert_eq!(seen[1].header("if-none-match"), Some("\"v1\""));
    assert_eq!(
        seen[1].header("if-modified-since"),
        Some("Wed, 21 Oct 2026 07:28:00 GMT")
    );
    xyz.tile(2, 1, 1).expect("fresh again");
    assert_eq!(service.count(), 2, "the 304 made it fresh for ten minutes");
}

#[test]
fn a_tile_asked_by_many_at_once_is_fetched_once() {
    let service = Service::start(|_| {
        thread::sleep(Duration::from_millis(300));
        tile("max-age=60")
    });
    let dir = scratch("once");
    let xyz = open(&service.address, &dir);
    let askers: Vec<_> = (0..8)
        .map(|_| {
            let xyz = xyz.clone();
            thread::spawn(move || xyz.tile(4, 5, 6))
        })
        .collect();
    for asker in askers {
        let image = asker.join().expect("joined").expect("a tile");
        assert_eq!(image.bytes.as_ref(), png(16).as_slice());
    }
    assert_eq!(service.count(), 1);
}

#[test]
fn at_most_two_requests_go_at_once() {
    let busy = Arc::new(Mutex::new((0usize, 0usize)));
    let counted = Arc::clone(&busy);
    let service = Service::start(move |_| {
        {
            let mut b = counted.lock().expect("count");
            b.0 += 1;
            b.1 = b.1.max(b.0);
        }
        thread::sleep(Duration::from_millis(150));
        counted.lock().expect("count").0 -= 1;
        tile("max-age=60")
    });
    let dir = scratch("at-once");
    let xyz = open(&service.address, &dir);
    let askers: Vec<_> = (0..6u32)
        .map(|x| {
            let xyz = xyz.clone();
            thread::spawn(move || xyz.tile(3, x, 0))
        })
        .collect();
    for asker in askers {
        asker.join().expect("joined").expect("a tile");
    }
    assert_eq!(service.count(), 6);
    assert_eq!(busy.lock().expect("count").1, areyto_tiles_xyz::AT_ONCE);
}

#[test]
fn a_tile_past_its_time_is_answered_while_the_service_cannot_be_reached() {
    let service = Service::start(|_| tile("max-age=0"));
    let dir = scratch("unreachable");
    let kept = open(&service.address, &dir).tile(1, 0, 1).expect("a tile");
    // The same folder, the service gone: nobody listens on port 9.
    let gone = open("http://127.0.0.1:9/{z}/{x}/{y}.png", &dir);
    let stale = gone.fresh_tile(1, 0, 1).expect("the old tile");
    assert_eq!(stale.image, kept);
    assert_eq!(stale.fresh_s, Some(0), "shown, and asked again next time");
}

#[test]
fn a_service_that_cannot_be_reached_is_left_alone_for_a_moment() {
    let dir = scratch("left-alone");
    let config = config("http://127.0.0.1:9/{z}/{x}/{y}.png", &dir);
    let gone = Xyz::open(config, Duration::from_millis(300)).expect("a tile set");
    // Not "there is none", but "could not ask".
    let e = gone.tile(1, 1, 1).expect_err("not kept");
    assert_eq!(e.status, Status::GUATIAO_ERR_INTERNAL, "{e:?}");
    // The rest of the map does not wait for it again, tile after tile.
    let e = gone.tile(1, 0, 0).expect_err("left alone");
    assert_eq!(e.status, Status::GUATIAO_ERR_BUSY, "{e:?}");
    assert_eq!(gone.pauses(), 0, "it refused nothing");
    thread::sleep(Duration::from_millis(350));
    let e = gone.tile(1, 0, 0).expect_err("asked again");
    assert_eq!(e.status, Status::GUATIAO_ERR_INTERNAL, "{e:?}");
}

#[test]
fn tiles_waiting_their_turn_are_not_asked_once_the_service_refuses() {
    let service = Service::start(|_| {
        thread::sleep(Duration::from_millis(150));
        (403, Vec::new(), Vec::new())
    });
    let dir = scratch("refused-waiting");
    let xyz = open(&service.address, &dir);
    let askers: Vec<_> = (0..8u32)
        .map(|x| {
            let xyz = xyz.clone();
            thread::spawn(move || xyz.tile(3, x, 0))
        })
        .collect();
    for asker in askers {
        asker.join().expect("joined").expect_err("refused");
    }
    assert!(
        service.count() <= areyto_tiles_xyz::AT_ONCE,
        "{} asked",
        service.count()
    );
}

#[test]
fn a_refusal_is_waited_out_longer_each_time_with_one_line_a_pause() {
    for status in [429u16, 403] {
        let service = Service::start(move |_| (status, Vec::new(), Vec::new()));
        let dir = scratch(&format!("refused-{status}"));
        let xyz = Xyz::open(config(&service.address, &dir), Duration::from_millis(300))
            .expect("a tile set");
        let e = xyz.tile(2, 0, 0).expect_err("refused");
        assert_eq!(e.status, Status::GUATIAO_ERR_BUSY, "{e:?}");
        assert!(areyto_api::error::retry_after(&e).is_some(), "{e:?}");
        let first = xyz.paused_for().expect("paused");
        assert!(first <= Duration::from_millis(300), "{first:?}");
        // While paused, no tile is asked, whichever it is.
        for x in 0..4 {
            let e = xyz.tile(2, x, 1).expect_err("paused");
            assert_eq!(e.status, Status::GUATIAO_ERR_BUSY);
        }
        assert_eq!(service.count(), 1);
        assert_eq!(xyz.pauses(), 1);
        thread::sleep(Duration::from_millis(350));
        assert!(xyz.paused_for().is_none());
        xyz.tile(2, 1, 1).expect_err("refused again");
        assert_eq!(service.count(), 2);
        assert_eq!(xyz.pauses(), 2);
        let second = xyz.paused_for().expect("paused again");
        assert!(second > Duration::from_millis(400), "longer: {second:?}");
    }
}

#[test]
fn a_service_asking_for_longer_is_waited_for_as_long() {
    let service = Service::start(|_| (429, vec![("Retry-After", "120".to_string())], Vec::new()));
    let dir = scratch("retry-after");
    let xyz = open(&service.address, &dir);
    xyz.tile(0, 0, 0).expect_err("refused");
    assert!(xyz.paused_for().expect("paused") > Duration::from_secs(100));
}

#[test]
fn kept_tiles_stay_under_their_limit_the_longest_unused_going_first() {
    let big = 400 * 1024;
    let service = Service::start(move |_| {
        (
            200,
            vec![
                ("Content-Type", "image/png".to_string()),
                ("Cache-Control", "max-age=3600".to_string()),
            ],
            png(big),
        )
    });
    let dir = scratch("limit");
    let xyz = Xyz::try_from(XyzConfig {
        kept_mb: 1,
        ..config(&service.address, &dir)
    })
    .expect("a tile set");
    xyz.tile(2, 0, 0).expect("a");
    thread::sleep(Duration::from_millis(20));
    xyz.tile(2, 1, 0).expect("b");
    thread::sleep(Duration::from_millis(20));
    xyz.tile(2, 0, 0).expect("a again, kept");
    assert_eq!(service.count(), 2);
    thread::sleep(Duration::from_millis(20));
    xyz.tile(2, 2, 0).expect("c: one too many");
    assert_eq!(service.count(), 3);
    let total: u64 = walk(&dir)
        .iter()
        .map(|p| p.metadata().expect("a file").len())
        .sum();
    assert!(total <= 1024 * 1024, "{total}");
    xyz.tile(2, 0, 0).expect("a, used last but one, stayed");
    xyz.tile(2, 2, 0).expect("c stayed");
    assert_eq!(service.count(), 3);
    xyz.tile(2, 1, 0).expect("b, unused longest, went");
    assert_eq!(service.count(), 4);
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

#[test]
fn an_answer_that_is_no_picture_or_too_large_is_refused_and_not_kept() {
    let service = Service::start(|seen| {
        if seen.line.contains("/1/0/0.png") {
            (
                200,
                vec![("Content-Type", "text/html".to_string())],
                b"<html>sign in first</html>".to_vec(),
            )
        } else if seen.line.contains("/1/1/0.png") {
            // A picture's bytes, sent as something else.
            (
                200,
                vec![("Content-Type", "text/html".to_string())],
                png(16),
            )
        } else {
            (
                200,
                vec![("Content-Type", "image/png".to_string())],
                png(usize::try_from(MAX_TILE).expect("small") + 1),
            )
        }
    });
    let dir = scratch("no-picture");
    let xyz = open(&service.address, &dir);
    for (z, x, y) in [(1, 0, 0), (1, 1, 0), (1, 0, 1)] {
        let e = xyz.tile(z, x, y).expect_err("refused");
        assert_eq!(e.status, Status::GUATIAO_ERR_INTERNAL, "{e:?}");
        xyz.tile(z, x, y)
            .expect_err("asked again: nothing was kept");
    }
    assert_eq!(service.count(), 6);
    assert!(walk(&dir).is_empty(), "{:?}", walk(&dir));
}

#[test]
fn an_absent_tile_is_not_found() {
    let service = Service::start(|_| (404, Vec::new(), Vec::new()));
    let dir = scratch("absent");
    let e = open(&service.address, &dir)
        .tile(0, 0, 0)
        .expect_err("none");
    assert_eq!(e.status, Status::GUATIAO_ERR_NOT_FOUND);
}

#[test]
fn a_tile_the_service_says_not_to_store_is_answered_and_not_kept() {
    let service = Service::start(|_| tile("no-store"));
    let dir = scratch("no-store");
    let xyz = open(&service.address, &dir);
    assert_eq!(xyz.fresh_tile(0, 0, 0).expect("a tile").fresh_s, Some(0));
    xyz.tile(0, 0, 0).expect("asked again");
    assert_eq!(service.count(), 2);
    assert!(walk(&dir).is_empty());
}
