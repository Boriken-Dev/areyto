//! Which way a request goes and whom it trusts: a key reaches the address it is for alone, not another server by a
//! redirect nor a proxy; this machine's own addresses are reached with no proxy; a certificate nobody trusted vouches
//! for is refused; an error shows neither a query nor a key.
#![cfg(all(feature = "fetch", feature = "web"))]

extern crate alloc;

mod stand_ins;

use std::env;
use std::io::Read as _;
use std::process::Command;

use areyto_kit::web::{Client, certificate_fingerprint};
use areyto_kit::{fetch, http, web};
use coqui_peer_tls::{Identity, SERVER_NAME};
use coqui_syshttp::tls::Trust;
use coqui_syshttp::{Environment, Resolver};
use stand_ins::{Origin, Proxy, SECRET, answer, run, said};
use ureq::config::Config;

/// Follows the proxy variables given, and nothing of this machine's.
fn following(variables: &[(&str, &str)]) -> Resolver {
    Resolver::builder()
        .environment(Environment::from_pairs(variables.iter().copied()))
        .system(false)
        .build()
}

fn through(proxy: &Proxy) -> Resolver {
    let url = proxy.url();
    following(&[("HTTP_PROXY", &url), ("HTTPS_PROXY", &url)])
}

/// Trusts what `identity` signed: its own certificate.
fn trusting(identity: &Identity) -> Trust {
    Trust::Roots(identity.certificate_chain())
}

fn ask(agent: &ureq::Agent, url: &str) -> Result<String, ureq::Error> {
    agent
        .get(url)
        .header("Authorization", &format!("Bearer {SECRET}"))
        .call()?
        .into_body()
        .read_to_string()
}

fn keyed(heads: &[String]) -> Vec<bool> {
    heads.iter().map(|h| h.contains(SECRET)).collect()
}

#[test]
fn over_https_a_proxy_can_read_no_key() {
    let identity = Identity::generate().expect("an identity");
    let origin = Origin::tls(&identity, answer(200, "", "there"));
    let proxy = Proxy::start(Some(origin.address));
    let agent =
        http::agent_with(Config::default(), trusting(&identity), through(&proxy)).expect("agent");
    let body = ask(&agent, &format!("https://{SERVER_NAME}/x")).expect("an answer");
    assert_eq!(body, "there");
    assert_eq!(keyed(&origin.heads()), [true]);
    let asked = proxy.heads();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].starts_with(&format!("CONNECT {SERVER_NAME}:443 ")),
        "{asked:?}"
    );
    assert_eq!(keyed(&asked), [false]);
    assert!(!proxy.read(SECRET), "the tunnel is encrypted");
}

#[test]
fn over_plain_http_a_proxy_is_asked_for_a_tunnel_without_the_key() {
    let origin = Origin::plain(answer(200, "", "there"));
    let proxy = Proxy::start(Some(origin.address));
    let agent = http::agent_with(Config::default(), Trust::System, through(&proxy)).expect("agent");
    let body = ask(&agent, &format!("http://{SERVER_NAME}/x")).expect("an answer");
    assert_eq!(body, "there");
    let asked = proxy.heads();
    assert_eq!(asked.len(), 1);
    assert!(
        asked[0].starts_with(&format!("CONNECT {SERVER_NAME}:80 ")),
        "{asked:?}"
    );
    assert_eq!(keyed(&asked), [false]);
    assert_eq!(keyed(&origin.heads()), [true]);
    // What `http` means, with a proxy or without: whoever carries it can read it.
    assert!(proxy.read(SECRET));
}

#[test]
fn a_redirect_to_another_server_takes_no_key_along() {
    let other = Origin::plain(answer(200, "", "there"));
    let first = Origin::plain(answer(
        302,
        &format!("Location: http://{}/moved\r\n", other.address),
        "",
    ));
    let mut body = String::new();
    fetch::open(&format!("http://{}/x", first.address), Some(SECRET))
        .expect("an answer")
        .read_to_string(&mut body)
        .expect("a body");
    assert_eq!(body, "there");
    assert_eq!(keyed(&first.heads()), [true]);
    assert_eq!(keyed(&other.heads()), [false]);
}

#[test]
fn this_machine_is_reached_without_the_proxy_the_environment_names() {
    let origin = Origin::plain(answer(200, "", "there"));
    let proxy = Proxy::start(Some(origin.address));
    let agent = http::agent_with(Config::default(), Trust::System, through(&proxy)).expect("agent");
    for host in ["127.0.0.1", "localhost"] {
        let url = format!("http://{host}:{}/x", origin.address.port());
        assert_eq!(ask(&agent, &url).expect("an answer"), "there");
    }
    assert!(proxy.heads().is_empty(), "{:?}", proxy.heads());

    // The library's one exception: `<-loopback>` among the addresses that need no proxy sends these there too.
    let url = proxy.url();
    let told = following(&[("HTTP_PROXY", &url), ("NO_PROXY", "<-loopback>")]);
    let agent = http::agent_with(Config::default(), Trust::System, told).expect("agent");
    ask(&agent, &format!("http://{}/x", origin.address)).expect("an answer");
    assert_eq!(proxy.heads().len(), 1);
}

#[test]
fn a_certificate_the_system_does_not_know_is_refused_before_the_key_is_sent() {
    let identity = Identity::generate().expect("an identity");
    let origin = Origin::tls(&identity, answer(200, "", "there"));
    let url = format!("https://{}/x?ticket={SECRET}", origin.address);
    let Err(refused) = fetch::open(&url, Some(SECRET)) else {
        panic!("a certificate nobody vouches for was accepted");
    };
    let text = refused.to_string();
    assert!(text.contains("TLS: invalid peer certificate"), "{text}");
    assert!(
        text.contains(&format!("https://{}/x", origin.address)),
        "{text}"
    );
    assert!(!text.contains(SECRET), "{text}");
    assert!(origin.heads().is_empty(), "nothing was asked of it");
}

#[test]
fn a_proxy_asking_for_a_login_is_an_error_without_a_query_or_a_key() {
    let proxy = Proxy::start(None);
    let agent = http::agent_with(Config::default(), Trust::System, through(&proxy)).expect("agent");
    let refused = ask(&agent, &format!("http://{SERVER_NAME}/x?ticket={SECRET}"))
        .expect_err("refused")
        .to_string();
    assert!(refused.contains("login"), "{refused}");
    assert!(!refused.contains(SECRET), "{refused}");
    assert_eq!(keyed(&proxy.heads()), [false]);
}

#[test]
fn an_address_that_is_none_is_not_repeated_with_its_query() {
    let Err(error) = fetch::open(&format!("media.lan/stream?ticket={SECRET}"), None) else {
        panic!("not an address");
    };
    assert!(!error.to_string().contains(SECRET), "{error}");
}

/// Set for this test program run again as one test in a process of its own, whose agent is made from its environment.
const ALONE: &str = "AREYTO_KIT_TEST_ALONE";

/// Runs the test `name` again in a process with `variables`, `given` being what it finds in [`ALONE`].
fn alone(name: &str, given: &str, variables: &[(&str, &str)]) {
    let mut command = Command::new(env::current_exe().expect("this program"));
    command
        .args(["--exact", name, "--nocapture"])
        .env(ALONE, given);
    let output = run(&mut command, variables);
    let said = said(&output);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "it ran: {said}");
}

fn headers() -> Vec<(String, String)> {
    vec![("X-Key".to_string(), SECRET.to_string())]
}

#[test]
fn every_client_reaches_this_machine_past_the_environments_proxy() {
    if let Ok(given) = env::var(ALONE) {
        let mut given = given.split(' ');
        let mut next = || given.next().expect("an address").to_string();
        let (plain, tls, pin) = (next(), next(), next());
        fetch::open(&format!("{plain}/x"), None).expect("a stream");
        let pinned = web::Trust::of("", &pin).expect("a pin");
        for (base, trust) in [(plain, web::Trust::System), (tls, pinned)] {
            let client = Client::new(&base, &trust, headers()).expect("a client");
            assert_eq!(client.get("/x", 100).expect("an answer").body, b"there");
        }
        return;
    }
    let identity = Identity::generate().expect("an identity");
    let plain = Origin::plain(answer(200, "", "there"));
    let tls = Origin::tls(&identity, answer(200, "", "there"));
    let proxy = Proxy::start(Some(plain.address));
    let pin: String = certificate_fingerprint(identity.certificate_der())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let url = proxy.url();
    alone(
        "every_client_reaches_this_machine_past_the_environments_proxy",
        &format!("http://{} https://{} {pin}", plain.address, tls.address),
        &[
            ("HTTP_PROXY", &url),
            ("HTTPS_PROXY", &url),
            ("ALL_PROXY", &url),
        ],
    );
    assert_eq!((plain.heads().len(), tls.heads().len()), (2, 1));
    assert!(proxy.heads().is_empty(), "{:?}", proxy.heads());
}

/// On Linux the system's authorities can be another file's for one process; elsewhere they are the machine's own.
#[cfg(target_os = "linux")]
#[test]
fn the_systems_authorities_and_proxy_are_the_ones_followed() {
    if env::var(ALONE).is_ok() {
        let base = format!("https://{SERVER_NAME}");
        let mut body = String::new();
        fetch::open(&format!("{base}/x"), Some(SECRET))
            .expect("a stream")
            .read_to_string(&mut body)
            .expect("a body");
        assert_eq!(body, "there");
        let client = Client::new(&base, &web::Trust::System, headers()).expect("a client");
        assert_eq!(client.get("/x", 100).expect("an answer").body, b"there");
        return;
    }
    let identity = Identity::generate().expect("an identity");
    let origin = Origin::tls(&identity, answer(200, "", "there"));
    let proxy = Proxy::start(Some(origin.address));
    let file = env::temp_dir().join(format!("areyto-kit-authorities-{}", std::process::id()));
    std::fs::write(&file, identity.to_pem().expect("PEM")).expect("written");
    alone(
        "the_systems_authorities_and_proxy_are_the_ones_followed",
        "yes",
        &[
            ("HTTPS_PROXY", &proxy.url()),
            ("SSL_CERT_FILE", &file.to_string_lossy()),
        ],
    );
    let _ = std::fs::remove_file(&file);
    assert_eq!(keyed(&origin.heads()), [true, true]);
    assert_eq!(keyed(&proxy.heads()), [false, false]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_system_without_authorities_reaches_no_https_server_and_no_other_trust_is_used() {
    if let Ok(given) = env::var(ALONE) {
        let (plain, tls) = given.split_once(' ').expect("two addresses");
        // Plain HTTP needs no authority.
        let mut body = String::new();
        fetch::open(&format!("http://{plain}/x"), None)
            .expect("a stream")
            .read_to_string(&mut body)
            .expect("a body");
        assert_eq!(body, "there");
        let url = format!("https://{tls}/x?ticket={SECRET}");
        // Asked twice: a failure is not kept as the process's answer, nor is it a panic the second time.
        for _ in 0..2 {
            let Err(error) = fetch::open(&url, Some(SECRET)) else {
                panic!("no authority vouches for anything");
            };
            let text = error.to_string();
            assert!(text.contains("certificate store"), "{text}");
            assert!(
                text.contains(&format!("https://{tls}/x")) && !text.contains(SECRET),
                "{text}"
            );
        }
        let client = Client::new(&format!("https://{tls}"), &web::Trust::System, headers())
            .expect("a client");
        let Err(failure) = client.get("/x", 100) else {
            panic!("no authority vouches for anything");
        };
        let text = failure.to_string();
        assert!(text.contains("certificate store"), "{text}");
        return;
    }
    let identity = Identity::generate().expect("an identity");
    let plain = Origin::plain(answer(200, "", "there"));
    let tls = Origin::tls(&identity, answer(200, "", "there"));
    let file = env::temp_dir().join(format!("areyto-kit-no-authority-{}", std::process::id()));
    std::fs::write(&file, "").expect("written");
    alone(
        "a_system_without_authorities_reaches_no_https_server_and_no_other_trust_is_used",
        &format!("{} {}", plain.address, tls.address),
        &[("SSL_CERT_FILE", &file.to_string_lossy())],
    );
    let _ = std::fs::remove_file(&file);
    assert!(tls.heads().is_empty(), "nothing was asked of it");
}
