//! A client certificate nobody pinned signs in as the directory's account it names, by the rules configured and only
//! where the proxy checked it against an authority; a pin comes first, and whatever leaves the account in doubt is
//! refused.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use std::path::Path;

use areyto_server::access::{Access, Judged};
use areyto_server::caller::{Forwarded, Presented, caller, proxies};
use areyto_server::config;
use areyto_server::gate::Gate;
use areyto_server::signins::RECHECK;
use axum::http::{HeaderMap, HeaderValue};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use coqui_access_kit::matcher::{MatchRule, Matcher, MatcherConfig};
use coqui_access_ldap::LdapAccounts;
use rcgen::{CertificateParams, DnType, KeyPair};
use serde_json::{Value, json};
use support::ldap::{Directory, Entry};
use support::{Answer, Lab};

const HEADER: &str = "X-Client-Cert";
const OUTSIDE: &str = "203.0.113.9";

fn entry(name: &'static str) -> Entry {
    Entry {
        name,
        password: "a long secret phrase",
        group: "readers",
    }
}

/// A certificate whose subject's common name is `name`, as the header carries it.
fn certificate(name: &str) -> String {
    let mut params = CertificateParams::new(Vec::new()).expect("parameters");
    params.distinguished_name.push(DnType::CommonName, name);
    let key = KeyPair::generate().expect("a key");
    let made = params.self_signed(&key).expect("a certificate");
    STANDARD.encode(made.der())
}

/// The certificate in `header` as a proxy presents it, `verified` when that proxy checks authorities.
fn presented(header: &str, verified: bool) -> Presented {
    let proxies = proxies(&["10.0.0.1".to_owned()], None, Some(HEADER), verified).expect("proxies");
    let mut headers = HeaderMap::new();
    headers.insert(HEADER, HeaderValue::from_str(header).expect("a value"));
    match caller(&proxies, "10.0.0.1".parse().ok(), &headers).certificate {
        Forwarded::Certificate(presented) => *presented,
        other => panic!("no certificate: {other:?}"),
    }
}

fn matcher(rules: Vec<MatchRule>) -> Matcher {
    let mut config = MatcherConfig::default();
    config.rule = rules;
    Matcher::new(config).expect("rules")
}

fn by_common_name() -> MatchRule {
    MatchRule::new("name", "{subject.cn}")
}

/// The directory's accounts, asked by filter too.
fn accounts(directory: &Directory) -> LdapAccounts {
    support::ldap::accounts_filtered(&directory.url())
}

fn access(directory: &Directory, rules: Vec<MatchRule>) -> Access {
    Access::in_memory()
        .with_directory(accounts(directory))
        .with_certificate_match(matcher(rules))
}

#[track_caller]
fn named(access: &Access, header: &str) -> Option<String> {
    match access
        .by_certificate(&presented(header, true), None)
        .expect("judged")
    {
        Judged::Named(who) => Some(who.name),
        Judged::Unpinned => None,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_certificate_an_authority_checked_is_the_account_it_names() {
    let directory = Directory::start(&[entry("bea"), entry("cy")]);
    let access = access(&directory, vec![by_common_name()]);
    let bea = certificate("bea");
    assert_eq!(named(&access, &bea).as_deref(), Some("bea"));
    assert_eq!(access.waiting().expect("read"), [], "it waits for no pin");
    assert_eq!(named(&access, &certificate("dee")), None, "nobody there");
    assert_eq!(access.waiting().expect("read").len(), 1, "that one waits");

    assert_eq!(
        access.by_certificate(&presented(&bea, false), None),
        Ok(Judged::Unpinned),
        "one no authority checked says nothing of who holds it"
    );
    directory.set_people_disabled(&[entry("bea"), entry("cy")], &["bea"]);
    let access = self::access(&directory, vec![by_common_name()]);
    assert_eq!(named(&access, &bea), None, "disabled in the directory");
}

#[test]
fn a_pin_comes_before_what_a_certificate_says() {
    let directory = Directory::start(&[entry("bea"), entry("cy")]);
    let access = access(&directory, vec![by_common_name()]);
    let header = certificate("bea");
    let shown = presented(&header, true);
    access.pin("cy", &shown.fingerprint()).expect("pinned");
    assert!(
        matches!(access.by_certificate(&shown, None), Ok(Judged::Account(who)) if who.name == "cy")
    );
}

#[test]
fn a_name_that_is_not_one_account_of_the_directory_is_refused() {
    let directory = Directory::start(&[entry("bea"), entry("cy")]);
    let either = MatchRule::new(
        "filter",
        "(|(sAMAccountName={subject.cn})(sAMAccountName=cy))",
    );
    assert_eq!(
        named(&access(&directory, vec![either]), &certificate("bea")),
        None,
        "two accounts"
    );
    let filter = || MatchRule::new("filter", "(sAMAccountName={subject.cn})");
    let filtered = access(&directory, vec![filter()]);
    assert_eq!(
        named(&filtered, &certificate("bea")).as_deref(),
        Some("bea")
    );
    for hostile in ["be*", "bea)(objectClass=*", "*"] {
        assert_eq!(
            named(&filtered, &certificate(hostile)),
            None,
            "{hostile}: a name is no part of the question"
        );
    }
    let issued = by_common_name().issuer(["CN=People CA"]);
    assert_eq!(
        named(&access(&directory, vec![issued]), &certificate("bea")),
        None,
        "another authority's"
    );
    // One name is one account: an account here closes the directory's.
    let shared = access(&directory, vec![by_common_name()]);
    shared
        .add_password("bea", "another long phrase", &["admin"])
        .expect("an account");
    assert_eq!(named(&shared, &certificate("bea")), None);
}

#[test]
fn a_directory_that_does_not_answer_is_no_refusal() {
    let directory = Directory::start(&[entry("bea")]);
    let access = access(&directory, vec![by_common_name()]);
    drop(directory);
    assert!(
        access
            .by_certificate(&presented(&certificate("bea"), true), None)
            .is_err()
    );
}

#[test]
fn its_sign_in_stands_until_the_account_goes() {
    let directory = Directory::start(&[entry("bea")]);
    let people = Access::in_memory()
        .with_directory(support::ldap::accounts_uncached(&directory.url()))
        .with_certificate_match(matcher(vec![by_common_name()]));
    people.grant("group:readers", &["read"]).expect("a grant");
    let lab = Lab::over("certificate-match", people);
    let gate = Gate::new(&config::Access {
        trusted_proxies: vec!["127.0.0.1".to_owned()],
        certificate_header: Some(HEADER.to_owned()),
        certificate_verified: true,
        ..config::Access::default()
    });
    lab.node.set_gate(gate.expect("a gate")).expect("keyed");
    let shown = certificate("bea");
    let send = |method: &str, path: &str, token: Option<&str>| -> Answer {
        let headers = [("X-Forwarded-For", OUTSIDE), (HEADER, shown.as_str())];
        lab.request(method, path, token, &headers, &Value::Null)
    };
    let signed = send("POST", "/api/v1/sign-in/certificate", None);
    assert_eq!(signed.status, 200, "{}", signed.text());
    let token = signed.json()["data"]["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let account = send("GET", "/api/v1/account", Some(&token));
    assert_eq!(account.status, 200, "{}", account.text());
    assert_eq!(account.json()["by"], "certificate", "{}", account.text());
    assert_eq!(account.json()["name"], json!("bea"), "{}", account.text());

    directory.set_people(&[]);
    // The directory is asked again when a recheck is due, off the request that finds it so.
    let later = lab.node.now() + RECHECK.as_secs().cast_signed();
    lab.node.set_clock(Arc::new(move || later));
    send("GET", "/api/v1/account", Some(&token));
    lab.node.sign_ins.settle();
    let gone = send("GET", "/api/v1/account", Some(&token));
    assert_eq!(gone.status, 401, "{}", gone.text());
}

#[test]
fn rules_without_what_makes_them_safe_are_refused() {
    let read = |access: &str, rule: &str, ldap: &str| {
        let text = format!(
            "[access]\n{access}\n[[access.certificate_match]]\n{rule}\n[access.ldap]\n{ldap}"
        );
        config::parse(Path::new("areyto.cfg"), &text)
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let checked = "certificate_header = \"x-client-cert\"\ncertificate_verified = true";
    let name = "by = \"name\"\ntemplate = \"{subject.uid}\"";
    let ldap = "url = \"ldaps://directory.example.org\"\nbase = \"dc=example,dc=org\"";
    assert_eq!(read(checked, name, ldap), Ok(()));
    let filter = "by = \"filter\"\ntemplate = \"(uid={subject.uid})\"";
    let allowed = format!("{ldap}\nallow_filter_lookups = true");
    assert_eq!(read(checked, filter, &allowed), Ok(()));
    for (access, rule, ldap, says) in [
        (
            "certificate_verified = true",
            name,
            ldap,
            "certificate_header",
        ),
        (
            "certificate_header = \"x-client-cert\"",
            name,
            ldap,
            "certificate_verified",
        ),
        (checked, filter, ldap, "allow_filter_lookups"),
        (
            checked,
            "by = \"email\"\ntemplate = \"{san.email}\"",
            ldap,
            "email",
        ),
        (
            checked,
            "by = \"name\"\ntemplate = \"bea\"",
            ldap,
            "template",
        ),
        // A key misspelled would drop what it holds a rule to.
        (
            checked,
            "by = \"name\"\ntemplate = \"{subject.uid}\"\nissuers = [\"CN=People CA\"]",
            ldap,
            "issuers",
        ),
    ] {
        let why = read(access, rule, ldap).expect_err(says);
        assert!(why.contains(says), "{says}: {why}");
    }
    let text = format!("[access]\n{checked}\n[[access.certificate_match]]\n{name}\n");
    let why = config::parse(Path::new("areyto.cfg"), &text).expect_err("no directory");
    assert!(why.to_string().contains("[access.ldap]"), "{why}");
}
