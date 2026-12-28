//! TMDB against a server in this process answering as its API reference documents: scoring by table, a doubtful
//! search left below `auto_accept`, ids before names, seasons and episodes by their series' match, pictures by
//! reference at the size asked from the pictures' server only, the notice carried, the token in no error, a busy
//! answer waited for, and nothing done without a key file.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::Mutex;
use std::thread;

use areyto_api::error;
use areyto_api::guatiao::Map;
use areyto_api::kinds::metadata::Metadata;
use areyto_api::models::{Ancestor, ArtRef, ItemRef};
use areyto_api::names;
use areyto_api::testing::mocks::MemorySource;
use areyto_kit::score::{Hit, confidences};
use areyto_metadata_tmdb::{NOTICE, Tmdb, TmdbConfig};

const TOKEN: &str = "eyJhbGciOiJIUzI1NiJ9.token-never-seen.sig";
const AUTO_ACCEPT: u8 = 80;

fn hit(title: &str, original: Option<&str>, year: Option<i32>) -> Hit {
    Hit {
        title: title.to_string(),
        original: original.map(str::to_string),
        year,
    }
}

#[test]
fn scoring_by_table() {
    struct Case {
        what: &'static str,
        name: &'static str,
        year: Option<i32>,
        hits: Vec<Hit>,
        expect: Vec<u8>,
    }
    let cases = [
        Case {
            what: "exact title, same year",
            name: "Alien",
            year: Some(1979),
            hits: vec![hit("Alien", None, Some(1979))],
            expect: vec![90],
        },
        Case {
            what: "a year apart either way still agrees",
            name: "Alien",
            year: Some(1980),
            hits: vec![hit("Alien", None, Some(1979))],
            expect: vec![85],
        },
        Case {
            what: "two of a name a year apart: the one of its own year",
            name: "Heat",
            year: Some(2006),
            hits: vec![hit("Heat", None, Some(2006)), hit("Heat", None, Some(2007))],
            expect: vec![90, 85],
        },
        Case {
            what: "a remake: same title, the year tells them apart",
            name: "Dune",
            year: Some(1984),
            hits: vec![hit("Dune", None, Some(2021)), hit("Dune", None, Some(1984))],
            expect: vec![50, 90],
        },
        Case {
            what: "a remake with no year known: both exact, neither sure",
            name: "Dune",
            year: None,
            hits: vec![hit("Dune", None, Some(2021)), hit("Dune", None, Some(1984))],
            expect: vec![60, 60],
        },
        Case {
            what: "the original title counts as the title",
            name: "Le Fabuleux Destin d'Amélie Poulain",
            year: Some(2001),
            hits: vec![hit(
                "Amélie",
                Some("Le Fabuleux Destin d'Amélie Poulain"),
                Some(2001),
            )],
            expect: vec![90],
        },
        Case {
            what: "the only exact hit with no year known is taken",
            name: "Primer",
            year: None,
            hits: vec![
                hit("Primer", None, Some(2004)),
                hit("Primer 2", None, Some(2020)),
            ],
            expect: vec![80, 35],
        },
        Case {
            what: "the first words alone are not enough",
            name: "Star Wars",
            year: Some(1977),
            hits: vec![hit("Star Wars: A New Hope", None, Some(1977))],
            expect: vec![55],
        },
        Case {
            what: "a series of the same name in another year waits",
            name: "The Office",
            year: Some(2005),
            hits: vec![
                hit("The Office", None, Some(2001)),
                hit("The Office", None, Some(2005)),
            ],
            expect: vec![50, 90],
        },
        Case {
            what: "two of the same name and year: a person decides",
            name: "Heat",
            year: Some(1995),
            hits: vec![hit("Heat", None, Some(1995)), hit("Heat", None, Some(1995))],
            expect: vec![60, 60],
        },
        Case {
            what: "case, punctuation and spacing are not differences",
            name: "spider man   into the spider verse",
            year: Some(2018),
            hits: vec![hit("Spider-Man: Into the Spider-Verse", None, Some(2018))],
            expect: vec![90],
        },
        Case {
            what: "another title scores nothing",
            name: "Alien",
            year: Some(1979),
            hits: vec![
                hit("Aliens", None, Some(1986)),
                hit("Predator", None, Some(1979)),
            ],
            expect: vec![0, 0],
        },
    ];
    for case in cases {
        let got = confidences(case.name, case.year, &case.hits);
        assert_eq!(got, case.expect, "{}", case.what);
    }
}

/// What the fake saw.
#[derive(Default)]
struct Fake {
    seen: Mutex<Vec<String>>,
    /// Whether a request carried the token.
    keyed: Mutex<Vec<bool>>,
    busy: Mutex<usize>,
    broken: bool,
}

const SEARCH_DUNE: &str = r#"{"page":1,"results":[{"id":438631,"title":"Dune","original_title":"Dune","release_date":"2021-09-15","overview":"Paul Atreides...","poster_path":"/d5NXSklXo0qyIYkgV94XAgMIckC.jpg"},{"id":841,"title":"Dune","original_title":"Dune","release_date":"1984-12-14","poster_path":"/a3nDwAnKAl0jsSmsGaen9mJTJs4.jpg"}],"total_pages":1,"total_results":2}"#;
const SEARCH_ALIEN: &str = r#"{"page":1,"results":[{"id":348,"title":"Alien","original_title":"Alien","release_date":"1979-05-25","poster_path":"/vfrQk5IPloGg1v9Rzbh2Eg3VGyM.jpg"}],"total_pages":1,"total_results":1}"#;
const MOVIE_348: &str = r#"{"id":348,"title":"Alien","original_title":"Alien","release_date":"1979-05-25","overview":"During its return to the earth...","tagline":"In space no one can hear you scream.","vote_average":8.16,"genres":[{"id":27,"name":"Horror"}],"production_companies":[{"id":25,"name":"20th Century Fox"}],"imdb_id":"tt0078748","poster_path":"/vfrQk5IPloGg1v9Rzbh2Eg3VGyM.jpg","backdrop_path":"/AmR3JG1VQVxU8TfAvljUhfSFUOx.jpg","credits":{"cast":[{"name":"Sigourney Weaver","character":"Ellen Ripley","order":0},{"name":"Tom Skerritt","character":"Dallas","order":1}],"crew":[{"name":"Ridley Scott","job":"Director"},{"name":"Dan O'Bannon","job":"Screenplay"},{"name":"Someone","job":"Gaffer"}]},"external_ids":{"imdb_id":"tt0078748"},"release_dates":{"results":[{"iso_3166_1":"US","release_dates":[{"certification":"R","type":3}]}]}}"#;
const EPISODE: &str = r#"{"id":63056,"name":"Winter Is Coming","air_date":"2011-04-17","overview":"Lord Eddard Stark...","still_path":"/9hGF3WUkBf7cSjMg0cdMDHJkByd.jpg","episode_number":1,"season_number":1,"crew":[{"name":"Tim Van Patten","job":"Director"}],"guest_stars":[{"name":"Jason Momoa","character":"Khal Drogo","order":0}]}"#;
const FIND_IMDB: &str =
    r#"{"movie_results":[{"id":348,"title":"Alien","release_date":"1979-05-25"}],"tv_results":[]}"#;

fn respond(fake: &Fake, target: &str) -> (u16, Vec<(&'static str, String)>, Vec<u8>) {
    let json = |body: &str| {
        (
            200,
            vec![("Content-Type", "application/json".to_string())],
            body.as_bytes().to_vec(),
        )
    };
    if fake.broken {
        return (
            401,
            Vec::new(),
            br#"{"status_code":7,"status_message":"Invalid API key"}"#.to_vec(),
        );
    }
    {
        let mut busy = fake.busy.lock().expect("busy");
        if *busy > 0 {
            *busy -= 1;
            return (429, vec![("Retry-After", "3".to_string())], Vec::new());
        }
    }
    let path = target.split('?').next().unwrap_or_default();
    match path {
        "/3/search/movie" if target.contains("query=Dune") => json(SEARCH_DUNE),
        "/3/search/movie" if target.contains("query=Alien") => json(SEARCH_ALIEN),
        "/3/search/movie" | "/3/search/tv" => {
            json(r#"{"page":1,"results":[],"total_pages":0,"total_results":0}"#)
        }
        "/3/movie/348" => json(MOVIE_348),
        "/3/movie/841" => json(r#"{"id":841,"title":"Dune","release_date":"1984-12-14"}"#),
        "/3/find/tt0078748" => json(FIND_IMDB),
        "/3/tv/1399/season/1/episode/1" => json(EPISODE),
        _ if path.starts_with("/t/p/") => (
            200,
            vec![("Content-Type", "image/jpeg".to_string())],
            b"jpeg".to_vec(),
        ),
        _ => (404, Vec::new(), br#"{"status_code":34}"#.to_vec()),
    }
}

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
            let mut keyed = false;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if line == "\r\n" => break,
                    Ok(_) => keyed |= line.contains(TOKEN),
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
            fake.keyed.lock().expect("keyed").push(keyed);
            let (status, headers, body) = respond(&fake, target);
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

/// A provider asking `api` for answers and `images` for pictures.
fn tmdb(api: &Arc<Fake>, images: &Arc<Fake>) -> Tmdb {
    let config = TmdbConfig {
        address: start(Arc::clone(api)),
        images: start(Arc::clone(images)),
        ..TmdbConfig::default()
    };
    Tmdb::new(config, TOKEN).expect("a provider")
}

fn film(title: &str, year: Option<i32>) -> ItemRef {
    ItemRef {
        id: format!("film-{title}"),
        source: Some("films".to_string()),
        key: Some(format!("{title}.mkv")),
        item_kind: Some("movie".to_string()),
        content_type: Some("video".to_string()),
        title: Some(title.to_string()),
        year,
        ..ItemRef::default()
    }
}

fn nothing() -> MemorySource {
    MemorySource::with_files(core::iter::empty::<(&str, &[u8])>())
}

#[test]
fn a_sure_hit_is_above_auto_accept_and_a_remake_is_told_apart() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let found = provider
        .find(film("Dune", Some(1984)), &mut nothing().access(false))
        .expect("found");
    let best = found.iter().max_by_key(|c| c.confidence).expect("a hit");
    assert_eq!(best.key, "movie/841");
    assert!(best.confidence >= AUTO_ACCEPT, "{found:?}");
    assert!(
        found.iter().filter(|c| c.confidence >= AUTO_ACCEPT).count() == 1,
        "{found:?}"
    );
    let seen = api.seen.lock().expect("seen").clone();
    assert!(seen[0].contains("primary_release_year=1984"), "{seen:?}");
    assert!(
        api.keyed.lock().expect("keyed").iter().all(|k| *k),
        "every request carries the token"
    );
}

#[test]
fn a_doubtful_search_stays_below_auto_accept() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let found = provider
        .find(film("Dune", None), &mut nothing().access(false))
        .expect("found");
    assert_eq!(found.len(), 2);
    assert!(
        found.iter().all(|c| c.confidence < AUTO_ACCEPT),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .all(|c| c.year.is_some() && c.artwork.len() == 1),
        "year and picture to choose by"
    );
    // No hit with the year: asked again in any year, still not sure.
    let found = provider
        .find(film("Dune", Some(1999)), &mut nothing().access(false))
        .expect("found");
    assert!(
        found.iter().all(|c| c.confidence < AUTO_ACCEPT),
        "{found:?}"
    );
    let seen = api.seen.lock().expect("seen").clone();
    assert!(seen.iter().any(|l| l.contains("primary_release_year=1999")));
    assert!(
        seen.last()
            .is_some_and(|l| !l.contains("primary_release_year")),
        "{seen:?}"
    );
}

#[test]
fn an_id_already_known_is_read_not_searched() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let mut item = film("Something Else", Some(1979));
    let mut ids = Map::new();
    ids.set("imdb", "tt0078748");
    item.ids = ids;
    let found = provider
        .find(item, &mut nothing().access(false))
        .expect("found");
    assert_eq!(
        (found[0].key.as_str(), found[0].confidence),
        ("movie/348", 100)
    );
    let seen = api.seen.lock().expect("seen").clone();
    assert!(seen.iter().all(|l| !l.contains("/search/")), "{seen:?}");
}

#[test]
fn a_record_carries_titles_people_ratings_and_pictures() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let record = provider
        .read(
            film("Alien", Some(1979)),
            "movie/348",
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
        text("tagline").as_deref(),
        Some("In space no one can hear you scream.")
    );
    assert_eq!(text("age_rating").as_deref(), Some("R"));
    let id = |c: &str| {
        record
            .ids
            .get(c)
            .and_then(|v| <&str>::try_from(v).ok())
            .map(str::to_string)
    };
    assert_eq!(
        (id("tmdb").as_deref(), id("imdb").as_deref()),
        (Some("348"), Some("tt0078748"))
    );
    let people: Vec<(&str, &str)> = record
        .people
        .iter()
        .map(|p| (p.name.as_str(), p.role.as_str()))
        .collect();
    assert_eq!(
        people,
        [
            ("Sigourney Weaver", "actor"),
            ("Tom Skerritt", "actor"),
            ("Ridley Scott", "director"),
            ("Dan O'Bannon", "writer")
        ]
    );
    let roles: Vec<&str> = record.artwork.iter().map(|a| a.kind.as_str()).collect();
    assert_eq!(roles, [names::art::POSTER, names::art::BACKDROP]);
    let seen = api.seen.lock().expect("seen").clone();
    assert!(
        seen[0].contains("append_to_response=credits,external_ids,release_dates"),
        "{seen:?}"
    );
}

#[test]
fn an_episode_follows_its_series_match() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let mut series_ids = Map::new();
    series_ids.set("tmdb", "1399");
    let mut indexes = Map::new();
    indexes.set(names::axis::EPISODE, "1");
    let mut season_index = Map::new();
    season_index.set(names::axis::SEASON, "1");
    let episode = ItemRef {
        id: "e".to_string(),
        item_kind: Some("episode".to_string()),
        indexes,
        parents: vec![
            Ancestor {
                id: "n".to_string(),
                item_kind: "season".to_string(),
                indexes: season_index,
                ..Ancestor::default()
            },
            Ancestor {
                id: "s".to_string(),
                item_kind: "series".to_string(),
                ids: series_ids,
                ..Ancestor::default()
            },
        ],
        ..ItemRef::default()
    };
    let found = provider
        .find(episode.clone(), &mut nothing().access(false))
        .expect("found");
    assert_eq!(found[0].key, "tv/1399/season/1/episode/1");
    assert!(
        api.seen.lock().expect("seen").is_empty(),
        "nothing asked to find it"
    );
    let record = provider
        .read(episode.clone(), &found[0].key, &mut nothing().access(false))
        .expect("read");
    assert!(
        record.ids.get("tmdb").is_none(),
        "an episode is never taken for its series"
    );
    assert_eq!(record.artwork[0].kind, names::art::STILL);
    assert!(record.people.iter().any(|p| p.name == "Jason Momoa"));
    // No series match yet: nothing to say.
    let alone = ItemRef {
        parents: Vec::new(),
        ..episode
    };
    assert!(
        provider
            .find(alone, &mut nothing().access(false))
            .expect("asked")
            .is_empty()
    );
}

#[test]
fn pictures_come_from_its_pictures_server_at_the_size_asked() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let provider = tmdb(&api, &images);
    let poster = ArtRef {
        kind: names::art::POSTER.to_string(),
        key: "poster/vfrQk5IPloGg1v9Rzbh2Eg3VGyM.jpg".to_string(),
        edge: Some(300),
        ..ArtRef::default()
    };
    provider
        .artwork(
            film("Alien", None),
            poster.clone(),
            &mut nothing().access(false),
        )
        .expect("a picture");
    let large = ArtRef {
        edge: Some(2048),
        ..poster
    };
    provider
        .artwork(film("Alien", None), large, &mut nothing().access(false))
        .expect("a picture");
    let seen = images.seen.lock().expect("seen").clone();
    assert_eq!(
        seen,
        [
            "GET /t/p/w342/vfrQk5IPloGg1v9Rzbh2Eg3VGyM.jpg",
            "GET /t/p/original/vfrQk5IPloGg1v9Rzbh2Eg3VGyM.jpg"
        ]
    );
    assert!(
        images.keyed.lock().expect("keyed").iter().all(|k| !k),
        "the pictures' server gets no token"
    );
    assert!(api.seen.lock().expect("seen").is_empty());
    for key in [
        "poster//evil.example/x.jpg",
        "poster/../x.jpg",
        "https://elsewhere/a.jpg",
        "logo/a.jpg",
    ] {
        let foreign = ArtRef {
            kind: names::art::POSTER.to_string(),
            key: key.to_string(),
            ..ArtRef::default()
        };
        assert!(
            provider
                .artwork(film("Alien", None), foreign, &mut nothing().access(false))
                .is_err(),
            "{key}"
        );
    }
    assert_eq!(images.seen.lock().expect("seen").len(), 2);
}

#[test]
fn it_carries_tmdbs_notice_and_says_it_sends_names() {
    let (api, images) = (Arc::new(Fake::default()), Arc::new(Fake::default()));
    let info = tmdb(&api, &images).describe().expect("described");
    assert!(info.notices.iter().any(|n| n.text == NOTICE));
    assert!(info.sends_content);
    assert_eq!(info.location, names::location::ONLINE);
    assert!(!info.writes);
}

#[test]
fn its_token_shows_in_no_error() {
    let api = Arc::new(Fake {
        broken: true,
        ..Fake::default()
    });
    let provider = tmdb(&api, &Arc::new(Fake::default()));
    let failed = provider
        .find(film("Alien", Some(1979)), &mut nothing().access(false))
        .expect_err("refused");
    assert!(!format!("{failed:?}").contains(TOKEN), "{failed:?}");
    assert!(!format!("{provider:?}").contains(TOKEN));
}

#[test]
fn a_busy_answer_is_waited_for() {
    let api = Arc::new(Fake {
        busy: Mutex::new(1),
        ..Fake::default()
    });
    let provider = tmdb(&api, &Arc::new(Fake::default()));
    let failed = provider
        .find(film("Alien", Some(1979)), &mut nothing().access(false))
        .expect_err("busy");
    assert_eq!(error::retry_after(&failed), Some(3));
    let found = provider
        .find(film("Alien", Some(1979)), &mut nothing().access(false))
        .expect("then found");
    assert_eq!(found[0].key, "movie/348");
}

#[test]
fn it_is_off_without_a_key_file_and_refuses_the_short_key() {
    assert!(Tmdb::try_from(TmdbConfig::default()).is_err());
    let short = "0123456789abcdef0123456789abcdef";
    assert!(Tmdb::new(TmdbConfig::default(), short).is_err());
}

#[test]
fn a_changed_address_or_trust_does_not_take_the_token_along() {
    use areyto_api::guatiao::schema::{
        SchemaRef, UnredactError, destinations_changed, inline_refs, redact, unredact,
    };
    use areyto_api::guatiao::{FromValue as _, Schema as _, ToValue as _, Value};

    let schema = inline_refs(&TmdbConfig::schema().expect("a schema")).expect("no references");
    let schema = SchemaRef::new(&schema).expect("a schema");
    let stored = TmdbConfig {
        key_file: "tmdb.token".into(),
        ..TmdbConfig::default()
    };
    // What a changed destination binds, of the settings as `edit` leaves them.
    let bound = |edit: fn(&mut TmdbConfig)| {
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
        bound(|s| s.address = "https://proxy.lan".into()),
        key_file("address")
    );
    assert_eq!(
        bound(|s| s.ca_file = "proxy.pem".into()),
        key_file("ca_file")
    );
    assert_eq!(
        bound(|s| s.fingerprint = "ab".repeat(32)),
        key_file("fingerprint")
    );
    // Pictures are asked without the token.
    assert_eq!(
        bound(|s| s.images = "https://pictures.lan".into()),
        Vec::new()
    );

    // `unredact` refuses what `redact` hid. A token file's name is shown as it is, so there is none of it to refuse;
    // a secret written into the settings under a key they lack is hidden, and is not put back under a new address.
    let mut kept = Map::from_value(&stored.to_value().expect("a value")).expect("a map");
    kept.set("token", Value::from("typed here"));
    let kept = Value::from(kept);
    let shown = redact(schema, &kept, "***").expect("shown");
    let mut form = Map::from_value(&shown).expect("a map");
    assert_eq!(form.get("token"), Some(&Value::from("***")));
    assert_eq!(form.get("key_file"), Some(&Value::from("tmdb.token")));
    assert_eq!(unredact(schema, &shown, &kept, "***").expect("kept"), kept);
    form.set("address", Value::from("https://proxy.lan"));
    let answer = unredact(schema, &Value::from(form), &kept, "***");
    let Err(UnredactError::Refused(refused)) = answer else {
        panic!("the secret followed the address");
    };
    let refused: Vec<_> = refused
        .iter()
        .map(|b| (b.key.as_str(), b.by.as_deref()))
        .collect();
    assert_eq!(refused, [("token", Some("address"))]);
}
