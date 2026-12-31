//! Labels for a picture from a small ImageNet classifier run locally: MobileNetV2 on ONNX Runtime,
//! on the CPU by default, or on the NPU or GPU the job's compute profile names.
//!
//! [`Labels`] is the enricher. The model is fetched once into `$AREYTO_MODELS` by the crate's
//! `fetch` example, which checks its SHA-256; nothing of it is in the repository. ONNX Runtime is
//! loaded when the first job runs, from `$ORT_DYLIB_PATH`, the copy the example fetched, or the
//! system's library: it is never linked or downloaded at build time.

#![forbid(unsafe_code)]

pub mod paths;

extern crate alloc;

use alloc::collections::BTreeMap;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use areyto_api::facets::FacetValue;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::enricher::{
    Applies, EnrichInput, Enricher, EnricherInfo, Enrichment, Job, ModelInfo,
};
use areyto_api::models::{OwnRows, RecordDecl};
use areyto_api::{error, formats, names};
use image::codecs::jpeg::JpegDecoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder};
use ort::environment::Environment;
use ort::ep::{self, ExecutionProvider, ExecutionProviderDispatch};
use ort::session::Session;
use ort::value::Tensor;
use sha2::{Digest, Sha256};

/// The enricher's id.
pub const ID: &str = "labels";

/// The side of the square the model sees, in pixels.
pub const SIDE: u32 = 224;

/// The most of a picture read.
const MOST_BYTES: u64 = 16 * 1024 * 1024;

/// The most labels a picture gets.
pub const TOP: usize = 5;

/// The facets it fills.
pub mod facet {
    /// What the picture shows, by the model's classes: `tabby`, `seashore`.
    pub const LABELS: &str = "labels";
}

/// The name of the enricher's own table, one [`LabelScore`] row per label of a picture.
pub const SCORE_RECORD: &str = "score";

/// How sure the model is of one label of a picture: a row of the enricher's table, keyed by the picture
/// and the label, which is also the picture's `labels` facet value.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct LabelScore {
    /// The class name, as the `labels` facet holds it.
    pub label: String,
    /// The model's probability for it, a percentage from 1 to 100.
    pub score: u8,
}

impl LabelScore {
    /// The declaration of the table, as the enricher's `describe` gives it.
    pub fn declaration() -> Result<RecordDecl, ProviderError> {
        let decl = RecordDecl::of::<LabelScore>(SCORE_RECORD)
            .map_err(|e| error::bad_value(&format!("the score table: {e:?}")))?;
        Ok(decl.title("Label scores").key(&["label"]))
    }
}

/// What a picture ranked as `ranked` (from [`ranked`]) is answered as: each label a `labels` value with its
/// confidence, source `enricher:labels` and the model, and a [`LabelScore`] row. A name the class list
/// holds twice (ImageNet's `crane`, the bird and the machine) is one label, at its higher score.
///
/// # Errors
///
/// `bad_value` when a row cannot be written, which does not happen for these rows.
pub fn labelled(ranked: Vec<(String, u8)>) -> Result<Enrichment, ProviderError> {
    let mut scores: Vec<LabelScore> = Vec::new();
    for (label, score) in ranked {
        match scores.iter_mut().find(|s| s.label == label) {
            Some(seen) => seen.score = seen.score.max(score),
            None => scores.push(LabelScore { label, score }),
        }
    }
    let source = names::source::of(names::source::ENRICHER, ID);
    let facets = scores
        .iter()
        .map(|s| FacetValue {
            facet: facet::LABELS.to_string(),
            value: Value::from(s.label.as_str()),
            confidence: Some(s.score),
            source: source.clone(),
            model: Some(format!("{}@{}", model::NAME, model::VERSION)),
            ..FacetValue::default()
        })
        .collect();
    let own = OwnRows::of(SCORE_RECORD, &scores)
        .map_err(|e| error::bad_value(&format!("score rows: {e:?}")))?;
    Ok(Enrichment {
        facets,
        own: vec![own],
        ..Enrichment::default()
    })
}

/// The model, pinned: MobileNetV2 from the ONNX model zoo, and its ImageNet class names.
pub mod model {
    /// Its name.
    pub const NAME: &str = "mobilenetv2-12";
    /// Its version: the first eight hex digits of its SHA-256.
    pub const VERSION: &str = "c0c3f76d";
    /// Its licence, as the model zoo states it.
    pub const LICENCE: &str = "Apache-2.0";
    /// Where it is fetched from.
    pub const URL: &str = "https://media.githubusercontent.com/media/onnx/models/c5cae0f1942c8d7727372c7b1f6b485aa39e4421/validated/vision/classification/mobilenet/model/mobilenetv2-12.onnx";
    /// Its SHA-256.
    pub const SHA256: &str = "c0c3f76d93fa3fd6580652a45618618a220fced18babf65774ed169de0432ad5";
    /// Its size in bytes.
    pub const SIZE: u64 = 13_964_571;
    /// Where its class names are fetched from.
    pub const LABELS_URL: &str = "https://raw.githubusercontent.com/onnx/models/c5cae0f1942c8d7727372c7b1f6b485aa39e4421/validated/vision/classification/synset.txt";
    /// The class names' SHA-256.
    pub const LABELS_SHA256: &str =
        "acf75ef0abe89694b19056e0796401068b459c457baa30335f240c7692857355";
    /// The class names' size in bytes.
    pub const LABELS_SIZE: u64 = 31_675;
    /// How many classes it tells apart.
    pub const CLASSES: usize = 1000;
}

/// The ImageNet mean and standard deviation of each channel, red first, that the model was
/// trained on.
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// The longer side a picture `width` by `height` is scaled to, so its shorter side is [`SIDE`]. A panorama past four
/// to one is scaled to four times `SIDE` and cropped.
pub fn edge(width: u32, height: u32) -> u32 {
    let (long, short) = (width.max(height), width.min(height).max(1));
    let edge = (u64::from(SIDE) * u64::from(long)).div_ceil(u64::from(short));
    edge.clamp(u64::from(SIDE), u64::from(SIDE) * 4) as u32
}

/// RGB rows, top down, as the model's input: the centre `SIDE` square, a plane a channel, each value normalised by the
/// ImageNet mean and deviation. A picture smaller than the square sits in its centre on the mean, which normalises to
/// zero.
pub fn tensor(rgb: &[u8], width: u32, height: u32) -> Vec<f32> {
    let side = SIDE as usize;
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0f32; 3 * side * side];
    let (cw, ch) = (w.min(side), h.min(side));
    let (sx, sy) = ((w - cw) / 2, (h - ch) / 2);
    let (dx, dy) = ((side - cw) / 2, (side - ch) / 2);
    for y in 0..ch {
        for x in 0..cw {
            let at = ((sy + y) * w + sx + x) * 3;
            let Some(px) = rgb.get(at..at + 3) else {
                continue;
            };
            let to = (dy + y) * side + dx + x;
            for (c, byte) in px.iter().enumerate() {
                out[c * side * side + to] = (f32::from(*byte) / 255.0 - MEAN[c]) / STD[c];
            }
        }
    }
    out
}

/// The item's picture as the model's input: asked as a JPEG, turned as it says it is held, scaled by [`edge`] and cut
/// by [`tensor`].
///
/// # Errors
///
/// What the input answers (`not_found` when nothing gives the item as a JPEG), or `bad_value` for bytes that are none.
pub fn picture(input: &mut dyn EnrichInput) -> Result<Vec<f32>, ProviderError> {
    let mut options = Map::new();
    // The longer side of the widest picture the model is shown.
    options.set("limit.max_edge", Value::from(SIDE * 4));
    let mut form = input.convert(formats::JPEG, options)?;
    let mut bytes = Vec::new();
    areyto_kit::Reader::new(&mut *form)
        .take(MOST_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|e| areyto_kit::from_io(&e))?;
    let broken = |e: image::ImageError| error::bad_value(&format!("the item's picture: {e}"));
    let mut decoder = JpegDecoder::new(Cursor::new(bytes)).map_err(broken)?;
    let turned = decoder.orientation().map_err(broken)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(broken)?;
    picture.apply_orientation(turned);
    let (width, height) = (picture.width(), picture.height());
    let to = edge(width, height);
    let scaled = picture.resize(to, to, FilterType::Triangle).to_rgb8();
    Ok(tensor(scaled.as_raw(), scaled.width(), scaled.height()))
}

/// Class names from the model's synset file, one a line: the first name of each
/// (`n01440764 tench, Tinca tinca` is `tench`).
pub fn class_names(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let names = line.split_once(' ').map_or(line, |(_, rest)| rest);
            names.split(',').next().unwrap_or(names).trim().to_string()
        })
        .collect()
}

/// The classes most likely, by softmax over `logits`: at most [`TOP`], each with its confidence
/// in percent, highest first, and none under 1%.
pub fn ranked(logits: &[f32], classes: &[String]) -> Vec<(String, u8)> {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exp: Vec<f32> = logits.iter().map(|l| (l - max).exp()).collect();
    let sum: f32 = exp.iter().sum();
    let mut order: Vec<usize> = (0..exp.len().min(classes.len())).collect();
    order.sort_by(|a, b| exp[*b].total_cmp(&exp[*a]).then(a.cmp(b)));
    order
        .into_iter()
        .take(TOP)
        .map(|i| (classes[i].clone(), (exp[i] / sum * 100.0).round() as u8))
        .filter(|(_, confidence)| *confidence >= 1)
        .collect()
}

/// Where a job runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    Cpu,
    Npu(i32),
    Gpu(i32),
}

fn device(text: &str) -> Result<Device, ProviderError> {
    let (kind, index) = text.split_once(':').unwrap_or((text, "0"));
    let index: i32 = index
        .parse()
        .map_err(|_| error::bad_value(&format!("not a device: `{text}`")))?;
    match kind {
        "" | names::compute::CPU => Ok(Device::Cpu),
        names::compute::NPU => Ok(Device::Npu(index)),
        names::compute::GPU => Ok(Device::Gpu(index)),
        _ => Err(error::bad_value(&format!(
            "not a device this enricher runs on: `{text}`; it runs on cpu, npu or gpu"
        ))),
    }
}

/// The execution provider for a device, and whether the loaded runtime has it.
fn provider(
    device: Device,
) -> Result<Option<(ExecutionProviderDispatch, &'static str, bool)>, ort::Error> {
    fn with<E: ExecutionProvider>(
        dispatch: ExecutionProviderDispatch,
    ) -> Result<Option<(ExecutionProviderDispatch, &'static str, bool)>, ort::Error> {
        Ok(Some((
            dispatch.error_on_failure(),
            E::NAME,
            E::is_available()?,
        )))
    }
    match device {
        Device::Cpu => Ok(None),
        Device::Npu(index) => {
            let backend = if cfg!(windows) {
                "QnnHtp.dll"
            } else {
                "libQnnHtp.so"
            };
            with::<ep::QNN>(
                ep::QNN::default()
                    .with_backend_path(backend)
                    .with_device_id(index)
                    .build(),
            )
        }
        Device::Gpu(index) if cfg!(windows) => {
            with::<ep::DirectML>(ep::DirectML::default().with_device_id(index).build())
        }
        Device::Gpu(index) => with::<ep::CUDA>(ep::CUDA::default().with_device_id(index).build()),
    }
}

/// ONNX Runtime, once loaded, and a session per device.
struct Runtime {
    environment: Environment,
    library: PathBuf,
    classes: Vec<String>,
    /// By the model's file and the device.
    sessions: BTreeMap<(PathBuf, String), Session>,
}

/// One environment per process, as ONNX Runtime allows; a failed load is tried again by the next
/// job, so fetching the runtime needs no restart.
static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);

fn runtime() -> MutexGuard<'static, Option<Runtime>> {
    RUNTIME.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load(library: &Path) -> Result<Environment, String> {
    ort::init_from(library)
        .map_err(|e| e.to_string())?
        .with_name("areyto-labels")
        .build()
        .map_err(|e| e.to_string())
}

fn fetch_hint() -> String {
    format!(
        "set {} and run `cargo run -p areyto-enricher-labels --example fetch`",
        paths::MODELS_ENV
    )
}

/// The runtime, loaded if it was not, with the device checked against it.
fn ready<'a>(
    state: &'a mut Option<Runtime>,
    text: &str,
    device: Device,
) -> Result<&'a mut Runtime, ProviderError> {
    if state.is_none() {
        let library = paths::runtime_library(std::env::consts::OS);
        let environment = load(&library).map_err(|e| {
            error::unsupported(&format!(
                "{text} is not available: ONNX Runtime could not be loaded ({e}); set {} or {}",
                paths::RUNTIME_ENV,
                fetch_hint()
            ))
        })?;
        *state = Some(Runtime {
            environment,
            library,
            classes: Vec::new(),
            sessions: BTreeMap::new(),
        });
    }
    let runtime = state.as_mut().expect("loaded above");
    if let Some((_, name, false)) = provider(device).map_err(|e| error::internal(&e.to_string()))? {
        return Err(error::unsupported(&format!(
            "{text} is not available: the ONNX Runtime at {} has no {name}",
            runtime.library.display()
        )));
    }
    Ok(runtime)
}

/// Checks that the file at `path` is the pinned model, by its SHA-256: `refused` naming the
/// digest found when it is not.
pub fn verify_model(path: &Path) -> Result<(), ProviderError> {
    let file = File::open(path).map_err(|e| areyto_kit::from_io(&e))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut std::io::BufReader::new(file), &mut hasher)
        .map_err(|e| areyto_kit::from_io(&e))?;
    let digest = areyto_kit::hex(&hasher.finalize());
    if digest != model::SHA256 {
        return Err(error::refused(&format!(
            "the model at {} is not {}@{}: its SHA-256 is {digest}; {}",
            path.display(),
            model::NAME,
            model::VERSION,
            fetch_hint()
        )));
    }
    Ok(())
}

fn failed(text: &str, e: impl core::fmt::Display) -> ProviderError {
    error::internal(&format!("{text}: {e}"))
}

/// Opens the session for a device on first use, from the model, which must be the pinned one.
fn open(
    runtime: &mut Runtime,
    text: &str,
    device: Device,
    models: &Path,
) -> Result<(PathBuf, String), ProviderError> {
    let (model_path, labels_path) = paths::model_files(models);
    let key = (model_path.clone(), text.to_string());
    if !runtime.sessions.contains_key(&key) {
        for path in [&model_path, &labels_path] {
            if !path.is_file() {
                return Err(error::unsupported(&format!(
                    "the model is not at {}: {}",
                    path.display(),
                    fetch_hint()
                )));
            }
        }
        verify_model(&model_path)?;
        let text_labels =
            std::fs::read_to_string(&labels_path).map_err(|e| areyto_kit::from_io(&e))?;
        let classes = class_names(&text_labels);
        if classes.len() != model::CLASSES {
            return Err(error::refused(&format!(
                "{} names {} classes, not {}",
                labels_path.display(),
                classes.len(),
                model::CLASSES
            )));
        }
        runtime.classes = classes;
        let mut builder = Session::builder(&runtime.environment).map_err(|e| failed(text, e))?;
        if let Some((dispatch, _, _)) = provider(device).map_err(|e| failed(text, e))? {
            builder = builder
                .with_execution_providers([dispatch])
                .map_err(|e| failed(text, e))?;
        }
        let made = builder
            .commit_from_file(&model_path)
            .map_err(|e| failed(text, e))?;
        runtime.sessions.insert(key.clone(), made);
    }
    Ok(key)
}

/// How the labeller is set up. ONNX Runtime is code this node runs, so it is no setting: [`paths::runtime_library`] says
/// where it is found.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct LabelsConfig {
    /// The folder the model was fetched into; absent, the one [`paths::MODELS_ENV`] names.
    pub models: Option<String>,
}

/// The picture labeller, as an enricher.
#[derive(Debug, Clone, Default, Provider)]
#[provider(
    Enricher,
    crate = ::areyto_api::guatiao,
    id = "areyto_enricher_labels",
    name = "Picture labels",
    config = LabelsConfig
)]
pub struct Labels {
    /// `None` for the folder the environment names when a job runs.
    models: Option<PathBuf>,
}

impl TryFrom<LabelsConfig> for Labels {
    type Error = ProviderError;

    fn try_from(config: LabelsConfig) -> Result<Labels, ProviderError> {
        Ok(Labels {
            models: config.models.map(PathBuf::from),
        })
    }
}

impl Enricher for Labels {
    fn describe(&self) -> Result<EnricherInfo, ProviderError> {
        Ok(EnricherInfo {
            records: vec![LabelScore::declaration()?],
            id: ID.to_string(),
            title: "Picture labels".to_string(),
            applies_to: vec![Applies {
                content_types: vec!["pictures".to_string()],
                item_kinds: vec!["photo".to_string()],
                ..Applies::default()
            }],
            produces: vec![areyto_api::facets::FacetDef {
                id: facet::LABELS.to_string(),
                title: "Labels".to_string(),
                value: names::value::TERM.to_string(),
                multi: true,
                applies_to: vec!["photo".to_string()],
                ..areyto_api::facets::FacetDef::default()
            }],
            requires: Vec::new(),
            input: formats::JPEG.to_string(),
            compute: vec![
                names::compute::CPU.to_string(),
                names::compute::NPU.to_string(),
                names::compute::GPU.to_string(),
            ],
            sends_content: false,
            model: Some(ModelInfo {
                name: model::NAME.to_string(),
                version: model::VERSION.to_string(),
                licence: Some(model::LICENCE.to_string()),
            }),
            when: names::when::INGEST.to_string(),
        })
    }

    fn enrich(&self, job: Job, input: &mut dyn EnrichInput) -> Result<Enrichment, ProviderError> {
        let text = if job.device.is_empty() {
            names::compute::CPU
        } else {
            job.device.as_str()
        };
        let device = device(text)?;
        let mut state = runtime();
        let ready = ready(&mut state, text, device)?;
        let models = self
            .models
            .clone()
            .or_else(paths::models_dir)
            .ok_or_else(|| {
                error::unsupported(&format!(
                    "neither this enricher's `models` nor {} is set: {}",
                    paths::MODELS_ENV,
                    fetch_hint()
                ))
            })?;
        let key = open(ready, text, device, &models)?;
        drop(state);
        // Asked once the model is open, so a node without it has nothing made, and outside the lock, since it may
        // wait its turn.
        let pixels = picture(input)?;
        let mut state = runtime();
        let Runtime {
            sessions, classes, ..
        } = state.as_mut().expect("loaded above");
        let session = sessions.get_mut(&key).expect("opened above");
        if !input.progress(0.5)? {
            return Err(error::gone("the job was cancelled"));
        }
        let side = SIDE as usize;
        let tensor =
            Tensor::from_array(([1usize, 3, side, side], pixels)).map_err(|e| failed(text, e))?;
        let outputs = session
            .run(ort::inputs![tensor])
            .map_err(|e| failed(text, e))?;
        let (_, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| failed(text, e))?;
        let labels = labelled(ranked(logits, classes))?;
        let _ = input.progress(1.0)?;
        Ok(labels)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
