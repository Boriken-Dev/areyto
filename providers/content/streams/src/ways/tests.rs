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
fn an_end_too_short_for_a_picture_is_counted_in_the_segment_before() {
    for (duration_ms, count, last_ms) in [
        (20_000, 10, 2_000),
        (20_005, 10, 2_005),
        (20_039, 10, 2_039),
        (20_040, 11, 40),
        // Nothing comes before it, so it is listed as it is.
        (5, 1, 5),
    ] {
        let segments = on_the_grid(duration_ms);
        assert_eq!(segments.len(), count, "{duration_ms} ms");
        assert_eq!(
            segments.last().map(|s| s.1),
            Some(last_ms),
            "{duration_ms} ms"
        );
        assert_eq!(segments.iter().map(|s| s.1).sum::<u64>(), duration_ms);
    }
}

#[test]
fn a_playlist_of_sizes_is_named_one_way() {
    for (file, most) in [("sizes", None), ("sizes-720", Some(720))] {
        assert_eq!(sizes_of(file), Some(most));
        assert_eq!(sizes_key(most), file);
    }
    for file in [
        "index",
        "one",
        "sizes-",
        "sizes-0720",
        "sizes-+720",
        "sizes720",
        "sizes-720p",
        "sizes-99999999999",
    ] {
        assert_eq!(sizes_of(file), None, "{file}");
    }
}

#[test]
fn hardware_counts_where_it_encodes_h264_and_the_settings_let_it() {
    let engine = |kind: &str, encodes: &str| Abilities {
        abilities: vec![cibucan_media::Ability {
            devices: vec![cibucan_media::Device {
                id: "card".to_string(),
                kind: kind.to_string(),
                encodes: vec![encodes.to_string()],
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let card = [engine(device_kind::HARDWARE, codec::H264)];
    assert!(on_hardware(&card, None));
    assert!(on_hardware(&card, Some("card")));
    assert!(!on_hardware(&card, Some("software")));
    assert!(!on_hardware(
        &[engine(device_kind::HARDWARE, codec::HEVC)],
        None
    ));
    assert!(!on_hardware(
        &[engine(device_kind::SOFTWARE, codec::H264)],
        None
    ));
    assert!(!on_hardware(&[], None));
}
