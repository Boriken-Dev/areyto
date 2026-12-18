//! Sets `labels_ready` when the model and ONNX Runtime are where the enricher looks for them, so
//! the tests that run the model are ignored, with the reason, when they are not.

#[path = "src/paths.rs"]
#[allow(dead_code)]
mod paths;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(labels_ready)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/paths.rs");
    println!("cargo::rerun-if-env-changed={}", paths::MODELS_ENV);
    println!("cargo::rerun-if-env-changed={}", paths::RUNTIME_ENV);
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let Some(models) = paths::models_dir() else {
        return;
    };
    let (model, labels) = paths::model_files(&models);
    let runtime = paths::runtime_library(&os);
    for path in [&model, &labels, &runtime] {
        if path.is_absolute() {
            println!("cargo::rerun-if-changed={}", path.display());
        }
    }
    if model.is_file() && labels.is_file() && runtime.is_file() {
        println!("cargo::rustc-cfg=labels_ready");
    }
}
