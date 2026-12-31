//! A chapter's picture: the one a person set from a time of the item, else one its metadata names of that slice, else
//! one drawn of the chapter. The person's is taken back, and made anew from the same time when the file changes. An
//! output of the test's own draws each slice as a picture whose width tells where the slice starts.

mod support;

use std::sync::Mutex;

use areyto_api::facets::Selector;
use areyto_api::guatiao::Provider;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::kinds::output::{Offer, Offers, OutputAsk, OutputInfo, OutputItem, Wanted, given};
use areyto_api::models::{ArtRef, Record};
use areyto_api::playback::limit;
use areyto_api::shape::TocEntry;
use areyto_api::{ByteStream, Lent, Output, error, names, selector};
use areyto_core::{LayerWrite, Store as _};
use areyto_kit::Memory;
use areyto_server::config::Convert;
use areyto_server::plugins::PluginHost;
use serde_json::json;
use support::{Answer, Lab, item_ref};

/// The slices drawn so far, by their value.
static DRAWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// A picture `width` wide, as a PNG.
fn png(width: u32) -> Vec<u8> {
    let picture = image::RgbImage::from_pixel(width, 8, image::Rgb([1, 2, 3]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("a picture");
    out
}

#[derive(Debug, Clone, Default, Provider)]
#[provider(Output, crate = ::areyto_api::guatiao, id = "test_stills", name = "Stills of slices")]
struct Stills;

impl Output for Stills {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo {
            id: "test-stills".to_string(),
            title: "Stills of slices".to_string(),
            takes: vec!["audio/*".to_string()],
            gives: vec!["image/png".to_string()],
            selectors: vec![names::selector::TIME.to_string()],
            limits: vec![limit::MAX_EDGE.to_string()],
            accompanies: true,
            ..OutputInfo::default()
        })
    }

    fn offers(
        &self,
        _item: OutputItem,
        ask: OutputAsk,
        _lent: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        let Some(slice) = ask.selector else {
            return Ok(Offers::default());
        };
        Ok(Offers {
            offers: vec![Offer {
                key: slice.value,
                format: "image/png".to_string(),
                given: given::UNITS.to_string(),
                units: Some(1),
                played: true,
                ..Offer::default()
            }],
            ..Offers::default()
        })
    }

    fn open(
        &self,
        _item: OutputItem,
        wanted: Wanted,
        _lent: Object<dyn Lent>,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let start = selector::time(&wanted.key)
            .map_err(|_| error::bad_value("not a time"))?
            .start_ms;
        DRAWN.lock().expect("the drawn").push(wanted.key);
        let width = 64 + u32::try_from(start / 100).unwrap_or(0);
        Ok(Memory::new(png(width)).into_object())
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-chapter-picture-tests",
    version = "0.0.0",
    providers = [Stills]
);

fn link(host: &mut PluginHost) {
    host.register_local("chapter-picture-tests", library)
        .expect("linked");
}

/// `seconds` of 8-bit mono PCM silence.
fn wav(seconds: u32) -> Vec<u8> {
    let data = vec![128u8; 8000 * seconds as usize];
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

/// Gives the item two chapters of five seconds each, which a scan takes away again.
fn chapters(lab: &Lab, id: &str) {
    let mut store = lab.node.store();
    let mut item = store.item(id).expect("read").expect("the item");
    item.shape.toc = [(0, 5_000), (5_000, 10_000)]
        .map(|(start, end)| TocEntry {
            label: String::new(),
            selector: Some(Selector::time(start, Some(end))),
            ..TocEntry::default()
        })
        .to_vec();
    store.put_item(&item).expect("chapters kept");
}

/// A picture's width and validator.
fn got(answer: &Answer) -> (u32, String) {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let picture = image::load_from_memory(&answer.body).expect("a picture");
    let etag = answer.header("etag").expect("a validator").to_string();
    (picture.width(), etag)
}

#[test]
fn a_chapter_takes_a_persons_picture_gives_it_back_and_makes_it_anew() {
    let lab = Lab::converting("chapter-pictures", Convert::default(), link);
    lab.library(&[("talk.wav", &wav(10)), ("named.png", &png(20))]);
    lab.scan();
    let id = lab.ids("kind:track").remove(0);
    chapters(&lab, &id);
    let item = format!("/api/v1/items/{}", item_ref(&id));
    let second = format!("{item}/artwork/thumb?chapter=1");
    assert_eq!(lab.get(&item).json()["chapter_art"], true);

    // Drawn of the chapter: it starts at 5 s.
    let (made, made_etag) = got(&lab.get(&second));
    assert_eq!(made, 114);

    let set = lab.put(&second, &json!({ "position_ms": 7_500 }));
    assert_eq!(set.status, 204, "{}", set.text());
    let (width, etag) = got(&lab.get(&second));
    assert_eq!(width, 139, "drawn from the time set");
    assert_ne!(etag, made_etag);
    assert_eq!(
        got(&lab.get(&format!("{item}/artwork/thumb?chapter=0"))).0,
        64
    );
    let roles = lab.get(&item).json()["item"]["art"].to_string();

    // A changed file: the picture is made anew from the same time.
    lab.media.file("talk.wav", &wav(11));
    lab.scan();
    chapters(&lab, &id);
    let drawn = DRAWN.lock().expect("the drawn").len();
    let (width, anew) = got(&lab.get(&second));
    assert_eq!(width, 139);
    assert_ne!(anew, etag);
    assert_eq!(
        DRAWN.lock().expect("the drawn")[drawn..],
        ["7500-".to_string()]
    );
    assert_eq!(lab.get(&item).json()["item"]["art"].to_string(), roles);

    let taken = lab.delete_as(&second, Some(&lab.admin));
    assert_eq!(taken.status, 204, "{}", taken.text());
    assert_eq!(got(&lab.get(&second)).0, 114);

    // One its metadata names of the slice stands before the drawn one, and under a person's.
    let named = Record {
        artwork: vec![ArtRef {
            kind: names::art::THUMB.to_string(),
            key: "named.png".to_string(),
            slice: Some(Selector::time(5_000, Some(10_000))),
            ..ArtRef::default()
        }],
        ..Record::default()
    };
    lab.node
        .store()
        .write_record(
            &id,
            "metadata:nfo",
            &LayerWrite {
                record: Some(named),
                ..LayerWrite::default()
            },
        )
        .expect("a record");
    assert_eq!(got(&lab.get(&second)).0, 20);
    assert_eq!(
        lab.put(&second, &json!({ "position_ms": 7_500 })).status,
        204
    );
    assert_eq!(got(&lab.get(&second)).0, 139);
    assert_eq!(lab.delete_as(&second, Some(&lab.admin)).status, 204);
    assert_eq!(got(&lab.get(&second)).0, 20);
}

#[test]
fn a_chapters_picture_is_set_with_edit_metadata_from_a_time_of_the_item() {
    let lab = Lab::converting("chapter-pictures-refused", Convert::default(), link);
    lab.library(&[("talk.wav", &wav(10))]);
    lab.scan();
    let id = lab.ids("kind:track").remove(0);
    chapters(&lab, &id);
    let art = format!("/api/v1/items/{}/artwork", item_ref(&id));
    let reader = lab.node.access.add_key("ana", &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    let body = json!({ "position_ms": 1_000 });
    let first = format!("{art}/thumb?chapter=0");
    assert_eq!(lab.send_as("PUT", &first, &reader, &body).status, 403);
    assert_eq!(lab.delete_as(&first, Some(&reader)).status, 403);
    for (path, wanted) in [
        (format!("{art}/poster?chapter=0"), 400),
        (format!("{art}/thumb"), 400),
        (format!("{art}/thumb?chapter=2"), 404),
    ] {
        let answer = lab.put(&path, &body);
        assert_eq!(answer.status, wanted, "{path}: {}", answer.text());
    }
    let past = lab.put(&first, &json!({ "position_ms": 10_000 }));
    assert_eq!(past.status, 400, "{}", past.text());
}
