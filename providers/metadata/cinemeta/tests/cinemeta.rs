//! Cinemeta against servers in this process answering as it does: a film by name and year or by its IMDb id, a remake
//! told apart, an episode through its series asked once for many, pictures by reference at the size asked, stills
//! where it sends them on, a title it does not know, and nothing asked when it is off.

extern crate alloc;

use alloc::sync::Arc;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::Mutex;
use std::thread;

use areyto_api::error;
use areyto_api::guatiao::{FromValue as _, Map};
use areyto_api::kinds::metadata::Metadata;
use areyto_api::models::{Ancestor, ArtRef, ItemRef};
use areyto_api::names;
use areyto_api::testing::mocks::MemorySource;
use areyto_metadata_cinemeta::{Cinemeta, CinemetaConfig, NOTICE};

const AUTO_ACCEPT: u8 = 80;

const SEARCH_DUNE: &str = r#"{"metas":[{"id":"tt1160419","imdb_id":"tt1160419","type":"movie","name":"Dune","releaseInfo":"2021","poster":"https://images.example/a"},{"id":"tt0087182","type":"movie","name":"Dune","releaseInfo":"1984","poster":"https://images.example/b"},{"id":"kitsu:1","type":"movie","name":"Dune","releaseInfo":"1984"}]}"#;
const FILM: &str = r#"{"meta":{"id":"tt0087182","imdb_id":"tt0087182","type":"movie","name":"Dune","releaseInfo":"1984","released":"1984-12-14T00:00:00.000Z","description":"A duke's son...","imdbRating":"6.3","genres":["Adventure","Sci-Fi"],"cast":["Kyle MacLachlan","Francesca Annis"],"director":["David Lynch"],"writer":"David Lynch","moviedb_id":841,"poster":"https://images.example/b","background":"https://images.example/c","videos":null}}"#;
const SERIES: &str = r#"{"meta":{"id":"tt0436992","type":"series","name":"Doctor Who","releaseInfo":"2005-2022","released":"2005-03-26T00:00:00.000Z","imdbRating":"8.6","director":null,"poster":"https://images.example/d","videos":[{"name":"A special","season":0,"number":1,"episode":1},{"name":"Rose","season":1,"number":1,"episode":1,"released":"2005-03-26T18:30:00.000Z","overview":"Rose Tyler meets...","thumbnail":"https://stills.example/1"},{"name":"The End of the World","season":1,"number":2,"episode":2}]}}"#;

type Reply = (u16, Vec<(&'static str, String)>, Vec<u8>);
type Seen = Arc<Mutex<Vec<String>>>;

/// A server answering what `reply` says of each target: its address and the targets it was asked.
fn serve(reply: impl Fn(&str) -> Reply + Send + 'static) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = format!("http://{}", listener.local_addr().expect("address"));
    let seen: Seen = Arc::default();
    let kept = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            if reader.read_line(&mut first).is_err() {
                continue;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                line.clear();
            }
            let target = first.split_whitespace().nth(1).unwrap_or_default();
            kept.lock().expect("seen").push(target.to_string());
            let (status, headers, body) = reply(target);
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
    (address, seen)
}

fn json(body: &str) -> Reply {
    (
        200,
        vec![("Content-Type", "application/json".to_string())],
        body.as_bytes().to_vec(),
    )
}

fn picture(_: &str) -> Reply {
    (
        200,
        vec![("Content-Type", "image/jpeg".to_string())],
        b"jpeg".to_vec(),
    )
}

struct Lab {
    provider: Cinemeta,
    api: Seen,
    images: Seen,
    kept: Seen,
}

fn lab() -> Lab {
    let (api, api_seen) = serve(|target| match target {
        "/catalog/movie/top/search=Dune.json" => json(SEARCH_DUNE),
        "/meta/movie/tt0087182.json" => json(FILM),
        "/meta/series/tt0436992.json" => json(SERIES),
        "/meta/movie/tt0000007.json" => json("{}"),
        "/meta/movie/tt0000008.json" => (429, vec![("Retry-After", "7".to_string())], Vec::new()),
        "/catalog/movie/top/search=Heat.json" => json(
            r#"{"metas":[{"id":"tt0000011","name":"Heat","releaseInfo":"1995"},{"id":"tt0000012","name":"Heat","releaseInfo":"1995"},{"id":"tt0000013","name":"Heat","releaseInfo":"1996"}]}"#,
        ),
        "/catalog/movie/top/search=The%20Great%20Clock%20of%20Ponce.json" => json(
            r#"{"metas":[{"id":"tt0000021","name":"The Old Clock of Ponce","releaseInfo":"2001"},{"id":"tt0000022","name":"Clock Repairs","releaseInfo":"2001"}]}"#,
        ),
        t if t.starts_with("/catalog/") => json(r#"{"metas":[]}"#),
        _ => (404, Vec::new(), Vec::new()),
    });
    let (images, images_seen) = serve(picture);
    let (kept, kept_seen) = serve(picture);
    let there = kept.clone();
    let (stills, _) = serve(move |target| {
        let host = if target.starts_with("/tt0000009/") {
            "http://127.0.0.1:9"
        } else {
            &there
        };
        (
            301,
            vec![("Location", format!("{host}/kept{target}"))],
            Vec::new(),
        )
    });
    let config = CinemetaConfig {
        address: api,
        images,
        stills,
        follow: vec![kept],
        ..CinemetaConfig::default()
    };
    Lab {
        provider: Cinemeta::try_from(config).expect("a provider"),
        api: api_seen,
        images: images_seen,
        kept: kept_seen,
    }
}

fn item(kind: &str, title: &str, year: Option<i32>) -> ItemRef {
    ItemRef {
        id: format!("{kind}-{title}"),
        content_type: Some("video".to_string()),
        item_kind: Some(kind.to_string()),
        title: Some(title.to_string()),
        year,
        ..ItemRef::default()
    }
}

fn map(key: &str, value: &str) -> Map {
    let mut map = Map::new();
    map.set(key, value);
    map
}

fn episode(series: Option<&str>, season: &str, number: &str) -> ItemRef {
    ItemRef {
        indexes: map("episode", number),
        parents: vec![
            Ancestor {
                item_kind: "season".to_string(),
                indexes: map("season", season),
                ..Ancestor::default()
            },
            Ancestor {
                item_kind: "series".to_string(),
                ids: series.map(|s| map("imdb", s)).unwrap_or_default(),
                ..Ancestor::default()
            },
        ],
        ..item("episode", "from its name", None)
    }
}

fn nothing() -> MemorySource {
    MemorySource::with_files(core::iter::empty::<(&str, &[u8])>())
}

fn text(map: &Map, key: &str) -> Option<String> {
    map.get(key).and_then(|v| String::from_value(v).ok())
}

#[test]
fn a_film_is_found_by_name_and_year_and_a_remake_is_told_apart() {
    let lab = lab();
    let found = lab
        .provider
        .find(
            item("movie", "Dune", Some(1984)),
            &mut nothing().access(false),
        )
        .expect("found");
    let sure: Vec<_> = found
        .iter()
        .filter(|c| c.confidence >= AUTO_ACCEPT)
        .collect();
    assert_eq!(sure.len(), 1, "{found:?}");
    assert_eq!(sure[0].key, "movie/tt0087182");
    assert_eq!(sure[0].artwork[0].key, "poster/tt0087182");
    assert_eq!(found.len(), 2, "a hit with no IMDb id is left out");
    // With no year, two of the name wait for a person.
    let found = lab
        .provider
        .find(item("movie", "Dune", None), &mut nothing().access(false))
        .expect("found");
    assert!(
        found.iter().all(|c| c.confidence < AUTO_ACCEPT),
        "{found:?}"
    );
}

#[test]
fn of_two_with_one_name_and_year_the_first_listed_is_taken() {
    let lab = lab();
    let sure = |year| {
        lab.provider
            .find(item("movie", "Heat", year), &mut nothing().access(false))
            .expect("found")
            .iter()
            .filter(|c| c.confidence >= AUTO_ACCEPT && c.year == year)
            .map(|c| c.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(sure(Some(1995)), ["movie/tt0000011"]);
    assert_eq!(sure(Some(1996)), ["movie/tt0000013"]);
    assert!(sure(None).is_empty(), "with no year a person decides");
}

#[test]
fn a_film_listed_under_its_other_name_is_taken_in_its_own_year() {
    let lab = lab();
    let sure = |year| {
        lab.provider
            .find(
                item("movie", "The Great Clock of Ponce", year),
                &mut nothing().access(false),
            )
            .expect("found")
            .iter()
            .filter(|c| c.confidence >= AUTO_ACCEPT)
            .map(|c| c.key.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(sure(Some(2001)), ["movie/tt0000021"]);
    assert!(sure(Some(1999)).is_empty(), "another year is another film");
    assert!(sure(None).is_empty(), "with no year a person decides");
}

#[test]
fn an_imdb_id_is_read_and_never_searched_unless_unknown() {
    let lab = lab();
    let mut film = item("movie", "Another name", None);
    film.ids = map("imdb", "tt0087182");
    let found = lab
        .provider
        .find(film.clone(), &mut nothing().access(false))
        .expect("found");
    assert_eq!((found.len(), found[0].confidence), (1, 100));
    assert_eq!(
        lab.api.lock().expect("seen").as_slice(),
        ["/meta/movie/tt0087182.json"]
    );
    film.ids = map("imdb", "tt0000007");
    let found = lab
        .provider
        .find(film, &mut nothing().access(false))
        .expect("found");
    assert!(found.is_empty(), "{found:?}");
    let seen = lab.api.lock().expect("seen").clone();
    assert_eq!(
        seen.last().map(String::as_str),
        Some("/catalog/movie/top/search=Another%20name.json")
    );
}

#[test]
fn a_film_says_what_it_is() {
    let lab = lab();
    let record = lab
        .provider
        .read(
            item("movie", "Dune", None),
            "movie/tt0087182",
            &mut nothing().access(false),
        )
        .expect("a record");
    assert_eq!(text(&record.fields, "title").as_deref(), Some("Dune"));
    assert_eq!(
        record.fields.get("year").map(|v| i64::from_value(v).ok()),
        Some(Some(1984))
    );
    assert_eq!(
        record.fields.get("rating").map(|v| f64::from_value(v).ok()),
        Some(Some(6.3))
    );
    assert_eq!(text(&record.ids, "imdb").as_deref(), Some("tt0087182"));
    assert_eq!(text(&record.ids, "tmdb").as_deref(), Some("841"));
    let people: Vec<(&str, &str)> = record
        .people
        .iter()
        .map(|p| (p.name.as_str(), p.role.as_str()))
        .collect();
    assert_eq!(
        people,
        [
            ("Kyle MacLachlan", "actor"),
            ("Francesca Annis", "actor"),
            ("David Lynch", "director"),
            ("David Lynch", "writer"),
        ]
    );
    assert_eq!(record.times[0].reason, names::time_reason::RELEASED);
    assert_eq!(record.times[0].precision, names::precision::DAY);
    let art: Vec<&str> = record.artwork.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(
        art,
        ["poster/tt0087182", "backdrop/tt0087182"],
        "and no logo"
    );
}

#[test]
fn episodes_follow_their_series_which_is_asked_once() {
    let lab = lab();
    let find = |item| {
        lab.provider
            .find(item, &mut nothing().access(false))
            .expect("found")
    };
    let rose = find(episode(Some("tt0436992"), "1", "1"));
    assert_eq!(rose[0].key, "series/tt0436992/1/1");
    assert_eq!(rose[0].confidence, 100);
    assert_eq!(find(episode(Some("tt0436992"), "1", "2")).len(), 1);
    assert!(find(episode(Some("tt0436992"), "9", "1")).is_empty());
    let record = lab
        .provider
        .read(
            episode(Some("tt0436992"), "1", "1"),
            &rose[0].key,
            &mut nothing().access(false),
        )
        .expect("a record");
    assert_eq!(text(&record.fields, "title").as_deref(), Some("Rose"));
    assert!(record.ids.is_empty(), "the series' id is not the episode's");
    assert_eq!(record.artwork[0].key, "still/tt0436992/1/1");
    assert_eq!(record.times[0].reason, names::time_reason::AIRED);
    assert_eq!(
        lab.api.lock().expect("seen").as_slice(),
        ["/meta/series/tt0436992.json"]
    );
    // A series with no match yet: nothing to say, nothing asked.
    assert!(find(episode(None, "1", "1")).is_empty());
    assert!(find(item("season", "Season 1", None)).is_empty());
    assert_eq!(lab.api.lock().expect("seen").len(), 1);
}

#[test]
fn pictures_are_fetched_at_the_size_asked_and_only_its_own() {
    let lab = lab();
    let fetch = |key: &str, edge: Option<u32>| {
        lab.provider.artwork(
            item("movie", "Dune", None),
            ArtRef {
                key: key.to_string(),
                edge,
                ..ArtRef::default()
            },
            &mut nothing().access(false),
        )
    };
    for (key, edge) in [
        ("poster/tt0087182", Some(256)),
        ("poster/tt0087182", Some(600)),
        ("poster/tt0087182", None),
        ("backdrop/tt0087182", Some(1920)),
        ("logo/tt0087182", Some(100)),
    ] {
        let image = fetch(key, edge).expect("a picture");
        assert_eq!(image.mime, "image/jpeg");
    }
    assert_eq!(
        lab.images.lock().expect("seen").as_slice(),
        [
            "/poster/small/tt0087182/img",
            "/poster/medium/tt0087182/img",
            "/poster/big/tt0087182/img",
            "/background/medium/tt0087182/img",
            "/logo/medium/tt0087182/img",
        ]
    );
    // A still is where it sends the request on, and nowhere it was not told of.
    fetch("still/tt0436992/1/1", Some(256)).expect("a still");
    assert_eq!(
        lab.kept.lock().expect("seen").as_slice(),
        ["/kept/tt0436992/1/1/w300.jpg"]
    );
    fetch("still/tt0000009/1/1", None).expect_err("another server");
    for key in [
        "https://elsewhere/a.jpg",
        "poster/../secret",
        "poster/603",
        "still/tt0436992",
        "banner/tt0087182",
    ] {
        fetch(key, None).expect_err(key);
    }
    assert_eq!(lab.images.lock().expect("seen").len(), 5);
}

#[test]
fn a_busy_service_is_waited_for_and_an_unknown_title_is_not_found() {
    let lab = lab();
    let read = |key: &str| {
        lab.provider
            .read(item("movie", "x", None), key, &mut nothing().access(false))
            .expect_err("no record")
    };
    assert_eq!(error::retry_after(&read("movie/tt0000008")), Some(7));
    assert!(error::is_not_found(&read("movie/tt0000007")));
    assert!(error::is_not_found(&read("movie/tt0000404")));
    assert!(error::is_not_found(&read("series/tt0436992/7/7")));
}

#[test]
fn it_is_on_as_loaded_says_what_it_sends_and_can_be_turned_off() {
    let info = Cinemeta::try_from(CinemetaConfig::default())
        .expect("on as loaded")
        .describe()
        .expect("its description");
    assert!(info.sends_content);
    assert_eq!(info.location, names::location::ONLINE);
    assert_eq!(info.notices[0].text, NOTICE);
    let off = CinemetaConfig {
        enabled: false,
        ..CinemetaConfig::default()
    };
    Cinemeta::try_from(off).expect_err("off");
}
