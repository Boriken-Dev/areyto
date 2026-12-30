//! The server converting films with the FFmpeg engine: the films are made here, and the segments it answers are decoded
//! again.

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use core::time::Duration;
use std::path::{Path, PathBuf};
use std::time::Instant;

use areyto_core::{DbStore, Settings, Store as _};
use areyto_server::access::Access;
use areyto_server::api::{Running, item_ref};
use areyto_server::config::Convert;
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use cibucan_ffmpeg::steps::Library;
use cibucan_ffmpeg::steps::sample::{self, Probed, Sample};
use serde_json::{Value as Json, json};

#[path = "support/browser.rs"]
mod browser;
#[path = "support/stills.rs"]
mod stills;
#[path = "support/subtitles.rs"]
mod subtitles;

areyto_api::guatiao::local_providers!(
    id = "areyto-ffmpeg-tests",
    version = "0.0.0",
    providers = [
        areyto_content_video::Video,
        areyto_content_video::StreamOutput,
        areyto_content_video::CueOutput,
        areyto_content_video::StillOutput,
        areyto_source_fs::Fs
    ]
);

/// How the tests' folders are named, before the process and a number.
const NAMED: &str = "areyto-ffmpeg-";

/// Removes what earlier runs left. Windows deletes no library while it is loaded, so each leaves its copies of the
/// engine to the next; one of the last hour may be of a run still going.
fn clear_earlier() {
    let hour = Duration::from_secs(60 * 60);
    for entry in std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at.elapsed().is_ok_and(|past| past > hour));
        if old && entry.file_name().to_string_lossy().starts_with(NAMED) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A folder of the test's own, gone when it ends but for a library still loaded.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Folder {
        static MADE: AtomicU32 = AtomicU32::new(0);
        let at = MADE.fetch_add(1, Ordering::Relaxed);
        if at == 0 {
            clear_earlier();
        }
        let path = std::env::temp_dir().join(format!("{NAMED}{}-{at}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a folder");
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Each on its own: one that cannot go keeps none of the others.
        for made in ["media", "segments", "plugins", "worker"] {
            let _ = std::fs::remove_dir_all(self.0.join(made));
        }
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// The engine's library in `from`, or in a folder at most `depth` below it.
fn plugin(from: &Path, stem: &str, depth: u32) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(from).ok()?.flatten() {
        let path = entry.path();
        if depth > 0 && path.is_dir() {
            found.extend(plugin(&path, stem, depth - 1));
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let library = [".so", ".dll", ".dylib"]
            .iter()
            .any(|end| name.ends_with(end));
        if library && name.contains(stem) {
            found.push(path);
        }
    }
    found
        .into_iter()
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

/// A node with the engine as a plugin, over a library of films.
struct Lab {
    node: Arc<Node>,
    server: Running,
    key: String,
    clock: Arc<AtomicI64>,
    agent: ureq::Agent,
    _folder: Folder,
}

impl Lab {
    fn with(films: &[(&str, &[u8])]) -> Lab {
        Lab::of_sizes(films, &[])
    }

    /// One that offers films in each of `sizes` too: lines, and kilobits a second.
    fn of_sizes(films: &[(&str, &[u8])], sizes: &[(u32, u64)]) -> Lab {
        Lab::engine(films, sizes, false)
    }

    /// One whose engine runs in the tests' worker program when `worker`, and on threads of this process otherwise.
    fn engine(films: &[(&str, &[u8])], sizes: &[(u32, u64)], worker: bool) -> Lab {
        let folder = Folder::new();
        let plugins = folder.0.join("plugins");
        let media = folder.0.join("media");
        for made in [&plugins, &media] {
            std::fs::create_dir_all(made).expect("a folder");
        }
        let exe = std::env::current_exe().expect("this program");
        // Beside this program, or in the package's own folder under `build`, as Cargo lays them out.
        for stem in ["cibucan_ffmpeg_plugin", "cibucan_hls_plugin"] {
            let package = Path::new("build").join(stem.replace('_', "-"));
            let library = exe
                .ancestors()
                .skip(1)
                .take(5)
                .find_map(|dir| {
                    plugin(dir, stem, 0).or_else(|| plugin(&dir.join(&package), stem, 2))
                })
                .unwrap_or_else(|| panic!("{stem}'s library beside the tests"));
            let extension = library.extension().and_then(|e| e.to_str()).unwrap_or("so");
            std::fs::copy(&library, plugins.join(format!("{stem}.{extension}")))
                .expect("a copied library");
        }
        for (name, bytes) in films {
            std::fs::write(media.join(name), bytes).expect("a film");
        }

        let mut host = PluginHost::scan(core::slice::from_ref(&plugins));
        let summary = host.summary();
        assert_eq!(summary.loaded.len(), 2, "{summary:#?}");
        host.register_local("ffmpeg-tests", self::library)
            .expect("linked");
        let access = Access::in_memory();
        let key = access.add_key("admin", &["admin"]).expect("a key");
        let store = DbStore::in_memory(Settings::default()).expect("a catalog");
        let node = Arc::new(Node::new(store, host, access));
        node.set_output_dir(&folder.0, &Convert::default())
            .expect("output storage");
        let server = Running::start(Arc::clone(&node), "127.0.0.1:0").expect("a server");
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let clock = Arc::new(AtomicI64::new(node.now()));
        let lab = Lab {
            node,
            server,
            key,
            clock,
            agent,
            _folder: folder,
        };
        // On the processor alone, so every machine makes the same.
        let settings = if worker {
            let program = subtitles::worker_in(&lab.folder().join("worker"));
            json!({ "hardware": "off", "mode": "worker", "worker": program.to_string_lossy() })
        } else {
            json!({ "hardware": "off", "mode": "library" })
        };
        lab.put("/api/v1/providers/cibucan_ffmpeg/settings", &settings);
        let named: Vec<_> = sizes
            .iter()
            .map(|(height, rate_kbps)| {
                json!({
                    "name": format!("{height} lines"), "height": height, "rate_kbps": rate_kbps,
                })
            })
            .collect();
        lab.put(
            "/api/v1/providers/areyto_output_video/settings",
            &json!({ "sizes": named }),
        );
        let held = Arc::clone(&lab.clock);
        lab.node
            .set_clock(Arc::new(move || held.load(Ordering::SeqCst)));
        let started = Instant::now();
        while !lab.node.engines_ready() {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the engine said nothing"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let source = json!({
            "provider": "areyto_source_fs",
            "settings": { "root": media.to_string_lossy() },
        });
        lab.put("/api/v1/sources/lab", &source);
        let library = json!({ "id": "lab", "name": "Lab", "sources": ["lab"] });
        lab.put("/api/v1/libraries/lab", &library);
        let (status, _) = lab.send("POST", "/api/v1/libraries/lab/scans", &json!({}));
        assert_eq!(status, 202);
        let started = Instant::now();
        while lab.node.scan_running("lab") {
            assert!(started.elapsed() < Duration::from_secs(60), "a scan");
            std::thread::sleep(Duration::from_millis(20));
        }
        lab
    }

    /// Its folder, in which what a test makes beside the films goes with them.
    fn folder(&self) -> &Path {
        &self._folder.0
    }

    fn send(&self, method: &str, path: &str, body: &Json) -> (u16, Json) {
        let url = format!("{}{path}", self.server.url());
        let request = match method {
            "PUT" => self.agent.put(&url),
            _ => self.agent.post(&url),
        };
        let mut answer = request
            .header("Authorization", &format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(body.to_string())
            .expect("an answer");
        let text = answer.body_mut().read_to_string().expect("a body");
        (
            answer.status().as_u16(),
            serde_json::from_str(&text).unwrap_or(Json::Null),
        )
    }

    fn put(&self, path: &str, body: &Json) {
        let (status, said) = self.send("PUT", path, body);
        assert!((200..300).contains(&status), "{path}: {status} {said}");
    }

    /// The first choice of the film named `name` for a client that plays `codecs` in a playlist.
    fn choice(&self, name: &str, codecs: &str) -> Json {
        let id = self
            .node
            .store()
            .item(&format!("lab:lab:{name}"))
            .expect("read")
            .map_or_else(|| panic!("no item for {name}"), |item| item.id);
        let ask = json!({
            "takes": [{ "format": format!("application/vnd.apple.mpegurl; codecs=\"{codecs}\"") }],
        });
        let path = format!("/api/v1/items/{}/playback", item_ref(&id));
        let (status, said) = self.send("POST", &path, &ask);
        assert_eq!(status, 200, "{said}");
        said["choices"]
            .as_array()
            .expect("choices")
            .iter()
            .find(|c| c["takes"] == true)
            .unwrap_or_else(|| panic!("nothing is taken: {said}"))
            .clone()
    }

    fn get(&self, path: &str) -> (u16, Vec<u8>) {
        let mut answer = self
            .agent
            .get(&format!("{}{path}", self.server.url()))
            .call()
            .expect("an answer");
        let body = answer
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_vec()
            .expect("a body");
        (answer.status().as_u16(), body)
    }

    fn segment(&self, choice: &Json, number: usize) -> Vec<u8> {
        let index = choice["path"].as_str().expect("a path");
        let (folder, _) = index.rsplit_once('/').expect("a playlist address");
        let last = folder.rsplit('/').next().expect("a key or rendition");
        let segment = format!("seg-{number}.ts");
        let path = match last.split_once(".one.") {
            Some((recipe, _)) => format!("{folder}/{recipe}/{segment}"),
            None => format!("{folder}/{segment}"),
        };
        let (status, body) = self.get(&path);
        assert_eq!(status, 200, "{number}: {}", String::from_utf8_lossy(&body));
        body
    }

    /// The length of each segment listed, in milliseconds.
    fn lengths(&self, choice: &Json) -> Vec<u64> {
        let (status, body) = self.get(choice["path"].as_str().expect("a path"));
        assert_eq!(status, 200);
        String::from_utf8(body)
            .expect("text")
            .lines()
            .filter_map(|l| l.strip_prefix("#EXTINF:")?.strip_suffix(','))
            .map(|s| (s.parse::<f64>().expect("seconds") * 1_000.0).round() as u64)
            .collect()
    }

    /// Each size a choice of several lists, in order: the bits a second it says, and it as a choice of its own.
    fn sizes(&self, choice: &Json) -> Vec<(u64, Json)> {
        let path = choice["path"].as_str().expect("a path");
        let (status, body) = self.get(path);
        let list = String::from_utf8(body).expect("text");
        assert_eq!(status, 200, "{path}: {list}");
        let (folder, _) = path.rsplit_once('/').expect("a playlist");
        let lines: Vec<&str> = list.lines().collect();
        lines
            .windows(2)
            .filter_map(|pair| {
                let said = pair[0].strip_prefix("#EXT-X-STREAM-INF:BANDWIDTH=")?;
                let bits = said.split(',').next()?.parse().ok()?;
                assert!(!pair[1].starts_with(['/', '.']), "a relative address");
                Some((bits, json!({ "path": format!("{folder}/{}", pair[1]) })))
            })
            .collect()
    }

    fn running(&self) -> usize {
        self.node.running_makings()
    }
}

fn library_of() -> Library {
    Library::with_worker(None)
}

fn made(sample: &Sample) -> Vec<u8> {
    let stream = sample::make(&library_of(), sample).expect("a film");
    sample::cued_matroska(&stream).expect("a film with cues")
}

fn film(seconds: u32) -> Sample {
    Sample {
        pictures: 25 * seconds,
        ..Sample::new("video/x-matroska", 320, 180)
    }
}

fn track(segments: &[Vec<u8>], medium: &str) -> Option<Probed> {
    sample::probe(&segments.concat())
        .expect("the segments read back")
        .into_iter()
        .find(|track| track.medium == medium)
}

/// Every segment of `choice` asked in `order`, and what they are together: every one of `pictures` once, and the sound
/// of each segment beginning where the one before ended.
fn whole(lab: &Lab, choice: &Json, order: &[usize], pictures: usize) -> Vec<Vec<u8>> {
    let mut made = vec![Vec::new(); order.len()];
    for number in order {
        made[*number] = lab.segment(choice, *number);
    }
    if pictures > 0 {
        let picture = track(&made, "picture").expect("a picture");
        assert_eq!(picture.codec, "h264");
        assert_eq!(picture.count, pictures, "every picture once");
    }
    let sounds: Vec<Probed> = made
        .iter()
        .filter_map(|segment| track(core::slice::from_ref(segment), "sound"))
        .collect();
    assert_eq!(sounds.len(), made.len(), "sound in each");
    for (at, pair) in sounds.windows(2).enumerate() {
        let apart = pair[1].first - pair[0].end;
        assert!(
            apart.abs() < 0.04,
            "the sound is {apart} s apart between segments {at} and {}",
            at + 1
        );
    }
    made
}

/// The last, the first, a middle one, then the others backwards.
fn shuffled(count: usize) -> Vec<usize> {
    let mut order = vec![count - 1, 0, count / 2];
    order.dedup();
    for number in (0..count).rev() {
        if !order.contains(&number) {
            order.push(number);
        }
    }
    order
}

const PLAYED: &str = "avc1.640034,avc1.4d0034,avc1.420034,mp4a.40.2";

#[test]
fn the_picture_is_handed_on_and_its_sound_converted() {
    let sample = Sample {
        sound_encoder: "ac3".to_string(),
        channels: 6,
        ..film(24)
    };
    let lab = Lab::with(&[("Film (2001).mkv", &made(&sample))]);
    let choice = lab.choice("Film (2001).mkv", PLAYED);
    let path = choice["path"].as_str().expect("a path");
    assert!(path.contains("/v0copy-a0aac-c2.one."), "{choice}");
    let lengths = lab.lengths(&choice);
    let ends: u64 = lengths.iter().sum();
    assert!((23_900..=24_200).contains(&ends), "{ends} ms");
    assert_eq!(lab.running(), 0, "a playlist begins nothing");

    let out_of_order = whole(&lab, &choice, &shuffled(lengths.len()), 600);
    let sound = track(&out_of_order, "sound").expect("sound");
    assert_eq!((sound.codec.as_str(), sound.channels), ("aac", 2));
    let picture = track(&out_of_order, "picture").expect("a picture");
    assert!(
        (sound.first - picture.first).abs() < 0.1,
        "the sound begins with the picture: {} and {}",
        sound.first,
        picture.first
    );

    // Nobody asks for 30 s: nothing is left running.
    lab.clock.fetch_add(31, Ordering::SeqCst);
    let started = Instant::now();
    while lab.running() > 0 {
        assert!(started.elapsed() < Duration::from_secs(10), "still running");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_film_with_pictures_shown_out_of_order_is_whole() {
    let sample = Sample {
        sound_encoder: "ac3".to_string(),
        channels: 2,
        b_frames: Some(2),
        encoder: Some("mpeg2video".to_string()),
        ..film(14)
    };
    let lab = Lab::with(&[("Film (2002).mkv", &made(&sample))]);
    let choice = lab.choice("Film (2002).mkv", "mp4v.61,mp4a.40.2");
    let path = choice["path"].as_str().expect("a path");
    assert!(path.contains("/v0copy-a0aac"), "{choice}");
    let count = lab.lengths(&choice).len();
    let segments: Vec<Vec<u8>> = shuffled(count)
        .into_iter()
        .map(|n| (n, lab.segment(&choice, n)))
        .fold(vec![Vec::new(); count], |mut all, (n, bytes)| {
            all[n] = bytes;
            all
        });
    let picture = track(&segments, "picture").expect("a picture");
    assert_eq!(picture.count, 350, "every picture once");
}

#[test]
fn a_picture_no_browser_has_is_encoded_on_the_grid() {
    let sample = Sample {
        sound_encoder: "mp2".to_string(),
        encoder: Some("mpeg2video".to_string()),
        interlaced: true,
        ..film(15)
    };
    let lab = Lab::with(&[("Film (2003).mkv", &made(&sample))]);
    let choice = lab.choice("Film (2003).mkv", PLAYED);
    let changes = choice["changes"].to_string();
    assert!(changes.contains("from MPEG-2 to H.264"), "{changes}");
    let lengths = lab.lengths(&choice);
    assert!(
        lengths[..lengths.len() - 1].iter().all(|l| *l == 2_000),
        "{lengths:?}"
    );
    let segments = whole(&lab, &choice, &shuffled(lengths.len()), 375);
    for (n, segment) in segments.iter().enumerate() {
        let picture = track(core::slice::from_ref(segment), "picture").expect("a picture");
        let off = picture.first - segments_begin(&segments) - (n * 2) as f64;
        assert!(off.abs() < 0.05, "segment {n} is {off} s off the grid");
    }
}

/// The time the first picture of all is shown at.
fn segments_begin(segments: &[Vec<u8>]) -> f64 {
    track(&segments[..1], "picture").expect("a picture").first
}

#[test]
fn sound_alone_is_converted() {
    let sample = Sample {
        picture: false,
        sound_encoder: "ac3".to_string(),
        channels: 6,
        ..film(13)
    };
    let lab = Lab::with(&[("Concert (2004).mkv", &made(&sample))]);
    let choice = lab.choice("Concert (2004).mkv", "mp4a.40.2");
    let count = lab.lengths(&choice).len();
    let segments = whole(&lab, &choice, &shuffled(count), 0);
    let sound = track(&segments, "sound").expect("sound");
    assert!(
        (12.8..13.3).contains(&(sound.end - sound.first)),
        "{sound:?}"
    );
}

/// Which picture of a sample the first one of `segment` is, of every 128: a sample's pictures are grey slopes that move
/// two levels each.
fn shown(segment: &[u8]) -> u32 {
    let folder = Folder::new();
    let path = folder.0.join("media");
    std::fs::create_dir_all(&path).expect("a folder");
    let path = path.join("segment.ts");
    std::fs::write(&path, segment).expect("written");
    let mut input = ffmpeg_next::format::input(&path).expect("read back");
    let stream = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .expect("a picture");
    let at = stream.index();
    let mut decoder = ffmpeg_next::codec::context::Context::from_parameters(stream.parameters())
        .and_then(|context| context.decoder().video())
        .expect("a decoder");
    let mut picture = ffmpeg_next::frame::Video::empty();
    let mut found = false;
    for (stream, packet) in input.packets() {
        if stream.index() != at {
            continue;
        }
        decoder.send_packet(&packet).expect("decoded");
        found = decoder.receive_frame(&mut picture).is_ok();
        if found {
            break;
        }
    }
    if !found {
        decoder.send_eof().expect("ended");
        decoder.receive_frame(&mut picture).expect("a picture");
    }
    // Each pixel less its place is the same level all over, but for what coding lost: the levels' mean on a circle.
    let (stride, luma) = (picture.stride(0), picture.data(0));
    let turn = core::f64::consts::TAU / 256.0;
    let (mut sine, mut cosine) = (0.0, 0.0);
    for y in 0..picture.height() as usize {
        for x in 0..picture.width() as usize {
            let level = (usize::from(luma[y * stride + x]) + 512 - (x + y) % 256) % 256;
            let angle = level as f64 * turn;
            sine += angle.sin();
            cosine += angle.cos();
        }
    }
    let level = sine.atan2(cosine).rem_euclid(core::f64::consts::TAU) / turn;
    (level / 2.0).round() as u32 % 128
}

/// How many pictures after the one of its moment segment `number` begins: a film of 25 pictures a second, in segments
/// of two seconds.
fn late(segment: &[u8], number: usize) -> i32 {
    let wanted = (number as u32 * 50) % 128;
    // Of the 128 pictures that differ, the nearer way round.
    ((shown(segment) + 192 - wanted) % 128) as i32 - 64
}

/// The H.264 and AC-3 of a transport stream as an AVI, a chunk a packet. FFmpeg's own writer refuses them in a copy:
/// it keeps the transport stream's tags for their codecs, and nothing safe clears those.
fn avi_of(stream: &[u8]) -> Vec<u8> {
    let folder = Folder::new();
    let path = folder.0.join("media");
    std::fs::create_dir_all(&path).expect("a folder");
    let path = path.join("from.ts");
    std::fs::write(&path, stream).expect("written");
    let mut input = ffmpeg_next::format::input(&path).expect("read back");
    let video = input
        .streams()
        .best(ffmpeg_next::media::Type::Video)
        .expect("a picture")
        .index();

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend(u32::try_from(body.len()).expect("a chunk").to_le_bytes());
        out.extend(body);
        out.resize(out.len() + body.len() % 2, 0);
        out
    }
    fn list(form: &[u8; 4], body: &[u8]) -> Vec<u8> {
        chunk(b"LIST", &[&form[..], body].concat())
    }
    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }
    let (mut media, mut index, mut frames, mut sounds) = (Vec::new(), Vec::new(), 0, 0);
    for (stream, packet) in input.packets() {
        let picture = stream.index() == video;
        let data = packet.data().expect("a packet's bytes");
        let (id, key): (&[u8; 4], bool) = if picture {
            frames += 1;
            (b"00dc", packet.is_key())
        } else {
            sounds += 1;
            (b"01wb", true)
        };
        // Offsets count from the list's type, four bytes before its first chunk.
        index.extend(id);
        index.extend(words(&[
            if key { 0x10 } else { 0 },
            u32::try_from(media.len() + 4).expect("an offset"),
            u32::try_from(data.len()).expect("a size"),
        ]));
        media.extend(chunk(id, data));
    }
    let strh = |kind: &[u8; 4], code: &[u8; 4], scale, rate, length| {
        let rest = words(&[0, 0, 0, scale, rate, 0, length, 0, 0, 0, 0, 0]);
        chunk(b"strh", &[&kind[..], code, &rest].concat())
    };
    let picture = [
        &words(&[40, 320, 180, 0x0018_0001])[..],
        b"H264",
        &words(&[0; 5]),
    ]
    .concat();
    // AC-3 (0x2000), six channels at 48 kHz, one frame of 1536 samples a chunk.
    let sound = [&[0x00, 0x20, 6, 0][..], &words(&[48_000, 56_000]), &[0; 6]].concat();
    let header = [
        chunk(
            b"avih",
            &words(&[40_000, 0, 0, 0x10, frames, 0, 2, 0, 320, 180, 0, 0, 0, 0]),
        ),
        list(
            b"strl",
            &[
                strh(b"vids", b"H264", 1, 25, frames),
                chunk(b"strf", &picture),
            ]
            .concat(),
        ),
        list(
            b"strl",
            &[
                strh(b"auds", &[0; 4], 1_536, 48_000, sounds),
                chunk(b"strf", &sound),
            ]
            .concat(),
        ),
    ]
    .concat();
    let body = [
        list(b"hdrl", &header),
        list(b"movi", &media),
        chunk(b"idx1", &index),
    ]
    .concat();
    chunk(b"RIFF", &[&b"AVI "[..], &body].concat())
}

#[test]
fn a_program_stream_and_an_avi_are_converted_from_the_start_and_from_the_middle() {
    let disc = Sample {
        encoder: Some("mpeg2video".to_string()),
        sound_encoder: "ac3".to_string(),
        channels: 6,
        ..film(40)
    };
    let rip = Sample {
        encoder: Some("mpeg4".to_string()),
        sound_encoder: "mp2".to_string(),
        ..film(40)
    };
    // A transport stream's H.264 is in the form AVI takes it, with start codes.
    let copy = Sample {
        container: "video/mp2t".to_string(),
        sound_encoder: "ac3".to_string(),
        channels: 6,
        b_frames: Some(0),
        ..film(40)
    };
    let mut wrong = Vec::new();
    for (name, muxer, sample, from) in [
        ("Disc (2007).vob", "vob", disc, "MPEG-2"),
        ("Rip (2008).avi", "avi", rip, "MPEG-4"),
        ("Copy (2009).avi", "avi", copy, "H.264"),
    ] {
        let film = sample::make(&library_of(), &sample).expect("a film");
        let file = match from {
            "H.264" => avi_of(&film),
            _ => subtitles::whole(&film, muxer),
        };
        let lab = Lab::with(&[(name, &file)]);
        let choice = lab.choice(name, PLAYED);
        let changes = choice["changes"].to_string();
        assert!(
            changes.contains(&format!("picture converted from {from} to H.264")),
            "{name}: {changes}"
        );
        let lengths = lab.lengths(&choice);
        let ends: u64 = lengths.iter().sum();
        assert!((39_900..=40_200).contains(&ends), "{name}: {ends} ms");

        // A jump first, so its conversion begins in the middle of the file.
        let middle = lengths.len() / 2;
        let jumped = late(&lab.segment(&choice, middle), middle);
        let segments = whole(&lab, &choice, &shuffled(lengths.len()), 1_000);
        let each: Vec<i32> = segments
            .iter()
            .enumerate()
            .map(|(number, segment)| late(segment, number))
            .collect();
        println!("{name}: the jump {jumped} late, each segment {each:?}");
        if jumped != 0 || each.iter().any(|late| *late != 0) {
            wrong.push(name);
        }
    }
    assert!(
        wrong.is_empty(),
        "segments of another moment than their own: {wrong:?}"
    );
}

/// When the picture of each segment begins and ends, in seconds, and what the playlist says it does.
fn times(lab: &Lab, size: &Json) -> (Vec<(f64, f64)>, Vec<f64>) {
    let lengths = lab.lengths(size);
    let shown = (0..lengths.len())
        .map(|n| {
            let picture = track(&[lab.segment(size, n)], "picture").expect("a picture");
            (picture.first, picture.end)
        })
        .collect();
    let listed = lengths.iter().scan(0, |at, length| {
        let begins = *at;
        *at += length;
        Some(begins as f64 / 1_000.0)
    });
    (shown, listed.collect())
}

/// Half a picture at the films' 25 a second.
const HALF: f64 = 0.02;

/// Every change from `one` to `other` after any segment of it: the segment holding that moment is there, so nothing
/// is lost, and what it shows again is less than the segment itself, which a player writes over what it held.
fn changes_whole(one: &[(f64, f64)], other: &[(f64, f64)]) {
    for (n, (_, end)) in one.iter().enumerate().take(one.len() - 1) {
        let next = other
            .iter()
            .rev()
            .find(|(first, _)| *first <= end + HALF)
            .expect("a segment that holds it");
        assert!(
            next.1 > end + HALF,
            "after segment {n}, at {end}, nothing goes on: {other:?}"
        );
    }
}

#[test]
fn a_film_changes_size_with_no_picture_lost() {
    let sample = Sample {
        sound_encoder: "ac3".to_string(),
        channels: 6,
        bit_rate: Some(8_000_000),
        pictures: 25 * 24,
        ..Sample::new("video/x-matroska", 1280, 720)
    };
    let film = made(&sample);
    // Rates the engine can hold: it takes its sound's 160 kbit/s out of them and gives the picture 200 at least.
    let lab = Lab::of_sizes(&[("Film (2006).mkv", &film)], &[(360, 450), (480, 700)]);
    let choice = lab.choice("Film (2006).mkv", PLAYED);
    let sizes = lab.sizes(&choice);
    assert_eq!(sizes.len(), 3, "{sizes:?}");
    let [(small_bits, small), (medium_bits, medium), (own_bits, own)] = &sizes[..] else {
        panic!("{sizes:?}");
    };
    let path = own["path"].as_str().expect("a path");
    assert!(path.contains("/v0copy-"), "its own is handed on: {path}");
    let took = film.len() as f64 * 8.0 / 24.0;
    assert!(
        (*own_bits as f64 / took - 1.0).abs() < 0.05,
        "the file takes {took}, and is said to take {own_bits}"
    );

    for size in [small, medium, own] {
        let count = lab.lengths(size).len();
        whole(&lab, size, &shuffled(count), 600);
    }
    for (said, size) in [(small_bits, small), (medium_bits, medium)] {
        let lengths = lab.lengths(size);
        let bytes: usize = (0..lengths.len()).map(|n| lab.segment(size, n).len()).sum();
        let is = bytes as f64 * 8_000.0 / lengths.iter().sum::<u64>() as f64;
        println!("said to take {said} bits a second, takes {is:.0}");
        // Encoders hold a rate loosely: Windows' own by about a fifth.
        assert!(is <= *said as f64 * 1.25, "said {said}, is {is}");
    }

    let ((small, listed), (medium, _), (own, cuts)) =
        (times(&lab, small), times(&lab, medium), times(&lab, own));
    let begins = small[0].0;
    for (n, (one, other)) in small.iter().zip(&medium).enumerate() {
        let apart = (one.0 - other.0).abs();
        assert!(apart < 0.001, "segment {n} begins {apart} s apart");
    }
    // The handed-on size's segments are others, by the same clock.
    for (shown, listed) in [(&small, &listed), (&own, &cuts)] {
        for (n, (is, said)) in shown.iter().zip(listed).enumerate() {
            let off = is.0 - begins - said;
            assert!(off.abs() < HALF, "segment {n} is {off} s from its place");
        }
    }
    for (one, other) in [
        (&small, &medium),
        (&medium, &small),
        (&own, &small),
        (&small, &own),
    ] {
        changes_whole(one, other);
    }
}

/// The processor time this process took so far, in milliseconds.
fn processor_ms() -> u64 {
    use sysinfo::{ProcessesToUpdate, System};
    let me = sysinfo::get_current_pid().expect("this process");
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::Some(&[me]), true);
    system.process(me).map_or(0, |p| p.accumulated_cpu_time())
}

#[test]
#[ignore = "measures: cargo test --release --manifest-path testing/ffmpeg/Cargo.toml -- --ignored --nocapture measure"]
fn measure() {
    let seconds = 60;
    let common = Sample {
        sound_encoder: "ac3".to_string(),
        channels: 6,
        bit_rate: Some(8_000_000),
        ..Sample::new("video/x-matroska", 1920, 1080)
    };
    let older = Sample {
        sound_encoder: "mp2".to_string(),
        encoder: Some("mpeg2video".to_string()),
        // One rate is asked of both encoders, and no MP2 is made at the picture's.
        bit_rate: None,
        ..common.clone()
    };
    for (said, sample) in [
        ("H.264 handed on, 5.1 AC-3 to stereo AAC", common),
        (
            "MPEG-2 to H.264, MP2 to AAC",
            Sample {
                channels: 2,
                ..older
            },
        ),
    ] {
        let sample = Sample {
            pictures: 25 * seconds,
            ..sample
        };
        let bytes = made(&sample);
        let lab = Lab::with(&[("Film (2005).mkv", &bytes)]);
        let choice = lab.choice("Film (2005).mkv", PLAYED);
        let count = lab.lengths(&choice).len();
        // The last one first, as a seek is, then the whole from the start.
        let seek = Instant::now();
        lab.segment(&choice, count - 2);
        let seek = seek.elapsed();
        lab.clock.fetch_add(31, Ordering::SeqCst);
        while lab.running() > 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        let (before, started) = (processor_ms(), Instant::now());
        lab.segment(&choice, 0);
        let first = started.elapsed();
        for number in 1..count {
            lab.segment(&choice, number);
        }
        let (took, spent) = (started.elapsed(), processor_ms() - before);
        println!(
            "1080p {said}: {} MB a minute; first segment {} ms, after a seek {} ms; a minute of film in {:.2} s, \
             {:.2} s of processor time",
            bytes.len() / 1_000_000,
            first.as_millis(),
            seek.as_millis(),
            took.as_secs_f64(),
            spent as f64 / 1_000.0,
        );
    }
}
