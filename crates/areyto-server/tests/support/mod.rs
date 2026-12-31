//! What the server's tests share: the plugin libraries Cargo built for them, gathered in one folder.

#![allow(dead_code, reason = "each test file uses part of it")]

use core::time::Duration;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub mod ldap;

/// The start of the name of every folder these tests make; the process's number follows.
const FOLDERS: &str = "areyto-server-";

/// Where the folders of plugin libraries are made: Cargo's folder for what tests write. The system's temporary folder
/// may be held in memory, and every test that loads plugins has a copy of its own, mapped until the process ends.
const LIBRARIES: &str = env!("CARGO_TARGET_TMPDIR");

fn places() -> [PathBuf; 2] {
    [std::env::temp_dir(), PathBuf::from(LIBRARIES)]
}

/// How old a folder of a process that left no lock is before it is taken for a leftover.
const LEFT: Duration = Duration::from_secs(60 * 60);

fn lock_of(process: &str) -> PathBuf {
    std::env::temp_dir().join(format!("{FOLDERS}{process}.lock"))
}

/// Locks this process's number for as long as it runs, and removes the folders of processes that ended. Windows
/// deletes no library while it is loaded, and a killed test removes nothing, so what one run leaves the next clears.
fn sweep() {
    static HELD: OnceLock<Option<File>> = OnceLock::new();
    HELD.get_or_init(|| {
        let own = std::process::id().to_string();
        let held = File::create(lock_of(&own)).ok()?;
        held.lock().ok()?;
        let entries = places()
            .into_iter()
            .filter_map(|place| std::fs::read_dir(place).ok())
            .flatten();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(rest) = name.to_str().and_then(|n| n.strip_prefix(FOLDERS)) else {
                continue;
            };
            let process = rest.split(['-', '.']).next().unwrap_or_default();
            if process == own || process.is_empty() || !process.bytes().all(|b| b.is_ascii_digit())
            {
                continue;
            }
            let lock = lock_of(process);
            let ended = match File::open(&lock).map(|f| f.try_lock()) {
                Ok(Ok(())) => true,
                Ok(Err(TryLockError::WouldBlock | TryLockError::Error(_))) => false,
                Err(_) => entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFT)),
            };
            if ended && entry.path() != lock {
                let _ = std::fs::remove_dir_all(entry.path());
            } else if ended && !leaves_folders(process) {
                let _ = std::fs::remove_file(&lock);
            }
        }
        Some(held)
    });
}

/// Whether a folder of `process` is still there.
fn leaves_folders(process: &str) -> bool {
    let start = format!("{FOLDERS}{process}-");
    places()
        .into_iter()
        .filter_map(|place| std::fs::read_dir(place).ok())
        .flatten()
        .flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with(&start))
}

/// A fresh folder, removed when dropped, or by the next run of the tests: under the system's temporary folder, or
/// [`LIBRARIES`] when it holds the plugin libraries.
#[derive(Debug)]
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        Folder::within(&std::env::temp_dir(), name)
    }

    fn within(place: &Path, name: &str) -> Folder {
        sweep();
        let path = place.join(format!("{FOLDERS}{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a temporary folder");
        Folder(path)
    }

    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a folder");
        }
        std::fs::write(&path, bytes).expect("a written file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Gives `path` the permissions `mode` on Unix; nothing on Windows.
pub fn mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("a mode");
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

fn is_library(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    // This workspace's own: another's may lie in a build folder they share.
    name.contains("areyto_")
        && name.contains("_plugin")
        && (name.ends_with(".so") || name.ends_with(".dll") || name.ends_with(".dylib"))
}

/// Copies one library from another repository, built as a dev dependency, into `folder`.
fn copy_library(folder: &Path, stem: &str) {
    let exe = std::env::current_exe().expect("the test binary");
    let wanted = [".dll", ".so", ".dylib"];
    let matches = |path: &PathBuf| {
        path.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.contains(stem) && wanted.iter().any(|ext| name.ends_with(ext)))
    };
    let file = walk(exe.parent().expect("the test binaries"), 0)
        .into_iter()
        .find(matches)
        .or_else(|| {
            let package = stem.replace('_', "-");
            let build = profile_dir().join("build");
            std::fs::read_dir(build)
                .ok()?
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().starts_with(&package))
                .flat_map(|entry| walk(&entry.path(), 3))
                .filter(matches)
                .max_by_key(|path| path.metadata().and_then(|m| m.modified()).ok())
        })
        .unwrap_or_else(|| panic!("Cargo did not build {stem}"));
    std::fs::copy(&file, folder.join(file.file_name().expect("a name"))).expect("a copied library");
}

/// The profile folder (`target/debug`) holding this test binary.
fn profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("the test binary");
    exe.ancestors()
        .find(|dir| dir.join("build").is_dir() && dir.file_name().is_some_and(|n| n != "build"))
        .expect("the profile folder")
        .to_path_buf()
}

/// The newest library in `dir` (one package's build outputs), if any.
fn newest_in(dir: &Path) -> Option<PathBuf> {
    walk(dir, 3)
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_library)
        })
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

fn walk(dir: &Path, depth: u32) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            found.extend(walk(&path, depth - 1));
        } else if path.is_file() {
            found.push(path);
        }
    }
    found
}

/// Every plugin library this test run built (the server dev-depends on each plugin crate),
/// copied under its plain name into a fresh folder, less those that ask a public service as loaded: a test
/// reaches nothing outside this machine.
pub fn plugins(name: &str) -> Folder {
    let folder = every_plugin(name);
    for lib in walk(&folder.0, 0) {
        if lib.to_string_lossy().contains("metadata_cinemeta") {
            std::fs::remove_file(&lib).expect("a library left out");
        }
    }
    folder
}

/// [`plugins`] with every provider's library: to load them, not to scan with.
pub fn every_plugin(name: &str) -> Folder {
    let folder = every_library(name);
    for lib in walk(&folder.0, 0) {
        if is_made_up(&lib) {
            std::fs::remove_file(&lib).expect("a library left out");
        }
    }
    folder
}

/// [`plugins`] with the made-up medium's library beside them, as a person adds one.
pub fn plugins_and_the_made_up(name: &str) -> Folder {
    let folder = every_library(name);
    for lib in walk(&folder.0, 0) {
        if lib.to_string_lossy().contains("metadata_cinemeta") {
            std::fs::remove_file(&lib).expect("a library left out");
        }
    }
    folder
}

/// Whether `lib` is the made-up medium's, which only a test that asks for it loads.
fn is_made_up(lib: &Path) -> bool {
    lib.to_string_lossy().contains("areyto_testing_")
}

/// Every plugin library this test run built, the made-up medium's with them.
fn every_library(name: &str) -> Folder {
    let folder = Folder::within(Path::new(LIBRARIES), name);
    let exe_dir = std::env::current_exe().expect("the test binary");
    let mut found: Vec<PathBuf> = exe_dir
        .parent()
        .map(|d| walk(d, 0))
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(is_library)
        })
        .collect();
    if found.is_empty() {
        let build = profile_dir().join("build");
        for package in std::fs::read_dir(&build)
            .expect("the build folder")
            .flatten()
        {
            let name = package.file_name();
            if name.to_string_lossy().ends_with("-plugin")
                && let Some(lib) = newest_in(&package.path())
            {
                found.push(lib);
            }
        }
    }
    for lib in found {
        let name = lib.file_name().and_then(|n| n.to_str()).expect("a name");
        // `libareyto_x_plugin-<hash>.so` in the classic layout: drop the hash.
        let plain = match name.split_once('-') {
            Some((stem, rest)) => format!("{stem}.{}", rest.rsplit('.').next().unwrap_or("so")),
            None => name.to_string(),
        };
        std::fs::copy(&lib, folder.0.join(plain)).expect("a copied library");
    }
    folder
}

// ---- A lab node: the plugins, an in-memory catalog and people, served on 127.0.0.1:0. ----

extern crate alloc;

use alloc::sync::Arc;

use areyto_core::store::Location;
use areyto_core::{DbStore, Settings};
use areyto_kit::capture::{Frame, write};
use areyto_server::access::Access;
use areyto_server::api::Running;
use areyto_server::config::Convert;
use areyto_server::node::Node;
use areyto_server::plugins::PluginHost;
use etherparse::PacketBuilder;

pub const CLIENT: [u8; 4] = [10, 0, 0, 2];
pub const RESOLVER: [u8; 4] = [10, 0, 0, 1];
pub const SERVER: [u8; 4] = [93, 184, 215, 14];

fn udp(src: ([u8; 4], u16), dst: ([u8; 4], u16), payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    PacketBuilder::ethernet2([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2])
        .ipv4(src.0, dst.0, 64)
        .udp(src.1, dst.1)
        .write(&mut out, payload)
        .expect("a UDP frame");
    out
}

fn tcp(src: ([u8; 4], u16), dst: ([u8; 4], u16), payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    PacketBuilder::ethernet2([2, 0, 0, 0, 0, 1], [2, 0, 0, 0, 0, 2])
        .ipv4(src.0, dst.0, 64)
        .tcp(src.1, dst.1, 1000, 64_000)
        .write(&mut out, payload)
        .expect("a TCP frame");
    out
}

/// A DNS query for `example.org`.
pub fn dns_query() -> Vec<u8> {
    let mut packet = simple_dns::Packet::new_query(0x1234);
    packet.questions.push(simple_dns::Question::new(
        simple_dns::Name::new_unchecked("example.org"),
        simple_dns::TYPE::A.into(),
        simple_dns::CLASS::IN.into(),
        false,
    ));
    packet.build_bytes_vec().expect("a DNS message")
}

/// A legacy pcap: an HTTP flow's two frames (0 s and 2 s) and, when `with_dns`, a DNS query
/// between them (1 s).
pub fn capture(with_dns: bool) -> Vec<u8> {
    let mut frames = vec![(
        0,
        tcp((CLIENT, 40_000), (SERVER, 80), b"GET / HTTP/1.1\r\n\r\n"),
    )];
    if with_dns {
        frames.push((1, udp((CLIENT, 50_000), (RESOLVER, 53), &dns_query())));
    }
    frames.push((
        2,
        tcp((SERVER, 80), (CLIENT, 40_000), b"HTTP/1.1 200 OK\r\n\r\n"),
    ));
    let mut out = Vec::new();
    write::legacy_header(&mut out, 1);
    for (index, (seconds, data)) in frames.iter().enumerate() {
        write::legacy_record(
            &mut out,
            &Frame {
                index: index as u64,
                interface: 0,
                link: 1,
                at: Some((1_765_000_000 + seconds, 0)),
                data,
                original: data.len() as u32,
            },
        );
    }
    out
}

/// A running node over the plugins and `folder` as the library `lab`.
pub struct Lab {
    pub node: Arc<Node>,
    pub server: Running,
    pub admin: String,
    pub plugins: Folder,
    pub media: Folder,
    /// The node's state folder: its pictures under `artwork`.
    pub state: Folder,
    agent: ureq::Agent,
    /// Where the catalog's file is, when it is one; last, so it goes after what has it open.
    catalog: Option<Folder>,
}

/// A second of 8-bit mono PCM silence, which the audio type reads.
pub fn wav_second() -> Vec<u8> {
    let data = [128u8; 8000];
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    for field in [1u16, 1] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&8000u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&8u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// A response: status and body.
#[derive(Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Answer {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("JSON: {}", String::from_utf8_lossy(&self.body)))
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

impl Lab {
    /// A node with no library yet.
    pub fn empty(name: &str) -> Lab {
        Lab::linking(name, |_| {})
    }

    /// A node with no library yet whose plugin host also has what `link` registers.
    pub fn linking(name: &str, link: fn(&mut PluginHost)) -> Lab {
        Lab::built(name, Access::in_memory(), link)
    }

    /// As [`Lab::linking`], converting as `convert` says once the converters have said what they do.
    pub fn converting(name: &str, convert: Convert, link: fn(&mut PluginHost)) -> Lab {
        let libraries = plugins(&format!("{name}-plugins"));
        copy_library(&libraries.0, "cibucan_hls_plugin");
        let lab = Lab::loaded_with_settings(
            libraries,
            Folder::new(&format!("{name}-media")),
            Folder::new(&format!("{name}-state")),
            DbStore::in_memory(Settings::default()).expect("a catalog"),
            Access::in_memory(),
            link,
            &convert,
        );
        lab.wait_for_engines();
        lab
    }

    /// A node with or without the video library, its catalog a file: `previous` is the same node before it was
    /// stopped, whose catalog and files it starts again over.
    pub fn with_video_library(
        name: &str,
        enabled: bool,
        previous: Option<Lab>,
        link: fn(&mut PluginHost),
    ) -> Lab {
        let (media, state, catalog) = if let Some(lab) = previous {
            let Lab {
                media,
                state,
                server,
                node,
                catalog,
                ..
            } = lab;
            drop(server);
            drop(node);
            (media, state, catalog.expect("a catalog in a file"))
        } else {
            (
                Folder::new(&format!("{name}-media")),
                Folder::new(&format!("{name}-state")),
                Folder::new(&format!("{name}-catalog")),
            )
        };
        let libraries = plugins(&format!("{name}-plugins"));
        copy_library(&libraries.0, "cibucan_hls_plugin");
        if !enabled {
            for file in walk(&libraries.0, 0).into_iter().filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.contains("areyto_content_video_plugin"))
            }) {
                std::fs::remove_file(file).expect("leave the video library out");
            }
        }
        let store = DbStore::open(
            Location::file(&catalog.0.join("catalog.db")),
            Settings::default(),
        )
        .expect("a catalog");
        let mut lab = Lab::loaded(libraries, media, state, store, Access::in_memory(), link);
        lab.catalog = Some(catalog);
        lab.wait_for_engines();
        lab
    }

    pub fn wait_for_engines(&self) {
        let start = std::time::Instant::now();
        while !self.node.engines_ready() {
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "the converters said nothing"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// As [`Lab::linking`], its catalog a file whose scans have a connection of their own, as `areyto serve` gives them.
    pub fn scanning_apart(name: &str, link: fn(&mut PluginHost)) -> Lab {
        let catalog = Folder::new(&format!("{name}-catalog"));
        let open = || {
            DbStore::open(
                Location::file(&catalog.0.join("catalog.db")),
                Settings::default(),
            )
            .expect("a catalog")
        };
        let mut lab = Lab::on(name, open(), Access::in_memory(), link);
        lab.node.set_scan_store(open());
        lab.catalog = Some(catalog);
        lab
    }

    /// As [`Lab::linking`], its plugin folder also holding the library `stem` of another repository.
    pub fn with_library(name: &str, stem: &str, link: fn(&mut PluginHost)) -> Lab {
        let folder = plugins(&format!("{name}-plugins"));
        copy_library(&folder.0, stem);
        Lab::loaded(
            folder,
            Folder::new(&format!("{name}-media")),
            Folder::new(&format!("{name}-state")),
            DbStore::in_memory(Settings::default()).expect("a catalog"),
            Access::in_memory(),
            link,
        )
    }

    /// A node with no library yet over the people and rights `access`.
    pub fn over(name: &str, access: Access) -> Lab {
        Lab::built(name, access, |_| {})
    }

    fn built(name: &str, access: Access, link: fn(&mut PluginHost)) -> Lab {
        let store = DbStore::in_memory(Settings::default()).expect("a catalog");
        Lab::on(name, store, access, link)
    }

    /// A node that also loads the made-up medium's library, its catalog a file so [`Lab::without_the_made_up`] can
    /// open it again.
    pub fn with_the_made_up(name: &str) -> Lab {
        Lab::linking_the_made_up(name, |_| {})
    }

    /// As [`Lab::with_the_made_up`], its plugin host also holding what `link` registers.
    pub fn linking_the_made_up(name: &str, link: fn(&mut PluginHost)) -> Lab {
        let catalog = Folder::new(&format!("{name}-catalog"));
        let open = || {
            DbStore::open(
                Location::file(&catalog.0.join("catalog.db")),
                Settings::default(),
            )
            .expect("a catalog")
        };
        let mut lab = Lab::loaded(
            plugins_and_the_made_up(&format!("{name}-plugins")),
            Folder::new(&format!("{name}-media")),
            Folder::new(&format!("{name}-state")),
            open(),
            Access::open(open(), None).expect("catalog rights"),
            link,
        );
        lab.catalog = Some(catalog);
        lab
    }

    pub fn remove_grant(&self, subject: &str) {
        use areyto_server::access::{Grant, kinds};
        use coqui_access_kit::table::Table as _;
        let catalog = self.catalog.as_ref().expect("a catalog in a file");
        let people = DbStore::open(
            Location::file(&catalog.0.join("catalog.db")),
            Settings::default(),
        )
        .expect("a catalog")
        .into_people();
        assert!(
            people
                .tables()
                .table::<Grant>(kinds::GRANT)
                .remove(subject)
                .expect("the grant was removed")
        );
    }

    /// The node stopped and started again over the same catalog and files, the made-up medium's library taken out.
    pub fn without_the_made_up(self, name: &str) -> Lab {
        let Lab {
            node,
            server,
            media,
            state,
            catalog,
            ..
        } = self;
        drop(server);
        drop(node);
        let catalog = catalog.expect("a catalog in a file");
        let store = DbStore::open(
            Location::file(&catalog.0.join("catalog.db")),
            Settings::default(),
        )
        .expect("the catalog again");
        let mut lab = Lab::loaded(
            plugins(&format!("{name}-fewer-plugins")),
            media,
            state,
            store,
            Access::in_memory(),
            |_| {},
        );
        lab.catalog = Some(catalog);
        lab
    }

    fn on(name: &str, store: DbStore, access: Access, link: fn(&mut PluginHost)) -> Lab {
        Lab::loaded(
            plugins(&format!("{name}-plugins")),
            Folder::new(&format!("{name}-media")),
            Folder::new(&format!("{name}-state")),
            store,
            access,
            link,
        )
    }

    fn loaded(
        plugins: Folder,
        media: Folder,
        state: Folder,
        store: DbStore,
        access: Access,
        link: fn(&mut PluginHost),
    ) -> Lab {
        Lab::loaded_with_settings(
            plugins,
            media,
            state,
            store,
            access,
            link,
            &Convert::default(),
        )
    }

    fn loaded_with_settings(
        plugins: Folder,
        media: Folder,
        state: Folder,
        store: DbStore,
        access: Access,
        link: fn(&mut PluginHost),
        convert: &Convert,
    ) -> Lab {
        let mut host = PluginHost::scan(core::slice::from_ref(&plugins.0));
        link(&mut host);
        // A second node over the same people holds the first one's admin, its key given anew.
        let admin = match access.add_key("admin", &["admin"]) {
            Ok(key) => key,
            Err(_) => access
                .rotate_key("admin")
                .expect("an admin key")
                .expect("the admin"),
        };
        let node = Node::new(store, host, access);
        node.set_artwork_dir(&state.0.join("artwork"));
        node.set_output_dir(&state.0, convert)
            .expect("output storage");
        let node = Arc::new(node);
        let server = Running::start(Arc::clone(&node), "127.0.0.1:0").expect("a server");
        // A redirect is answered as it is, so a test reads where it points.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .into();
        Lab {
            node,
            server,
            admin,
            plugins,
            media,
            state,
            agent,
            catalog: None,
        }
    }

    /// A node whose library `lab` holds `files`, scanned.
    pub fn with(name: &str, files: &[(&str, &[u8])]) -> Lab {
        let lab = Lab::empty(name);
        lab.library(files);
        lab.scan();
        lab
    }

    /// Writes `files` and makes the source and the library `lab` over them, unscanned.
    pub fn library(&self, files: &[(&str, &[u8])]) {
        for (file, bytes) in files {
            self.media.file(file, bytes);
        }
        let root = self.media.0.to_string_lossy().into_owned();
        let put = self.put(
            "/api/v1/sources/lab",
            &serde_json::json!({ "provider": "areyto_source_fs", "settings": { "root": root } }),
        );
        assert_eq!(put.status, 204, "{}", put.text());
        let put = self.put(
            "/api/v1/libraries/lab",
            &serde_json::json!({ "id": "lab", "name": "Lab", "sources": ["lab"] }),
        );
        assert_eq!(put.status, 204, "{}", put.text());
    }

    /// Scans the library `lab` and waits for the task; its report.
    pub fn scan(&self) -> serde_json::Value {
        let scan = self.post("/api/v1/libraries/lab/scans", &serde_json::json!({}));
        self.scanned(&scan)
    }

    /// Scans the library `lab`, posting `body` as it is with `headers`, and waits for the task; its report.
    pub fn scan_posting(&self, headers: &[(&str, &str)], body: &[u8]) -> serde_json::Value {
        let scan = self.send_bytes("POST", "/api/v1/libraries/lab/scans", headers, body);
        self.scanned(&scan)
    }

    /// The report of the scan `scan` started, once it is done.
    fn scanned(&self, scan: &Answer) -> serde_json::Value {
        assert_eq!(scan.status, 202, "{}", scan.text());
        let location = scan.header("location").expect("a location").to_string();
        let started = std::time::Instant::now();
        loop {
            let task = self.get(&location).json();
            match task["state"].as_str() {
                Some("running") => {
                    assert!(
                        started.elapsed() < core::time::Duration::from_secs(60),
                        "the scan is still running"
                    );
                    std::thread::sleep(core::time::Duration::from_millis(20));
                }
                Some("done") => return task["report"].clone(),
                _ => panic!("the scan failed: {task}"),
            }
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.server.url())
    }

    fn answer(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Answer {
        let mut response = response.expect("an answer");
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_str().unwrap_or("").to_string()))
            .collect();
        let body = response.body_mut().read_to_vec().expect("a body");
        Answer {
            status,
            headers,
            body,
        }
    }

    /// GET `path` with `key` (none when `None`) and extra headers.
    pub fn get_as(&self, path: &str, key: Option<&str>, headers: &[(&str, &str)]) -> Answer {
        let mut request = self.agent.get(&self.url(path));
        if let Some(key) = key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        Lab::answer(request.call())
    }

    pub fn get(&self, path: &str) -> Answer {
        self.get_as(path, Some(&self.admin), &[])
    }

    pub fn head(&self, path: &str) -> Answer {
        Lab::answer(
            self.agent
                .head(&self.url(path))
                .header("Authorization", &format!("Bearer {}", self.admin))
                .call(),
        )
    }

    /// DELETE `path` with `key` (none when `None`).
    pub fn delete_as(&self, path: &str, key: Option<&str>) -> Answer {
        let mut request = self.agent.delete(&self.url(path));
        if let Some(key) = key {
            request = request.header("Authorization", &format!("Bearer {key}"));
        }
        Lab::answer(request.call())
    }

    pub fn send_as(&self, method: &str, path: &str, key: &str, body: &serde_json::Value) -> Answer {
        let url = self.url(path);
        let auth = format!("Bearer {key}");
        let text = body.to_string();
        let request = match method {
            "PUT" => self.agent.put(&url),
            _ => self.agent.post(&url),
        };
        Lab::answer(
            request
                .header("Authorization", &auth)
                .header("Content-Type", "application/json")
                .send(text.as_bytes()),
        )
    }

    /// `method` (`PUT` or `POST`) `path` as the admin, with `headers` and `body` as they are: no `Content-Type`
    /// unless `headers` holds one.
    pub fn send_bytes(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Answer {
        let url = self.url(path);
        let mut request = match method {
            "PUT" => self.agent.put(&url),
            _ => self.agent.post(&url),
        }
        .header("Authorization", &format!("Bearer {}", self.admin));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        Lab::answer(request.send(body))
    }

    /// Any `method` with `headers`, `key` and a JSON `body`; no body when it is null.
    pub fn request(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        headers: &[(&str, &str)],
        body: &serde_json::Value,
    ) -> Answer {
        let mut request = ureq::http::Request::builder()
            .method(method)
            .uri(self.url(path));
        if let Some(key) = key {
            request = request.header("Authorization", format!("Bearer {key}"));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if body.is_null() {
            return Lab::answer(self.agent.run(request.body(()).expect("a request")));
        }
        let request = request
            .header("Content-Type", "application/json")
            .body(body.to_string().into_bytes())
            .expect("a request");
        Lab::answer(self.agent.run(request))
    }

    pub fn put(&self, path: &str, body: &serde_json::Value) -> Answer {
        self.send_as("PUT", path, &self.admin, body)
    }

    pub fn post(&self, path: &str, body: &serde_json::Value) -> Answer {
        self.send_as("POST", path, &self.admin, body)
    }

    /// Every item id answering `q`.
    pub fn ids(&self, q: &str) -> Vec<String> {
        let answer = self.get(&format!("/api/v1/items?q={}", escape(q)));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer.json()["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|i| i["id"].as_str().expect("an id").to_string())
            .collect()
    }
}

/// `text` as a URL query value.
pub fn escape(text: &str) -> String {
    areyto_server::api::escape(text)
}

/// An item's ref, as a path names it.
pub fn item_ref(id: &str) -> String {
    areyto_server::api::item_ref(id)
}

/// Guatiao's wire encoding, as the app asks for its answers.
pub const WIRE: &str = "application/vnd.guatiao.wire";

/// `path` asked for with `key` in JSON and in Guatiao's wire encoding: each answers `status` in the format asked for,
/// and both hold the same value. The JSON answer, for the test to read.
pub fn both_formats(lab: &Lab, path: &str, key: &str, status: u16) -> serde_json::Value {
    use areyto_api::guatiao::{Alloc, Value};
    use guatiao_serde::{Presentation, text};
    let json = lab.get_as(path, Some(key), &[("Accept", "application/json")]);
    assert_eq!(json.status, status, "{path} in JSON: {}", json.text());
    assert_eq!(
        json.header("content-type"),
        Some("application/json"),
        "{path}"
    );
    let wire = lab.get_as(path, Some(key), &[("Accept", WIRE)]);
    assert_eq!(wire.status, status, "{path} in wire: {}", wire.text());
    assert_eq!(wire.header("content-type"), Some(WIRE), "{path}");
    let from_wire: Value = areyto_core::wire::decode(&wire.body).expect("wire bytes");
    let how = Presentation::new().reading_data_uris();
    let from_json: Value = text::json::from_str(&json.text(), Alloc::rust(), how).expect("JSON");
    assert_eq!(from_wire, from_json, "{path}: JSON and wire hold one value");
    json.json()
}

/// `method` `path` with `key` and a JSON `body`, for any method the API takes a body with.
pub fn send(
    lab: &Lab,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: &serde_json::Value,
) -> Answer {
    let text = body.to_string();
    let mut request = ureq::http::Request::builder()
        .method(method)
        .uri(lab.url(path))
        .header("Content-Type", "application/json");
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let request = request.body(text.into_bytes()).expect("a request");
    Lab::answer(lab.agent.run(request))
}
