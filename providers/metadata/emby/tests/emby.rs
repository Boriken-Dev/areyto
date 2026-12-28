//! The provider against a server in this process answering as Emby's and Jellyfin's API documents: items are matched
//! by their files through path pairs (set or found), never by a name; a container by its members' files; the list is
//! read once a run, page by page; pictures come only from that server at the size asked; it only ever sends `GET`;
//! its key shows in no error; a server asking to wait is waited for.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::Mutex;
use std::thread;

use areyto_api::error;
use areyto_api::kinds::metadata::Metadata;
use areyto_api::models::{ArtRef, EntryRef, ItemRef};
use areyto_api::names;
use areyto_api::testing::mocks::MemorySource;
use areyto_api::testing::suites;
use areyto_metadata_emby::{Emby, EmbyConfig, PathPair};

const KEY: &str = "0123abcdkeyneverseen";
const SOURCE: &str = "films";

/// The server's library: a film, a series with a season and two episodes, an album with a song; a second copy of a
/// film's name elsewhere, at another file.
const ITEMS: &[&str] = &[
    r#"{"Id":"m1","Name":"Alien","OriginalTitle":"Alien","Type":"Movie","Path":"/vault/media/movies/Alien (1979)/Alien.mkv","ProductionYear":1979,"PremiereDate":"1979-05-25T00:00:00.0000000Z","Overview":"In space no one can hear you scream.","Genres":["Horror","Science Fiction"],"Studios":[{"Name":"20th Century Fox"}],"People":[{"Name":"Sigourney Weaver","Role":"Ellen Ripley","Type":"Actor"},{"Name":"Ridley Scott","Type":"Director"}],"CommunityRating":8.46,"OfficialRating":"R","ProviderIds":{"Tmdb":"348","Imdb":"tt0078748"},"ImageTags":{"Primary":"aa11","Logo":"bb22"},"BackdropImageTags":["cc33"]}"#,
    r#"{"Id":"m2","Name":"Alien","Type":"Movie","Path":"/vault/media/remakes/Alien (2030)/Alien.mkv","ProductionYear":2030}"#,
    r#"{"Id":"s1","Name":"The Show","Type":"Series","Path":"/vault/media/tv/The Show","ProductionYear":2001,"ProviderIds":{"Tvdb":"7001"},"ImageTags":{"Primary":"dd44"},"BackdropImageTags":["ee55"]}"#,
    r#"{"Id":"n1","Name":"Season 1","Type":"Season","Path":"/vault/media/tv/The Show/Season 1","SeriesId":"s1","IndexNumber":1,"ParentId":"s1"}"#,
    r#"{"Id":"e1","Name":"Pilot","Type":"Episode","Path":"/vault/media/tv/The Show/Season 1/The Show S01E01.mkv","SeriesId":"s1","SeriesName":"The Show","SeasonId":"n1","IndexNumber":1,"ParentIndexNumber":1,"ImageTags":{"Primary":"ff66"}}"#,
    r#"{"Id":"e2","Name":"Second","Type":"Episode","Path":"/vault/media/tv/The Show/Season 1/The Show S01E02.mkv","SeriesId":"s1","SeriesName":"The Show","SeasonId":"n1","IndexNumber":2,"ParentIndexNumber":1}"#,
    r#"{"Id":"a1","Name":"An Album","Type":"MusicAlbum","Path":"/vault/media/music/Band/An Album","ProviderIds":{"MusicBrainzAlbum":"0f0e-aa"},"ImageTags":{"Primary":"ab12"}}"#,
    r#"{"Id":"t1","Name":"A Song","Type":"Audio","Path":"/vault/media/music/Band/An Album/01 A Song.flac","AlbumId":"a1","ParentId":"a1","IndexNumber":1}"#,
];

/// What the fake answers, and what it saw.
#[derive(Default)]
struct Fake {
    /// Each request's line: method, path and query.
    seen: Mutex<Vec<String>>,
    /// Answers `429` with `Retry-After` to this many list requests first.
    busy: Mutex<usize>,
    /// Answers `500` to every request.
    broken: bool,
}

fn query_of(target: &str, name: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.to_string())
}

fn respond(fake: &Fake, method: &str, target: &str) -> (u16, Vec<(&'static str, String)>, Vec<u8>) {
    let json = vec![("Content-Type", "application/json".to_string())];
    if fake.broken {
        return (500, Vec::new(), b"boom".to_vec());
    }
    if method != "GET" {
        return (405, Vec::new(), Vec::new());
    }
    let path = target.split('?').next().unwrap_or_default();
    if path == "/Items" || path.starts_with("/Users/") && path.ends_with("/Items") {
        {
            let mut busy = fake.busy.lock().expect("busy");
            if *busy > 0 {
                *busy -= 1;
                return (429, vec![("Retry-After", "12".to_string())], Vec::new());
            }
        }
        let chosen: Vec<&str> = match query_of(target, "Ids") {
            Some(ids) => ITEMS
                .iter()
                .copied()
                .filter(|i| {
                    ids.split(',')
                        .any(|id| i.contains(&format!("\"Id\":\"{id}\"")))
                })
                .collect(),
            None => {
                let start: usize = query_of(target, "StartIndex")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let limit: usize = query_of(target, "Limit")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(usize::MAX);
                ITEMS.iter().copied().skip(start).take(limit).collect()
            }
        };
        let body = format!(
            "{{\"Items\":[{}],\"TotalRecordCount\":{},\"StartIndex\":0}}",
            chosen.join(","),
            ITEMS.len()
        );
        return (200, json, body.into_bytes());
    }
    if let Some(rest) = path.strip_prefix("/Items/")
        && rest.contains("/Images/")
    {
        return (
            200,
            vec![("Content-Type", "image/png".to_string())],
            b"picture bytes".to_vec(),
        );
    }
    (404, Vec::new(), Vec::new())
}

/// Starts the fake: its address.
fn start(fake: Arc<Fake>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => {}
                }
            }
            let mut words = first.split_whitespace();
            let (method, target) = (
                words.next().unwrap_or_default(),
                words.next().unwrap_or_default(),
            );
            fake.seen
                .lock()
                .expect("seen")
                .push(format!("{method} {target}"));
            let (status, headers, body) = respond(&fake, method, target);
            let mut head = format!(
                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            let stream = reader.get_mut();
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    address
}

fn config(address: &str, paths: Vec<PathPair>) -> EmbyConfig {
    EmbyConfig {
        address: address.to_string(),
        paths,
        page: 3,
        ..EmbyConfig::default()
    }
}

fn movies() -> Vec<PathPair> {
    vec![PathPair {
        there: "/vault/media/movies".to_string(),
        source: SOURCE.to_string(),
        here: String::new(),
    }]
}

fn emby(fake: &Arc<Fake>, paths: Vec<PathPair>) -> Emby {
    let address = start(Arc::clone(fake));
    Emby::new(config(&address, paths), KEY).expect("a provider")
}

fn entry(source: &str, key: &str) -> ItemRef {
    ItemRef {
        id: format!("{source}:{key}"),
        source: Some(source.to_string()),
        key: Some(key.to_string()),
        content_type: Some("video".to_string()),
        title: Some("Alien".to_string()),
        year: Some(1979),
        ..ItemRef::default()
    }
}

fn nothing() -> MemorySource {
    MemorySource::with_files(core::iter::empty::<(&str, &[u8])>())
}

#[test]
fn a_film_is_matched_by_its_file_through_a_pair() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    let found = provider
        .find(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect("found");
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].key.as_str(), found[0].confidence), ("m1", 100));
    assert_eq!(found[0].year, Some(1979));
    assert_eq!(found[0].artwork.len(), 1, "a picture to choose by");
}

#[test]
fn a_name_alone_never_matches() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    // Same name and year as a film there, another file.
    let found = provider
        .find(
            entry(SOURCE, "Elsewhere/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect("asked");
    assert!(found.is_empty(), "{found:?}");
    let found = provider
        .find(
            entry("other", "Alien (1979)/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect("asked");
    assert_eq!(
        found.len(),
        1,
        "found by the path's end, not the name: {found:?}"
    );
    assert_eq!(found[0].key, "m1");
}

#[test]
fn a_pair_is_found_by_the_paths_ends_and_shown() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, Vec::new());
    let found = provider
        .find(
            entry("tv", "The Show/Season 1/The Show S01E01.mkv"),
            &mut nothing().access(false),
        )
        .expect("found");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "e1");
    let matched = found[0]
        .detail
        .get("matched")
        .and_then(|v| <&str>::try_from(v).ok())
        .unwrap_or_default();
    assert!(matched.contains("/vault/media/tv"), "{matched}");
    assert_eq!(
        provider.discovered(),
        vec![PathPair {
            there: "/vault/media/tv".to_string(),
            source: "tv".to_string(),
            here: String::new(),
        }]
    );
}

#[test]
fn roots_ending_alike_match_nothing() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, Vec::new());
    // `Alien.mkv` ends two of its paths: which root is this source's is not known.
    let found = provider
        .find(entry("films", "Alien.mkv"), &mut nothing().access(false))
        .expect("asked");
    assert!(found.is_empty(), "{found:?}");
    assert!(provider.discovered().is_empty());
}

#[test]
fn containers_are_matched_by_their_members_files() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, Vec::new());
    let members = vec![
        EntryRef {
            source: "tv".to_string(),
            key: "The Show/Season 1/The Show S01E01.mkv".to_string(),
        },
        EntryRef {
            source: "tv".to_string(),
            key: "The Show/Season 1/The Show S01E02.mkv".to_string(),
        },
    ];
    let container = |kind: &str| ItemRef {
        id: format!("{kind}-1"),
        item_kind: Some(kind.to_string()),
        members: members.clone(),
        ..ItemRef::default()
    };
    let series = provider
        .find(container("series"), &mut nothing().access(false))
        .expect("series");
    assert_eq!(
        (series[0].key.as_str(), series[0].confidence),
        ("s1", 100),
        "{series:?}"
    );
    let season = provider
        .find(container("season"), &mut nothing().access(false))
        .expect("season");
    assert_eq!(season[0].key, "n1");
    let album = provider
        .find(
            ItemRef {
                id: "album-1".to_string(),
                item_kind: Some("album".to_string()),
                members: vec![EntryRef {
                    source: "music".to_string(),
                    key: "Band/An Album/01 A Song.flac".to_string(),
                }],
                ..ItemRef::default()
            },
            &mut nothing().access(false),
        )
        .expect("album");
    assert_eq!(album[0].key, "a1");
}

#[test]
fn a_record_carries_what_the_server_knows() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    let record = provider
        .read(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            "m1",
            &mut nothing().access(false),
        )
        .expect("read");
    let text = |field: &str| {
        record
            .fields
            .get(field)
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::to_string)
    };
    assert_eq!(text("title").as_deref(), Some("Alien"));
    assert_eq!(
        text("summary").as_deref(),
        Some("In space no one can hear you scream.")
    );
    assert_eq!(text("age_rating").as_deref(), Some("R"));
    assert!(
        record.fields.get("original_title").is_none(),
        "the same as the title"
    );
    let id = |catalog: &str| {
        record
            .ids
            .get(catalog)
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::to_string)
    };
    assert_eq!(id("tmdb").as_deref(), Some("348"));
    assert_eq!(id("imdb").as_deref(), Some("tt0078748"));
    assert_eq!(id("emby").as_deref(), Some("m1"));
    let people: Vec<(&str, &str, Option<&str>)> = record
        .people
        .iter()
        .map(|p| (p.name.as_str(), p.role.as_str(), p.character.as_deref()))
        .collect();
    assert_eq!(
        people,
        [
            ("Sigourney Weaver", "actor", Some("Ellen Ripley")),
            ("Ridley Scott", "director", None)
        ]
    );
    let roles: Vec<&str> = record.artwork.iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(
        roles,
        [names::art::POSTER, names::art::BACKDROP, names::art::LOGO]
    );
    assert_eq!(record.times.len(), 1);
    assert_eq!(record.times[0].precision, names::precision::DAY);

    let episode = provider
        .read(entry("tv", "x"), "e1", &mut nothing().access(false))
        .expect("read");
    assert_eq!(episode.artwork[0].kind, names::art::STILL);
    let album = provider
        .read(entry("music", "x"), "a1", &mut nothing().access(false))
        .expect("read");
    assert_eq!(album.artwork[0].kind, names::art::COVER);
    let mb = album
        .ids
        .get("musicbrainz_album")
        .and_then(|v| <&str>::try_from(v).ok());
    assert_eq!(mb, Some("0f0e-aa"));
}

#[test]
fn the_list_is_read_once_a_run_page_by_page() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    for key in [
        "Alien (1979)/Alien.mkv",
        "Nope.mkv",
        "Alien (1979)/Alien.mkv",
    ] {
        provider
            .find(entry(SOURCE, key), &mut nothing().access(false))
            .expect("asked");
    }
    let lists = fake
        .seen
        .lock()
        .expect("seen")
        .iter()
        .filter(|l| l.starts_with("GET /Items?"))
        .count();
    // Eight items, three a page.
    assert_eq!(lists, 3);
}

#[test]
fn pictures_come_from_this_server_at_the_size_asked() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    let record = provider
        .read(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            "m1",
            &mut nothing().access(false),
        )
        .expect("read");
    let mut poster = record.artwork[0].clone();
    poster.edge = Some(256);
    let image = provider
        .artwork(entry(SOURCE, "x"), poster, &mut nothing().access(false))
        .expect("a picture");
    assert_eq!(image.mime, "image/png");
    assert_eq!(image.bytes.as_ref(), b"picture bytes");
    let seen = fake.seen.lock().expect("seen").clone();
    let asked = seen
        .iter()
        .find(|l| l.contains("/Images/"))
        .expect("asked for a picture");
    assert!(
        asked.starts_with("GET /Items/m1/Images/Primary/0?"),
        "{asked}"
    );
    assert!(
        asked.contains("maxWidth=256") && asked.contains("maxHeight=256"),
        "{asked}"
    );

    // A picture another provider named is never fetched from anywhere.
    let before = seen.len();
    for key in [
        "https://elsewhere.example/p.jpg",
        "../m1/Primary/0/aa11",
        "m1/Primary/0/aa11?x=1",
    ] {
        let foreign = ArtRef {
            kind: names::art::POSTER.to_string(),
            key: key.to_string(),
            ..ArtRef::default()
        };
        assert!(
            provider
                .artwork(entry(SOURCE, "x"), foreign, &mut nothing().access(false))
                .is_err(),
            "{key}"
        );
    }
    assert_eq!(fake.seen.lock().expect("seen").len(), before);
}

#[test]
fn it_only_ever_reads() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    let item = entry(SOURCE, "Alien (1979)/Alien.mkv");
    let mut at = nothing().access(true);
    let found = provider.find(item.clone(), &mut at).expect("found");
    let record = provider
        .read(item.clone(), &found[0].key, &mut at)
        .expect("read");
    assert!(provider.write(item, record, &mut at).is_err());
    let info = provider.describe().expect("described");
    assert!(!info.writes);
    assert!(!info.sends_content, "it asks the owner's own server");
    assert_eq!(info.location, names::location::REMOTE);
    let seen = fake.seen.lock().expect("seen");
    assert!(seen.iter().all(|l| l.starts_with("GET ")), "{seen:?}");
}

#[test]
fn its_key_shows_in_no_error() {
    let fake = Arc::new(Fake {
        broken: true,
        ..Fake::default()
    });
    let provider = emby(&fake, movies());
    let failed = provider
        .find(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect_err("a broken server");
    assert!(!format!("{failed:?}").contains(KEY), "{failed:?}");
    assert!(!format!("{provider:?}").contains(KEY));
    let gone = Emby::new(config("http://127.0.0.1:9", movies()), KEY).expect("a provider");
    let failed = gone
        .find(entry(SOURCE, "a.mkv"), &mut nothing().access(false))
        .expect_err("nobody there");
    assert!(!format!("{failed:?}").contains(KEY), "{failed:?}");
}

#[test]
fn a_server_asking_to_wait_is_waited_for() {
    let fake = Arc::new(Fake {
        busy: Mutex::new(1),
        ..Fake::default()
    });
    let provider = emby(&fake, movies());
    let failed = provider
        .find(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect_err("busy");
    assert_eq!(error::retry_after(&failed), Some(12));
    let found = provider
        .find(
            entry(SOURCE, "Alien (1979)/Alien.mkv"),
            &mut nothing().access(false),
        )
        .expect("then found");
    assert_eq!(found[0].key, "m1");
}

#[test]
fn it_is_off_without_an_address_or_a_key_file() {
    assert!(Emby::try_from(EmbyConfig::default()).is_err());
    let no_key = EmbyConfig {
        address: "http://127.0.0.1:9".to_string(),
        ..EmbyConfig::default()
    };
    assert!(Emby::try_from(no_key).is_err());
    let both = EmbyConfig {
        ca_file: "ca.pem".to_string(),
        fingerprint: "ab".repeat(32),
        ..config("http://127.0.0.1:9", Vec::new())
    };
    assert!(
        Emby::new(both, KEY).is_err(),
        "a CA file or a fingerprint, not both"
    );
}

#[cfg(unix)]
#[test]
fn a_key_file_others_may_read_is_refused() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("areyto-emby-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let file = dir.join("emby.key");
    std::fs::write(&file, format!("{KEY}\n")).expect("written");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).expect("mode");
    let settings = EmbyConfig {
        key_file: file.display().to_string(),
        ..config("http://127.0.0.1:9", Vec::new())
    };
    let refused = Emby::try_from(settings.clone()).expect_err("refused");
    assert!(!format!("{refused:?}").contains(KEY));
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).expect("mode");
    assert!(Emby::try_from(settings).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_metadata_suite_passes() {
    let fake = Arc::new(Fake::default());
    let provider = emby(&fake, movies());
    suites::metadata(
        &provider,
        &entry(SOURCE, "Alien (1979)/Alien.mkv"),
        &mut nothing().access(false),
    )
    .assert_ok();
}

#[test]
fn a_changed_address_or_trust_does_not_take_the_key_along() {
    use areyto_api::guatiao::schema::{
        SchemaRef, UnredactError, destinations_changed, inline_refs, redact, unredact,
    };
    use areyto_api::guatiao::{FromValue as _, Map, Schema as _, ToValue as _, Value};

    let schema = inline_refs(&EmbyConfig::schema().expect("a schema")).expect("no references");
    let schema = SchemaRef::new(&schema).expect("a schema");
    let stored = EmbyConfig {
        address: "https://media.lan:8920".into(),
        key_file: "emby.key".into(),
        ..EmbyConfig::default()
    };
    // What a changed destination binds, of the settings as `edit` leaves them.
    let bound = |edit: fn(&mut EmbyConfig)| {
        let mut submitted = stored.clone();
        edit(&mut submitted);
        let submitted = submitted.to_value().expect("a value");
        let stored = stored.to_value().expect("a value");
        destinations_changed(schema, &submitted, &stored, "***")
            .expect("compared")
            .into_iter()
            .map(|bound| (bound.key, bound.by.expect("a destination")))
            .collect::<Vec<_>>()
    };
    let key_file = |by: &str| vec![("key_file".to_string(), by.to_string())];

    assert_eq!(
        bound(|s| s.address = "https://elsewhere.lan:8920".into()),
        key_file("address")
    );
    assert_eq!(
        bound(|s| s.address = "http://media.lan:8920".into()),
        key_file("address")
    );
    assert_eq!(
        bound(|s| s.ca_file = "other.pem".into()),
        key_file("ca_file")
    );
    assert_eq!(
        bound(|s| s.fingerprint = "ab".repeat(32)),
        key_file("fingerprint")
    );
    assert_eq!(bound(|s| s.user = "u1".into()), Vec::new());

    // `unredact` refuses what `redact` hid. A key file's name is shown as it is, so there is none of it to refuse; a
    // secret written into the settings under a key they lack is hidden, and is not put back under a new address.
    let mut kept = Map::from_value(&stored.to_value().expect("a value")).expect("a map");
    kept.set("api_key", Value::from("typed here"));
    let kept = Value::from(kept);
    let shown = redact(schema, &kept, "***").expect("shown");
    let mut form = Map::from_value(&shown).expect("a map");
    assert_eq!(form.get("api_key"), Some(&Value::from("***")));
    assert_eq!(form.get("key_file"), Some(&Value::from("emby.key")));
    assert_eq!(unredact(schema, &shown, &kept, "***").expect("kept"), kept);
    form.set("address", Value::from("https://elsewhere.lan:8920"));
    let answer = unredact(schema, &Value::from(form), &kept, "***");
    let Err(UnredactError::Refused(refused)) = answer else {
        panic!("the secret followed the address");
    };
    let refused: Vec<_> = refused
        .iter()
        .map(|b| (b.key.as_str(), b.by.as_deref()))
        .collect();
    assert_eq!(refused, [("api_key", Some("address"))]);
}
