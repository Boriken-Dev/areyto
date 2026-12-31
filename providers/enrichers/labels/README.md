# areyto-enricher-labels

[![Version](https://img.shields.io/badge/version-planned-lightgrey.svg)](https://github.com/Boriken-Dev/areyto/blob/main/CHANGELOG.md#unreleased)
[![Rust version](https://img.shields.io/badge/rust-1.100%2B-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/Cargo.toml)
[![License: MPL-2.0](https://img.shields.io/badge/license-MPL--2.0-blue.svg)](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE)
[![Docs](https://img.shields.io/badge/docs-site-blue.svg)](https://boriken-dev.github.io/areyto/rust/areyto_enricher_labels/)
[![CI](https://img.shields.io/github/actions/workflow/status/Boriken-Dev/areyto/test.yml)](https://github.com/Boriken-Dev/areyto/actions/workflows/test.yml)

Labels for pictures from a small ImageNet classifier run on the machine itself: MobileNetV2 on ONNX Runtime, on the
CPU by default, or on the NPU or GPU a job's compute profile names. Nothing leaves the machine. Documentation:
<https://boriken-dev.github.io/areyto/>.

## Features

- **A pinned model**: MobileNetV2 (opset 12) from the ONNX model zoo, Apache-2.0, and its 1000 ImageNet class names,
  each checked by SHA-256 when fetched and the model again when loaded. Every label names it:
  `mobilenetv2-12@c0c3f76d`.
- **Fetched, never committed**: `examples/fetch.rs` downloads the model and ONNX Runtime 1.32.0 for the platform into
  `$AREYTO_MODELS`.
- **ONNX Runtime loaded at run time**, from `$ORT_DYLIB_PATH`, the fetched copy, or the system's library (1.22 or
  newer): the build links nothing and downloads nothing.
- **Devices**: `cpu`; `npu:N` through Qualcomm's QNN; `gpu:N` through CUDA, or DirectML on Windows. A device the
  runtime cannot serve fails the job with the reason, rather than running elsewhere.
- **A JPEG from areyto**: the node makes the picture, as it does for its thumbnails; it is scaled so its shorter side
  is 224 pixels and its centre square is read.
- **Labels with confidences**: at most five, each 1 to 100 percent, highest first.

## Installation

areyto loads the `plugin/` library beside this crate. To use the enricher in Rust:

```toml
[dependencies]
areyto-enricher-labels = { git = "https://github.com/Boriken-Dev/areyto" }
```

No Cargo features. Then fetch the model (and, unless the system has it, ONNX Runtime):

```sh
AREYTO_MODELS=$HOME/areyto-models cargo run -p areyto-enricher-labels --example fetch
```

## Quick start

```rust
use areyto_enricher_labels::{edge, ranked, SIDE};

// A 3:2 picture is scaled to 336 pixels on its longer side, so its shorter side is the model's 224.
assert_eq!(edge(300, 200), 336);
assert_eq!(SIDE, 224);

// The model's scores become labels with confidences, highest first.
let classes = vec!["tabby".to_string(), "seashore".to_string(), "pizza".to_string()];
let labels = ranked(&[4.0, 1.0, 0.0], &classes);
assert_eq!(labels[0], ("tabby".to_string(), 94));
```

The enricher itself runs in areyto on each photo as it is ingested; `tests/labels.rs` runs it over a picture made in
the test.

## API overview

| item | what |
| --- | --- |
| `Labels` | the enricher `labels` (a Guatiao provider) |
| `LabelsConfig` | its settings: `models`, the folder the model was fetched into, else `$AREYTO_MODELS` |
| `facet::LABELS` | the facet it fills |
| `LabelScore`, `SCORE_RECORD`, `labelled` | the enricher's own table, a score per label, and the answer it builds |
| `model` | the pinned model: name, version, licence, addresses, digests, sizes |
| `paths` | where the model and ONNX Runtime are looked for |
| `picture`, `edge`, `tensor`, `class_names`, `ranked`, `verify_model` | the steps around the model, each usable alone |
| `ID`, `SIDE`, `TOP` | the enricher's id; the model's square; the most labels |

The full surface is in `AGENTS.md` beside this file.

## Development

```sh
cargo test -p areyto-enricher-labels
```

The two tests that run the model are ignored, with the reason, unless `$AREYTO_MODELS` holds the model and ONNX
Runtime when the crate is built; fetch them first to run them.

### Releasing

Not released yet: the crate is `publish = false` until a release is chosen.

## License

[MPL-2.0](https://github.com/Boriken-Dev/areyto/blob/main/LICENSE).

The model is Apache-2.0, as the ONNX model zoo publishes it; ONNX
Runtime is MIT. Neither is in this repository.
