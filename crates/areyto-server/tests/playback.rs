//! `POST /api/v1/items/{id}/playback`: what the client takes in, the choices out, each ready to use by its ticket;
//! and `GET /api/v1/conversions`, what this node converts.

mod support;

use std::io::{Cursor, Write as _};

use serde_json::json;
use support::Lab;

fn picture(width: u32, height: u32) -> Vec<u8> {
    let pixels = image::RgbImage::from_fn(width, height, |x, _| image::Rgb([x as u8, 1, 1]));
    let mut out = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(pixels)
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("a picture");
    out.into_inner()
}

fn comic() -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, width) in [("p1.png", 100), ("p2.png", 200)] {
        w.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("an entry");
        w.write_all(&picture(width, 80)).expect("its bytes");
    }
    w.finish().expect("an archive").into_inner()
}

fn playback(lab: &Lab, id: &str, body: &serde_json::Value) -> support::Answer {
    lab.post(
        &format!("/api/v1/items/{}/playback", support::item_ref(id)),
        body,
    )
}

#[test]
fn a_comic_s_pages_fitted_come_first_and_the_original_is_still_there() {
    let lab = Lab::with("playback-comic", &[("comic.cbz", &comic())]);
    let id = lab.ids("kind:comic").remove(0);
    let answer = playback(
        &lab,
        &id,
        &json!({ "takes": [{ "format": "image/*" }], "limits": { "max_edge": 50 } }),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    assert_eq!(body["item"]["structure"], "sequence");
    assert_eq!(body["item"]["units"], 2);
    let choices = body["choices"].as_array().expect("choices");
    assert_eq!(choices.len(), 2, "{body}");
    let fitted = &choices[0];
    assert_eq!(fitted["how"], "converted");
    assert_eq!(fitted["format"], "image/jpeg");
    assert_eq!(fitted["takes"], true);
    assert_eq!(fitted["seek"], "units");
    assert_eq!(fitted["limits"]["max_edge"], 50);
    let path = fitted["path"].as_str().expect("a path");
    assert!(
        fitted["url"].as_str().expect("a url").ends_with(path),
        "{fitted}"
    );
    let page = lab.get_as(&path.replace("/units/0", "/units/1"), None, &[]);
    assert_eq!(page.status, 200, "{}", page.text());
    assert_eq!(page.header("content-type"), Some("image/jpeg"));
    let shown = image::load_from_memory(&page.body).expect("a picture");
    assert_eq!((shown.width(), shown.height()), (50, 20));

    let original = &choices[1];
    assert_eq!(original["how"], "original");
    assert_eq!(original["format"], "application/vnd.comicbook+zip");
    assert_eq!(original["takes"], false);
    assert_eq!(original["seek"], "range");
    let bytes = lab.get_as(original["path"].as_str().expect("a path"), None, &[]);
    assert_eq!(bytes.status, 200);
    assert_eq!(bytes.body, comic());
    assert!(body["why"].is_null(), "{body}");
}

#[test]
fn nothing_said_answers_every_choice_and_a_wrong_word_is_named() {
    let lab = Lab::with("playback-asks", &[("comic.cbz", &comic())]);
    let id = lab.ids("kind:comic").remove(0);
    let empty = lab.send_bytes(
        "POST",
        &format!("/api/v1/items/{}/playback", support::item_ref(&id)),
        &[],
        b"",
    );
    assert_eq!(empty.status, 200, "{}", empty.text());
    let choices = empty.json()["choices"].as_array().expect("choices").clone();
    assert_eq!(choices.len(), 2);
    assert!(choices.iter().all(|c| c["takes"] == false));
    assert_eq!(choices[0]["how"], "original");

    let unknown = playback(&lab, &id, &json!({ "limits": { "max_depth": 3 } }));
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    assert!(unknown.text().contains("max_depth"), "{}", unknown.text());
    let prefer = playback(&lab, &id, &json!({ "prefer": "fastest" }));
    assert_eq!(prefer.status, 400, "{}", prefer.text());
    let tracks = playback(&lab, &id, &json!({ "tracks": { "sound": 0 } }));
    assert_eq!(tracks.status, 400, "{}", tracks.text());
    let nobody = lab.request(
        "POST",
        &format!("/api/v1/items/{}/playback", support::item_ref(&id)),
        None,
        &[],
        &json!({}),
    );
    assert_eq!(nobody.status, 401);
}

#[test]
fn a_capture_no_browser_takes_says_why() {
    let lab = Lab::with("playback-why", &[("one.pcap", &support::capture(true))]);
    let id = lab.ids("kind:capture").remove(0);
    let answer = playback(
        &lab,
        &id,
        &json!({ "takes": [{ "format": "video/mp4; codecs=\"avc1.640028\"" }] }),
    );
    let body = answer.json();
    let why = body["why"].as_str().expect("why");
    assert!(why.contains("application/vnd.tcpdump.pcap"), "{why}");
    assert!(why.contains("no other format"), "{why}");
    assert_eq!(body["choices"][0]["how"], "original");
}

#[test]
fn this_node_converts_nothing_and_says_so() {
    let lab = Lab::empty("playback-conversions");
    let answer = lab.get("/api/v1/conversions");
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json(), json!({ "conversions": [] }));
}

#[test]
fn choices_need_the_right_to_stream_as_each_carries_a_ticket() {
    let lab = Lab::with("playback-right", &[("comic.cbz", &comic())]);
    let id = lab.ids("kind:comic").remove(0);
    let player = lab
        .node
        .access
        .add_key("player", &["players"])
        .expect("a key");
    lab.node
        .access
        .grant("group:players", &["read", "play"])
        .expect("a grant");
    let path = format!("/api/v1/items/{}/playback", support::item_ref(&id));
    let refused = lab.send_as("POST", &path, &player, &json!({}));
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(refused.json()["right"], "play.stream");
}
