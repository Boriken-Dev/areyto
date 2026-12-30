//! The labeller: its preparation of a frame and its ranking everywhere; the model itself where
//! `$AREYTO_MODELS` holds it and ONNX Runtime (the `fetch` example puts both there).

extern crate alloc;

use alloc::sync::Arc;

use areyto_api::Enricher;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Status};
use areyto_api::kinds::enricher::{EnrichInput, FrameInfo, FrameList, FrameSpec, Job};
use areyto_api::shape::{self, Shape};
use areyto_api::testing::mocks::{MemoryInput, MemorySource};
use areyto_api::{ByteStream, names};
use areyto_core::registry::Providers;
use areyto_core::{DbStore, Item, LayerWrite, Store};
use areyto_enricher_labels::{
    LabelScore, Labels, LabelsConfig, SCORE_RECORD, SIDE, TOP, class_names, edge, labelled, model,
    ranked, tensor, verify_model,
};

/// A picture `width` by `height`, offered as frames scaled to the edge asked: a pattern of
/// stripes, the same at every scale. Keeps the specs it was asked for.
struct Picture {
    inner: MemoryInput,
    width: u32,
    height: u32,
    asked: Vec<u32>,
    size: (u32, u32),
}

fn source() -> MemorySource {
    MemorySource::with_files([("p.jpg", &b"a picture"[..])])
}

fn picture(source: &MemorySource, width: u32, height: u32) -> Picture {
    Picture {
        inner: source.enrich_input("p.jpg"),
        width,
        height,
        asked: Vec::new(),
        size: (0, 0),
    }
}

impl EnrichInput for Picture {
    fn record(&mut self) -> Result<Map, ProviderError> {
        self.inner.record()
    }
    fn open(&mut self, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.inner.open(offset)
    }
    fn convert(
        &mut self,
        format: &str,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        self.inner.convert(format, options)
    }
    fn frames(&mut self, spec: FrameSpec) -> Result<FrameList, ProviderError> {
        self.asked.push(spec.edge);
        let long = self.width.max(self.height);
        let scale = |n: u32| (u64::from(n) * u64::from(spec.edge) / u64::from(long)) as u32;
        self.size = (scale(self.width), scale(self.height));
        Ok(FrameList {
            frames: vec![FrameInfo {
                index: 0,
                width: self.size.0,
                height: self.size.1,
                ..FrameInfo::default()
            }],
        })
    }
    fn frame(&mut self, index: u32, dst: &mut [u8]) -> Result<i64, ProviderError> {
        assert_eq!(index, 0);
        let (w, h) = self.size;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let at = (y * w as usize + x) * 4;
                let stripe = (x * 8 / w as usize + y * 8 / h as usize).is_multiple_of(2);
                dst[at..at + 4].copy_from_slice(if stripe {
                    &[30, 120, 200, 0]
                } else {
                    &[240, 230, 220, 0]
                });
            }
        }
        Ok(i64::from(w * h * 4))
    }
    fn progress(&mut self, done: f64) -> Result<bool, ProviderError> {
        self.inner.progress(done)
    }
}

fn job(device: &str) -> Job {
    Job {
        device: device.to_string(),
        ..Job::default()
    }
}

#[test]
fn asks_frames_whose_shorter_side_is_the_models() {
    assert_eq!(edge(224, 224), SIDE);
    assert_eq!(edge(448, 224), 448);
    assert_eq!(edge(100, 300), 672);
    assert_eq!(edge(301, 200), 338, "rounded up, never under the side");
    assert_eq!(edge(1000, 1000), SIDE, "scale does not matter, shape does");
    assert_eq!(edge(4000, 100), SIDE * 4, "a panorama is capped");
    assert_eq!(edge(0, 0), SIDE);
}

#[test]
fn a_frame_becomes_the_centre_square_in_rgb_planes_normalised() {
    let plane = (SIDE * SIDE) as usize;
    // 230 wide: three columns are cut from each side. The first column kept is red.
    let (w, h) = (230u32, 224u32);
    let mut bgrx = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        let at = (y * w as usize + 3) * 4;
        bgrx[at..at + 4].copy_from_slice(&[0, 0, 255, 0]);
    }
    let input = tensor(&bgrx, w, h);
    assert_eq!(input.len(), 3 * plane);
    let red = |c: usize, x: usize| input[c * plane + x];
    assert!(
        (red(0, 0) - (1.0 - 0.485) / 0.229).abs() < 1e-5,
        "red plane first"
    );
    assert!((red(1, 0) - (0.0 - 0.456) / 0.224).abs() < 1e-5);
    assert!((red(2, 0) - (0.0 - 0.406) / 0.225).abs() < 1e-5);
    assert!(
        (red(0, 1) - (0.0 - 0.485) / 0.229).abs() < 1e-5,
        "the next column is black"
    );

    // A frame smaller than the square sits in its centre, on zeros.
    let small = tensor(&[255u8; 2 * 2 * 4], 2, 2);
    let centre = 111 * SIDE as usize + 111;
    assert!(small[centre] > 2.0 && small[centre + 2] == 0.0 && small[0] == 0.0);
}

#[test]
fn class_names_are_the_first_name_of_each_synset() {
    let names = class_names(
        "n01440764 tench, Tinca tinca\nn01443537 goldfish, Carassius auratus\n\nn15075141 toilet tissue\n",
    );
    assert_eq!(names, ["tench", "goldfish", "toilet tissue"]);
}

#[test]
fn ranks_by_softmax_highest_first_in_percent() {
    let classes: Vec<String> = (0..8).map(|i| format!("c{i}")).collect();
    let logits = [0.0, 5.0, 1.0, 4.0, -9.0, 4.0, 2.0, 0.5];
    let top = ranked(&logits, &classes);
    assert!(top.len() <= TOP);
    let names: Vec<&str> = top.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["c1", "c3", "c5", "c6", "c2"],
        "ties keep class order"
    );
    let percent: Vec<u8> = top.iter().map(|(_, c)| *c).collect();
    assert_eq!(percent, [55, 20, 20, 3, 1]);
    assert!(
        ranked(&[10.0, 0.0, 0.0], &classes[..3])
            .iter()
            .all(|(_, c)| *c >= 1),
        "nothing under 1%"
    );
}

#[test]
fn describes_its_model_and_where_it_runs() {
    let info = Labels::default().describe().unwrap();
    let model_info = info.model.expect("a model");
    assert_eq!(
        (model_info.name.as_str(), model_info.version.as_str()),
        (model::NAME, model::VERSION)
    );
    assert_eq!(model_info.licence.as_deref(), Some("Apache-2.0"));
    assert_eq!(model::VERSION, &model::SHA256[..8]);
    assert_eq!(info.input, names::input::FRAMES);
    assert_eq!(info.compute, ["cpu", "npu", "gpu"]);
    assert!(!info.sends_content);
}

#[test]
fn a_device_it_does_not_run_on_is_a_bad_value() {
    let source = source();
    let (width, height) = (224, 224);
    for device in ["tpu:0", "npu:x"] {
        let error = Labels::default()
            .enrich(job(device), &mut picture(&source, width, height))
            .unwrap_err();
        assert_eq!(error.status, Status::GUATIAO_ERR_BAD_VALUE, "{device}");
    }
}

#[test]
fn asking_for_an_npu_where_there_is_none_fails_with_the_reason() {
    let source = source();
    let (width, height) = (224, 224);
    let error = Labels::default()
        .enrich(job("npu:0"), &mut picture(&source, width, height))
        .unwrap_err();
    assert_eq!(
        error.status,
        Status::GUATIAO_ERR_UNSUPPORTED,
        "{}",
        error.message()
    );
    let message = error.message();
    assert!(message.starts_with("npu:0 is not available: "), "{message}");
    let reason = if cfg!(labels_ready) {
        "has no QNNExecutionProvider"
    } else {
        "could not be loaded"
    };
    assert!(message.contains(reason), "the provider's reason: {message}");
}

#[test]
fn a_model_that_is_not_the_pinned_one_is_refused() {
    let path = std::env::temp_dir().join(format!(
        "areyto-labels-not-a-model-{}.onnx",
        std::process::id()
    ));
    std::fs::write(&path, b"not the model").unwrap();
    let error = verify_model(&path).unwrap_err();
    let _ = std::fs::remove_file(&path);
    assert_eq!(error.status, Status::GUATIAO_ERR_REFUSED);
    assert!(
        error.message().contains("is not mobilenetv2-12@c0c3f76d"),
        "{}",
        error.message()
    );
}

#[test]
#[cfg_attr(
    not(labels_ready),
    ignore = "needs the model and ONNX Runtime in $AREYTO_MODELS: cargo run -p areyto-enricher-labels --example fetch"
)]
fn passes_the_enricher_suite() {
    let source = source();
    let (width, height) = (320, 240);
    areyto_api::testing::suites::enricher(&Labels::default(), &mut picture(&source, width, height))
        .assert_ok();
}

#[test]
#[cfg_attr(
    not(labels_ready),
    ignore = "needs the model and ONNX Runtime in $AREYTO_MODELS: cargo run -p areyto-enricher-labels --example fetch"
)]
fn labels_a_generated_picture_with_sorted_confidences_and_the_model() {
    let source = source();
    let (width, height) = (448, 224);
    let mut picture = picture(&source, width, height);
    let found = Labels::default()
        .enrich(job("cpu"), &mut picture)
        .expect("labels");
    assert_eq!(
        picture.asked,
        [SIDE, 448],
        "asked again so the shorter side is {SIDE}"
    );
    assert!(!found.facets.is_empty() && found.facets.len() <= TOP);
    let mut last = 101u8;
    for value in &found.facets {
        assert_eq!(value.facet, "labels");
        let confidence = value.confidence.expect("a confidence");
        assert!(
            confidence <= 100 && confidence <= last,
            "sorted, highest first"
        );
        last = confidence;
        assert_eq!(value.model.as_deref(), Some("mobilenetv2-12@c0c3f76d"));
        assert_eq!(value.source, "enricher:labels");
        assert!(!String::from_value(&value.value).unwrap().is_empty());
    }
}

#[test]
fn the_enricher_declares_the_score_table_keyed_by_label() {
    let info = Labels::default().describe().unwrap();
    let names: Vec<&str> = info.records.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(names, [SCORE_RECORD]);
    let decl = &info.records[0];
    assert_eq!(decl.key, ["label"], "one row a label of a picture");
    assert_eq!(decl.version, 1);
}

#[test]
fn each_label_is_a_value_and_a_score_row_a_name_held_twice_once() {
    let found = labelled(vec![
        ("crane".to_string(), 40),
        ("seashore".to_string(), 30),
        ("crane".to_string(), 20),
    ])
    .expect("labels");
    let values: Vec<(String, Option<u8>)> = found
        .facets
        .iter()
        .map(|v| (String::from_value(&v.value).unwrap(), v.confidence))
        .collect();
    assert_eq!(
        values,
        [
            ("crane".to_string(), Some(40)),
            ("seashore".to_string(), Some(30))
        ]
    );
    assert!(
        found.facets.iter().all(|v| v.source == "enricher:labels"
            && v.model.as_deref() == Some("mobilenetv2-12@c0c3f76d"))
    );
    assert_eq!(found.own.len(), 1);
    assert_eq!(found.own[0].record, SCORE_RECORD);
    assert_eq!(
        found.own[0].read::<LabelScore>().expect("rows"),
        [
            LabelScore {
                label: "crane".to_string(),
                score: 40
            },
            LabelScore {
                label: "seashore".to_string(),
                score: 30
            }
        ]
    );
}

#[test]
fn a_pictures_scores_read_back_from_the_table_each_label_a_value_once() {
    let mut providers = Providers::default();
    providers
        .add_enricher(Arc::new(Labels::default()))
        .expect("the enricher");
    let mut store = DbStore::in_memory(areyto_core::Settings::default()).expect("a store");
    // As a server does once its providers are loaded.
    areyto_core::records::register(&mut store, &providers).expect("the tables");
    let table = store
        .record_tables()
        .expect("the registry")
        .into_iter()
        .find(|t| t.name == "areyto:enricher:labels/score")
        .expect("the score table");
    assert_eq!(
        (table.layer.as_str(), table.key.as_slice()),
        ("enricher:labels", ["label".to_string()].as_slice())
    );
    let photo = Item::new(
        "photos:disk:fox.jpg",
        "pictures",
        "photo",
        Shape::new(shape::temporality::STATIC, shape::structure::SINGLE),
    );
    store.put_item(&photo).expect("the photo");
    let write = LayerWrite {
        record: None,
        layer: labelled(vec![
            ("tabby".to_string(), 70),
            ("seashore".to_string(), 12),
        ])
        .expect("labels"),
        parts: None,
    };
    let (_, notices) = store
        .write_record(&photo.id, "enricher:labels", &write)
        .expect("written");
    assert!(notices.is_empty(), "{notices:?}");
    let record = store
        .record(&photo.id, "enricher:labels")
        .expect("a read")
        .expect("the enricher's rows");
    assert!(record.fields.is_empty());
    let mut rows = record
        .own
        .iter()
        .find(|o| o.record == SCORE_RECORD)
        .expect("the score rows")
        .read::<LabelScore>()
        .expect("score rows");
    rows.sort_by(|a, b| a.label.cmp(&b.label));
    assert_eq!(
        rows,
        [
            LabelScore {
                label: "seashore".to_string(),
                score: 12
            },
            LabelScore {
                label: "tabby".to_string(),
                score: 70
            }
        ]
    );
    let mut values: Vec<String> = store
        .values(&photo.id)
        .expect("values")
        .into_iter()
        .filter(|v| v.source == "enricher:labels")
        .map(|v| format!("{}={}", v.facet, v.value).replace('"', ""))
        .collect();
    values.sort();
    assert_eq!(
        values,
        ["labels=seashore", "labels=tabby"],
        "each label one value; its score only in the table"
    );
}

#[test]
fn the_models_folder_is_a_setting() {
    let labels = Labels::try_from(LabelsConfig {
        models: Some("the/models".to_string()),
    })
    .expect("set up");
    assert!(format!("{labels:?}").contains("the/models"));
}
