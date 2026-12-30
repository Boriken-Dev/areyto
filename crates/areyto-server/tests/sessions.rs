//! Sign-ins are sessions in the catalog: each lasts as `[access] sign_in_s` and `sign_in_idle_s` say on a clock the
//! test moves, is listed where its account is signed in and ended there one by one, all but this one, or all; a
//! browser's cookie is renewed when the page asks who it is, and one from before sessions is taken once.

mod support;

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicI64, Ordering};
use core::time::Duration;

use areyto_api::guatiao::FromValue as _;
use areyto_core::{DbStore, Settings, Store as _};
use areyto_server::access::Access;
use areyto_server::config;
use areyto_server::gate::Gate;
use areyto_server::node::{Node, Proof};
use areyto_server::signins::{Lasting, Made};
use coqui_db::Location;
use serde_json::{Value, json};
use support::{Answer, Folder, Lab};

const DAY: i64 = 24 * 60 * 60;
const ORIGIN: &str = "https://media.example";
const CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                      Chrome/131.0.0.0 Safari/537.36";
const FIREFOX: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";

/// A clock the test moves.
#[derive(Clone)]
struct Clock(Arc<AtomicI64>);

impl Clock {
    fn on(node: &Node) -> Clock {
        let clock = Clock(Arc::new(AtomicI64::new(node.now())));
        let held = Arc::clone(&clock.0);
        node.set_clock(Arc::new(move || held.load(Ordering::SeqCst)));
        clock
    }

    fn pass(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

fn people(lab: &Lab) {
    for name in ["ana", "bea"] {
        lab.node
            .access
            .add_password(name, "a long secret phrase", &["readers"])
            .expect("an account");
    }
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
}

fn open(name: &str, lasting: Lasting) -> (Lab, Clock) {
    let lab = Lab::empty(name);
    people(&lab);
    lab.node.sign_ins.set_lasting(lasting);
    lab.node.set_public_url(ORIGIN);
    let clock = Clock::on(&lab.node);
    (lab, clock)
}

fn idle(days: i64) -> Lasting {
    Lasting {
        most: None,
        idle: Some(Duration::from_secs(
            u64::try_from(days * DAY).expect("days"),
        )),
    }
}

/// Signs `name` in as a program with `agent`: the token.
fn sign_in(lab: &Lab, name: &str, agent: &str) -> String {
    let answer = lab.request(
        "POST",
        "/api/v1/sign-in",
        None,
        &[("User-Agent", agent)],
        &json!({ "name": name, "password": "a long secret phrase" }),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let token = answer.json()["data"]["token"].clone();
    token.as_str().expect("a token").to_owned()
}

/// Signs `name` in as a page of the node's own: the cookie's value.
fn sign_in_page(lab: &Lab, name: &str) -> String {
    let answer = lab.request(
        "POST",
        "/api/v1/sign-in?cookie=true",
        None,
        &[("Origin", ORIGIN), ("User-Agent", FIREFOX)],
        &json!({ "name": name, "password": "a long secret phrase" }),
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    cookie_of(&answer).expect("the cookie")
}

/// The sign-in cookie an answer sets, and its `Max-Age`.
fn set_cookie(answer: &Answer) -> Option<(String, i64)> {
    answer
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .find_map(|(_, value)| {
            let value = value.strip_prefix("__Host-areyto=")?;
            let (token, rest) = value.split_once(';')?;
            let age = rest
                .split(';')
                .find_map(|part| part.trim().strip_prefix("Max-Age="))?
                .parse()
                .ok()?;
            Some((token.to_owned(), age))
        })
}

fn cookie_of(answer: &Answer) -> Option<String> {
    set_cookie(answer).map(|(token, _)| token)
}

fn with_cookie(lab: &Lab, method: &str, path: &str, cookie: &str) -> Answer {
    let header = format!("__Host-areyto={cookie}");
    lab.request(
        method,
        path,
        None,
        &[("Cookie", &header), ("Origin", ORIGIN)],
        &Value::Null,
    )
}

fn status(lab: &Lab, token: &str) -> u16 {
    lab.get_as("/api/v1/libraries", Some(token), &[]).status
}

fn account(lab: &Lab, token: &str) -> Value {
    let answer = lab.get_as("/api/v1/account", Some(token), &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

fn listed(lab: &Lab, token: &str) -> Vec<Value> {
    let answer = lab.get_as("/api/v1/account/sessions", Some(token), &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["sessions"]
        .as_array()
        .expect("sessions")
        .clone()
}

#[test]
fn a_sign_in_ends_when_unused_for_its_idle_time_and_each_use_moves_its_end() {
    let (lab, clock) = open("sessions-idle", idle(30));
    let token = sign_in(&lab, "ana", CHROME);
    assert_eq!(account(&lab, &token)["seconds"], 30 * DAY, "no fixed end");
    clock.pass(20 * DAY);
    assert_eq!(account(&lab, &token)["seconds"], 30 * DAY, "used, moved on");
    clock.pass(29 * DAY);
    assert_eq!(status(&lab, &token), 200, "29 days unused");
    clock.pass(30 * DAY);
    assert_eq!(status(&lab, &token), 401, "30 days unused");
}

#[test]
fn with_both_limits_a_sign_in_ends_at_whichever_comes_first() {
    let lasting = Lasting {
        most: Some(Duration::from_secs(3600)),
        idle: Some(Duration::from_secs(600)),
    };
    let (lab, clock) = open("sessions-both", lasting);
    let token = sign_in(&lab, "ana", CHROME);
    assert_eq!(account(&lab, &token)["seconds"], 600);
    for _ in 0..6 {
        clock.pass(540);
        assert_eq!(status(&lab, &token), 200, "used within ten minutes");
    }
    clock.pass(540);
    assert_eq!(status(&lab, &token), 401, "past the hour, used or not");
    let other = sign_in(&lab, "ana", CHROME);
    clock.pass(601);
    assert_eq!(status(&lab, &other), 401, "ten minutes unused");

    let (lab, clock) = open("sessions-neither", Lasting::default());
    let token = sign_in(&lab, "ana", CHROME);
    assert_eq!(account(&lab, &token)["seconds"], 12 * 60 * 60);
    clock.pass(12 * 60 * 60 - 1);
    assert_eq!(status(&lab, &token), 200);
    clock.pass(1);
    assert_eq!(status(&lab, &token), 401, "twelve hours from the sign-in");
}

#[test]
fn a_certificate_s_sign_in_never_outlives_the_certificate_nor_its_pin() {
    let (lab, clock) = open("sessions-certificate", idle(30));
    // A certificate's sign-in stands only where a proxy forwards certificates.
    let behind = config::Access {
        trusted_proxies: vec!["127.0.0.1".to_owned()],
        certificate_header: Some("X-Client-Cert".to_owned()),
        ..config::Access::default()
    };
    lab.node
        .set_gate(Gate::new(&behind).expect("a gate"))
        .expect("keyed");
    let ana = lab.node.access.by_name("ana").expect("read").expect("ana");
    let fingerprint = format!("sha256:{}", "ab".repeat(32));
    lab.node.access.pin("ana", &fingerprint).expect("pinned");
    let until = lab.node.now() + 3600;
    let made = |lab: &Lab| {
        lab.node
            .sign_ins
            .make(&Made {
                who: &ana,
                proof: &Proof::Certificate(fingerprint.clone()),
                certificate_until: Some(until),
                page: false,
                agent: None,
                from: None,
            })
            .expect("signed in")
    };
    let (token, signed) = made(&lab);
    assert_eq!(signed.left, Duration::from_secs(3600));
    assert_eq!(account(&lab, &token)["by"], "certificate");
    assert_eq!(listed(&lab, &token)[0]["ends_unix"], until);
    clock.pass(3599);
    assert_eq!(status(&lab, &token), 200);
    clock.pass(1);
    assert_eq!(status(&lab, &token), 401, "the certificate has ended");

    let (token, _) = {
        let fresh = lab.node.now() + 3600;
        lab.node
            .sign_ins
            .make(&Made {
                who: &ana,
                proof: &Proof::Certificate(fingerprint.clone()),
                certificate_until: Some(fresh),
                page: false,
                agent: None,
                from: None,
            })
            .expect("signed in")
    };
    assert_eq!(status(&lab, &token), 200);
    assert!(
        lab.node
            .access
            .unpin("ana", Some(&fingerprint))
            .expect("unpinned")
    );
    assert_eq!(status(&lab, &token), 401, "its pin is gone");
}

#[test]
fn a_cookie_is_renewed_where_the_page_asks_who_it_is() {
    let (lab, clock) = open("sessions-cookie", idle(30));
    let cookie = sign_in_page(&lab, "ana");
    clock.pass(10 * DAY);
    let asked = with_cookie(&lab, "GET", "/api/v1/account", &cookie);
    assert_eq!(asked.status, 200, "{}", asked.text());
    assert_eq!(asked.json()["seconds"], 30 * DAY);
    assert_eq!(
        set_cookie(&asked),
        Some((cookie.clone(), 30 * DAY)),
        "the same token, its end moved"
    );
    let program = sign_in(&lab, "ana", CHROME);
    assert_eq!(
        set_cookie(&lab.get_as("/api/v1/account", Some(&program), &[])),
        None,
        "a bearer has no cookie to renew"
    );
}

#[test]
fn where_an_account_is_signed_in_is_listed_and_each_ended_on_its_own() {
    let (lab, clock) = open("sessions-list", idle(30));
    let chrome = sign_in(&lab, "ana", CHROME);
    clock.pass(60);
    let page = sign_in_page(&lab, "ana");
    clock.pass(60);
    let third = sign_in(&lab, "ana", "curl/8.5.0");
    let bea = sign_in(&lab, "bea", CHROME);
    clock.pass(60);

    let sessions = listed(&lab, &chrome);
    assert_eq!(sessions.len(), 3, "{sessions:?}");
    assert_eq!(
        sessions[0]["device"], "Chrome on Windows",
        "the latest used first"
    );
    assert_eq!(sessions[1]["device"], "curl");
    assert_eq!(sessions[2]["device"], "Firefox on Linux");
    assert_eq!(sessions[0]["current"], true);
    assert_eq!(sessions[1]["current"], false);
    assert_eq!(sessions[0]["by"], "password");
    assert_eq!(sessions[0]["made_from"], "127.0.0.1");
    assert_eq!(sessions[0]["used_from"], "127.0.0.1");
    for session in &sessions {
        let id = session["id"].as_str().expect("an id");
        for token in [&chrome, &page, &third] {
            let secret = token.split_once('.').expect("id.secret").1;
            assert!(!session.to_string().contains(secret), "no secret listed");
            assert_ne!(id, token.as_str());
        }
    }

    // Another account's is none of ana's.
    let bea_id = listed(&lab, &bea)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let path = |id: &str| format!("/api/v1/account/sessions/{id}");
    assert_eq!(lab.delete_as(&path(&bea_id), Some(&chrome)).status, 404);
    assert_eq!(status(&lab, &bea), 200);

    // One of ana's own, from a page: only from a page of the node's own.
    let third_id = sessions[1]["id"].as_str().expect("an id").to_owned();
    let foreign = lab.request(
        "DELETE",
        &path(&third_id),
        None,
        &[
            ("Cookie", &format!("__Host-areyto={page}")),
            ("Origin", "https://elsewhere.example"),
        ],
        &Value::Null,
    );
    assert_eq!(foreign.status, 403, "{}", foreign.text());
    assert_eq!(
        with_cookie(&lab, "DELETE", &path(&third_id), &page).status,
        204
    );
    assert_eq!(status(&lab, &third), 401);
    assert_eq!(lab.delete_as(&path(&third_id), Some(&chrome)).status, 404);

    // All but this one.
    let others = lab.request(
        "POST",
        "/api/v1/sign-out?others=true",
        Some(&chrome),
        &[],
        &Value::Null,
    );
    assert_eq!(others.status, 204, "{}", others.text());
    assert_eq!(status(&lab, &page), 401);
    assert_eq!(status(&lab, &chrome), 200, "this one stands");
    assert_eq!(listed(&lab, &chrome).len(), 1);

    // A key lists its account's, and may end them; it is none itself.
    assert_eq!(listed(&lab, &lab.admin).len(), 0);
    assert_eq!(lab.delete_as(&path(&bea_id), Some(&lab.admin)).status, 404);

    // This one, by its id: signed out here.
    let own = listed(&lab, &chrome)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    assert_eq!(lab.delete_as(&path(&own), Some(&chrome)).status, 204);
    assert_eq!(status(&lab, &chrome), 401);
}

#[test]
fn signing_out_everywhere_and_removing_the_account_end_every_sign_in() {
    let (lab, _clock) = open("sessions-everywhere", idle(30));
    let one = sign_in(&lab, "ana", CHROME);
    let two = sign_in(&lab, "ana", FIREFOX);
    let bea = sign_in(&lab, "bea", CHROME);
    let everywhere = lab.request(
        "POST",
        "/api/v1/sign-out?everywhere=true",
        Some(&one),
        &[],
        &Value::Null,
    );
    assert_eq!(everywhere.status, 204);
    assert_eq!((status(&lab, &one), status(&lab, &two)), (401, 401));
    assert_eq!(status(&lab, &bea), 200, "another account's stands");
    assert!(lab.node.access.remove("bea").expect("removed"));
    assert_eq!(status(&lab, &bea), 401);
}

/// Two nodes over one catalog of people, as two processes are.
fn two(name: &str) -> (Lab, Lab, Clock, Folder) {
    let folder = Folder::new(name);
    let open = || {
        let store = DbStore::open(
            Location::file(&folder.0.join("catalog.db")),
            Settings::default(),
        )
        .expect("a catalog");
        Access::open(store, None).expect("people")
    };
    let one = Lab::over(&format!("{name}-one"), open());
    let other = Lab::over(&format!("{name}-two"), open());
    people(&one);
    let clock = Clock::on(&one.node);
    let held = Arc::clone(&clock.0);
    other
        .node
        .set_clock(Arc::new(move || held.load(Ordering::SeqCst)));
    for lab in [&one, &other] {
        lab.node.sign_ins.set_lasting(idle(30));
    }
    (one, other, clock, folder)
}

#[test]
fn two_processes_on_one_catalog_agree_on_a_sign_in_s_use_and_its_end() {
    let (one, other, clock, _folder) = two("sessions-two");
    let token = sign_in(&one, "ana", CHROME);
    assert_eq!(status(&other, &token), 200, "the other process takes it");
    clock.pass(20 * DAY);
    assert_eq!(status(&one, &token), 200);
    // Its use is written off the request, a while later.
    one.node.sign_ins.settle();
    clock.pass(25 * DAY);
    assert_eq!(
        status(&other, &token),
        200,
        "used 25 days ago, as the first process wrote"
    );
    let id = listed(&other, &token)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    assert_eq!(
        one.delete_as(&format!("/api/v1/account/sessions/{id}"), Some(&token))
            .status,
        204
    );
    assert_eq!(status(&other, &token), 401, "ended for both");
}

/// A sign-in ticket as a build before sessions made it: version 1, signed for the account's generation and id.
fn legacy(lab: &Lab, name: &str, lasts: i64) -> String {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    // The catalog's key, made by the first ticket.
    lab.node
        .issue_ticket("lab:lab:one", "nobody", None, None)
        .expect("a ticket");
    let key = lab
        .node
        .store()
        .setting("secret", "tickets")
        .expect("read")
        .expect("the key");
    let key = String::from_value(&key).expect("hex").into_bytes();
    let who = lab.node.access.by_name(name).expect("read").expect("there");
    let generation = lab.node.access.generation_made(name).expect("a generation");
    let person = format!("{generation} {}", who.person);
    let expires = u64::try_from((lab.node.now() + lasts) * 1000).expect("later");
    let name = [7_u8; 16];
    let expiry = expires.to_be_bytes();
    let parts: [&[u8]; 5] = [
        &[1_u8],
        &expiry,
        &name,
        person.as_bytes(),
        b"sign-in/password",
    ];
    let mac = coqui_access_kit::secret::mac(&key, "areyto/ticket", &parts);
    let mut wire = vec![1_u8];
    wire.extend_from_slice(&expires.to_be_bytes());
    wire.extend_from_slice(&name);
    wire.extend_from_slice(person.as_bytes());
    wire.extend_from_slice(&mac);
    URL_SAFE_NO_PAD.encode(wire)
}

#[test]
fn a_cookie_from_before_sessions_is_taken_once_and_an_old_bearer_stands_unlisted() {
    let (lab, _clock) = open("sessions-legacy", idle(30));
    let old = legacy(&lab, "ana", 3600);
    assert_eq!(status(&lab, &old), 200, "an old bearer stands");
    assert_eq!(account(&lab, &old)["seconds"], 3600);
    assert!(listed(&lab, &old).is_empty(), "and is not listed");
    assert_eq!(status(&lab, &old), 200, "taken as it is, again");

    let cookie = legacy(&lab, "ana", 3600);
    let taken = with_cookie(&lab, "GET", "/api/v1/account", &cookie);
    assert_eq!(taken.status, 200, "{}", taken.text());
    assert_eq!(taken.json()["seconds"], 30 * DAY);
    let (fresh, age) = set_cookie(&taken).expect("a new cookie");
    assert_ne!(fresh, cookie);
    assert_eq!(age, 30 * DAY);
    assert_eq!(
        with_cookie(&lab, "GET", "/api/v1/account", &cookie).status,
        401,
        "the old ticket is revoked"
    );
    let sessions = listed(&lab, &fresh);
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert_eq!(sessions[0]["current"], true);
    assert_eq!(sessions[0]["by"], "password");
}

#[test]
fn the_first_question_of_a_sign_in_renews_the_cookie_as_the_account_does() {
    let (lab, clock) = open("sessions-first-question", idle(30));
    let cookie = legacy(&lab, "ana", 3600);
    let taken = with_cookie(&lab, "GET", "/api/v1/sign-in", &cookie);
    assert_eq!(taken.json()["kind"], "done", "{}", taken.text());
    let (fresh, age) = set_cookie(&taken).expect("a session's cookie in place of the old one");
    assert_ne!(fresh, cookie);
    assert_eq!(age, 30 * DAY);
    clock.pass(10 * DAY);
    let later = with_cookie(&lab, "GET", "/api/v1/sign-in", &fresh);
    assert_eq!(later.json()["data"]["seconds"], 30 * DAY);
    assert_eq!(
        set_cookie(&later),
        Some((fresh, 30 * DAY)),
        "as long as it is told"
    );
}

/// A key's and a sign-in's stream tickets for an item that runs three hours: long enough to play it once, pauses
/// included, ending with the sign-in's session.
#[test]
fn a_stream_ticket_lasts_one_play_of_a_three_hour_item_and_ends_with_its_session() {
    let (lab, clock) = open("sessions-tickets", idle(30));
    lab.node
        .access
        .grant("group:readers", &["play.stream"])
        .expect("a grant");
    lab.library(&[("film.wav", &support::wav_second())]);
    lab.scan();
    let id = lab.ids("kind:track")[0].clone();
    {
        let mut store = lab.node.store();
        let mut item = store.item(&id).expect("read").expect("the film");
        item.shape
            .stream
            .get_or_insert_with(Default::default)
            .duration_ms = Some(3 * 60 * 60 * 1000);
        store.put_item(&item).expect("kept");
    }
    let path = format!("/api/v1/items/{}/ticket", support::item_ref(&id));
    let ticket = |token: &str| {
        let answer = lab.request("POST", &path, Some(token), &[], &Value::Null);
        assert_eq!(answer.status, 200, "{}", answer.text());
        let body = answer.json();
        (
            body["path"].as_str().expect("a path").to_owned(),
            body["seconds"].as_i64().expect("seconds"),
        )
    };
    let seven_hours = 7 * 60 * 60;
    let token = sign_in(&lab, "ana", CHROME);
    let (signed, seconds) = ticket(&token);
    assert_eq!(seconds, seven_hours, "the film twice over and an hour");
    let (keyed, seconds) = ticket(&lab.admin);
    assert_eq!(seconds, seven_hours);
    let read = |path: &str| lab.get_as(path, None, &[]).status;
    clock.pass(4 * 60 * 60);
    assert_eq!(read(&signed), 200, "past the hour, the film still plays");
    assert_eq!(read(&keyed), 200, "a key's too");
    let id = listed(&lab, &token)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    assert_eq!(
        lab.delete_as(&format!("/api/v1/account/sessions/{id}"), Some(&token))
            .status,
        204
    );
    assert_eq!(read(&signed), 401, "it ends with its session");
    assert_eq!(read(&keyed), 200, "a key's stands");
    clock.pass(3 * 60 * 60 + 1);
    assert_eq!(read(&keyed), 401, "and ends in its own time");

    // No longer than its session could last.
    lab.node.sign_ins.set_lasting(Lasting {
        most: Some(Duration::from_secs(2 * 60 * 60)),
        idle: None,
    });
    let token = sign_in(&lab, "ana", CHROME);
    assert_eq!(ticket(&token).1, 2 * 60 * 60);
}

const DORA: support::ldap::Entry = support::ldap::Entry {
    name: "dora",
    password: "a long secret phrase",
    group: "staff",
};
const ELI: support::ldap::Entry = support::ldap::Entry {
    name: "eli",
    password: "a long secret phrase",
    group: "staff",
};

/// A node whose people are the directory's, asked again each time a lookup is due, and an item they may stream.
fn directory_lab(name: &str) -> (Lab, Clock, support::ldap::Directory, String) {
    let directory = support::ldap::Directory::start(&[DORA, ELI]);
    let access =
        Access::in_memory().with_directory(support::ldap::accounts_uncached(&directory.url()));
    let lab = Lab::over(name, access);
    lab.node
        .access
        .grant("group:staff", &["read", "play.stream"])
        .expect("a grant");
    lab.node.sign_ins.set_lasting(idle(30));
    let clock = Clock::on(&lab.node);
    lab.library(&[("film.wav", &support::wav_second())]);
    lab.scan();
    let id = lab.ids("kind:track")[0].clone();
    (lab, clock, directory, id)
}

fn stream_ticket(lab: &Lab, token: &str, id: &str) -> String {
    let path = format!("/api/v1/items/{}/ticket", support::item_ref(id));
    let answer = lab.request("POST", &path, Some(token), &[], &Value::Null);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["path"].as_str().expect("a path").to_owned()
}

const RECHECK: i64 = 15 * 60;

#[test]
fn a_directory_s_account_disabled_or_gone_there_is_signed_out_and_its_groups_follow() {
    let (lab, clock, directory, id) = directory_lab("sessions-directory");
    let dora = sign_in(&lab, "dora", CHROME);
    let dora_tv = sign_in(&lab, "dora", FIREFOX);
    let eli = sign_in(&lab, "eli", CHROME);
    let ticket = stream_ticket(&lab, &dora_tv, &id);
    assert_eq!(status(&lab, &dora), 200);

    // Moved to another group: its rights follow the directory's next answer.
    let moved = support::ldap::Entry {
        group: "visitors",
        ..DORA
    };
    directory.set_people(&[moved.clone(), ELI]);
    assert_eq!(status(&lab, &dora), 200, "asked again only when due");
    clock.pass(RECHECK);
    assert_eq!(status(&lab, &dora), 200, "the last answer stands meanwhile");
    lab.node.sign_ins.settle();
    assert_eq!(status(&lab, &dora), 403, "in a group with no grant now");
    assert_eq!(account(&lab, &dora)["rights"], json!([]));

    // Disabled there: one sign-in's use finds it out, and every sign-in of it ends, the others' tickets too.
    directory.set_people_disabled(&[moved, ELI], &["dora"]);
    clock.pass(RECHECK);
    assert_eq!(lab.get_as("/api/v1/account", Some(&dora), &[]).status, 200);
    lab.node.sign_ins.settle();
    assert_eq!(
        lab.get_as(&ticket, None, &[]).status,
        401,
        "another device's ticket"
    );
    assert_eq!(
        lab.get_as("/api/v1/account", Some(&dora_tv), &[]).status,
        401
    );
    assert_eq!(lab.get_as("/api/v1/account", Some(&dora), &[]).status, 401);

    // Gone from it.
    directory.set_people(&[]);
    assert_eq!(status(&lab, &eli), 200, "its last answer, a recheck due");
    lab.node.sign_ins.settle();
    assert_eq!(status(&lab, &eli), 401);
}

#[test]
fn a_silent_directory_is_no_refusal_for_a_day_then_requests_wait_for_it() {
    let (lab, clock, directory, _) = directory_lab("sessions-silent");
    let dora = sign_in(&lab, "dora", CHROME);
    directory.silent(true);

    clock.pass(60 * 60);
    let asked = std::time::Instant::now();
    assert_eq!(status(&lab, &dora), 200, "silent for an hour");
    assert!(
        asked.elapsed() < Duration::from_secs(2),
        "the request does not wait on the directory"
    );
    lab.node.sign_ins.settle();
    assert_eq!(status(&lab, &dora), 200, "still");

    clock.pass(24 * 60 * 60);
    let unavailable = lab.get_as("/api/v1/libraries", Some(&dora), &[]);
    assert_eq!(unavailable.status, 503, "silent for 25 hours");
    assert_eq!(unavailable.json()["code"], "unavailable");
    lab.node.sign_ins.settle();
    assert_eq!(status(&lab, &dora), 503);

    directory.silent(false);
    clock.pass(RECHECK);
    assert_eq!(status(&lab, &dora), 503, "asked again, off the request");
    lab.node.sign_ins.settle();
    assert_eq!(status(&lab, &dora), 200, "not signed out meanwhile");
}
