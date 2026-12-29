//! FFmpeg's worker for these tests: the engine's own, but for a chain of steps started where a file `hold` lies beside
//! the program, which says its process in `held` and then waits to be ended.

#![forbid(unsafe_code)]

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.first().map(String::as_str) {
        Some(cibucan_ffmpeg::steps::WORDS) => {
            held();
            cibucan_ffmpeg::steps::work_steps(&words)
        }
        Some(cibucan_ffmpeg::steps::PROVE) => cibucan_ffmpeg::steps::work_proof(&words),
        _ => cibucan_ffmpeg::library::work(words),
    }
}

/// Waits where `hold` lies in the folder the program was started from, which a test makes its own by starting it
/// through a link there.
fn held() {
    let started = std::env::args_os().next().map(PathBuf::from);
    let Some(folder) = started.as_deref().and_then(|program| program.parent()) else {
        return;
    };
    if !folder.join("hold").exists() {
        return;
    }
    // Under its name only once whole.
    let written = folder.join("held.part");
    if std::fs::write(&written, std::process::id().to_string()).is_ok() {
        let _ = std::fs::rename(&written, folder.join("held"));
    }
    // A test that failed leaves nothing running for long.
    std::thread::sleep(Duration::from_secs(60));
    std::process::exit(1);
}
