//! How a way is written and read back; what is made of an item is tested through the API.

use super::*;

#[test]
fn a_way_is_read_back_as_it_is_written_and_no_other_way() {
    for text in [
        "v0copy-a0aac-c2",
        "v0copy",
        "a1copy",
        "v2h264-a3aac-w1280-h720-r3000-c2",
    ] {
        let recipe = Recipe::parse(text).expect(text);
        assert_eq!(recipe.to_string(), text);
    }
    for text in [
        "",
        "-",
        "v0",
        "v0copy-",
        "a0aac-v0copy",
        "v0copy-v0copy",
        "v0copy-c2-a0aac",
        "v00copy",
        "v0aac",
        "a0h264",
        "v0copy-h",
        "v0copy-h07",
        "v0copy-h-1",
        "v0copy-x3",
        "v0copy a0aac",
        "é0copy",
        "v99999999999copy",
    ] {
        assert_eq!(Recipe::parse(text), None, "{text:?}");
    }
    assert_eq!(Recipe::parse(&"v0copy-".repeat(40)), None);
}

#[test]
fn an_encoded_picture_says_the_level_its_size_and_rate_need() {
    for (width, height, thousandths, codecs) in [
        (1_280, 720, 25_000, "avc1.64001f"),
        (1_920, 1_080, 25_000, "avc1.640028"),
        (1_920, 1_080, 50_000, "avc1.64002a"),
        (3_840, 2_160, 25_000, "avc1.640033"),
        (3_840, 2_160, 60_000, "avc1.640034"),
    ] {
        assert_eq!(encoded_codecs(width, height, thousandths), codecs);
    }
}

#[test]
fn a_playlist_of_sizes_is_named_one_way() {
    for (file, most) in [("sizes.m3u8", None), ("sizes-720.m3u8", Some(720))] {
        assert_eq!(sizes_of(file), Some(most));
        assert_eq!(sizes_file(most), file);
    }
    for file in [
        "index.m3u8",
        "sizes",
        "sizes-.m3u8",
        "sizes-0720.m3u8",
        "sizes-+720.m3u8",
        "sizes720.m3u8",
        "sizes-720p.m3u8",
        "sizes-99999999999.m3u8",
    ] {
        assert_eq!(sizes_of(file), None, "{file}");
    }
}
