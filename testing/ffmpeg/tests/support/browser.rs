//! A film of several sizes in a real browser, over a link that slows and recovers.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use core::time::Duration;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use cibucan_ffmpeg::steps::sample::Sample;
use serde_json::Value as Json;

use super::{Lab, PLAYED, made};

/// Plays the list named in its address, as the app sets the player up, and tells every quarter of a second what it
/// shows.
const PAGE: &str = r#"<!doctype html><video id="v" muted autoplay width="640"></video><script src="/player.js"></script>
<script>
const v = document.getElementById('v'), said = [], notes = [], begun = performance.now();
// The player holds by bytes: a real film's rate fills them at 30 s, which these light ones would pass many times.
const hls = new Hls({ autoStartLoad: false, maxMaxBufferLength: 30 });
const note = (what) => notes.push([Math.round(performance.now() - begun), what]);
hls.on('hlsManifestParsed', () => { hls.startLevel = 0; hls.startLoad(0); });
hls.on('hlsLevelSwitched', (_, d) => note('level ' + d.level));
hls.on('hlsError', (_, d) => note((d.fatal ? 'FATAL ' : 'error ') + d.details));
hls.loadSource(new URLSearchParams(location.search).get('list'));
hls.attachMedia(v);
hls.on('hlsFragLoading', (_, d) => note('ask ' + d.frag.level + '/' + d.frag.sn));
// As the app's player does: up only with 10 s in hand.
hls.on('hlsFragLoaded', (_, d) => note('got ' + d.frag.level + '/' + d.frag.sn + ' at ' + Math.round(hls.bandwidthEstimate / 1000)));
hls.on('hlsFragBuffered', (_, d) => {
  const ahead = v.buffered.length ? v.buffered.end(v.buffered.length - 1) - v.currentTime : 0;
  hls.autoLevelCapping = ahead < 10 ? d.frag.level : -1;
});
hls.on('hlsFragLoadEmergencyAborted', (_, d) => note('abort ' + d.frag.level + '/' + d.frag.sn));
v.addEventListener('waiting', () => note('waiting at ' + v.currentTime));
setInterval(() => {
  const ahead = v.buffered.length ? v.buffered.end(v.buffered.length - 1) - v.currentTime : 0;
  said.push([Math.round(performance.now() - begun), v.currentTime, v.videoHeight, ahead]);
}, 250);
setInterval(() => fetch('/said', { method: 'POST', body: JSON.stringify({ said, notes }) }), 1000);
</script>"#;

/// What stands between the browser and the node.
struct Link {
    /// Bits a second of all that goes through it together.
    carries: AtomicU64,
    /// When what was already let through has gone.
    free: Mutex<Instant>,
    said: Mutex<Json>,
    over: AtomicBool,
    node: String,
    player: Vec<u8>,
}

impl Link {
    /// Waits for `bytes` to go through.
    fn pass(&self, bytes: usize) {
        let bits = bytes as f64 * 8.0;
        let takes = Duration::from_secs_f64(bits / self.carries.load(Ordering::Relaxed) as f64);
        let until = {
            let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
            *free = (*free).max(Instant::now()) + takes;
            *free
        };
        std::thread::sleep(until.saturating_duration_since(Instant::now()));
    }

    fn answer(&self, mut stream: TcpStream) -> std::io::Result<()> {
        let mut lines = BufReader::new(stream.try_clone()?);
        let mut first = String::new();
        lines.read_line(&mut first)?;
        let mut length = 0;
        loop {
            let mut line = String::new();
            if lines.read_line(&mut line)? == 0 || line.trim().is_empty() {
                break;
            }
            let line = line.to_ascii_lowercase();
            if let Some(said) = line.strip_prefix("content-length:") {
                length = said.trim().parse().unwrap_or(0);
            }
        }
        let path = first.split(' ').nth(1).unwrap_or("/");
        let (status, kind, body, slowed) = if path == "/said" {
            let mut body = vec![0; length];
            lines.read_exact(&mut body)?;
            if let Ok(said) = serde_json::from_slice(&body) {
                *self.said.lock().unwrap_or_else(PoisonError::into_inner) = said;
            }
            (204, "text/plain".to_string(), Vec::new(), false)
        } else if path == "/player.js" {
            (
                200,
                "text/javascript".to_string(),
                self.player.clone(),
                false,
            )
        } else if path.starts_with("/api/") {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let asked = Instant::now();
            let mut answer = agent
                .get(&format!("{}{path}", self.node))
                .call()
                .map_err(std::io::Error::other)?;
            let kind = answer.headers().get("content-type");
            let kind = kind.and_then(|k| k.to_str().ok()).unwrap_or("").to_string();
            let body = answer.body_mut().with_config().limit(256 * 1024 * 1024);
            let body = body.read_to_vec().map_err(std::io::Error::other)?;
            println!(
                "node: {} {} bytes in {} ms: {}",
                answer.status().as_u16(),
                body.len(),
                asked.elapsed().as_millis(),
                &path[path.len().saturating_sub(40)..]
            );
            (answer.status().as_u16(), kind, body, true)
        } else if path.starts_with("/?") {
            (
                200,
                "text/html".to_string(),
                PAGE.as_bytes().to_vec(),
                false,
            )
        } else {
            (404, "text/plain".to_string(), Vec::new(), false)
        };
        write!(
            stream,
            "HTTP/1.1 {status} -\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )?;
        for part in body.chunks(4096) {
            if slowed {
                self.pass(part.len());
            }
            stream.write_all(part)?;
        }
        stream.flush()
    }
}

/// The browser, ended with the test however that ends.
struct Browser(Child);

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// How long the link carries much, then little, then much again, in seconds: long enough for what the player already
/// holds of one size to have played.
const TURNS: [u64; 3] = [40, 60, 60];

/// The hls.js the app comes with: in its player's package, where `flutter pub get` put it.
fn app_hls() -> Vec<u8> {
    let tool = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../clients/app/.dart_tool");
    let config = std::fs::read(tool.join("package_config.json"))
        .expect("the app's packages: run `flutter pub get` in clients/app");
    let config: Json = serde_json::from_slice(&config).expect("a package config");
    let root = config["packages"]
        .as_array()
        .and_then(|all| all.iter().find(|package| package["name"] == "caney_player"))
        .and_then(|package| package["rootUri"].as_str())
        .expect("the player's package");
    let root = match root.strip_prefix("file://") {
        // A slash comes before a Windows drive.
        Some(path) if cfg!(windows) => PathBuf::from(path.trim_start_matches('/')),
        Some(path) => PathBuf::from(path),
        None => tool.join(root),
    };
    std::fs::read(root.join("assets/hls/hls.min.js")).expect("the player's hls.js")
}

#[test]
#[ignore = "needs a browser: AREYTO_TEST_BROWSER is Chrome's program"]
fn a_browser_moves_between_sizes_as_its_link_allows() {
    let program = std::env::var_os("AREYTO_TEST_BROWSER").expect("AREYTO_TEST_BROWSER is set");
    let player = app_hls();
    let sample = Sample {
        sound_encoder: "ac3".to_string(),
        channels: 6,
        bit_rate: Some(8_000_000),
        pictures: 25 * 240,
        ..Sample::new("video/x-matroska", 1280, 720)
    };
    let film = made(&sample);
    let lab = Lab::of_sizes(&[("Film (2007).mkv", &film)], &[(480, 700), (360, 450)]);
    let choice = lab.choice("Film (2007).mkv", PLAYED);
    let takes: Vec<u64> = lab.sizes(&choice).iter().map(|(bits, _)| *bits).collect();
    println!("the sizes take {takes:?} bits a second");
    // Little carries the smallest size and not the one above it.
    let (much, little) = (takes[2] * 5, takes[1] * 8 / 10);

    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    listener
        .set_nonblocking(true)
        .expect("a port asked in turns");
    let page = format!(
        "http://{}/?list={}",
        listener.local_addr().expect("an address"),
        choice["path"].as_str().expect("a path")
    );
    let link = Arc::new(Link {
        carries: AtomicU64::new(much),
        free: Mutex::new(Instant::now()),
        said: Mutex::new(Json::Null),
        over: AtomicBool::new(false),
        node: lab.server.url(),
        player,
    });
    let held = Arc::clone(&link);
    let accepting = std::thread::spawn(move || {
        while !held.over.load(Ordering::Relaxed) {
            let Ok((stream, _)) = listener.accept() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            let link = Arc::clone(&held);
            std::thread::spawn(move || {
                // The browser drops what it no longer wants.
                let _ = stream
                    .set_nonblocking(false)
                    .and_then(|()| link.answer(stream));
            });
        }
    });
    let browser = Browser(
        Command::new(program)
            .arg("--headless=new")
            .arg(format!(
                "--user-data-dir={}",
                lab.folder().join("media/browser").display()
            ))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-extensions",
            ])
            .args([
                "--disable-background-networking",
                "--disable-component-update",
                "--mute-audio",
            ])
            .arg("--autoplay-policy=no-user-gesture-required")
            .arg(page)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the browser"),
    );
    // Counted from the first picture: a browser takes its time to start.
    let started = Instant::now();
    let shown = || {
        let said = link.said.lock().unwrap_or_else(PoisonError::into_inner);
        said["said"]
            .as_array()
            .and_then(|all| all.iter().find(|s| s[2] != 0)?[0].as_u64())
    };
    while shown().is_none() {
        assert!(started.elapsed() < Duration::from_secs(60), "nothing plays");
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut most = 0;
    let mut turned = Vec::new();
    let mut running = Vec::new();
    for (seconds, carries) in TURNS.into_iter().zip([much, little, much]) {
        link.carries.store(carries, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < until {
            most = most.max(lab.running());
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(1_100));
        let said = link.said.lock().unwrap_or_else(PoisonError::into_inner);
        turned.push(said["said"].as_array().map_or(0, Vec::len));
        running.push(lab.running());
    }
    let said = link
        .said
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    drop(browser);
    link.over.store(true, Ordering::Relaxed);
    accepting.join().expect("the link");

    let number = |s: &Json, at: usize| s[at].as_f64().unwrap_or(0.0);
    let samples = said["said"].as_array().expect("samples");
    for s in samples.iter().step_by(8) {
        println!(
            "{:>6} ms: at {:>6.2} s, {} lines, {:.1} s ahead",
            number(s, 0),
            number(s, 1),
            s[2],
            number(s, 3)
        );
    }
    println!("{}; at most {most} conversions at once", said["notes"]);
    let lines = |from: usize, to: usize| -> Vec<u64> {
        let of = samples[from..to].iter().filter_map(|s| s[2].as_u64());
        of.filter(|lines| *lines > 0).collect()
    };
    let (first, second, third) = (
        lines(0, turned[0]),
        lines(turned[0], turned[1]),
        lines(turned[1], turned[2]),
    );
    assert_eq!(first.first(), Some(&360), "it begins small");
    assert_eq!(
        first.last(),
        Some(&720),
        "a link that carries the film shows it"
    );
    assert!(
        second.last() < Some(&720),
        "a slow link shows less: {second:?}"
    );
    assert_eq!(third.last(), Some(&720), "and what it recovered, all of it");
    let playing: Vec<&Json> = samples.iter().filter(|s| number(s, 1) > 0.0).collect();
    let mut still = 0.0_f64;
    for pair in playing.windows(2) {
        let on = number(pair[1], 1) - number(pair[0], 1);
        assert!(on >= 0.0, "the time never goes back: {pair:?}");
        let passed = (number(pair[1], 0) - number(pair[0], 0)) / 1_000.0;
        assert!(on < passed + 0.5, "nor jumps: {pair:?}");
        still += (passed - on).max(0.0);
    }
    println!("it stood still for {still:.2} s in all");
    assert!(still < 3.0, "the picture runs on");
    assert!(
        !said["notes"].to_string().contains("FATAL"),
        "{}",
        said["notes"]
    );
    // One left for another size stays a moment, making nothing, so that a player finishing with it is answered.
    assert!(most <= takes.len(), "{most} conversions for one viewer");
    assert_eq!(running[1], 1, "one that stays in a size has one conversion");
}
