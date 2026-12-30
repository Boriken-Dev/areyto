//! The picture of a film's chapter, asked of the server.

use super::{Lab, film, library_of, sample};
use crate::subtitles::whole_with;

/// The light 10 pixels in and down of a JPEG `picture`.
fn light(picture: &[u8]) -> (u8, (u32, u32)) {
    let picture = image::load_from_memory(picture)
        .expect("a picture")
        .to_luma8();
    (picture.get_pixel(10, 10).0[0], picture.dimensions())
}

/// What `sample` draws there in picture `at` (`x + y`, and 2 lighter each picture), its range widened as a JPEG's is.
fn drawn(at: i32) -> i32 {
    ((20 + 2 * at - 16) * 255 / 219).clamp(0, 255)
}

#[test]
fn a_chapter_has_the_picture_it_begins_with() {
    let stream = sample::make(&library_of(), &film(4)).expect("a film");
    let chapters = [("One", 0, 1_400), ("Two", 1_400, 4_000)];
    let bytes = whole_with(&stream, "matroska", &chapters);
    let name = "Film (2018).mkv";
    for worker in [false, true] {
        let lab = Lab::engine(&[(name, &bytes)], &[], worker);
        let item = format!("/api/v1/items/{}", lab.film_ref(name));
        let (status, said) = lab.read(&item);
        assert_eq!(status, 200);
        let said: serde_json::Value = serde_json::from_slice(&said).expect("JSON");
        assert_eq!(said["chapters"].as_array().map(Vec::len), Some(2), "{said}");
        assert_eq!(said["chapter_art"], true);
        // The second begins between two key frames.
        for (chapter, at) in [(0, 0), (1, 35)] {
            let path = format!("{item}/artwork/thumb?chapter={chapter}");
            let (status, body) = lab.read(&path);
            assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
            let (light, size) = light(&body);
            assert_eq!(size, (320, 180));
            let off = (i32::from(light) - drawn(at)).abs();
            assert!(off < 6, "chapter {chapter}: {light}, not {}", drawn(at));
            assert_eq!(lab.read(&path), (200, body), "kept");
        }
        let (status, small) = lab.read(&format!("{item}/artwork/thumb?chapter=1&edge=128"));
        assert_eq!((status, light(&small).1), (200, (128, 72)));
        for (more, wanted) in [("thumb?chapter=2", 404), ("backdrop?chapter=0", 400)] {
            assert_eq!(lab.read(&format!("{item}/artwork/{more}")).0, wanted);
        }
    }
}
