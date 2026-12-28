//! The planner, by table: an item, what a client takes, the engines at hand, and the ways that come out.

use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::models::{Cost, Device};

fn device(id: &str, kind: &str, encodes: &[&str]) -> Device {
    Device {
        id: id.to_string(),
        name: id.to_string(),
        kind: kind.to_string(),
        decodes: encodes.iter().map(|codec| codec.to_string()).collect(),
        encodes: encodes.iter().map(|codec| codec.to_string()).collect(),
        at_once: None,
    }
}

fn ability(from: &str, to: &str, lossless: bool, cpu: f32) -> Ability {
    Ability {
        from: from.to_string(),
        to: to.to_string(),
        limits: if lossless {
            Vec::new()
        } else {
            limits::WELL_KNOWN
                .iter()
                .map(|name| name.to_string())
                .collect()
        },
        options: None,
        seek: crate::seek::BY_INPUT.to_string(),
        streaming: true,
        lossless,
        devices: if lossless {
            Vec::new()
        } else {
            vec![
                device(
                    "software",
                    device_kind::SOFTWARE,
                    &["h264", "hevc", "aac", "ac3"],
                ),
                device("gpu:0", device_kind::HARDWARE, &["h264", "hevc"]),
            ]
        },
        cost: Cost {
            cpu,
            ratio: 1.0,
            latency_ms: 0,
        },
    }
}

/// An engine of picture and sound: repackages into a transport stream and an MP4, and converts into either.
fn streams() -> Abilities {
    Abilities {
        engine: "streams".to_string(),
        abilities: vec![
            ability("video/*", "video/mp2t", true, 0.1),
            ability("video/*", "video/mp4", true, 0.1),
            ability(
                "video/*",
                "video/mp2t; codecs=\"avc1,hvc1,mp4a.40.2,ac-3\"",
                false,
                1.0,
            ),
            ability(
                "video/*",
                "video/mp4; codecs=\"avc1,hvc1,mp4a.40.2\"",
                false,
                1.0,
            ),
            ability("audio/*", "audio/aac", false, 0.3),
        ],
        failed: Vec::new(),
        why: None,
    }
}

/// An engine of still pictures: any into a grey one, held to a size, and its own limit of pages.
fn pictures() -> Abilities {
    Abilities {
        engine: "pictures".to_string(),
        abilities: vec![Ability {
            from: "image/*".to_string(),
            to: "image/x-portable-graymap".to_string(),
            limits: vec![
                limits::MAX_WIDTH.to_string(),
                limits::MAX_HEIGHT.to_string(),
                limits::MAX_EDGE.to_string(),
                "max_pages".to_string(),
            ],
            options: None,
            seek: crate::seek::NONE.to_string(),
            streaming: false,
            lossless: false,
            devices: Vec::new(),
            cost: Cost {
                cpu: 0.2,
                ratio: 1.0,
                latency_ms: 0,
            },
        }],
        failed: Vec::new(),
        why: None,
    }
}

fn item(format: &str, properties: &[(&str, u64)]) -> Media {
    Media {
        format: format.to_string(),
        properties: properties
            .iter()
            .map(|(name, value)| (name.to_string(), *value))
            .collect(),
    }
}

fn accept(format: &str, limits: &[(&str, u64)]) -> Accept {
    Accept {
        format: format.to_string(),
        limits: limits
            .iter()
            .map(|(name, value)| (name.to_string(), *value))
            .collect(),
    }
}

fn asked(input: Media, accepts: Vec<Accept>) -> Request {
    Request {
        input,
        accepts,
        limits: Limits::new(),
        engines: vec![streams(), pictures()],
    }
}

/// Each way as a line: `route accepted? device: changes => output`.
fn lines(ways: &[Way]) -> Vec<String> {
    ways.iter()
        .map(|way| {
            let taken = if way.accepted { "+" } else { "-" };
            let on = way.device.clone().unwrap_or_default();
            format!("{taken}{} [{on}] => {}", describe(way), way.output.format)
        })
        .collect()
}

const BROADCAST: &str = "video/mp2t; codecs=\"mp4v.61,ac-3\"";
const H264_AAC_TS: &str = "video/mp2t; codecs=\"avc1,mp4a.40.2\"";
const H264_AAC_MP4: &str = "video/mp4; codecs=\"avc1,mp4a.40.2\"";
const H264_AAC_MKV: &str = "video/x-matroska; codecs=\"avc1.640028,mp4a.40.2\"";

#[test]
fn an_item_the_client_takes_as_it_is_is_the_original_first_and_alone() {
    let ways = plan(&asked(
        item(
            H264_AAC_TS,
            &[(property::HEIGHT, 1080), (property::WIDTH, 1920)],
        ),
        vec![accept(H264_AAC_TS, &[])],
    ))
    .expect("a plan");
    assert_eq!(lines(&ways), [format!("+original [] => {H264_AAC_TS}")]);
    assert!(ways[0].spec.is_none() && ways[0].lossless);
}

#[test]
fn a_limit_the_original_already_meets_changes_nothing() {
    let ways = plan(&asked(
        item(
            H264_AAC_TS,
            &[
                (property::HEIGHT, 720),
                (property::WIDTH, 1280),
                (property::RATE_KBPS, 3000),
            ],
        ),
        vec![accept(
            H264_AAC_TS,
            &[(limits::MAX_HEIGHT, 1080), (limits::MAX_RATE_KBPS, 4000)],
        )],
    ))
    .expect("a plan");
    assert_eq!(ways[0].route, route::ORIGINAL);
    assert!(ways[0].accepted);
    assert_eq!(ways.len(), 1, "{:?}", lines(&ways));
}

#[test]
fn another_container_is_a_repackaging_and_the_original_is_still_offered() {
    let ways = plan(&asked(
        item(H264_AAC_MKV, &[]),
        vec![accept(H264_AAC_TS, &[])],
    ))
    .expect("a plan");
    let lines = lines(&ways);
    assert_eq!(
        lines[0],
        "+container: format video/x-matroska -> video/mp2t [] => video/mp2t; codecs=\"avc1,mp4a.40.2\""
    );
    // The original comes last, marked as not taken, for a client that asks for it anyway.
    assert_eq!(
        lines.last().map(String::as_str),
        Some(format!("-original [] => {H264_AAC_MKV}").as_str())
    );
    let spec = ways[0].spec.as_ref().expect("a repackaging is opened");
    assert!(spec.limits.is_empty(), "only the differences: {spec:?}");
    assert_eq!(ways[0].engine, Some(0));
    assert_eq!(ways[0].ability, Some(0), "the cheaper repackager first");
}

#[test]
fn a_broadcast_is_converted_track_by_track_with_its_limits_named_one_by_one() {
    let ways = plan(&asked(
        item(
            BROADCAST,
            &[
                (property::WIDTH, 1920),
                (property::HEIGHT, 1080),
                (property::INTERLACED, 1),
            ],
        ),
        vec![accept(H264_AAC_TS, &[(limits::MAX_HEIGHT, 720)])],
    ))
    .expect("a plan");
    let first = &ways[0];
    assert_eq!(
        describe(first),
        "converted: picture mpeg2video -> h264, sound ac3 -> aac, max_height 1080 -> 720, deinterlace"
    );
    // Hardware over software for the same output.
    assert_eq!(first.device.as_deref(), Some("gpu:0"));
    assert!(first.hardware && !first.lossless);
    assert_eq!(ways[1].device.as_deref(), Some("software"));
    assert_eq!(ways[1].output, first.output);
    assert_eq!(first.output.format, H264_AAC_TS);
    assert_eq!(first.output.properties.get(property::HEIGHT), Some(720));
    assert_eq!(first.output.properties.get(property::WIDTH), Some(1280));
    assert_eq!(first.output.properties.get(property::INTERLACED), Some(0));
    let spec = first.spec.as_ref().expect("a conversion is opened");
    assert_eq!(spec.limits, Limits::new().with(limits::MAX_HEIGHT, 720));
    assert_eq!(spec.device.as_deref(), Some("gpu:0"));
    let stream = spec.stream.as_ref().expect("a stream says its detail");
    assert_eq!(stream.deinterlace, Some(true));
    assert_eq!(stream.input.interlaced, Some(true));
    // The original is there, not taken.
    let original = ways.last().expect("the original");
    assert_eq!(
        (original.route.as_str(), original.accepted),
        (route::ORIGINAL, false)
    );
}

#[test]
fn a_limit_on_what_the_item_does_not_declare_is_enforced() {
    let ways = plan(&asked(
        item(H264_AAC_TS, &[]),
        vec![accept(H264_AAC_TS, &[(limits::MAX_HEIGHT, 720)])],
    ))
    .expect("a plan");
    assert_eq!(ways[0].route, route::CONVERTED);
    assert_eq!(describe(&ways[0]), "converted: max_height -> 720");
    assert!(!ways.last().expect("the original").accepted);
}

#[test]
fn a_limit_on_a_medium_the_item_has_not_got_does_not_apply() {
    let ways = plan(&asked(
        item("audio/mpeg", &[(property::CHANNELS, 2)]),
        vec![accept(
            "audio/mpeg",
            &[(limits::MAX_WIDTH, 640), (limits::MAX_CHANNELS, 2)],
        )],
    ))
    .expect("a plan");
    assert_eq!(lines(&ways), ["+original [] => audio/mpeg"]);
}

#[test]
fn sound_held_to_two_channels_is_mixed_down_as_stated() {
    let ways = plan(&asked(
        item(
            "audio/mp4; codecs=\"mp4a.40.2\"",
            &[(property::CHANNELS, 6)],
        ),
        vec![accept("audio/aac", &[(limits::MAX_CHANNELS, 2)])],
    ))
    .expect("a plan");
    let way = &ways[0];
    assert_eq!(way.route, route::CONVERTED, "{:?}", lines(&ways));
    let stream = way
        .spec
        .as_ref()
        .and_then(|spec| spec.stream.as_ref())
        .expect("a stream");
    assert_eq!(stream.downmix.as_deref(), Some(crate::downmix::STEREO));
    assert_eq!(way.output.properties.get(property::CHANNELS), Some(2));
}

#[test]
fn the_clients_liking_orders_ways_that_change_as_much() {
    let ways = plan(&asked(
        item(H264_AAC_MKV, &[]),
        vec![accept(H264_AAC_MP4, &[]), accept(H264_AAC_TS, &[])],
    ))
    .expect("a plan");
    let essences: Vec<String> = ways
        .iter()
        .filter(|way| way.route == route::CONTAINER)
        .map(|way| {
            Format::parse(&way.output.format)
                .expect("a format")
                .essence()
                .to_string()
        })
        .collect();
    assert_eq!(essences.first().map(String::as_str), Some("video/mp4"));
    assert!(essences.iter().any(|essence| essence == "video/mp2t"));
}

#[test]
fn an_original_the_client_takes_comes_before_any_change_whatever_its_liking() {
    let ways = plan(&asked(
        item(H264_AAC_TS, &[]),
        vec![accept(H264_AAC_MP4, &[]), accept(H264_AAC_TS, &[])],
    ))
    .expect("a plan");
    assert_eq!(ways[0].route, route::ORIGINAL);
    assert!(ways[0].accepted);
    assert_eq!(ways[1].route, route::CONTAINER);
}

#[test]
fn a_picture_is_planned_like_a_film_with_its_own_engine_and_limits() {
    let ways = plan(&asked(
        item(
            "image/x-portable-pixmap",
            &[(property::WIDTH, 4000), (property::HEIGHT, 3000)],
        ),
        vec![accept("image/*", &[(limits::MAX_EDGE, 1000)])],
    ))
    .expect("a plan");
    let lines = lines(&ways);
    assert_eq!(
        lines,
        [
            "+converted: format image/x-portable-pixmap -> image/x-portable-graymap, max_edge 4000 -> 1000 [] => \
             image/x-portable-graymap",
            "-original [] => image/x-portable-pixmap",
        ]
    );
    assert_eq!(ways[0].engine, Some(1));
    assert_eq!(ways[0].output.properties.get(property::WIDTH), Some(1000));
    assert_eq!(ways[0].output.properties.get(property::HEIGHT), Some(750));
    assert!(
        ways[0]
            .spec
            .as_ref()
            .is_some_and(|spec| spec.stream.is_none())
    );
}

#[test]
fn a_limit_nobody_knows_is_refused_by_name_and_one_an_engine_holds_is_planned() {
    let unknown = plan(&asked(
        item(H264_AAC_TS, &[]),
        vec![accept(H264_AAC_TS, &[("max_loudness", 3)])],
    ));
    assert_eq!(
        unknown,
        Err(PlanError::UnknownLimit("max_loudness".to_string()))
    );
    assert_eq!(
        unknown.expect_err("refused").to_string(),
        "no output here can be held to the limit `max_loudness`"
    );
    let held = plan(&asked(
        item("image/png", &[("pages", 40)]),
        vec![accept("image/*", &[("max_pages", 10)])],
    ))
    .expect("a limit an engine holds");
    assert_eq!(
        describe(&held[0]),
        "converted: format image/png -> image/x-portable-graymap, max_pages 40 -> 10"
    );
}

#[test]
fn a_format_that_does_not_read_is_refused_with_its_place() {
    assert_eq!(
        plan(&asked(item("video", &[]), Vec::new())),
        Err(PlanError::InputFormat)
    );
    assert_eq!(
        plan(&asked(
            item(H264_AAC_TS, &[]),
            vec![accept(H264_AAC_TS, &[]), accept("mp4", &[])]
        )),
        Err(PlanError::AcceptedFormat(1))
    );
}

#[test]
fn with_no_engine_at_hand_the_original_is_all_there_is() {
    let mut request = asked(item(BROADCAST, &[]), vec![accept(H264_AAC_TS, &[])]);
    request.engines.clear();
    let ways = plan(&request).expect("a plan");
    assert_eq!(lines(&ways), [format!("-original [] => {BROADCAST}")]);
    assert_eq!(first_conversion(&ways), None);
}

#[test]
fn the_limits_asked_besides_the_clients_hold_too_at_the_tighter_value() {
    let mut request = asked(
        item(
            H264_AAC_TS,
            &[(property::HEIGHT, 1080), (property::WIDTH, 1920)],
        ),
        vec![accept(H264_AAC_TS, &[(limits::MAX_HEIGHT, 720)])],
    );
    request.limits = Limits::new().with(limits::MAX_HEIGHT, 480);
    let ways = plan(&request).expect("a plan");
    assert_eq!(describe(&ways[0]), "converted: max_height 1080 -> 480");
    assert_eq!(ways[0].output.properties.get(property::WIDTH), Some(852));
}

#[test]
fn a_rate_held_lower_than_the_items_is_one_change() {
    let ways = plan(&asked(
        item(H264_AAC_TS, &[(property::RATE_KBPS, 8000)]),
        vec![accept(H264_AAC_TS, &[(limits::MAX_RATE_KBPS, 3000)])],
    ))
    .expect("a plan");
    assert_eq!(describe(&ways[0]), "converted: max_rate_kbps 8000 -> 3000");
    assert_eq!(
        ways[0].output.properties.get(property::RATE_KBPS),
        Some(3000)
    );
}

#[test]
fn an_item_whose_container_is_not_known_is_converted_into_one_that_is_named() {
    for (from, to) in [
        ("video/*", "video/mp4; codecs=\"avc1,mp4a.40.2\""),
        ("audio/*", "audio/aac"),
    ] {
        let ways = plan(&asked(item(from, &[]), vec![accept(to, &[])])).expect("a plan");
        let way = &ways[0];
        assert_eq!(way.route, route::CONVERTED, "{from}");
        let spec = way.spec.as_ref().expect("a conversion");
        assert_eq!(spec.from, from);
        assert!(!spec.to.contains('*'), "{}", spec.to);
    }
}
