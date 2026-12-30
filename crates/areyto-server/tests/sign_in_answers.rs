//! What the routes a person signs in by answer: one shape for the first question and for every way they end, in every
//! format; one word and one status a refusal; nothing that tells apart why a password was refused; and a wait that is
//! the same number in the answer and in `Retry-After`, the whole window where a shorter one would tell of other people's
//! tries.

mod support;

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::process::{Command, Stdio};

use areyto_api::guatiao::{Alloc, Value as Kept};
use areyto_core::{DbStore, Settings};
use areyto_server::access::Access;
use areyto_server::api::to_json;
use areyto_server::config;
use areyto_server::gate::{Gate, Rule};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use coqui_access_kit::ThrottleLimits;
use coqui_access_kit::table::Table as _;
use coqui_access_password::AccountRecord;
use coqui_db::Location;
use coqui_peer_tls::Identity;
use guatiao_serde::{Presentation, text};
use serde_json::{Value, json};
use support::ldap::Directory;
use support::{Answer, Lab, WIRE};

const SIGN_IN: &str = "/api/v1/sign-in";
const BY_CERTIFICATE: &str = "/api/v1/sign-in/certificate";
const INSIDE: &str = "10.1.2.3";
const OUTSIDE: &str = "203.0.113.9";
const SITE: &str = "https://media.example.org";
const PASSWORD: &str = "a long secret phrase";

/// `[access]` trusting this machine as the proxy, a refusal answered at once and slowed by nothing.
fn access() -> config::Access {
    let mut limits = ThrottleLimits::DEFAULT;
    limits.refusal_s = 0;
    limits.slow_s = 0;
    config::Access {
        trusted_proxies: vec!["127.0.0.1".to_owned()],
        certificate_header: Some("X-Client-Cert".to_owned()),
        throttle: config::Throttle(limits),
        ..config::Access::default()
    }
}

fn behind(lab: &Lab, access: &config::Access) {
    lab.node
        .set_gate(Gate::new(access).expect("a gate"))
        .expect("keyed");
}

/// A node behind a trusted proxy, with the account `ana`, who may read.
fn lab(name: &str) -> Lab {
    let lab = Lab::empty(name);
    let people = &lab.node.access;
    people
        .add_password("ana", PASSWORD, &["readers"])
        .expect("an account");
    people.grant("group:readers", &["read"]).expect("a grant");
    behind(&lab, &access());
    lab
}

fn typed(name: &str, password: &str) -> Value {
    json!({ "name": name, "password": password })
}

fn password(lab: &Lab, from: &str, body: &Value) -> Answer {
    lab.request("POST", SIGN_IN, None, &[("X-Forwarded-For", from)], body)
}

fn token(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let token = answer.json()["data"]["token"].clone();
    token.as_str().expect("a token").to_owned()
}

/// The headers of `answer` that say anything of it: not its date, and not what follows from its format.
///
/// `connection` stays: it must not tell two refusals of a password apart.
fn said(answer: &Answer) -> Vec<(String, String)> {
    let form = ["date", "content-type", "content-length"];
    let mut said: Vec<_> = answer
        .headers
        .iter()
        .map(|(name, value)| (name.to_lowercase(), value.clone()))
        .filter(|(name, _)| !form.contains(&name.as_str()))
        .collect();
    said.sort();
    said
}

fn kept(json: &str) -> Kept {
    text::json::from_str(json, Alloc::rust(), Presentation::new()).expect("JSON")
}

/// What `ask`, given the `Accept` to send, is answered: the same value, status and headers in JSON and in the wire
/// encoding. The JSON answer.
#[track_caller]
fn in_both(ask: impl Fn(&str) -> Answer) -> Answer {
    let (json, wire) = (ask("application/json"), ask(WIRE));
    assert_eq!(json.header("content-type"), Some("application/json"));
    assert_eq!(wire.header("content-type"), Some(WIRE));
    assert_eq!(json.status, wire.status);
    // Refused before its body was read, a request's connection may be closed or not, by when the body came.
    let apart = |answer: &Answer| {
        let mut said = said(answer);
        said.retain(|(name, _)| name != "connection");
        said
    };
    assert_eq!(apart(&json), apart(&wire));
    let from_wire: Kept = areyto_core::wire::decode(&wire.body).expect("wire bytes");
    assert_eq!(from_wire, kept(&json.text()));
    json
}

/// A refusal with no wait to say, word for word.
#[track_caller]
fn refused(answer: &Answer, status: u16, reason: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    let whole = json!({ "kind": "refused", "reason": reason, "ended": false });
    assert_eq!(answer.json(), whole);
    assert_eq!(answer.header("retry-after"), None);
}

fn shown(identity: &Identity) -> String {
    STANDARD.encode(identity.certificate_der())
}

/// A certificate that ended an hour ago.
fn expired() -> Identity {
    let now = std::time::SystemTime::now();
    let hour = core::time::Duration::from_secs(60 * 60);
    Identity::builder()
        .not_before(now - hour * 2)
        .not_after(now - hour)
        .generate()
        .expect("a certificate")
}

/// A request refused: the status and the reason, and the path, headers and body asked with.
type Case<'a> = (u16, &'a str, &'a str, Vec<(&'a str, &'a str)>, &'a Value);

#[test]
fn each_way_to_be_refused_is_one_word_and_one_status_in_every_format() {
    let lab = lab("answers-refused");
    let unknown = shown(&Identity::generate().expect("a certificate"));
    let old = shown(&expired());
    let (nobody, right) = (Value::Null, typed("ana", PASSWORD));
    let (wrong, shapeless) = (typed("ana", "wrong"), json!({ "name": "ana" }));
    let page = "/api/v1/sign-in?cookie=true";
    let certificate_page = "/api/v1/sign-in/certificate?cookie=true";
    let no_flag = "/api/v1/sign-in?cookie=perhaps";
    let inside = ("X-Forwarded-For", INSIDE);
    let outside = ("X-Forwarded-For", OUTSIDE);
    let evil = ("Origin", "https://evil.example.org");
    let old = vec![outside, ("X-Client-Cert", &*old)];
    let unknown = vec![outside, ("X-Client-Cert", &*unknown)];
    let foreign = [&unknown[..], &[evil]].concat();
    let text = ("Content-Type", "text/plain");
    let cases: Vec<Case> = vec![
        (401, "failed", SIGN_IN, vec![inside], &wrong),
        (403, "not_offered", SIGN_IN, vec![outside], &right),
        (401, "no_certificate", BY_CERTIFICATE, vec![inside], &nobody),
        (401, "certificate_expired", BY_CERTIFICATE, old, &nobody),
        (
            401,
            "certificate_not_enrolled",
            BY_CERTIFICATE,
            unknown,
            &nobody,
        ),
        (403, "foreign_origin", page, vec![inside, evil], &right),
        (403, "foreign_origin", certificate_page, foreign, &nobody),
        (400, "bad_request", SIGN_IN, vec![inside], &shapeless),
        (400, "bad_request", no_flag, vec![inside], &right),
        (
            415,
            "unsupported_media_type",
            SIGN_IN,
            vec![inside, text],
            &nobody,
        ),
    ];
    for (status, reason, path, headers, body) in cases {
        let answer = in_both(|accept| {
            let mut headers = headers.clone();
            headers.push(("Accept", accept));
            lab.request("POST", path, None, &headers, body)
        });
        refused(&answer, status, reason);
        let challenge = answer.header("www-authenticate");
        assert_eq!(challenge, (reason == "failed").then_some("Bearer"));
        assert_eq!(answer.header("set-cookie"), None);
    }
    for (method, path) in [
        ("GET", SIGN_IN),
        ("POST", SIGN_IN),
        ("POST", BY_CERTIFICATE),
    ] {
        let answer = lab.request(method, path, None, &[("Accept", "text/html")], &nobody);
        refused(&answer, 406, "not_acceptable");
    }
}

#[test]
fn a_directory_that_cannot_be_asked_is_unavailable_and_answers_no_sooner_than_a_refusal() {
    let directory = Directory::start(&[]);
    let accounts = support::ldap::accounts(&directory.url());
    let people = Access::in_memory().with_directory(accounts);
    people
        .add_password("ana", PASSWORD, &["readers"])
        .expect("an account kept here");
    let lab = Lab::over("answers-unavailable", people);
    let mut access = access();
    access.throttle.0.refusal_s = 1;
    behind(&lab, &access);
    drop(directory);
    let least = core::time::Duration::from_secs(1);
    // An account kept here is judged without the directory, and its people still sign in.
    for (name, status, reason) in [("bea", 503, "unavailable"), ("ana", 401, "failed")] {
        let answer = in_both(|accept| {
            let headers = [("X-Forwarded-For", INSIDE), ("Accept", accept)];
            let begun = std::time::Instant::now();
            let answer = lab.request("POST", SIGN_IN, None, &headers, &typed(name, "wrong"));
            assert!(begun.elapsed() >= least, "{name} is answered sooner");
            answer
        });
        refused(&answer, status, reason);
    }
    token(&password(&lab, INSIDE, &typed("ana", PASSWORD)));
}

#[test]
fn the_other_routes_keep_their_own_refusals() {
    let lab = lab("answers-others");
    let mut access = access();
    access.throttle.0.per_account = 1;
    behind(&lab, &access);
    let nobody = lab.delete_as(SIGN_IN, None);
    assert_eq!(nobody.status, 401);
    assert_eq!(nobody.json()["code"], "unauthorized", "{}", nobody.text());
    let method = lab.request("PUT", SIGN_IN, None, &[], &Value::Null);
    assert_eq!(method.status, 405);
    assert_eq!(method.json()["code"], "method_not_allowed");

    let identity = shown(&Identity::generate().expect("a certificate"));
    let signed = token(&password(&lab, INSIDE, &typed("ana", PASSWORD)));
    let enrol = |password: &str| {
        let headers = [("X-Forwarded-For", INSIDE), ("X-Client-Cert", &*identity)];
        let body = json!({ "password": password });
        let route = "/api/v1/account/certificates";
        lab.request("PUT", route, Some(&signed), &headers, &body)
    };
    let wrong = enrol("wrong");
    assert_eq!(wrong.status, 401);
    assert_eq!(wrong.json()["code"], "unauthorized", "{}", wrong.text());
    let held = enrol(PASSWORD);
    assert_eq!(held.status, 429);
    assert_eq!(held.json()["code"], "too_many_tries", "{}", held.text());
    assert_eq!(held.json().get("kind"), None);
    assert_eq!(held.header("retry-after"), None);
}

#[test]
fn nothing_tells_apart_why_a_password_was_refused() {
    let catalog = support::Folder::new("answers-alike-catalog");
    let open = || {
        let file = Location::file(&catalog.0.join("catalog.db"));
        DbStore::open(file, Settings::default()).expect("a catalog")
    };
    let people = Access::open(open(), None).expect("people");
    for (name, group) in [("ana", "readers"), ("eva", "readers"), ("root", "admin")] {
        people
            .add_password(name, PASSWORD, &[group])
            .expect("an account");
    }
    let records = open().into_people();
    let passwords = records.tables().table::<AccountRecord>("password");
    let mut eva = passwords.get("eva").expect("read").expect("eva");
    eva.disabled = true;
    passwords.put(eva).expect("disabled");
    let lab = Lab::over("answers-alike", people);
    let rule = |subjects: &[&str], allow: &str| Rule {
        allow: vec![allow.to_owned()],
        networks: Vec::new(),
        subjects: subjects.iter().map(ToString::to_string).collect(),
        purposes: None,
    };
    let mut access = access();
    access.throttle.0.refusal_s = 2;
    access.sign_in_rules = Some(vec![
        rule(&["group:admin"], "certificate"),
        rule(&[], "password"),
    ]);
    behind(&lab, &access);

    let least = core::time::Duration::from_secs(2);
    let answers = [
        ("a wrong password", typed("ana", "wrong")),
        ("a name nobody has", typed("nobody", PASSWORD)),
        ("a disabled account", typed("eva", PASSWORD)),
        ("one the rules want more of", typed("root", PASSWORD)),
    ]
    .map(|(what, body)| {
        let begun = std::time::Instant::now();
        let answer = password(&lab, INSIDE, &body);
        assert!(begun.elapsed() >= least, "{what} is answered sooner");
        refused(&answer, 401, "failed");
        (what, said(&answer), answer.body)
    });
    let (_, headers, body) = &answers[0];
    for (what, theirs, other) in &answers[1..] {
        assert_eq!(theirs, headers, "{what}");
        assert_eq!(other, body, "{what}");
    }
    // The last one's password is right, and the first's would have been.
    let root = lab.node.access.by_password("root", PASSWORD);
    assert!(root.expect("read").is_some());
    token(&password(&lab, INSIDE, &typed("ana", PASSWORD)));
}

/// Long enough that the wait left is a second less than the whole window.
const A_WHILE: core::time::Duration = core::time::Duration::from_millis(1100);

/// What a try past a limit says of the wait, the same in the answer and in the header.
#[track_caller]
fn wait(answer: &Answer) -> u64 {
    assert_eq!(answer.status, 429, "{}", answer.text());
    let body = answer.json();
    assert_eq!(body["kind"], "refused");
    assert_eq!(body["reason"], "too_many_attempts");
    assert_eq!(body["ended"], false);
    let told = body["again_in_s"].as_u64().expect("seconds");
    let header = answer.header("retry-after").expect("a `Retry-After`");
    assert_eq!(header, told.to_string(), "one number in both");
    told
}

/// A node whose limits `change` sets, where a password signs in from anywhere.
fn held_to(name: &str, change: impl FnOnce(&mut ThrottleLimits)) -> Lab {
    let lab = lab(name);
    let mut access = access();
    access.sign_in_rules = Some(vec![Rule {
        allow: vec!["password".to_owned()],
        networks: Vec::new(),
        subjects: Vec::new(),
        purposes: None,
    }]);
    change(&mut access.throttle.0);
    behind(&lab, &access);
    lab
}

#[test]
fn a_limit_ones_own_tries_reached_says_how_long_to_wait() {
    let window = ThrottleLimits::DEFAULT.window_s;
    let own = |told: u64| assert!((1..=window).contains(&told), "{told}");
    let wrong = |name: &str| typed(name, "wrong");
    let right = typed("ana", PASSWORD);

    let lab = held_to("answers-per-account", |limits| limits.per_account = 1);
    refused(&password(&lab, INSIDE, &wrong("ana")), 401, "failed");
    std::thread::sleep(A_WHILE);
    let told = wait(&password(&lab, INSIDE, &right));
    assert!((1..window).contains(&told), "what is left of it: {told}");
    refused(&password(&lab, INSIDE, &wrong("nobody")), 401, "failed");
    own(wait(&password(&lab, INSIDE, &wrong("nobody"))));

    let lab = held_to("answers-per-address", |limits| limits.per_address = 1);
    refused(&password(&lab, INSIDE, &wrong("one")), 401, "failed");
    own(wait(&password(&lab, INSIDE, &wrong("two"))));

    let lab = held_to("answers-per-device", |limits| limits.per_device = 1);
    let signed = password(&lab, INSIDE, &right);
    let mark = signed.json()["data"]["device"].clone();
    let known = json!({ "name": "ana", "password": "wrong", "device": mark });
    refused(&password(&lab, INSIDE, &known), 401, "failed");
    own(wait(&password(&lab, INSIDE, &known)));

    // Too many tries wait at once: nobody's are counted, and what is said is the longest one waits.
    let lab = held_to("answers-held", |limits| {
        limits.held_most = 0;
        limits.slow_after = 0;
        limits.slow_s = 1;
        limits.slow_most_s = 11;
    });
    assert_eq!(wait(&password(&lab, INSIDE, &right)), 11);
}

#[test]
fn a_limit_other_peoples_tries_reached_says_the_whole_window_and_not_when_they_were_made() {
    let window = ThrottleLimits::DEFAULT.window_s;
    let wrong = |name: &str| typed(name, "wrong");
    let right = typed("ana", PASSWORD);

    let lab = held_to("answers-account-all", |limits| limits.per_account_all = 1);
    refused(&password(&lab, INSIDE, &wrong("ana")), 401, "failed");
    std::thread::sleep(A_WHILE);
    let elsewhere = password(&lab, "10.9.9.9", &right);
    assert_eq!(wait(&elsewhere), window, "an account's, from everywhere");

    let lab = held_to("answers-network", |limits| limits.per_network = 1);
    let (one, two) = ("2001:db8:7:1::1", "2001:db8:7:2::1");
    refused(&password(&lab, one, &wrong("one")), 401, "failed");
    std::thread::sleep(A_WHILE);
    let neighbour = password(&lab, two, &wrong("two"));
    assert_eq!(wait(&neighbour), window, "an IPv6 network's");

    let lab = held_to("answers-unknown", |limits| limits.per_unknown = 1);
    refused(&password(&lab, "nowhere", &wrong("one")), 401, "failed");
    std::thread::sleep(A_WHILE);
    let another = password(&lab, "nowhere", &wrong("two"));
    assert_eq!(wait(&another), window, "every unknown address's");

    // Unknown addresses are one visitor at one account too.
    let lab = held_to("answers-unknown-at-one", |limits| limits.per_account = 1);
    refused(&password(&lab, "nowhere", &wrong("ana")), 401, "failed");
    std::thread::sleep(A_WHILE);
    let another = password(&lab, "nowhere", &right);
    assert_eq!(wait(&another), window, "every unknown address's at one");
}

#[test]
fn somebody_signed_in_already_is_told_so_without_what_they_hold() {
    let lab = lab("answers-already");
    lab.node.set_public_url(SITE);
    let asked = |headers: &[(&str, &str)]| {
        in_both(|accept| {
            let mut headers = headers.to_vec();
            headers.extend([("X-Forwarded-For", INSIDE), ("Accept", accept)]);
            lab.request("GET", SIGN_IN, None, &headers, &Value::Null)
        })
    };
    let nobody = asked(&[]);
    assert_eq!(nobody.status, 200);
    let offer = json!({
        "kind": "more", "methods": ["password", "certificate"], "next": false, "certificate": false
    });
    assert_eq!(nobody.json(), offer);

    let page = [("X-Forwarded-For", INSIDE), ("Origin", SITE)];
    let right = typed("ana", PASSWORD);
    let signed = lab.request("POST", "/api/v1/sign-in?cookie=true", None, &page, &right);
    let token = token(&signed);
    let bearer = format!("Bearer {token}");
    let cookie = format!("__Host-areyto={token}");
    for header in [("Authorization", &*bearer), ("Cookie", &*cookie)] {
        let inside = ("X-Forwarded-For", INSIDE);
        let answer = lab.request("GET", SIGN_IN, None, &[header, inside], &Value::Null);
        let (status, reply) = (answer.status, answer.json());
        assert_eq!((status, &reply["kind"]), (200, &json!("done")), "{reply}");
        let data = reply["data"].as_object().expect("a map");
        let mut keys: Vec<&str> = data.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["name", "rights", "seconds"]);
        assert_eq!(data["name"], "ana");
        assert_eq!(data["rights"], signed.json()["data"]["rights"]);
        let seconds = data["seconds"].as_u64().expect("seconds");
        assert!((43_100..=43_200).contains(&seconds), "{seconds}");
        assert!(!answer.text().contains(&token));
        // A browser's cookie is set again for as long as the page is told, and nothing is set for a bearer.
        let again =
            format!("{cookie}; Max-Age={seconds}; Path=/; Secure; HttpOnly; SameSite=Strict");
        let set = (header.0 == "Cookie").then_some(&*again);
        assert_eq!(answer.header("set-cookie"), set);
    }
    let keyed = format!("Bearer {}", lab.admin);
    let keyed = asked(&[("Authorization", &keyed)]).json();
    assert_eq!(keyed["kind"], "done", "{keyed}");
    assert_eq!(keyed["data"]["seconds"], Value::Null, "a key lasts");

    // One that ended, and one that never was: neither is refused, both are asked to sign in.
    let ended = lab.request("DELETE", SIGN_IN, Some(&token), &page[..1], &Value::Null);
    assert_eq!(ended.status, 204, "{}", ended.text());
    for header in [
        ("Authorization", &*bearer),
        ("Cookie", &*cookie),
        ("Authorization", "Bearer none"),
    ] {
        assert_eq!(asked(&[header]).json(), offer);
    }
}

#[test]
fn a_sign_in_whose_account_was_closed_or_signed_out_everywhere_is_asked_to_sign_in() {
    let catalog = support::Folder::new("answers-closed-catalog");
    let open = || {
        let file = Location::file(&catalog.0.join("catalog.db"));
        DbStore::open(file, Settings::default()).expect("a catalog")
    };
    let people = Access::open(open(), None).expect("people");
    for name in ["ana", "eva"] {
        people
            .add_password(name, PASSWORD, &["readers"])
            .expect("an account");
    }
    let lab = Lab::over("answers-closed", people);
    behind(&lab, &access());
    let signed = |name: &str| token(&password(&lab, INSIDE, &typed(name, PASSWORD)));
    let kind = |header: (&str, &str)| {
        let headers = [("X-Forwarded-For", INSIDE), header];
        let answer = lab.request("GET", SIGN_IN, None, &headers, &Value::Null);
        assert_eq!(answer.status, 200, "{}", answer.text());
        assert_eq!(answer.header("set-cookie"), None);
        let reply = answer.json();
        assert_eq!(reply.get("data").is_some(), reply["kind"] == "done");
        reply["kind"].as_str().expect("a kind").to_owned()
    };

    let (ana, elsewhere, eva) = (signed("ana"), signed("ana"), signed("eva"));
    let bearer = |token: &str| format!("Bearer {token}");
    for token in [&ana, &elsewhere, &eva] {
        assert_eq!(kind(("Authorization", &bearer(token))), "done");
    }
    let everywhere = "/api/v1/sign-out?everywhere=true";
    let inside = [("X-Forwarded-For", INSIDE)];
    let out = lab.request("POST", everywhere, Some(&ana), &inside, &Value::Null);
    assert_eq!(out.status, 204, "{}", out.text());
    let records = open().into_people();
    let passwords = records.tables().table::<AccountRecord>("password");
    let mut record = passwords.get("eva").expect("read").expect("eva");
    record.disabled = true;
    passwords.put(record).expect("disabled");
    for token in [&ana, &elsewhere, &eva] {
        assert_eq!(kind(("Authorization", &bearer(token))), "more");
        assert_eq!(kind(("Cookie", &format!("__Host-areyto={token}"))), "more");
    }
}

#[test]
fn signing_in_is_done_with_what_the_client_keeps_as_its_data() {
    let lab = lab("answers-done");
    let ask = |accept: &str| {
        let headers = [("X-Forwarded-For", INSIDE), ("Accept", accept)];
        let answer = lab.request("POST", SIGN_IN, None, &headers, &typed("ana", PASSWORD));
        assert_eq!(answer.status, 200, "{}", answer.text());
        answer
    };
    let json = ask("application/json").json();
    assert_eq!(json["kind"], "done");
    assert_eq!(json.as_object().map(serde_json::Map::len), Some(2));
    let data = json["data"].as_object().expect("a map");
    let mut keys: Vec<&str> = data.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["device", "name", "rights", "seconds", "token"]);
    let wire: Kept = areyto_core::wire::decode(&ask(WIRE).body).expect("wire bytes");
    let mut wire = to_json(&wire);
    // Each sign-in has its own.
    for own in ["token", "device", "seconds"] {
        assert!(!wire["data"][own].is_null(), "{own}");
        wire["data"][own] = json["data"][own].clone();
    }
    assert_eq!(wire, json);
}

/// Kills the server when the test ends, however it ends.
struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_server_prints_no_password_token_or_device() {
    let plugins = support::plugins("answers-log-plugins");
    let state = support::Folder::new("answers-log");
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
    let mut made = areyto(&["password", "ana", "--group", "readers"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("areyto password");
    let mut typing = made.stdin.take().expect("its input");
    writeln!(typing, "{PASSWORD}").expect("typed");
    drop(typing);
    assert!(made.wait().expect("ended").success());

    let mut child = Child(
        areyto(&["serve"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("areyto serve"),
    );
    let mut out = BufReader::new(child.0.stdout.take().expect("its output"));
    let mut printed = String::new();
    out.read_line(&mut printed).expect("a line");
    let url = printed.trim().strip_prefix("listening on ").expect("a URL");
    let route = format!("{url}{SIGN_IN}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let send = |body: &str| {
        let request = agent
            .post(&route)
            .header("Content-Type", "application/json");
        let mut answer = request.send(body.as_bytes()).expect("an answer");
        let text = answer.body_mut().read_to_string().expect("text");
        serde_json::from_str::<Value>(&text).expect("JSON")
    };
    let signed = send(&typed("ana", PASSWORD).to_string());
    assert_eq!(signed["kind"], "done", "{signed}");
    let secret = |key: &str| signed["data"][key].as_str().expect("text").to_owned();
    let (token, mark) = (secret("token"), secret("device"));
    let guess = "a guess nobody made";
    let with_mark = json!({ "name": "ana", "password": guess, "device": mark });
    assert_eq!(send(&with_mark.to_string())["reason"], "failed");
    let broken = format!("{{\"name\":\"ana\",\"password\":\"{PASSWORD}\",\"token\":\"{token}\"");
    assert_eq!(send(&broken)["reason"], "bad_request");

    child.0.kill().expect("ended");
    out.read_to_string(&mut printed).expect("its output");
    let mut errors = child.0.stderr.take().expect("its errors");
    errors.read_to_string(&mut printed).expect("its errors");
    for secret in [PASSWORD, guess, &token, &mark] {
        assert!(!printed.contains(secret), "a secret in what it printed");
    }
}

/// What the app's client sends and what a node answers it, which the app's own test reads too
/// (`clients/app/test/certificate_test.dart`, which writes the request). `AREYTO_WRITE_SIGN_IN_CASES=1` writes the
/// answers again.
const CASES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../clients/app/test/certificate_sign_in.json"
);

/// Sends the app's request, its lines as they are, through a proxy that adds who asks and `certificate`.
fn proxied(lab: &Lab, request: &[Value], certificate: Option<&str>) -> (u16, Vec<u8>) {
    let mut lines: Vec<String> = request
        .iter()
        .map(|line| line.as_str().expect("a line").to_owned())
        .collect();
    lines.push(format!("X-Forwarded-For: {OUTSIDE}"));
    lines.extend(certificate.map(|shown| format!("X-Client-Cert: {shown}")));
    lines.push("Connection: close".to_owned());
    let mut stream = std::net::TcpStream::connect(lab.server.addr()).expect("a connection");
    let head = format!("{}\r\n\r\n", lines.join("\r\n"));
    stream.write_all(head.as_bytes()).expect("sent");
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).expect("an answer");
    let end = answer.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = answer.split_at(end.expect("a head") + 4);
    let head = String::from_utf8_lossy(head).to_lowercase();
    assert!(head.contains(&format!("content-type: {WIRE}")), "{head}");
    let status = head.split(' ').nth(1).expect("a status");
    // A compressed answer has no length of its own and comes in chunks.
    let body = if head.contains("transfer-encoding: chunked") {
        whole(body)
    } else {
        body.to_vec()
    };
    let body = if head.contains("content-encoding: gzip") {
        let mut plain = Vec::new();
        flate2::read::GzDecoder::new(&body[..])
            .read_to_end(&mut plain)
            .expect("gzip");
        plain
    } else {
        body
    };
    (status.parse().expect("a status"), body)
}

/// The chunks of an HTTP/1.1 body as one.
fn whole(mut chunked: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    loop {
        let line = chunked.windows(2).position(|w| w == b"\r\n");
        let (size, rest) = chunked.split_at(line.expect("a chunk's size"));
        let size = core::str::from_utf8(size).expect("a size");
        let size = usize::from_str_radix(size, 16).expect("a size");
        if size == 0 {
            return body;
        }
        body.extend_from_slice(&rest[2..2 + size]);
        chunked = &rest[2 + size + 2..];
    }
}

/// `answer` with what is new in each sign-in replaced, encoded again; one with nothing new as it is.
fn settled(answer: Vec<u8>) -> Vec<u8> {
    let value: Kept = areyto_core::wire::decode(&answer).expect("wire bytes");
    let mut json = to_json(&value);
    if json["kind"] != "done" {
        return answer;
    }
    for (key, is) in [
        ("token", json!("token-of-a-certificate")),
        ("device", json!("mark-of-the-device")),
        ("seconds", json!(1800)),
    ] {
        assert!(!json["data"][key].is_null(), "{key}: {json}");
        json["data"][key] = is;
    }
    areyto_core::wire::encode(&kept(&json.to_string())).expect("wire bytes")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn the_apps_client_is_answered_by_certificate_behind_a_proxy() {
    let lab = lab("answers-app");
    let identity = Identity::generate().expect("a certificate");
    let people = &lab.node.access;
    people
        .pin("ana", &identity.fingerprint().canonical())
        .expect("pinned");
    let mut cases: Value =
        serde_json::from_slice(&std::fs::read(CASES).expect("the cases")).expect("JSON");
    let request = cases["request"].as_array().expect("lines").clone();
    let (accepted, old) = (shown(&identity), shown(&expired()));
    let answers: Vec<Value> = [
        ("accepted", Some(accepted.as_str())),
        ("missing", None),
        ("expired", Some(old.as_str())),
    ]
    .into_iter()
    .map(|(name, certificate)| {
        let (status, body) = proxied(&lab, &request, certificate);
        json!({ "name": name, "status": status, "wire": hex(&settled(body)) })
    })
    .collect();
    let answers = Value::from(answers);
    if std::env::var("AREYTO_WRITE_SIGN_IN_CASES").is_ok_and(|v| v == "1") {
        cases["answers"] = answers;
        let text = serde_json::to_string_pretty(&cases).expect("JSON");
        std::fs::write(CASES, format!("{text}\n")).expect("written");
        return;
    }
    assert_eq!(cases["answers"], answers);
}
