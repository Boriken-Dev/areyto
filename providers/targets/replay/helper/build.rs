//! Sets `areyto_netns` when this machine lets an unprivileged user make a user and network
//! namespace holding a veth pair, so the tests that replay onto one are ignored, with the reason,
//! where it does not.

use std::process::{Command, Stdio};

fn main() {
    println!("cargo::rustc-check-cfg=cfg(areyto_netns)");
    println!("cargo::rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    let made = Command::new("unshare")
        .args([
            "-rn", "ip", "link", "add", "v0", "type", "veth", "peer", "name", "v1",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if made {
        println!("cargo::rustc-cfg=areyto_netns");
    }
}
