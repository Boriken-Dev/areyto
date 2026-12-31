# `areyto-enricher-labels` — API header

Header-file-style reference for the `areyto-enricher-labels` crate: every public item with its signature, contract and
gotchas, so the crate can be used without reading its source. It ships inside the package and is self-contained.
Development documentation lives with the source at <https://github.com/Boriken-Dev/areyto>.

No Cargo features. MSRV: Rust 1.100. Depends on `areyto-api`, `areyto-kit`, `ort` =2.0.0-rc.15 (features `std`,
`load-dynamic`, `api-22`, `qnn`, `cuda`, `directml`), `image` (its JPEG decoder and scaler) and `sha2` 0.10. No `unsafe`. A build script sets the cfg
`labels_ready` for the crate's tests (below). `plugin/` beside it is the `cdylib` areyto loads:
`areyto_api::guatiao::providers!(areyto_enricher_labels::Labels)`.

## Items

```rust
pub const ID: &str = "labels";
pub const SIDE: u32 = 224;
pub const TOP: usize = 5;
pub mod facet { LABELS = "labels" }
pub mod model {
    NAME = "mobilenetv2-12", VERSION = "c0c3f76d", LICENCE = "Apache-2.0",
    URL, SHA256, SIZE: u64 = 13_964_571,                 // the ONNX model zoo's file, pinned by commit
    LABELS_URL, LABELS_SHA256, LABELS_SIZE: u64 = 31_675, // synset.txt
    CLASSES: usize = 1000,
}
pub mod paths {
    MODELS_ENV = "AREYTO_MODELS", RUNTIME_ENV = "ORT_DYLIB_PATH",
    MODEL_DIR = "mobilenetv2-12", MODEL_FILE = "model.onnx", LABELS_FILE = "synset.txt", RUNTIME_DIR = "onnxruntime",
    pub fn library_name(os: &str) -> &'static str;       // onnxruntime.dll, libonnxruntime.dylib, libonnxruntime.so
    pub fn models_dir() -> Option<PathBuf>;              // $AREYTO_MODELS, set and not empty
    pub fn model_files(models: &Path) -> (PathBuf, PathBuf);   // <models>/mobilenetv2-12/{model.onnx, synset.txt}
    pub fn runtime_library(os: &str) -> PathBuf;
}

pub fn edge(width: u32, height: u32) -> u32;
pub fn tensor(rgb: &[u8], width: u32, height: u32) -> Vec<f32>;
pub fn picture(input: &mut dyn EnrichInput) -> Result<Vec<f32>, ProviderError>;
pub fn class_names(text: &str) -> Vec<String>;
pub fn ranked(logits: &[f32], classes: &[String]) -> Vec<(String, u8)>;
pub fn verify_model(path: &Path) -> Result<(), ProviderError>;

pub const SCORE_RECORD: &str = "score";
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
pub struct LabelScore { pub label: String, pub score: u8 }   // score: a percentage, 1 to 100
impl LabelScore { pub fn declaration() -> Result<RecordDecl, ProviderError>; }  // table `score`, keyed by `label`, version 1
pub fn labelled(ranked: Vec<(String, u8)>) -> Result<Enrichment, ProviderError>;

#[derive(Debug, Clone, Default, Provider)]   // Guatiao provider id `areyto_enricher_labels`, kind Enricher
pub struct Labels;                                    // `Default`: the folder of $AREYTO_MODELS
pub struct LabelsConfig { pub models: Option<String> } // its settings; ONNX Runtime's library is none
```

- `edge`: the longer side a picture is scaled to so the shorter is `SIDE`, rounded up; at least `SIDE`, at most
  `4 * SIDE` (a wider panorama is cropped more). A zero side counts as one.
- `tensor`: RGB rows, top down, three bytes a pixel, as `[1, 3, SIDE, SIDE]` floats: the centre square, red, green and
  blue planes, each `(byte / 255 - mean) / std` with ImageNet's mean `[0.485, 0.456, 0.406]` and deviation
  `[0.229, 0.224, 0.225]`. A picture smaller than the square is centred on zeros (the mean).
- `picture`: asks the input for `image/jpeg` with `limit.max_edge` `4 * SIDE`, reads at most 16 MiB of it, turns it as
  its orientation says, scales it so its longer side is `edge(width, height)` and answers `tensor`'s floats. What the
  input answers is passed on (`not_found` when nothing gives the item as a JPEG); bytes that are no JPEG are
  `bad_value`.
- `class_names`: one name a non-empty line, the first after the synset id and before a comma.
- `labelled`: what `enrich` answers for `ranked`'s labels: each a `labels` value with its confidence, source
  `enricher:labels` and model `mobilenetv2-12@c0c3f76d`, and a `score` row in `own`. A name `ranked` gives twice
  (ImageNet names `crane` and `maillot` twice) is one label at its higher score.
- `ranked`: softmax over `logits`; at most `TOP` classes by probability, ties in class order, each its percentage
  rounded, those under 1 dropped. Logits past the classes given are ignored.
- `verify_model`: `refused` naming the digest found when the file's SHA-256 is not `model::SHA256`; an unreadable file
  is the `from_io` error.
- `paths::runtime_library`: `$ORT_DYLIB_PATH` when set and not empty; else `<models>/onnxruntime/lib/<library_name>`
  when that file exists; else the bare file name, for the system's library search.

## `Labels` as an `Enricher`

- `describe`: applies to content type `pictures`, item kind `photo`; produces `labels` (term, multi, applies to
  `photo`); input `image/jpeg`; compute `cpu`, `npu`, `gpu`; when `ingest`; sends no content; model `mobilenetv2-12`
  version `c0c3f76d`, licence `Apache-2.0`; `records`: the `score` table (`LabelScore::declaration`), one row a
  label of a picture, keyed by the label, which is also its `labels` value. The catalog keeps no confidence with a
  facet value: a label's score is the row's.
- `enrich`, in order:
  1. The job's `device` (`""` is `cpu`; `cpu`, `npu:N`, `gpu:N`, the index 0 when left out); anything else is
     `bad_value`.
  2. ONNX Runtime is loaded from `paths::runtime_library` if it is not yet. A failure is `unsupported`:
     `<device> is not available: ONNX Runtime could not be loaded (<why>); …`. For `npu:N` (QNN, backend
     `QnnHtp.dll` or `libQnnHtp.so`, device N) and `gpu:N` (DirectML on Windows, else CUDA, device N), a runtime
     built without that provider is `unsupported`: `<device> is not available: the ONNX Runtime at <path> has no
     <provider name>`. A provider that fails to register fails the job; it never falls back to the CPU.
  3. The session for the device is opened on first use: no `models` set and `$AREYTO_MODELS` unset, or the model or
     class names missing are `unsupported` with the fetch command; a model of another digest, or class names that are
     not 1000, are `refused`.
  4. `picture(input)`, outside the lock the sessions sit behind, and only once the model is open: a node without it
     has nothing made.
  5. `progress(0.5)`; `false` is `gone` (cancelled). Then the model runs, and `progress(1.0)`.
  Answers `labelled(ranked(..))`.

## Tests

`build.rs` sets `labels_ready` when `$AREYTO_MODELS` holds the model and class names and `paths::runtime_library` is
an existing file at build time; it reruns when either variable or those files change. Without it the tests that run
the model are `#[ignore]`d, with the reason, and counted as ignored.

## Gotchas

- ONNX Runtime allows one environment per process: this crate keeps its own for the process's life. Another
  provider in the same process that builds one first makes `enrich` fail with ort's error.
- Jobs on one process run one at a time: the sessions sit behind one lock.
- A runtime loaded once stays loaded: a changed `ORT_DYLIB_PATH` takes effect in a new process. A failed load is
  tried again by the next job.
