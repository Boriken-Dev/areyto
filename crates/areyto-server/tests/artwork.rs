//! Items' pictures: the roles an item lists in `art`, and `GET /api/v1/items/{ref}/artwork/{role}` answering a
//! picture fitted to the edge asked, with its validator, kept under the node's state folder; from pictures and media
//! made here.

mod support;

use std::path::{Path, PathBuf};

use serde_json::Value;
use support::{Answer, Lab};

/// A picture of `width` by `height` in `format`.
fn picture(width: u32, height: u32, format: image::ImageFormat) -> Vec<u8> {
    let picture = image::RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 120])
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(picture)
        .write_to(&mut std::io::Cursor::new(&mut out), format)
        .expect("a picture");
    out
}

/// An MP3 with an ID3v2.3 tag naming its title and no picture, then MPEG-1 Layer III frames.
fn mp3() -> Vec<u8> {
    let title = b"\x00A song";
    let mut frame = b"TIT2".to_vec();
    frame.extend_from_slice(&u32::try_from(title.len()).unwrap().to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(title);
    let mut out = b"ID3\x03\x00\x00\x00\x00\x00".to_vec();
    out.push(u8::try_from(frame.len()).unwrap());
    out.extend_from_slice(&frame);
    for _ in 0..40 {
        let mut audio = vec![0u8; 417];
        audio[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.extend_from_slice(&audio);
    }
    out
}

/// The listed item whose id ends with `key`.
fn listed(lab: &Lab, key: &str) -> Value {
    let page = lab.get("/api/v1/items?limit=100");
    assert_eq!(page.status, 200, "{}", page.text());
    page.json()["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|i| i["id"].as_str().is_some_and(|id| id.ends_with(key)))
        .unwrap_or_else(|| panic!("no item {key}: {}", page.text()))
        .clone()
}

/// The roles an answered item lists.
fn roles(item: &Value) -> Vec<String> {
    item.get("art")
        .and_then(Value::as_array)
        .map(|roles| {
            roles
                .iter()
                .map(|r| r.as_str().expect("a role").to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn artwork_path(item: &Value, role: &str, edge: Option<u32>) -> String {
    let reference = item["ref"].as_str().expect("a ref");
    let edge = edge.map_or_else(String::new, |e| format!("?edge={e}"));
    format!("/api/v1/items/{reference}/artwork/{role}{edge}")
}

/// The picture's size, decoded.
fn size(answer: &Answer) -> (u32, u32) {
    let back = image::load_from_memory(&answer.body)
        .unwrap_or_else(|e| panic!("a picture ({e}): {}", answer.text()));
    (back.width(), back.height())
}

/// Every file under `dir` whose name ends with `suffix`.
fn files(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path, suffix));
        } else if path.to_string_lossy().ends_with(suffix) {
            found.push(path);
        }
    }
    found
}

#[test]
fn a_pictures_thumbnail_is_listed_and_answered_fitted_with_its_validator_from_the_cache() {
    let photo = picture(600, 300, image::ImageFormat::Png);
    let lab = Lab::with("artwork-thumb", &[("photo.png", &photo)]);
    let item = listed(&lab, "photo.png");
    assert_eq!(roles(&item), ["thumb"], "{item}");
    let detail = lab.get(&format!(
        "/api/v1/items/{}",
        item["ref"].as_str().expect("a ref")
    ));
    assert_eq!(roles(&detail.json()["item"]), ["thumb"]);

    let fitted = lab.get(&artwork_path(&item, "thumb", Some(256)));
    assert_eq!(fitted.status, 200, "{}", fitted.text());
    assert_eq!(fitted.header("content-type"), Some("image/jpeg"));
    assert_eq!(
        fitted.header("cache-control"),
        Some("private, max-age=86400")
    );
    assert_eq!(size(&fitted), (256, 128));
    let etag = fitted.header("etag").expect("an ETag").to_string();
    assert!(etag.starts_with('"') && etag.ends_with('"'), "{etag}");

    let unchanged = lab.get_as(
        &artwork_path(&item, "thumb", Some(256)),
        Some(&lab.admin),
        &[("If-None-Match", &etag)],
    );
    assert_eq!(unchanged.status, 304);
    assert!(unchanged.body.is_empty());
    assert_eq!(unchanged.header("etag"), Some(etag.as_str()));

    let between = lab.get(&artwork_path(&item, "thumb", Some(200)));
    assert_eq!(size(&between), (256, 128), "200 rounds up to 256");
    assert_eq!(between.header("etag"), Some(etag.as_str()));
    let default = lab.get(&artwork_path(&item, "thumb", None));
    assert_eq!(size(&default), (512, 256));
    assert_ne!(default.header("etag"), Some(etag.as_str()));
    let largest = lab.get(&artwork_path(&item, "thumb", Some(100_000)));
    assert_eq!(size(&largest), (600, 300), "never enlarged");
    let smallest = lab.get(&artwork_path(&item, "thumb", Some(1)));
    assert_eq!(size(&smallest), (64, 32));

    let kept = files(&lab.state.0.join("artwork"), ".jpg");
    assert_eq!(kept.len(), 4, "{kept:?}");
    std::fs::remove_file(lab.media.0.join("photo.png")).expect("the picture removed");
    let again = lab.get(&artwork_path(&item, "thumb", Some(256)));
    assert_eq!(again.status, 200, "kept: {}", again.text());
    assert_eq!(again.body, fitted.body);

    let poster = lab.get(&artwork_path(&item, "poster", None));
    assert_eq!(poster.status, 404, "{}", poster.text());
    let unknown = lab.get("/api/v1/items/bm9uZQ/artwork/thumb");
    assert_eq!(unknown.status, 404);
}

#[test]
fn a_picture_needs_the_right_to_view_its_item() {
    let photo = picture(40, 40, image::ImageFormat::Png);
    let lab = Lab::with("artwork-rights", &[("photo.png", &photo)]);
    let item = listed(&lab, "photo.png");
    let path = artwork_path(&item, "thumb", Some(64));
    let nobody = lab
        .node
        .access
        .add_key("nobody", &["nobody"])
        .expect("a key");
    let refused = lab.get_as(&path, Some(&nobody), &[]);
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert_eq!(lab.get_as(&path, None, &[]).status, 401);
    assert_eq!(lab.get(&path).status, 200);
}

#[test]
fn a_films_poster_beside_it_is_its_art() {
    let poster = picture(300, 600, image::ImageFormat::Jpeg);
    let lab = Lab::with(
        "artwork-poster",
        &[
            ("Film (2010)/Film (2010).mkv", b"not really a film"),
            ("Film (2010)/poster.jpg", &poster),
        ],
    );
    let film = listed(&lab, "Film (2010).mkv");
    assert_eq!(film["content_type"], "video", "{film}");
    assert_eq!(
        roles(&film),
        ["poster"],
        "a video makes no thumbnail: {film}"
    );
    let answer = lab.get(&artwork_path(&film, "poster", Some(256)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(size(&answer), (128, 256));
    assert!(answer.header("etag").is_some());
    let full = lab.get(&artwork_path(&film, "poster", Some(1024)));
    assert_eq!(full.body, poster, "a JPEG that fits is answered as it is");
    assert_eq!(lab.get(&artwork_path(&film, "thumb", None)).status, 404);
    assert_eq!(lab.get(&artwork_path(&film, "backdrop", None)).status, 404);
}

#[test]
fn a_thumbnail_its_type_cannot_make_is_marked_and_no_longer_listed() {
    let lab = Lab::with("artwork-none", &[("song.mp3", &mp3())]);
    let song = listed(&lab, "song.mp3");
    assert_eq!(song["content_type"], "audio", "{song}");
    assert_eq!(roles(&song), ["thumb"], "{song}");
    let none = lab.get(&artwork_path(&song, "thumb", None));
    assert_eq!(none.status, 404, "{}", none.text());
    assert_eq!(files(&lab.state.0.join("artwork"), ".none").len(), 1);
    assert!(roles(&listed(&lab, "song.mp3")).is_empty());
    assert_eq!(lab.get(&artwork_path(&song, "thumb", None)).status, 404);
}

#[test]
fn a_container_shows_the_first_of_its_members_that_can_be_drawn() {
    let lab = Lab::with(
        "artwork-stack",
        &[
            (
                "shot.heic",
                b"\0\0\0\x18ftypheic\0\0\0\0mif1heic not a picture",
            ),
            ("shot.jpg", &picture(400, 200, image::ImageFormat::Jpeg)),
        ],
    );
    let stack = lab.get("/api/v1/items?q=kind:photo_stack").json()["items"][0].clone();
    assert_eq!(roles(&stack), ["thumb"], "{stack}");
    let answer = lab.get(&artwork_path(&stack, "thumb", Some(128)));
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(size(&answer), (128, 64));
}

#[test]
fn a_format_its_type_draws_no_cover_of_lists_no_thumb() {
    use areyto_api::formats;
    use areyto_api::shape::{self, Shape};
    use areyto_core::model::SourceRef;
    use areyto_core::{Item, Store as _};
    let lab = Lab::empty("artwork-formats");
    let comic = |id: &str, format: &str| Item {
        source: Some(SourceRef {
            source: "lab".to_string(),
            key: format!("{id}.cb"),
            stamp: "s".to_string(),
        }),
        format: Some(format.to_string()),
        ..Item::new(
            id,
            "books",
            "comic",
            Shape::new(shape::temporality::STATIC, shape::structure::SEQUENCE),
        )
    };
    {
        let mut store = lab.node.store();
        store
            .put_item(&comic("zipped", formats::CBZ))
            .expect("an item");
        store
            .put_item(&comic("rarred", formats::CBR))
            .expect("an item");
        store
            .put_item(&comic("printed", formats::PDF))
            .expect("an item");
    }
    let listed = lab.get("/api/v1/items?q=type:books&full=true").json();
    let art = |id: &str| {
        let item = listed["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|i| i["id"] == id)
            .unwrap_or_else(|| panic!("{id} in {listed}"))
            .clone();
        roles(&item)
    };
    assert_eq!(art("zipped"), ["thumb"]);
    assert!(art("rarred").is_empty(), "an RAR comic offers no cover");
    assert!(art("printed").is_empty(), "a PDF offers no cover");
}
