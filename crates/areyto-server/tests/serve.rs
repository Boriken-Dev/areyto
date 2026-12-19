//! The binary: a key made with `areyto key`, then `areyto serve` answering with it and with a key made while it
//! runs, and refusing one `areyto key --rotate` replaced or `--remove` removed from the next request; the keys are kept
//! in the catalog and nowhere else.

mod support;

use std::io::{BufRead as _, BufReader};
use std::process::{Command, Stdio};

/// Kills the server when the test ends, however it ends.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_key_made_by_the_binary_opens_the_api_it_serves() {
    let plugins = support::plugins("serve-plugins");
    let state = support::Folder::new("serve-state");
    let config = state.file(
        "areyto.cfg",
        format!(
            "[server]\nlisten = \"127.0.0.1:0\"\nstate_dir = \"state\"\n\n[plugins]\npath = [{:?}]\n",
            plugins.0.to_string_lossy()
        )
        .as_bytes(),
    );
    let areyto = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
        command
            .arg("--config")
            .arg(&config)
            .args(args)
            .env_remove("AREYTO_CONFIG");
        command
    };
    let made = areyto(&["key", "admin", "--group", "admin"])
        .output()
        .expect("areyto key");
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let key = String::from_utf8(made.stdout)
        .expect("UTF-8")
        .trim()
        .to_string();
    assert!(key.starts_with("ck_"), "a bearer key");
    let child = areyto(&["serve"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("areyto serve");
    let mut child = Child(child);
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().expect("its output"))
        .read_line(&mut line)
        .expect("a line");
    let url = line
        .trim()
        .strip_prefix("listening on ")
        .expect("the URL")
        .to_string();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let ok = agent
        .get(&format!("{url}/api/v1/plugins"))
        .header("Authorization", &format!("Bearer {key}"))
        .call()
        .expect("an answer");
    assert_eq!(ok.status().as_u16(), 200);
    let refused = agent
        .get(&format!("{url}/api/v1/plugins"))
        .call()
        .expect("an answer");
    assert_eq!(refused.status().as_u16(), 401);

    let later = areyto(&["key", "later", "--group", "admin"])
        .output()
        .expect("areyto key while serving");
    assert!(
        later.status.success(),
        "{}",
        String::from_utf8_lossy(&later.stderr)
    );
    let later = String::from_utf8(later.stdout)
        .expect("UTF-8")
        .trim()
        .to_string();
    let ok = agent
        .get(&format!("{url}/api/v1/plugins"))
        .header("Authorization", &format!("Bearer {later}"))
        .call()
        .expect("an answer");
    assert_eq!(ok.status().as_u16(), 200, "a key made while it serves");
    let taken = areyto(&["key", "later"]).output().expect("areyto key");
    assert!(!taken.status.success(), "a name made twice");
    assert!(
        String::from_utf8_lossy(&taken.stderr).contains("taken"),
        "{}",
        String::from_utf8_lossy(&taken.stderr)
    );

    // Rotated and removed while it serves: each refused key is refused from the next request.
    let status = |key: &str| {
        agent
            .get(&format!("{url}/api/v1/plugins"))
            .header("Authorization", &format!("Bearer {key}"))
            .call()
            .expect("an answer")
            .status()
            .as_u16()
    };
    let rotated = areyto(&["key", "--rotate", "later"])
        .output()
        .expect("areyto key --rotate");
    assert!(
        rotated.status.success(),
        "{}",
        String::from_utf8_lossy(&rotated.stderr)
    );
    let rotated = String::from_utf8(rotated.stdout)
        .expect("UTF-8")
        .trim()
        .to_string();
    assert!(rotated.starts_with("ck_") && rotated != later, "a new key");
    assert_eq!(status(&later), 401, "the key it replaced");
    assert_eq!(status(&rotated), 200, "the new key, still an admin's");

    let removed = areyto(&["key", "--remove", "later"])
        .output()
        .expect("areyto key --remove");
    assert!(
        removed.status.success(),
        "{}",
        String::from_utf8_lossy(&removed.stderr)
    );
    assert!(removed.stdout.is_empty(), "nothing to print");
    assert_eq!(status(&rotated), 401, "a removed key");
    assert_eq!(status(&key), 200, "another account's key");

    for action in ["--remove", "--rotate"] {
        let unknown = areyto(&["key", action, "later"])
            .output()
            .expect("areyto key");
        let said = String::from_utf8_lossy(&unknown.stderr);
        assert!(!unknown.status.success(), "{action} of a removed key");
        assert!(said.contains("there is no key named `later`"), "{said}");
        assert!(unknown.stdout.is_empty(), "{action}: no key printed");
    }
    let both = areyto(&["key", "--remove", "admin", "--group", "admin"])
        .output()
        .expect("areyto key");
    assert!(!both.status.success(), "--group with --remove");
    assert_eq!(status(&key), 200, "a refused command removes nothing");

    assert!(state.0.join("state").join("catalog.db").is_file());
    let kept: Vec<String> = std::fs::read_dir(state.0.join("state"))
        .expect("the state folder")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .filter(|name| !name.starts_with("catalog.db"))
        .collect();
    assert!(kept.is_empty(), "only the catalog is kept: {kept:?}");
}

#[test]
fn a_second_serve_on_a_catalog_its_database_cannot_share_is_refused() {
    let plugins = support::plugins("serve-twice-plugins");
    let state = support::Folder::new("serve-twice-state");
    let config = state.file(
        "areyto.cfg",
        format!(
            "[server]\nlisten = \"127.0.0.1:0\"\nstate_dir = \"state\"\n\n[plugins]\npath = [{:?}]\n",
            plugins.0.to_string_lossy()
        )
        .as_bytes(),
    );
    let areyto = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
        command
            .arg("--config")
            .arg(&config)
            .arg("serve")
            .env_remove("AREYTO_CONFIG");
        command
    };
    let first = areyto()
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("areyto serve");
    let mut first = Child(first);
    let mut line = String::new();
    BufReader::new(first.0.stdout.take().expect("its output"))
        .read_line(&mut line)
        .expect("a line");
    assert!(line.starts_with("listening on "), "{line}");
    let second = areyto().output().expect("a second areyto serve");
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(!second.status.success(), "{said}");
    assert!(
        said.contains("does not support several processes"),
        "{said}"
    );
    assert!(!said.contains("PostgreSQL"), "{said}");
}
