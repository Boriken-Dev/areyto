//! Signing in from elsewhere: a trusted proxy on loopback says where a client is and which certificate it holds, and
//! the node offers a password inside and a certificate anywhere, refuses the rest before an account or a directory is
//! asked, asks again at every request a sign-in's token makes, and refuses tries past the limits.

mod support;

use areyto_server::access::Access;
use areyto_server::config;
use areyto_server::gate::Gate;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use coqui_access_kit::ThrottleLimits;
use coqui_peer_tls::Identity;
use serde_json::{Value, json};
use support::ldap::{Directory, Entry};
use support::{Answer, Lab};

const INSIDE: &str = "10.1.2.3";
const OUTSIDE: &str = "203.0.113.9";
const PASSWORD: &str = "a long secret phrase";

/// `[access]` trusting this machine as the proxy, a refusal answered at once, three failures at an account from one
/// address.
fn access() -> config::Access {
    let mut limits = ThrottleLimits::DEFAULT;
    limits.refusal_s = 0;
    limits.slow_s = 0;
    limits.per_account = 3;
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

fn header(identity: &Identity) -> String {
    STANDARD.encode(identity.certificate_der())
}

fn certificate() -> Identity {
    Identity::generate().expect("a certificate")
}

/// A client at `address`, holding `certificate`, whose requests carry `token`.
#[derive(Clone, Copy)]
struct Client<'a> {
    lab: &'a Lab,
    address: &'a str,
    certificate: Option<&'a Identity>,
    token: Option<&'a str>,
}

impl<'a> Client<'a> {
    fn at(lab: &'a Lab, address: &'a str) -> Client<'a> {
        Client {
            lab,
            address,
            certificate: None,
            token: None,
        }
    }
    fn with(mut self, certificate: &'a Identity) -> Client<'a> {
        self.certificate = Some(certificate);
        self
    }
    fn by(mut self, token: &'a str) -> Client<'a> {
        self.token = Some(token);
        self
    }
    fn send(&self, method: &str, path: &str, body: &Value) -> Answer {
        let shown = self.certificate.map(header);
        let mut headers = vec![("X-Forwarded-For", self.address)];
        if let Some(shown) = &shown {
            headers.push(("X-Client-Cert", shown));
        }
        self.lab.request(method, path, self.token, &headers, body)
    }
    fn get(&self, path: &str) -> Answer {
        self.send("GET", path, &Value::Null)
    }
    fn password(&self, name: &str, password: &str) -> Answer {
        let body = json!({ "name": name, "password": password });
        self.send("POST", "/api/v1/sign-in", &body)
    }
    fn by_certificate(&self) -> Answer {
        self.send("POST", "/api/v1/sign-in/certificate", &Value::Null)
    }
}

fn token(answer: &Answer) -> String {
    assert_eq!(answer.status, 200, "{}", answer.text());
    let token = answer.json()["data"]["token"].clone();
    token.as_str().expect("a token").to_owned()
}

/// A sign-in refused.
#[track_caller]
fn denied(answer: &Answer, status: u16, reason: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(answer.json()["kind"], "refused", "{}", answer.text());
    assert_eq!(answer.json()["reason"], reason, "{}", answer.text());
}

/// Any other route's refusal.
#[track_caller]
fn refused(answer: &Answer, status: u16, code: &str) {
    assert_eq!(answer.status, status, "{}", answer.text());
    assert_eq!(answer.json()["code"], code, "{}", answer.text());
}

#[test]
fn the_methods_offered_are_those_of_where_the_caller_is() {
    let lab = lab("remote-offers");
    let identity = certificate();
    let offered = |client: Client| client.get("/api/v1/sign-in").json();
    let first = |methods: &[&str], certificate: bool| json!({ "kind": "more", "methods": methods, "next": false, "certificate": certificate });
    assert_eq!(
        offered(Client::at(&lab, INSIDE)),
        first(&["password", "certificate"], false)
    );
    assert_eq!(
        offered(Client::at(&lab, OUTSIDE).with(&identity)),
        first(&["certificate"], true)
    );
    for unknown in ["", "127.0.0.1", "nowhere"] {
        assert_eq!(
            offered(Client::at(&lab, unknown))["methods"],
            json!(["certificate"]),
            "{unknown:?} is no address inside"
        );
    }
    // The proxy is no longer trusted: its headers are any client's words.
    behind(&lab, &config::Access::default());
    assert_eq!(
        offered(Client::at(&lab, OUTSIDE).with(&identity)),
        first(&["password"], false)
    );
}

#[test]
fn a_password_from_outside_is_refused_and_no_directory_is_asked() {
    let bea = Entry {
        name: "bea",
        password: PASSWORD,
        group: "readers",
    };
    let directory = Directory::start(core::slice::from_ref(&bea));
    let accounts = support::ldap::accounts(&directory.url());
    let lab = Lab::over(
        "remote-directory",
        Access::in_memory().with_directory(accounts),
    );
    behind(&lab, &access());
    let (inside, outside) = (Client::at(&lab, INSIDE), Client::at(&lab, OUTSIDE));

    denied(&outside.password("bea", PASSWORD), 403, "not_offered");
    let shapeless = outside.send("POST", "/api/v1/sign-in", &json!({}));
    denied(&shapeless, 403, "not_offered");
    assert_eq!(directory.people_bound(), 0, "nobody was asked");

    let signed = token(&inside.password("bea", PASSWORD));
    assert_eq!(inside.by(&signed).get("/api/v1/sign-in").status, 200);
    let before = directory.binds_as(&bea.dn());
    for _ in 0..3 {
        denied(&inside.password("bea", "wrong"), 401, "failed");
    }
    assert_eq!(directory.binds_as(&bea.dn()), before + 3);
    for password in ["wrong", PASSWORD] {
        denied(&inside.password("bea", password), 429, "too_many_attempts");
        denied(&inside.password("BEA", password), 429, "too_many_attempts");
    }
    assert_eq!(
        directory.binds_as(&bea.dn()),
        before + 3,
        "a try past the limit counts toward no lockout there"
    );
}

#[test]
fn a_directory_that_does_not_answer_is_no_refusal_and_counts_no_try() {
    let directory = Directory::start(&[]);
    let accounts = support::ldap::accounts(&directory.url());
    let lab = Lab::over(
        "remote-unanswered",
        Access::in_memory().with_directory(accounts),
    );
    behind(&lab, &access());
    drop(directory);
    let inside = Client::at(&lab, INSIDE);
    for _ in 0..12 {
        denied(&inside.password("bea", PASSWORD), 503, "unavailable");
    }
}

#[test]
fn a_password_sign_in_ends_when_it_is_used_from_outside() {
    let lab = lab("remote-resume");
    let (inside, outside) = (Client::at(&lab, INSIDE), Client::at(&lab, OUTSIDE));
    let signed = token(&inside.password("ana", PASSWORD));
    assert_eq!(inside.by(&signed).get("/api/v1/libraries").status, 200);
    refused(
        &outside.by(&signed).get("/api/v1/libraries"),
        401,
        "unauthorized",
    );
    refused(
        &inside.by(&signed).get("/api/v1/libraries"),
        401,
        "unauthorized",
    );
    let key = lab.admin.clone();
    assert_eq!(
        outside.by(&key).get("/api/v1/libraries").status,
        200,
        "a key is held to no sign-in rule"
    );
}

#[test]
fn a_certificate_pinned_inside_signs_in_from_outside() {
    let lab = lab("remote-enrol");
    let identity = certificate();
    let fingerprint = identity.fingerprint().canonical();
    let (inside, outside) = (
        Client::at(&lab, INSIDE).with(&identity),
        Client::at(&lab, OUTSIDE).with(&identity),
    );
    denied(&outside.by_certificate(), 401, "certificate_not_enrolled");
    let admin = lab.admin.clone();
    let waiting = inside.by(&admin).get("/api/v1/certificates/waiting").json();
    assert_eq!(
        waiting["waiting"][0]["fingerprint"], fingerprint,
        "{waiting}"
    );
    assert_eq!(waiting["waiting"][0]["address"], OUTSIDE, "{waiting}");

    let signed = token(&inside.password("ana", PASSWORD));
    let me = inside.by(&signed);
    assert_eq!(me.get("/api/v1/certificates/waiting").status, 403);
    let route = "/api/v1/account/certificates";
    let again = json!({ "password": PASSWORD });
    refused(
        &me.send("PUT", route, &json!({ "password": "wrong" })),
        401,
        "unauthorized",
    );
    refused(
        &Client::at(&lab, INSIDE)
            .by(&signed)
            .send("PUT", route, &again),
        401,
        "no_certificate",
    );
    assert_eq!(
        me.get(route).json(),
        json!({ "taken": true, "certificates": [] })
    );
    let pinned = me.send("PUT", route, &again);
    assert_eq!(pinned.status, 200, "{}", pinned.text());
    let own = json!({ "fingerprint": fingerprint, "presented": true });
    assert_eq!(pinned.json(), own);
    assert_eq!(
        me.get(route).json(),
        json!({ "taken": true, "certificates": [own] })
    );
    let waiting = inside.by(&admin).get("/api/v1/certificates/waiting").json();
    assert_eq!(waiting, json!({ "waiting": [] }));

    let answer = outside.by_certificate();
    assert_eq!(answer.json()["data"]["name"], "ana", "{}", answer.text());
    let far = token(&answer);
    assert_eq!(outside.by(&far).get("/api/v1/libraries").status, 200);
    assert_eq!(inside.by(&far).get("/api/v1/libraries").status, 200);
    refused(
        &outside.by(&far).send("PUT", route, &again),
        403,
        "not_offered",
    );

    let path = format!("{route}/{fingerprint}");
    assert_eq!(
        outside.by(&far).send("DELETE", &path, &Value::Null).status,
        204
    );
    refused(
        &outside.by(&far).get("/api/v1/libraries"),
        401,
        "unauthorized",
    );
    denied(&outside.by_certificate(), 401, "certificate_not_enrolled");
    let missing = Client::at(&lab, INSIDE)
        .by(&admin)
        .send("DELETE", &path, &Value::Null);
    assert_eq!(missing.status, 404, "one removes one's own alone");
}

#[test]
fn a_certificate_missing_or_expired_is_told_apart() {
    let lab = lab("remote-certificates");
    let outside = Client::at(&lab, OUTSIDE);
    denied(&outside.by_certificate(), 401, "no_certificate");
    let garbage = [("X-Forwarded-For", OUTSIDE), ("X-Client-Cert", "garbage")];
    let route = "/api/v1/sign-in/certificate";
    denied(
        &lab.request("POST", route, None, &garbage, &Value::Null),
        401,
        "no_certificate",
    );
    let now = std::time::SystemTime::now();
    let hour = core::time::Duration::from_secs(60 * 60);
    let old = Identity::builder()
        .not_before(now - hour * 2)
        .not_after(now - hour)
        .generate()
        .expect("a certificate");
    let people = &lab.node.access;
    people
        .pin("ana", &old.fingerprint().canonical())
        .expect("pinned");
    denied(
        &outside.with(&old).by_certificate(),
        401,
        "certificate_expired",
    );

    let short = Identity::builder()
        .not_before(now - hour)
        .not_after(now + hour)
        .generate()
        .expect("a certificate");
    people
        .pin("ana", &short.fingerprint().canonical())
        .expect("pinned");
    let signed = outside.with(&short).by_certificate();
    let seconds = signed.json()["data"]["seconds"].as_u64().expect("seconds");
    assert!(
        (3000..=3600).contains(&seconds),
        "no longer than the certificate: {seconds}"
    );
}

#[test]
fn an_account_made_again_ends_the_sign_ins_and_pins_of_the_first() {
    let lab = lab("remote-again");
    let identity = certificate();
    let outside = Client::at(&lab, OUTSIDE).with(&identity);
    let people = &lab.node.access;
    let fingerprint = identity.fingerprint().canonical();
    people.pin("ana", &fingerprint).expect("pinned");
    let far = token(&outside.by_certificate());
    assert!(people.remove("ana").expect("removed"));
    people
        .add_password("ana", PASSWORD, &["readers"])
        .expect("an account");
    refused(
        &outside.by(&far).get("/api/v1/libraries"),
        401,
        "unauthorized",
    );
    denied(&outside.by_certificate(), 401, "certificate_not_enrolled");
}

#[test]
fn certificates_and_enrolment_are_throttled_too() {
    let lab = lab("remote-throttle");
    let outside = Client::at(&lab, OUTSIDE);
    for _ in 0..10 {
        denied(
            &outside.with(&certificate()).by_certificate(),
            401,
            "certificate_not_enrolled",
        );
    }
    let known = certificate();
    let people = &lab.node.access;
    people
        .pin("ana", &known.fingerprint().canonical())
        .expect("pinned");
    denied(
        &outside.with(&known).by_certificate(),
        429,
        "too_many_attempts",
    );
    let elsewhere = Client::at(&lab, "198.51.100.7").with(&known);
    assert_eq!(elsewhere.by_certificate().status, 200);

    let inside = Client::at(&lab, INSIDE).with(&known);
    let signed = token(&inside.password("ana", PASSWORD));
    let me = inside.by(&signed);
    let route = "/api/v1/account/certificates";
    for _ in 0..3 {
        refused(
            &me.send("PUT", route, &json!({ "password": "wrong" })),
            401,
            "unauthorized",
        );
    }
    refused(
        &me.send("PUT", route, &json!({ "password": PASSWORD })),
        429,
        "too_many_tries",
    );
}

#[test]
fn a_refusal_takes_as_long_as_the_limits_say() {
    let lab = lab("remote-slow");
    let mut access = access();
    access.throttle.0.refusal_s = 1;
    behind(&lab, &access);
    let inside = Client::at(&lab, INSIDE);
    for name in ["ana", "nobody"] {
        let started = std::time::Instant::now();
        assert_eq!(inside.password(name, "wrong").status, 401);
        assert!(started.elapsed() >= core::time::Duration::from_secs(1));
    }
}

#[test]
fn a_bearer_key_is_no_sign_in_and_is_never_held_by_the_limits() {
    let lab = lab("remote-key-free");
    let key = lab.node.access.add_key("bot", &["readers"]).expect("a key");
    let held = Client::at(&lab, INSIDE);
    for at in 0..10 {
        let name = format!("nobody-{at}");
        denied(&held.password(&name, "wrong"), 401, "failed");
    }
    denied(&held.password("ana", PASSWORD), 429, "too_many_attempts");
    assert_eq!(held.by(&key).get(LIBRARIES).status, 200);

    let guessing = Client::at(&lab, "10.9.8.7");
    for _ in 0..20 {
        refused(&guessing.by("ck_wrong").get(LIBRARIES), 401, "unauthorized");
    }
    token(&guessing.password("ana", PASSWORD));
}

const SITE: &str = "https://media.example.org";
const LIBRARIES: &str = "/api/v1/libraries";

/// The one cookie `answer` sets, as the browser sends it back, and its attributes.
fn cookie(answer: &Answer) -> (String, Vec<String>) {
    let set = answer.header("set-cookie").expect("a cookie");
    let mut parts = set.split("; ").map(ToOwned::to_owned);
    (parts.next().expect("a pair"), parts.collect())
}

/// A sign-in by a page of the node's own, and the cookie it left.
fn signed_page(lab: &Lab) -> String {
    let body = json!({ "name": "ana", "password": PASSWORD });
    let headers = [("X-Forwarded-For", INSIDE), ("Origin", SITE)];
    let signed = lab.request("POST", "/api/v1/sign-in?cookie=true", None, &headers, &body);
    let token = token(&signed);
    let (pair, attributes) = cookie(&signed);
    assert_eq!(pair, format!("__Host-areyto={token}"));
    let wanted = [
        "Max-Age=43200",
        "Path=/",
        "Secure",
        "HttpOnly",
        "SameSite=Strict",
    ];
    assert_eq!(attributes, wanted);
    pair
}

#[test]
fn a_page_signs_in_for_a_cookie_that_reads_and_changes_things_from_that_page_alone() {
    let lab = lab("remote-cookie");
    lab.node.set_public_url("https://Media.example.org:443/");
    let cookie = signed_page(&lab);
    let ask = |method: &str, path: &str, more: &[(&str, &str)]| {
        let mut headers = vec![("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
        headers.extend(more);
        lab.request(method, path, None, &headers, &Value::Null)
    };
    assert_eq!(ask("GET", LIBRARIES, &[]).status, 200);
    let bad_bearer = ask("GET", LIBRARIES, &[("Authorization", "Bearer none")]);
    refused(&bad_bearer, 401, "unauthorized");
    let two = ask("GET", LIBRARIES, &[("Cookie", "__Host-areyto=other")]);
    refused(&two, 401, "unauthorized");
    for foreign in [
        &[][..],
        &[("Origin", "https://evil.example.org")],
        &[("Origin", "null")],
        &[("Origin", "http://media.example.org")],
    ] {
        refused(
            &ask("DELETE", "/api/v1/sign-in", foreign),
            403,
            "foreign_origin",
        );
    }
    let out = ask("DELETE", "/api/v1/sign-in", &[("Origin", SITE)]);
    assert_eq!(out.status, 204, "{}", out.text());
    let gone = out.header("set-cookie").expect("the cookie is taken back");
    assert!(gone.starts_with("__Host-areyto=; Max-Age=0; "), "{gone}");
    refused(&ask("GET", LIBRARIES, &[]), 401, "unauthorized");
}

#[test]
fn a_cookie_is_set_for_a_page_of_the_nodes_own_and_holds_no_key() {
    let lab = lab("remote-cookie-set");
    let identity = certificate();
    let people = &lab.node.access;
    people
        .pin("ana", &identity.fingerprint().canonical())
        .expect("pinned");
    let shown = header(&identity);
    let route = "/api/v1/sign-in/certificate?cookie=true";
    let ask = |origin: Option<&str>| {
        let mut headers = vec![("X-Forwarded-For", OUTSIDE), ("X-Client-Cert", &*shown)];
        headers.extend(origin.map(|origin| ("Origin", origin)));
        lab.request("POST", route, None, &headers, &Value::Null)
    };
    denied(&ask(Some(SITE)), 403, "foreign_origin");
    lab.node.set_public_url(SITE);
    denied(&ask(None), 403, "foreign_origin");
    denied(
        &ask(Some("https://evil.example.org")),
        403,
        "foreign_origin",
    );
    let signed = ask(Some(SITE));
    assert_eq!(
        cookie(&signed).0,
        format!("__Host-areyto={}", token(&signed))
    );

    let key = format!("__Host-areyto={}", lab.admin);
    let headers = [("X-Forwarded-For", INSIDE), ("Cookie", &*key)];
    let keyed = lab.request("GET", LIBRARIES, None, &headers, &Value::Null);
    refused(&keyed, 401, "unauthorized");
}

#[test]
fn the_event_socket_takes_the_cookie_from_the_nodes_own_page_alone() {
    use tungstenite::client::IntoClientRequest as _;
    let lab = lab("remote-cookie-events");
    lab.node.set_public_url(SITE);
    let cookie = signed_page(&lab);
    let open = |origin: Option<&str>| {
        let url = format!("ws://{}/api/v1/events", lab.server.addr());
        let mut request = url.into_client_request().expect("a request");
        let headers = request.headers_mut();
        headers.insert("X-Forwarded-For", INSIDE.parse().expect("a header"));
        headers.insert("Cookie", cookie.parse().expect("a header"));
        if let Some(origin) = origin {
            headers.insert("Origin", origin.parse().expect("a header"));
        }
        let stream = std::net::TcpStream::connect(lab.server.addr()).expect("a connection");
        tungstenite::client(request, stream).is_ok()
    };
    assert!(open(Some(SITE)));
    assert!(!open(None));
    assert!(!open(Some("https://evil.example.org")));
}

#[test]
fn a_page_signed_in_by_its_cookie_draws_an_items_picture() {
    let lab = lab("remote-cookie-artwork");
    lab.node.set_public_url(SITE);
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(80, 40, image::Rgb([9, 9, 9])))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .expect("a picture");
    lab.library(&[("photo.png", &png)]);
    lab.scan();
    let id = lab.ids("").remove(0);
    let path = format!(
        "/api/v1/items/{}/artwork/thumb?edge=64",
        support::item_ref(&id)
    );
    let cookie = signed_page(&lab);
    let headers = [("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
    let drawn = lab.request("GET", &path, None, &headers, &Value::Null);
    assert_eq!(drawn.status, 200, "{}", drawn.text());
    assert_eq!(drawn.header("content-type"), Some("image/jpeg"));
}

/// Every cookie `answer` sets, as `name=value` and its attributes.
fn cookies(answer: &Answer) -> Vec<(String, Vec<String>)> {
    answer
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, set)| {
            let mut parts = set.split("; ").map(ToOwned::to_owned);
            (parts.next().expect("a pair"), parts.collect())
        })
        .collect()
}

#[test]
fn a_known_device_signs_in_while_guessers_elsewhere_hold_the_account_until_it_signs_out_everywhere()
{
    let lab = lab("remote-devices");
    lab.node.set_public_url(SITE);
    let mut access = access();
    access.throttle.0.per_account_all = 2;
    behind(&lab, &access);
    let home = Client::at(&lab, INSIDE);
    let page = [("X-Forwarded-For", INSIDE), ("Origin", SITE)];
    let body = json!({ "name": "ana", "password": PASSWORD });
    let signed = lab.request("POST", "/api/v1/sign-in?cookie=true", None, &page, &body);
    let mark = signed.json()["data"]["device"]
        .as_str()
        .expect("a device's mark")
        .to_owned();
    let device = cookies(&signed)
        .into_iter()
        .find(|(pair, _)| pair.starts_with("__Host-areyto-device="))
        .expect("the device's cookie");
    assert_eq!(device.0, format!("__Host-areyto-device={mark}"));
    for wanted in ["Path=/", "Secure", "HttpOnly", "SameSite=Strict"] {
        assert!(device.1.iter().any(|a| a == wanted), "{wanted}: {device:?}");
    }

    for guesser in ["10.9.0.1", "10.9.0.2"] {
        denied(
            &Client::at(&lab, guesser).password("ana", "wrong"),
            401,
            "failed",
        );
    }
    denied(
        &Client::at(&lab, "10.9.0.3").password("ana", PASSWORD),
        429,
        "too_many_attempts",
    );
    denied(&home.password("ana", PASSWORD), 429, "too_many_attempts");
    let with_mark = || {
        let body = json!({ "name": "ana", "password": PASSWORD, "device": mark });
        home.send("POST", "/api/v1/sign-in", &body)
    };
    let first = token(&with_mark());
    let cookie = format!("__Host-areyto-device={mark}");
    let from_browser = [("X-Forwarded-For", INSIDE), ("Cookie", cookie.as_str())];
    let second = token(&lab.request("POST", "/api/v1/sign-in", None, &from_browser, &body));
    let elsewhere = Client::at(&lab, "10.9.0.3").by(&lab.admin);
    assert_eq!(
        elsewhere.get(LIBRARIES).status,
        200,
        "a key is no sign-in and is never held to the limits"
    );

    let out = home
        .by(&first)
        .send("POST", "/api/v1/sign-out?everywhere=true", &Value::Null);
    assert_eq!(out.status, 204, "{}", out.text());
    refused(&home.by(&first).get(LIBRARIES), 401, "unauthorized");
    refused(&home.by(&second).get(LIBRARIES), 401, "unauthorized");
    denied(&with_mark(), 429, "too_many_attempts");
    assert_eq!(elsewhere.get(LIBRARIES).status, 200, "keys are untouched");
}

#[test]
fn signing_out_ends_the_one_sign_in_and_a_key_signs_out_of_nothing() {
    let lab = lab("remote-sign-out");
    let inside = Client::at(&lab, INSIDE);
    let (one, two) = (
        token(&inside.password("ana", PASSWORD)),
        token(&inside.password("ana", PASSWORD)),
    );
    let out = inside
        .by(&one)
        .send("POST", "/api/v1/sign-out", &Value::Null);
    assert_eq!(out.status, 204, "{}", out.text());
    refused(&inside.by(&one).get(LIBRARIES), 401, "unauthorized");
    assert_eq!(inside.by(&two).get(LIBRARIES).status, 200);
    refused(
        &inside
            .by(&lab.admin)
            .send("POST", "/api/v1/sign-out", &Value::Null),
        400,
        "bad_request",
    );
}

const ACCOUNT: &str = "/api/v1/account";

#[test]
fn the_account_route_says_who_asks_by_what_and_for_how_long() {
    let lab = lab("remote-account");
    lab.node.set_public_url(SITE);
    let inside = Client::at(&lab, INSIDE);
    let lasts = 43_200;
    let between = |answer: &Value| {
        let left = answer["seconds"].as_u64().expect("seconds left");
        assert!(left <= lasts && left >= lasts - 60, "{answer}");
    };

    let bearer = inside
        .by(&token(&inside.password("ana", PASSWORD)))
        .get(ACCOUNT);
    assert_eq!(bearer.status, 200, "{}", bearer.text());
    let asked = bearer.json();
    assert_eq!(asked["name"], "ana");
    let rights = asked["rights"].as_array().expect("rights").clone();
    assert!(rights.iter().any(|r| r == "view"), "{asked}");
    assert!(!rights.iter().any(|r| r == "manage"), "{asked}");
    assert_eq!(asked["by"], "password");
    between(&asked);

    let cookie = signed_page(&lab);
    let headers = [("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
    let by_cookie = lab.request("GET", ACCOUNT, None, &headers, &Value::Null);
    assert_eq!(by_cookie.status, 200, "{}", by_cookie.text());
    assert_eq!(by_cookie.json()["by"], "password");
    between(&by_cookie.json());

    let identity = certificate();
    lab.node
        .access
        .pin("ana", &identity.fingerprint().canonical())
        .expect("pinned");
    let outside = Client::at(&lab, OUTSIDE).with(&identity);
    let pinned = outside.by(&token(&outside.by_certificate())).get(ACCOUNT);
    assert_eq!(pinned.json()["by"], "certificate", "{}", pinned.text());

    let keyed = inside.by(&lab.admin).get(ACCOUNT).json();
    assert_eq!(keyed["by"], "key", "{keyed}");
    assert_eq!(keyed["seconds"], Value::Null, "{keyed}");
    assert!(
        keyed["rights"]
            .as_array()
            .is_some_and(|r| r.iter().any(|r| r == "manage")),
        "{keyed}"
    );

    refused(&inside.get(ACCOUNT), 401, "unauthorized");
    refused(&inside.by("not a token").get(ACCOUNT), 401, "unauthorized");
    let out = lab.request(
        "POST",
        "/api/v1/sign-out",
        None,
        &[
            ("X-Forwarded-For", INSIDE),
            ("Cookie", &*cookie),
            ("Origin", SITE),
        ],
        &Value::Null,
    );
    assert_eq!(out.status, 204, "{}", out.text());
    let after = lab.request("GET", ACCOUNT, None, &headers, &Value::Null);
    refused(&after, 401, "unauthorized");
}

#[test]
fn a_cookie_changes_things_from_the_nodes_own_page_alone() {
    let lab = lab("remote-cookie-origin");
    lab.node.set_public_url(SITE);
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.scan();
    let id = lab.ids("").remove(0);
    let path = format!("/api/v1/items/{}/state/hidden", support::item_ref(&id));
    let cookie = signed_page(&lab);
    let hide = |origin: Option<&str>| {
        let mut headers = vec![("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
        headers.extend(origin.map(|origin| ("Origin", origin)));
        lab.request("PUT", &path, None, &headers, &json!({ "hidden": true }))
    };
    refused(&hide(None), 403, "foreign_origin");
    refused(
        &hide(Some("https://evil.example.org")),
        403,
        "foreign_origin",
    );
    let hidden = hide(Some(SITE));
    assert_eq!(hidden.status, 200, "{}", hidden.text());

    let everywhere = |origin: Option<&str>| {
        let mut headers = vec![("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
        headers.extend(origin.map(|origin| ("Origin", origin)));
        let route = "/api/v1/sign-out?everywhere=true";
        lab.request("POST", route, None, &headers, &Value::Null)
    };
    refused(&everywhere(None), 403, "foreign_origin");
    let out = everywhere(Some(SITE));
    assert_eq!(out.status, 204, "{}", out.text());
    let gone = out.header("set-cookie").expect("the cookie is taken back");
    assert!(gone.starts_with("__Host-areyto=; Max-Age=0; "), "{gone}");
    let headers = [("X-Forwarded-For", INSIDE), ("Cookie", &*cookie)];
    let after = lab.request("GET", ACCOUNT, None, &headers, &Value::Null);
    refused(&after, 401, "unauthorized");
}
