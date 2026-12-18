//! Where the model and ONNX Runtime are found. Shared with `build.rs`, which uses it to tell
//! whether the tests that need both can run: std only.

use std::path::{Path, PathBuf};

/// The environment variable naming the directory models are fetched into.
pub const MODELS_ENV: &str = "AREYTO_MODELS";
/// The environment variable naming ONNX Runtime's library file, ort's own convention.
pub const RUNTIME_ENV: &str = "ORT_DYLIB_PATH";
/// The model's directory under the models directory.
pub const MODEL_DIR: &str = "mobilenetv2-12";
/// The model file in it.
pub const MODEL_FILE: &str = "model.onnx";
/// Its labels, one ImageNet synset a line (`n01440764 tench, Tinca tinca`).
pub const LABELS_FILE: &str = "synset.txt";
/// ONNX Runtime's directory under the models directory, as the fetch example unpacks it.
pub const RUNTIME_DIR: &str = "onnxruntime";

/// ONNX Runtime's library file name on a platform (`std::env::consts::OS`).
pub fn library_name(os: &str) -> &'static str {
    match os {
        "windows" => "onnxruntime.dll",
        "macos" => "libonnxruntime.dylib",
        _ => "libonnxruntime.so",
    }
}

/// The models directory: `$AREYTO_MODELS`, when set and not empty.
pub fn models_dir() -> Option<PathBuf> {
    std::env::var_os(MODELS_ENV)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The model file and its labels, under `models`.
pub fn model_files(models: &Path) -> (PathBuf, PathBuf) {
    let dir = models.join(MODEL_DIR);
    (dir.join(MODEL_FILE), dir.join(LABELS_FILE))
}

/// The ONNX Runtime library to load: `$ORT_DYLIB_PATH`, else the one fetched under the models
/// directory, else the bare file name, for the system's own search.
pub fn runtime_library(os: &str) -> PathBuf {
    if let Some(path) = std::env::var_os(RUNTIME_ENV).filter(|v| !v.is_empty()) {
        return PathBuf::from(path);
    }
    let name = library_name(os);
    if let Some(fetched) = models_dir().map(|m| m.join(RUNTIME_DIR).join("lib").join(name))
        && fetched.is_file()
    {
        return fetched;
    }
    PathBuf::from(name)
}
