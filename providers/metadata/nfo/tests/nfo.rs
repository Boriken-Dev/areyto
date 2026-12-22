//! NFO files found, read and written through a lent source.

use areyto_api::guatiao::{FromValue, List, Map, Status};
use areyto_api::models::{ItemRef, Person, Record};
use areyto_api::names;
use areyto_api::testing::mocks::MemorySource;
use areyto_api::testing::{read_all, suites};
use areyto_api::{Metadata, Source};
use areyto_metadata_nfo::{Nfo, kind};

const MOVIE: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- written by a media manager -->
<movie>
    <title>Film Title</title>
    <originaltitle>Le Film</originaltitle>
    <year>2010</year>
    <outline>A short one.</outline>
    <tagline>Your mind's the "scene"</tagline>
    <genre>Drama</genre>
    <genre>Mystery</genre>
    <uniqueid type="imdb" default="true">tt1375666</uniqueid>
    <uniqueid type="tmdb">27205</uniqueid>
    <thumb aspect="poster" preview="https://example.org/p_small.jpg">https://example.org/p.jpg</thumb>
    <fileinfo>
        <streamdetails>
            <video><codec>h264</codec><width>1920</width></video>
        </streamdetails>
    </fileinfo>
    <actor>
        <name>An Actor</name>
        <role>The Lead</role>
        <order>0</order>
        <thumb>https://example.org/a.jpg</thumb>
    </actor>
    <director>A Director</director>
    <premiered>2010-07-16</premiered>
    <studio>A &amp; B Pictures</studio>
</movie>
"#;

const SHOW: &str = "<tvshow><title>Show</title><premiered>2011</premiered></tvshow>";

const EPISODE: &str = "<episodedetails>\n  <title>Second</title>\n  <showtitle>Show</showtitle>\n  \
                       <season>1</season>\n  <episode>2</episode>\n  <aired>2011-04-24</aired>\n</episodedetails>\n";

fn text(record: &Record, facet: &str) -> Option<String> {
    record
        .fields
        .get(facet)
        .and_then(|v| String::from_value(v).ok())
}

fn texts(record: &Record, facet: &str) -> Vec<String> {
    record
        .fields
        .get(facet)
        .and_then(|v| Vec::<String>::from_value(v).ok())
        .unwrap_or_default()
}

fn file(source: &MemorySource, key: &str) -> String {
    let mut stream = source.open(key, 0).expect("the file");
    String::from_utf8(read_all(&mut *stream).expect("its bytes")).expect("UTF-8")
}

fn episode_item(key: &str) -> ItemRef {
    ItemRef {
        item_kind: Some(kind::EPISODE.to_string()),
        ..ItemRef::for_key(key)
    }
}

#[test]
fn passes_the_metadata_suite() {
    let source = MemorySource::with_files([
        ("Film (2010)/Film (2010).mkv", b"x".as_slice()),
        ("Film (2010)/movie.nfo", MOVIE.as_bytes()),
    ]);
    suites::metadata(
        &Nfo,
        &ItemRef::for_key("Film (2010)/Film (2010).mkv"),
        &mut source.access(true),
    )
    .assert_ok();
    let source = MemorySource::with_files([("Show/Season 1/Show S01E02.nfo", EPISODE.as_bytes())]);
    suites::metadata(
        &Nfo,
        &episode_item("Show/Season 1/Show S01E02.mkv"),
        &mut source.access(true),
    )
    .assert_ok();
    let source = MemorySource::with_files([("Show/tvshow.nfo", SHOW.as_bytes())]);
    let series = ItemRef {
        item_kind: Some(kind::SERIES.to_string()),
        ..ItemRef::for_key("Show")
    };
    suites::metadata(&Nfo, &series, &mut source.access(true)).assert_ok();
    assert!(
        file(&source, "Show/tvshow.nfo").contains("<premiered>2011</premiered>"),
        "a year stays a year"
    );
}

#[test]
fn a_movie_nfo_reads_titles_year_ids_people_and_its_date() {
    let source = MemorySource::with_files([("Film (2010)/movie.nfo", MOVIE.as_bytes())]);
    let mut at = source.access(false);
    let item = ItemRef::for_key("Film (2010)/Film (2010).mkv");
    let found = Nfo.find(item.clone(), &mut at).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (
            found[0].key.as_str(),
            found[0].title.as_str(),
            found[0].year
        ),
        ("Film (2010)/movie.nfo", "Film Title", Some(2010))
    );

    let record = Nfo.read(item, &found[0].key, &mut at).unwrap();
    assert_eq!(text(&record, "title").as_deref(), Some("Film Title"));
    assert_eq!(text(&record, "original_title").as_deref(), Some("Le Film"));
    assert_eq!(
        text(&record, "summary").as_deref(),
        Some("A short one."),
        "the outline when there is no plot"
    );
    assert_eq!(
        record
            .fields
            .get("year")
            .and_then(|v| i64::from_value(v).ok()),
        Some(2010)
    );
    assert_eq!(texts(&record, "genre"), ["Drama", "Mystery"]);
    assert_eq!(texts(&record, "studio"), ["A & B Pictures"]);
    let id = |scheme: &str| {
        record
            .ids
            .get(scheme)
            .and_then(|v| String::from_value(v).ok())
    };
    assert_eq!(
        (id("imdb").as_deref(), id("tmdb").as_deref()),
        (Some("tt1375666"), Some("27205"))
    );
    let actor = &record.people[0];
    assert_eq!(
        (
            actor.name.as_str(),
            actor.role.as_str(),
            actor.character.as_deref()
        ),
        ("An Actor", "actor", Some("The Lead"))
    );
    assert_eq!(
        (
            record.people[1].name.as_str(),
            record.people[1].role.as_str()
        ),
        ("A Director", "director")
    );
    let time = &record.times[0];
    assert_eq!(time.reason, names::time_reason::RELEASED);
    assert_eq!(time.precision, names::precision::DAY);
    assert_eq!(time.start.seconds(), 14_806 * 86_400);
}

#[test]
fn an_episode_nfo_places_it_in_its_season_and_series() {
    let source = MemorySource::with_files([
        ("Show/Season 1/Show S01E02.nfo", EPISODE.as_bytes()),
        ("Show/Season 1/movie.nfo", MOVIE.as_bytes()),
    ]);
    let mut at = source.access(false);
    let item = episode_item("Show/Season 1/Show S01E02.mkv");
    let found = Nfo.find(item.clone(), &mut at).unwrap();
    assert_eq!(found.len(), 1, "an episode is not described by movie.nfo");
    let record = Nfo.read(item, &found[0].key, &mut at).unwrap();
    let places: Vec<_> = record
        .positions
        .iter()
        .map(|p| {
            (
                p.axis.as_str(),
                p.index.as_str(),
                p.set
                    .group
                    .as_ref()
                    .map(|g| (g.kind.as_str(), g.key.as_str())),
            )
        })
        .collect();
    assert_eq!(
        places,
        [
            ("season", "1", Some(("series", "Show"))),
            ("episode", "2", Some(("season", "Show/1")))
        ]
    );
    assert_eq!(record.times[0].reason, names::time_reason::AIRED);
}

#[test]
fn a_write_changes_only_what_the_record_speaks_for() {
    let source = MemorySource::with_files([("Film (2010)/movie.nfo", MOVIE.as_bytes())]);
    let mut at = source.access(true);
    let item = ItemRef::for_key("Film (2010)/Film (2010).mkv");
    let mut fields = Map::new();
    fields.set("title", "New Title");
    let mut genres = List::new();
    genres.push("Thriller");
    fields.set("genre", genres);
    let record = Record {
        fields,
        people: vec![Person {
            name: "An Actor".to_string(),
            role: "actor".to_string(),
            character: Some("Another Part".to_string()),
            ..Person::default()
        }],
        ..Record::default()
    };
    let written = Nfo.write(item.clone(), record.clone(), &mut at).unwrap();
    assert_eq!(written.keys, ["Film (2010)/movie.nfo"]);
    assert!(written.notices.is_empty(), "{:?}", written.notices);

    let after = file(&source, "Film (2010)/movie.nfo");
    let expected = MOVIE
        .replace("<title>Film Title</title>", "<title>New Title</title>")
        .replace(
            "    <genre>Drama</genre>\n    <genre>Mystery</genre>",
            "    <genre>Thriller</genre>",
        )
        .replace("<role>The Lead</role>", "<role>Another Part</role>");
    assert_eq!(
        after, expected,
        "everything else, comment and artwork and stream details included, is as it was"
    );

    Nfo.write(item, record, &mut at).unwrap();
    assert_eq!(
        file(&source, "Film (2010)/movie.nfo"),
        expected,
        "writing the same record again changes nothing"
    );
}

#[test]
fn a_write_without_an_nfo_creates_one_beside_the_item() {
    let source = MemorySource::with_files([("Film.mkv", b"x".as_slice())]);
    let mut at = source.access(true);
    let mut fields = Map::new();
    fields.set("title", "Film");
    fields.set("year", 2010_i64);
    fields.set("rating", 5_i64);
    let record = Record {
        fields,
        ..Record::default()
    };
    let written = Nfo
        .write(ItemRef::for_key("Film.mkv"), record, &mut at)
        .unwrap();
    assert_eq!(written.keys, ["Film.nfo"]);
    assert_eq!(written.notices.len(), 1, "rating has no element");
    assert_eq!(
        file(&source, "Film.nfo"),
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<movie>\n    <title>Film</title>\n    <year>2010</year>\n</movie>\n"
    );
}

#[test]
fn a_series_folder_is_described_by_its_tvshow_nfo() {
    let source = MemorySource::with_files([("Show/tvshow.nfo", SHOW.as_bytes())]);
    let mut at = source.access(false);
    let item = ItemRef {
        item_kind: Some(kind::SERIES.to_string()),
        ..ItemRef::for_key("Show")
    };
    let found = Nfo.find(item.clone(), &mut at).unwrap();
    assert_eq!(found[0].key, "Show/tvshow.nfo");
    let record = Nfo.read(item, "Show/tvshow.nfo", &mut at).unwrap();
    assert_eq!(record.times[0].precision, names::precision::YEAR);
}

#[test]
fn what_is_not_an_nfo_is_said_so() {
    let big = vec![b' '; 2 * 1024 * 1024];
    let source = MemorySource::with_files([
        ("a.nfo", b"<movie><title>unclosed</movie>".as_slice()),
        ("b.nfo", big.as_slice()),
        ("c.txt", b"<movie/>".as_slice()),
    ]);
    let mut at = source.access(false);
    let found = Nfo.find(ItemRef::for_key("a.mkv"), &mut at).unwrap();
    assert_eq!(
        (found.len(), found[0].confidence),
        (1, 10),
        "named, with little confidence"
    );
    let status = |key: &str| {
        Nfo.read(ItemRef::for_key("x.mkv"), key, &mut source.access(false))
            .unwrap_err()
            .status
    };
    assert_eq!(status("a.nfo"), Status::GUATIAO_ERR_BAD_VALUE);
    assert_eq!(status("b.nfo"), Status::GUATIAO_ERR_REFUSED);
    assert_eq!(status("c.txt"), Status::GUATIAO_ERR_BAD_VALUE);
}

/// The roles and keys of a record's artwork.
fn art(record: &Record) -> Vec<(String, String)> {
    record
        .artwork
        .iter()
        .map(|a| (a.kind.clone(), a.key.clone()))
        .collect()
}

fn pair(role: &str, key: &str) -> (String, String) {
    (role.to_string(), key.to_string())
}

#[test]
fn pictures_beside_a_film_are_its_artwork_its_own_before_the_folder_s() {
    let source = MemorySource::with_files([
        ("Film/Film.mkv", b"x".as_slice()),
        ("Film/movie.nfo", MOVIE.as_bytes()),
        ("Film/Film-poster.png", b"own poster".as_slice()),
        ("Film/poster.jpg", b"folder poster".as_slice()),
        ("Film/folder.jpg", b"folder".as_slice()),
        ("Film/fanart.webp", b"fanart".as_slice()),
        ("Film/Film-thumb.jpg", b"thumb".as_slice()),
        ("Film/cover.txt", b"not a picture".as_slice()),
    ]);
    let mut at = source.access(false);
    assert!(Nfo.describe().unwrap().artwork);
    let item = ItemRef::for_key("Film/Film.mkv");
    let found = Nfo.find(item.clone(), &mut at).unwrap();
    assert_eq!(found.len(), 1, "the NFO alone: {found:?}");
    let record = Nfo.read(item.clone(), &found[0].key, &mut at).unwrap();
    assert_eq!(text(&record, "title").as_deref(), Some("Film Title"));
    assert_eq!(
        art(&record),
        [
            pair(names::art::POSTER, "Film/Film-poster.png"),
            pair(names::art::BACKDROP, "Film/fanart.webp"),
            pair(names::art::THUMB, "Film/Film-thumb.jpg"),
        ]
    );
    let poster = Nfo
        .artwork(item.clone(), record.artwork[0].clone(), &mut at)
        .unwrap();
    assert_eq!(
        (poster.mime.as_str(), poster.bytes.as_ref()),
        ("image/png", b"own poster".as_slice())
    );
    let backdrop = Nfo
        .artwork(item, record.artwork[1].clone(), &mut at)
        .unwrap();
    assert_eq!(backdrop.mime, "image/webp");
}

#[test]
fn pictures_alone_are_a_candidate_whose_record_is_its_artwork() {
    let source = MemorySource::with_files([
        ("Film/Film.mkv", b"x".as_slice()),
        ("Film/folder.jpg", b"folder".as_slice()),
        ("Film/backdrop.jpeg", b"wide".as_slice()),
    ]);
    let mut at = source.access(false);
    let item = ItemRef::for_key("Film/Film.mkv");
    let found = Nfo.find(item.clone(), &mut at).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        (found[0].key.as_str(), found[0].confidence),
        ("Film/folder.jpg", 80)
    );
    let record = Nfo.read(item.clone(), &found[0].key, &mut at).unwrap();
    assert!(record.fields.is_empty());
    assert_eq!(
        art(&record),
        [
            pair(names::art::POSTER, "Film/folder.jpg"),
            pair(names::art::BACKDROP, "Film/backdrop.jpeg"),
        ]
    );
    suites::metadata(&Nfo, &item, &mut source.access(true)).assert_ok();

    let bare = MemorySource::with_files([("Film/Film.mkv", b"x".as_slice())]);
    assert!(
        Nfo.find(item.clone(), &mut bare.access(false))
            .unwrap()
            .is_empty()
    );
    let gone = Nfo
        .read(item, "Film/folder.jpg", &mut bare.access(false))
        .unwrap_err();
    assert_eq!(gone.status, Status::GUATIAO_ERR_NOT_FOUND);
}

#[test]
fn an_episode_has_only_its_own_pictures_and_a_series_those_in_its_folder() {
    let source = MemorySource::with_files([
        ("Show/poster.jpg", b"series poster".as_slice()),
        ("Show/fanart.jpg", b"series fanart".as_slice()),
        ("Show/Season 1/poster.jpg", b"season poster".as_slice()),
        ("Show/Season 1/Show S01E02.mkv", b"x".as_slice()),
        ("Show/Season 1/Show S01E02-thumb.jpg", b"still".as_slice()),
    ]);
    let mut at = source.access(false);
    let episode = episode_item("Show/Season 1/Show S01E02.mkv");
    let found = Nfo.find(episode.clone(), &mut at).unwrap();
    let record = Nfo.read(episode, &found[0].key, &mut at).unwrap();
    assert_eq!(
        art(&record),
        [pair(
            names::art::THUMB,
            "Show/Season 1/Show S01E02-thumb.jpg"
        )]
    );
    let series = ItemRef {
        item_kind: Some(kind::SERIES.to_string()),
        ..ItemRef::for_key("Show")
    };
    let found = Nfo.find(series.clone(), &mut at).unwrap();
    let record = Nfo.read(series, &found[0].key, &mut at).unwrap();
    assert_eq!(
        art(&record),
        [
            pair(names::art::POSTER, "Show/poster.jpg"),
            pair(names::art::BACKDROP, "Show/fanart.jpg"),
        ]
    );
}

#[test]
fn only_a_picture_is_fetched_as_artwork() {
    let big = vec![0u8; 33 * 1024 * 1024];
    let source = MemorySource::with_files([
        ("a.mkv.nfo", b"<movie/>".as_slice()),
        ("huge.jpg", big.as_slice()),
    ]);
    let fetch = |key: &str| {
        Nfo.artwork(
            ItemRef::for_key("a.mkv"),
            areyto_api::models::ArtRef {
                kind: names::art::POSTER.to_string(),
                key: key.to_string(),
                ..areyto_api::models::ArtRef::default()
            },
            &mut source.access(false),
        )
        .unwrap_err()
        .status
    };
    assert_eq!(fetch("a.mkv.nfo"), Status::GUATIAO_ERR_BAD_VALUE);
    assert_eq!(fetch("huge.jpg"), Status::GUATIAO_ERR_REFUSED);
    assert_eq!(fetch("missing.png"), Status::GUATIAO_ERR_NOT_FOUND);
}
