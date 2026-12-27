//! `areyto worker` on its way to the server it works for: the system's authorities and proxy, its key given to that
//! server alone, and this machine's own addresses reached with no proxy. The program is run, since it reads what the
//! system says for its whole process.

extern crate alloc;

#[path = "../../areyto-kit/tests/stand_ins/mod.rs"]
mod stand_ins;
mod support;

use std::process::Command;

use coqui_peer_tls::Identity;
use stand_ins::{Origin, Proxy, SECRET, answer, run, said};

/// What a worker for `server` said before it stopped, its environment naming `variables`.
fn work(name: &str, server: &str, variables: &[(&str, &str)]) -> String {
    let folder = support::Folder::new(name);
    let key = folder.file("worker.key", SECRET.as_bytes());
    support::mode(&key, 0o600);
    let config = folder.file(
        "areyto.cfg",
        format!(
            "[server]\nstate_dir = \"state\"\n[worker]\nserver = \"{server}\"\nkey_file = \"worker.key\"\n"
        )
        .as_bytes(),
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
    command
        .arg("--config")
        .arg(config)
        .arg("worker")
        .env_remove("AREYTO_CONFIG");
    let output = run(&mut command, variables);
    let said = said(&output);
    assert!(!output.status.success(), "it was refused: {said}");
    assert!(!said.contains(SECRET), "{said}");
    said
}

/// Refuses whatever it is asked, so a worker that reached it stops and says so.
fn refusing() -> String {
    answer(403, "", "{\"error\":\"not for you\"}")
}

const REFUSED: &str = "the server refused (403): not for you";

#[test]
fn a_server_whose_certificate_the_system_does_not_know_gets_no_key() {
    let origin = Origin::tls(&Identity::generate().expect("an identity"), refusing());
    let said = work(
        "worker-unknown",
        &format!("https://{}", origin.address),
        &[],
    );
    assert!(said.contains("invalid peer certificate"), "{said}");
    assert!(origin.heads().is_empty(), "nothing was asked of it");
}

#[test]
fn a_server_on_this_machine_is_reached_without_the_environments_proxy() {
    let origin = Origin::plain(refusing());
    let proxy = Proxy::start(Some(origin.address));
    let url = proxy.url();
    let said = work(
        "worker-loopback",
        &format!("http://{}", origin.address),
        &[("HTTP_PROXY", &url), ("ALL_PROXY", &url)],
    );
    assert!(said.contains(REFUSED), "{said}");
    assert!(origin.heads()[0].contains(SECRET), "its key was sent");
    assert!(proxy.heads().is_empty(), "{:?}", proxy.heads());
}

#[test]
fn a_server_that_sends_the_worker_elsewhere_does_not_send_its_key_there() {
    let other = Origin::plain(refusing());
    let first = Origin::plain(answer(
        302,
        &format!("Location: http://{}/moved\r\n", other.address),
        "",
    ));
    let said = work("worker-redirect", &format!("http://{}", first.address), &[]);
    assert!(said.contains(REFUSED), "{said}");
    assert!(first.heads()[0].contains(SECRET));
    let heads = other.heads();
    assert_eq!(heads.len(), 1);
    assert!(!heads[0].contains(SECRET), "{heads:?}");
}

/// On Linux the system's authorities can be another file's for one process; elsewhere they are the machine's own.
#[cfg(target_os = "linux")]
#[test]
fn a_server_an_authority_of_the_system_vouches_for_is_worked_for_through_the_proxy() {
    let identity = Identity::generate().expect("an identity");
    let origin = Origin::tls(&identity, refusing());
    let proxy = Proxy::start(Some(origin.address));
    let folder = support::Folder::new("worker-authority");
    let file = folder.file("ca.pem", identity.to_pem().expect("PEM").as_bytes());
    let said = work(
        "worker-system",
        &format!("https://{}", coqui_peer_tls::SERVER_NAME),
        &[
            ("HTTPS_PROXY", &proxy.url()),
            ("SSL_CERT_FILE", &file.to_string_lossy()),
        ],
    );
    assert!(said.contains(REFUSED), "{said}");
    assert!(origin.heads()[0].contains(SECRET), "its key was sent");
    let asked = proxy.heads();
    assert!(asked[0].starts_with("CONNECT "), "{asked:?}");
    assert!(!asked.concat().contains(SECRET) && !proxy.read(SECRET));
}
