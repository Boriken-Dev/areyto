//! Matches from a provider asked by lookups: `GET /api/v1/items/{ref}/matches` lists a doubtful one's candidates,
//! `POST` picks one (only with the right to edit metadata), a candidate's picture is fetched through its provider,
//! and once read the item shows the match's title and people; the provider's notice is at `/api/v1/notices`.

extern crate alloc;

mod support;

use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{Bytes, Map, Provider, Value};
use areyto_api::kinds::metadata::{Candidate, Metadata, MetadataInfo, Pace};
use areyto_api::models::{ArtRef, Image, ItemRef, Notice, Person, Record};
use areyto_api::{SourceAccess, names};
use areyto_server::plugins::PluginHost;
use serde_json::{Value as Json, json};
use support::Lab;

const PROVIDER: &str = "test_online";

/// A service that is never sure: two candidates below any `auto_accept`, each with a picture.
#[derive(Debug, Clone, Default, Provider)]
#[provider(Metadata, crate = ::areyto_api::guatiao, id = "test_online", name = "Online")]
struct Online;

impl Metadata for Online {
    fn describe(&self) -> Result<MetadataInfo, ProviderError> {
        Ok(MetadataInfo {
            id: PROVIDER.to_string(),
            title: "Online".to_string(),
            content_types: vec!["*".to_string()],
            location: names::location::ONLINE.to_string(),
            sends_content: false,
            reader_version: Some(1),
            pace: Some(Pace {
                per_second: 100,
                at_once: 1,
            }),
            notices: vec![Notice::warning(PROVIDER, "Data from a test service.")],
            ..MetadataInfo::default()
        })
    }

    fn find(
        &self,
        item: ItemRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Vec<Candidate>, ProviderError> {
        let _ = (item, at);
        Ok(["k1", "k2"]
            .iter()
            .zip([1979, 2003])
            .map(|(key, year)| Candidate {
                key: (*key).to_string(),
                title: format!("Found {key}"),
                year: Some(year),
                confidence: 50,
                artwork: vec![ArtRef {
                    kind: names::art::POSTER.to_string(),
                    key: format!("{key}.png"),
                    ..ArtRef::default()
                }],
                ..Candidate::default()
            })
            .collect())
    }

    fn read(
        &self,
        item: ItemRef,
        key: &str,
        at: &mut dyn SourceAccess,
    ) -> Result<Record, ProviderError> {
        let _ = (item, at);
        let mut fields = Map::new();
        fields.set("title", Value::from(format!("Matched {key}")));
        Ok(Record {
            fields,
            people: vec![Person {
                name: "A. Director".to_string(),
                role: "director".to_string(),
                ..Person::default()
            }],
            ..Record::default()
        })
    }

    fn artwork(
        &self,
        item: ItemRef,
        art: ArtRef,
        at: &mut dyn SourceAccess,
    ) -> Result<Image, ProviderError> {
        let _ = (item, at);
        assert_eq!(
            art.edge,
            Some(64),
            "the picture is asked at the size wanted"
        );
        let picture = image::RgbImage::from_pixel(200, 300, image::Rgb([20, 90, 160]));
        let mut out = Vec::new();
        image::DynamicImage::ImageRgb8(picture)
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .expect("a picture");
        Ok(Image {
            mime: "image/png".to_string(),
            bytes: Bytes(out),
        })
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-matches-tests",
    version = "0.0.0",
    providers = [Online]
);

fn link(host: &mut PluginHost) {
    host.register_local("matches-tests", library)
        .expect("linked");
}

/// Runs the queued lookups as the worker role does.
fn look_up(lab: &Lab) {
    let libraries = lab.node.all_libraries().expect("the libraries");
    let built = lab.node.built();
    lab.node
        .lookups()
        .run(&mut *lab.node.store(), built.providers(), &libraries)
        .expect("the lookups run");
}

/// The one item's reference.
fn the_item(lab: &Lab) -> String {
    let page = lab.get("/api/v1/items?limit=10");
    assert_eq!(page.status, 200, "{}", page.text());
    page.json()["items"][0]["ref"]
        .as_str()
        .expect("an item")
        .to_string()
}

fn the_match(answer: &Json) -> &Json {
    answer["matches"]
        .as_array()
        .expect("matches")
        .iter()
        .find(|m| m["provider"] == PROVIDER)
        .unwrap_or_else(|| panic!("no match of {PROVIDER}: {answer}"))
}

#[test]
fn a_doubtful_match_is_chosen_by_a_person_who_may_and_then_read() {
    let lab = Lab::linking("matches", link);
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.scan();
    let item = the_item(&lab);
    let matches = format!("/api/v1/items/{item}/matches");

    let before = lab.get(&matches);
    assert_eq!(before.status, 200, "{}", before.text());
    assert!(
        before.json()["matches"]
            .as_array()
            .is_none_or(Vec::is_empty),
        "the scan asks no service: {}",
        before.text()
    );

    look_up(&lab);
    let pending = lab.get(&matches).json();
    assert_eq!(pending["may_choose"], true);
    let link = the_match(&pending);
    assert_eq!(link["state"], "pending", "{pending}");
    assert_eq!(link["candidates"].as_array().expect("candidates").len(), 2);
    assert_eq!(link["candidates"][1]["year"], 2003);
    let title = lab.get(&format!("/api/v1/items/{item}")).json()["item"]["title"].clone();
    assert!(
        !title.as_str().unwrap_or_default().starts_with("Matched"),
        "a pending match is never applied: {title}"
    );

    let picture = lab.get(&format!(
        "{matches}/{PROVIDER}/candidates/0/picture?edge=64"
    ));
    assert_eq!(picture.status, 200, "{}", picture.text());
    let shown = image::load_from_memory(&picture.body).expect("a picture");
    assert_eq!(shown.width().max(shown.height()), 64);
    let missing = lab.get(&format!(
        "{matches}/{PROVIDER}/candidates/5/picture?edge=64"
    ));
    assert_eq!(missing.status, 404, "{}", missing.text());

    lab.node
        .access
        .grant("group:viewers", &["read"])
        .expect("a grant");
    let viewer = lab
        .node
        .access
        .add_key("viewer", &["viewers"])
        .expect("a viewer key");
    let seen = lab.get_as(&matches, Some(&viewer), &[]);
    assert_eq!(seen.status, 200, "{}", seen.text());
    assert_eq!(seen.json()["may_choose"], false);
    let refused = lab.send_as(
        "POST",
        &matches,
        &viewer,
        &json!({ "provider": PROVIDER, "key": "k2" }),
    );
    assert_eq!(refused.status, 403, "{}", refused.text());

    let both = lab.post(
        &matches,
        &json!({ "provider": PROVIDER, "none": true, "again": true }),
    );
    assert_eq!(both.status, 400, "{}", both.text());
    let stranger = lab.post(
        &matches,
        &json!({ "provider": PROVIDER, "key": "elsewhere" }),
    );
    assert_eq!(
        stranger.status,
        400,
        "only a candidate is chosen: {}",
        stranger.text()
    );

    let chosen = lab.post(&matches, &json!({ "provider": PROVIDER, "key": "k2" }));
    assert_eq!(chosen.status, 200, "{}", chosen.text());
    let chosen = chosen.json();
    assert_eq!(chosen["state"], "linked", "{chosen}");
    assert_eq!(chosen["key"], "k2");
    assert_eq!(chosen["locked"], true);

    look_up(&lab);
    let detail = lab.get(&format!("/api/v1/items/{item}"));
    assert_eq!(detail.status, 200, "{}", detail.text());
    let detail = detail.json();
    assert_eq!(detail["item"]["title"], "Matched k2", "{detail}");
    assert_eq!(detail["people"][0]["name"], "A. Director", "{detail}");
    assert_eq!(
        detail["notices"][0]["text"], "Data from a test service.",
        "{detail}"
    );

    let notices = lab.get("/api/v1/notices");
    assert_eq!(notices.status, 200, "{}", notices.text());
    let notices = notices.json();
    assert!(
        notices["notices"]
            .as_array()
            .expect("notices")
            .iter()
            .any(|n| n["provider"] == PROVIDER && n["text"] == "Data from a test service."),
        "{notices}"
    );
}

#[test]
fn none_of_these_keeps_the_service_from_asking_again() {
    let lab = Lab::linking("matches-none", link);
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.scan();
    look_up(&lab);
    let item = the_item(&lab);
    let matches = format!("/api/v1/items/{item}/matches");
    let declined = lab.post(&matches, &json!({ "provider": PROVIDER, "none": true }));
    assert_eq!(declined.status, 200, "{}", declined.text());
    assert_eq!(declined.json()["state"], "declined");

    lab.scan();
    look_up(&lab);
    let link = lab.get(&matches).json();
    assert_eq!(the_match(&link)["state"], "declined", "{link}");

    let again = lab.post(&matches, &json!({ "provider": PROVIDER, "again": true }));
    assert_eq!(again.status, 200, "{}", again.text());
    look_up(&lab);
    let link = lab.get(&matches).json();
    assert_eq!(
        the_match(&link)["state"],
        "pending",
        "searched again when asked: {link}"
    );
}
