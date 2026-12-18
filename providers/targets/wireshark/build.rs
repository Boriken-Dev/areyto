//! Sets `areyto_tshark` when `tshark` runs here, so the tests that have it read a stream are
//! ignored, with the reason, where it is not installed.

use std::process::{Command, Stdio};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(areyto_tshark)");
    println!("cargo::rerun-if-changed=build.rs");
    let runs = Command::new("tshark")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if runs {
        println!("cargo::rustc-cfg=areyto_tshark");
    }
}
