//! Fetches what the labeller runs on into `$AREYTO_MODELS`: the model and its class names, and
//! ONNX Runtime for this platform unpacked into `onnxruntime/`. Each download is kept only when
//! its SHA-256 is the pinned one; a file already there and correct is not fetched again.
//!
//! `cargo run -p areyto-enricher-labels --example fetch [-- --no-runtime]`; `--no-runtime` leaves
//! ONNX Runtime to the system (`ORT_DYLIB_PATH`, or the library search path).

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use areyto_enricher_labels::{model, paths};
use areyto_kit::fetch::{Fetched, Pinned, fetch};

/// ONNX Runtime 1.32.0's release builds, by `(OS, ARCH)`: file, size, SHA-256.
const RUNTIME_VERSION: &str = "1.32.0";
const RUNTIMES: &[(&str, &str, &str, u64, &str)] = &[
    (
        "linux",
        "aarch64",
        "onnxruntime-linux-aarch64-1.32.0.tgz",
        11_167_120,
        "81a46251dd90da4122f4b9ceb4433f836fbc79ee1eddffca7c09033af81a1939",
    ),
    (
        "linux",
        "x86_64",
        "onnxruntime-linux-x64-1.32.0.tgz",
        13_425_244,
        "bb169b7e374731730d2ae406fb39de7be4b315f413a9132efe896261c31bb503",
    ),
    (
        "macos",
        "aarch64",
        "onnxruntime-osx-arm64-1.32.0.tgz",
        38_721_388,
        "8ddca23f532b9d4fbb279ba9b08dab6c0ac94fdc9aec2eb44a1db7049216c043",
    ),
    (
        "windows",
        "aarch64",
        "onnxruntime-win-arm64-1.32.0.zip",
        97_544_700,
        "5eacf4eb3bee0cc99e280ddef563c90c561de61b1e08809fe648922326e3ce50",
    ),
    (
        "windows",
        "x86_64",
        "onnxruntime-win-x64-1.32.0.zip",
        96_945_131,
        "aaa1d04fcf86bd31e84b90bc0cbde80e632bd0720dcc5d8ba05c4fe45c09d127",
    ),
];

fn say(what: &str, path: &Path, fetched: Fetched) {
    let how = match fetched {
        Fetched::Kept => "already there",
        Fetched::Downloaded => "downloaded and checked",
    };
    println!("{what}: {} ({how})", path.display());
}

/// An archive entry's path without its top folder, refused if it would leave the destination.
fn inner(path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    parts.next()?;
    let rest: PathBuf = parts.collect();
    let safe = rest.components().all(|c| matches!(c, Component::Normal(_)));
    (safe && !rest.as_os_str().is_empty()).then_some(rest)
}

fn unpack_tgz(archive: &Path, into: &Path) -> io::Result<()> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let Some(rest) = inner(&entry.path()?) else {
            continue;
        };
        let to = into.join(rest);
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&to)?;
    }
    Ok(())
}

fn unpack_zip(archive: &Path, into: &Path) -> io::Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(archive)?).map_err(io::Error::other)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(io::Error::other)?;
        let Some(rest) = entry.enclosed_name().as_deref().and_then(inner) else {
            continue;
        };
        let to = into.join(rest);
        if entry.is_dir() {
            fs::create_dir_all(&to)?;
            continue;
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        io::copy(&mut entry, &mut File::create(&to)?)?;
    }
    Ok(())
}

fn runtime(models: &Path) -> io::Result<()> {
    let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
    let Some((_, _, name, size, sha256)) = RUNTIMES.iter().find(|r| r.0 == os && r.1 == arch)
    else {
        println!(
            "ONNX Runtime: none pinned for {os}/{arch}; install {RUNTIME_VERSION} or newer and set {}",
            paths::RUNTIME_ENV
        );
        return Ok(());
    };
    let url = format!(
        "https://github.com/microsoft/onnxruntime/releases/download/v{RUNTIME_VERSION}/{name}"
    );
    let archive = models.join("downloads").join(name);
    let fetched = fetch(
        &Pinned {
            url: &url,
            sha256,
            size: *size,
        },
        &archive,
    )?;
    say("ONNX Runtime archive", &archive, fetched);
    let into = models.join(paths::RUNTIME_DIR);
    let library = into.join("lib").join(paths::library_name(os));
    if fetched == Fetched::Kept && library.exists() {
        say("ONNX Runtime", &library, Fetched::Kept);
        return Ok(());
    }
    if into.exists() {
        fs::remove_dir_all(&into)?;
    }
    if name.ends_with(".zip") {
        unpack_zip(&archive, &into)?;
    } else {
        unpack_tgz(&archive, &into)?;
    }
    if !library.exists() {
        return Err(io::Error::other(format!(
            "{name} holds no {}",
            library.display()
        )));
    }
    say("ONNX Runtime", &library, Fetched::Downloaded);
    Ok(())
}

fn run() -> io::Result<()> {
    let models = paths::models_dir().ok_or_else(|| {
        io::Error::other(format!(
            "{} is not set: name the folder models are kept in",
            paths::MODELS_ENV
        ))
    })?;
    let (model_path, labels_path) = paths::model_files(&models);
    let pinned = Pinned {
        url: model::URL,
        sha256: model::SHA256,
        size: model::SIZE,
    };
    say(model::NAME, &model_path, fetch(&pinned, &model_path)?);
    let pinned = Pinned {
        url: model::LABELS_URL,
        sha256: model::LABELS_SHA256,
        size: model::LABELS_SIZE,
    };
    say("class names", &labels_path, fetch(&pinned, &labels_path)?);
    if !std::env::args().any(|a| a == "--no-runtime") {
        runtime(&models)?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fetch: {e}");
            ExitCode::FAILURE
        }
    }
}
