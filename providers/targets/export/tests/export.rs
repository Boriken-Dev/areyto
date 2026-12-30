//! The export target: a new file in the operator's folder, never another path, never over a file.

use core::time::Duration;
use std::path::PathBuf;
use std::time::Instant;

use areyto_api::guatiao::{Map, Status};
use areyto_api::kinds::play_target::{Input, PlayRequest};
use areyto_api::models::{ItemRecord, ItemRef};
use areyto_api::testing::http::{Route, Server};
use areyto_api::testing::suites::EventLog;
use areyto_api::{PlayEvents as _, PlayTarget, error, names, needs};
use areyto_target_export::{Export, FOLDER};

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("areyto-export-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the folder");
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn item() -> Map {
    ItemRecord {
        id: "item:9".to_string(),
        content_type: "pcap".to_string(),
        item_kind: "flow".to_string(),
        format: Some(areyto_api::formats::PCAP.to_string()),
        ..ItemRecord::default()
    }
    .to_map()
    .expect("a map")
}

fn request(url: &str, name: Option<&str>) -> PlayRequest {
    let mut options = Map::new();
    if let Some(name) = name {
        options.set("name", name);
    }
    PlayRequest {
        item: ItemRef {
            id: "item:9".to_string(),
            ..ItemRef::default()
        },
        destination: FOLDER.to_string(),
        input: Input {
            url: url.to_string(),
            expires_s: None,
        },
        options,
        ..PlayRequest::default()
    }
}

fn finished(target: &Export, url: &str, name: Option<&str>) -> (String, Vec<String>) {
    let log = EventLog::default();
    let mut session = target
        .open(request(url, name), log.clone().into_object())
        .expect("opened");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let state = session.state().expect("a state").state;
        if state == names::state::ENDED || state == names::state::FAILED {
            return (state, log.events());
        }
        assert!(Instant::now() < deadline, "the export did not end");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn it_writes_a_new_file_and_never_over_one() {
    let folder = Folder::new("write");
    let target = Export::new(Some(folder.0.clone()));
    let server = Server::start(vec![Route::new("/flow", b"the flow's bytes".to_vec())]);
    let url = format!("{}/flow", server.url());
    let (state, events) = finished(&target, &url, Some("flow 1.pcap"));
    assert_eq!(state, names::state::ENDED, "{events:?}");
    assert!(events.contains(&"progress 16/16".to_string()), "{events:?}");
    assert_eq!(
        std::fs::read(folder.0.join("flow 1.pcap")).expect("written"),
        b"the flow's bytes"
    );
    let again = target.open(
        request(&url, Some("flow 1.pcap")),
        EventLog::default().into_object(),
    );
    assert_eq!(
        again.expect_err("taken").status,
        Status::GUATIAO_ERR_REFUSED
    );
    let (state, _) = finished(&target, &url, None);
    assert_eq!(state, names::state::ENDED);
    assert!(folder.0.join("item_9").is_file(), "the id as a name");
}

#[test]
fn a_name_is_a_plain_file_name() {
    let folder = Folder::new("names");
    let target = Export::new(Some(folder.0.clone()));
    for name in ["../escape", "a/b", ".hidden", "", "c:\\x", "tab\tname"] {
        let e = target
            .open(
                request("http://127.0.0.1:9/x", Some(name)),
                EventLog::default().into_object(),
            )
            .expect_err(name);
        assert_eq!(e.status, Status::GUATIAO_ERR_BAD_VALUE, "{name}");
    }
    assert_eq!(std::fs::read_dir(&folder.0).expect("the folder").count(), 0);
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let folder = Folder::new("fail");
    let target = Export::new(Some(folder.0.clone()));
    let server = Server::start(Vec::new());
    let (state, events) = finished(&target, &format!("{}/gone", server.url()), Some("gone.bin"));
    assert_eq!(state, names::state::FAILED);
    assert!(
        events.iter().any(|e| e.starts_with("failed ")),
        "{events:?}"
    );
    assert!(!folder.0.join("gone.bin").exists());
}

#[test]
fn it_is_an_export_to_one_folder() {
    let folder = Folder::new("describe");
    let target = Export::new(Some(folder.0.clone()));
    let info = target.describe().expect("described");
    assert_eq!(info.mode, names::mode::EXPORT);
    assert_eq!(info.right, names::right::EXPORT);
    assert_eq!(info.needs, [needs::FS_WRITE]);
    let destinations = target.destinations().expect("destinations");
    assert_eq!(destinations.len(), 1);
    assert_eq!(destinations[0].id, FOLDER);
    assert!(target.fit(&item(), FOLDER).expect("a fit").ask.is_some());
    assert!(
        !target
            .fit(&item(), "elsewhere")
            .expect("a fit")
            .ask
            .is_some()
    );
    areyto_api::testing::suites::play_target(&target, &item()).assert_ok();
    let none = Export::new(None);
    assert!(error::is_unsupported(
        &none.destinations().expect_err("no folder")
    ));
    let missing = Export::new(Some(folder.0.join("missing")));
    assert!(error::is_unsupported(
        &missing.destinations().expect_err("no folder")
    ));
}

/// Answers once with a body that stops short of the length it states.
fn cut_short() -> String {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}/cut", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let Ok((mut stream, _)) = listener.accept() else {
            return;
        };
        let mut request = [0_u8; 1024];
        let _ = stream.read(&mut request);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\n\r\npart of it");
    });
    url
}

#[test]
fn an_export_cut_short_removes_what_it_wrote() {
    let folder = Folder::new("cut");
    let target = Export::new(Some(folder.0.clone()));
    let (state, events) = finished(&target, &cut_short(), Some("cut.bin"));
    assert_eq!(state, names::state::FAILED, "{events:?}");
    assert!(!folder.0.join("cut.bin").exists());
}
