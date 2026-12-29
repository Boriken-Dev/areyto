//! The subtitle output of the Video provider against the contract.

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::guatiao::Map;
use areyto_api::kinds::output::{OutputAsk, OutputItem};
use areyto_api::shape::{self, Shape, StreamShape, Track};
use areyto_api::testing::mocks::MockLent;
use areyto_api::testing::suites::{self, OutputProbe};
use areyto_content_streams::testing::{Cued, Film, Said};
use areyto_content_video::CueOutput;

#[test]
fn the_subtitle_output_answers_as_the_contract_says() {
    let mut film = Film::common(45_000);
    film.said = vec![Said {
        codec: "S_TEXT/UTF8",
        cues: vec![(1_000, 2_000, "one".to_string())],
    }];
    let mut shape = Shape::new(shape::temporality::RECORDED, shape::structure::STREAM);
    shape.stream = Some(StreamShape {
        tracks: vec![Track {
            kind: shape::track::SUBTITLE.to_string(),
            format: None,
            codec: Some("subrip".to_string()),
            detail: Map::new(),
        }],
        duration_ms: Some(45_000),
        ..StreamShape::default()
    });
    let probe = OutputProbe {
        item: OutputItem {
            id: "a-film".to_string(),
            content_type: "video".to_string(),
            item_kind: "movie".to_string(),
            format: Some("video/x-matroska".to_string()),
            shape,
            facets: Map::new(),
            beside: Vec::new(),
        },
        ask: OutputAsk::default(),
        lent: MockLent::new(film.matroska()).with_step("cues", Arc::new(Cued::default())),
    };
    suites::output(&CueOutput, &[probe]).assert_ok();
}
