//! Signing in with a name and password for a token every route takes as its bearer, and signing out: a wrong
//! password and an unknown name are refused alike, a removed account's token opens nothing, a stream ticket is no
//! sign-in, and the token is the account's as it stands at each request.

mod support;

use serde_json::json;
use support::{Lab, send};

fn lab(name: &str) -> Lab {
    let lab = Lab::empty(name);
    lab.node
        .access
        .add_password("ana", "a long secret phrase", &["readers"])
        .expect("an account");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    lab
}

fn sign_in(lab: &Lab, name: &str, password: &str) -> support::Answer {
    send(
        lab,
        "POST",
        "/api/v1/sign-in",
        None,
        &json!({ "name": name, "password": password }),
    )
}

#[test]
fn a_password_signs_in_for_a_token_the_api_takes_as_its_bearer() {
    let lab = lab("sign-in");
    let signed = sign_in(&lab, "ana", "a long secret phrase");
    assert_eq!(signed.status, 200, "{}", signed.text());
    let body = signed.json()["data"].clone();
    let token = body["token"].as_str().expect("a token").to_string();
    assert_eq!(body["seconds"], 12 * 60 * 60, "{body}");
    assert_eq!(body["name"], "ana");
    let rights = body["rights"].as_array().expect("rights");
    assert!(rights.iter().any(|r| r == "list"), "{body}");
    assert!(rights.iter().all(|r| r != "manage"), "{body}");
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&token), &[]).status,
        200
    );
    assert_eq!(
        lab.get_as("/api/v1/sources", Some(&token), &[]).status,
        403,
        "as the account's rights say"
    );
    let wire = lab.get_as(
        "/api/v1/libraries",
        Some(&token),
        &[("Accept", support::WIRE)],
    );
    assert_eq!(wire.header("content-type"), Some(support::WIRE));
    let unsigned = lab.get_as("/api/v1/libraries", None, &[]);
    assert_eq!(unsigned.status, 401);
}

#[test]
fn a_wrong_password_and_an_unknown_name_are_refused_alike() {
    let lab = lab("sign-in-refused");
    let wrong = sign_in(&lab, "ana", "not the phrase");
    let unknown = sign_in(&lab, "nobody", "a long secret phrase");
    assert_eq!(wrong.status, 401);
    assert_eq!(unknown.status, 401);
    assert_eq!(wrong.text(), unknown.text());
    let shapeless = send(
        &lab,
        "POST",
        "/api/v1/sign-in",
        None,
        &json!({ "name": "ana" }),
    );
    assert_eq!(shapeless.status, 400, "{}", shapeless.text());
    // A bearer key is a key, not a password.
    let key = lab.node.access.add_key("ben", &["readers"]).expect("a key");
    assert_eq!(sign_in(&lab, "ben", &key).status, 401);
}

#[test]
fn signing_out_ends_the_token_and_a_removed_account_signs_in_no_more() {
    let lab = lab("sign-out");
    let first = sign_in(&lab, "ana", "a long secret phrase").json()["data"]["token"]
        .as_str()
        .expect("a token")
        .to_string();
    let second = sign_in(&lab, "ana", "a long secret phrase").json()["data"]["token"]
        .as_str()
        .expect("a token")
        .to_string();
    assert_ne!(first, second, "each sign-in its own");
    assert_eq!(lab.delete_as("/api/v1/sign-in", Some(&first)).status, 204);
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&first), &[]).status,
        401
    );
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&second), &[]).status,
        200,
        "the other sign-in stands"
    );
    assert_eq!(lab.delete_as("/api/v1/sign-in", Some(&first)).status, 401);
    let key = lab.admin.clone();
    assert_eq!(
        lab.delete_as("/api/v1/sign-in", Some(&key)).status,
        400,
        "a key is no sign-in"
    );
    assert!(lab.node.access.remove("ana").expect("removed"));
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&second), &[]).status,
        401
    );
    assert_eq!(sign_in(&lab, "ana", "a long secret phrase").status, 401);
}

#[test]
fn a_stream_ticket_is_no_sign_in_and_an_altered_token_opens_nothing() {
    let lab = lab("sign-in-tickets");
    let who = lab
        .node
        .access
        .by_password("ana", "a long secret phrase")
        .expect("checked")
        .expect("ana");
    let (ticket, _) = lab
        .node
        .issue_ticket("lab:lab:one", &who.person, None, None)
        .expect("a ticket");
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&ticket), &[]).status,
        401
    );
    let token = sign_in(&lab, "ana", "a long secret phrase").json()["data"]["token"]
        .as_str()
        .expect("a token")
        .to_string();
    let mut altered = token.into_bytes();
    let last = altered.len() - 1;
    altered[last] = if altered[last] == b'A' { b'B' } else { b'A' };
    let altered = String::from_utf8(altered).expect("ASCII");
    assert_eq!(
        lab.get_as("/api/v1/libraries", Some(&altered), &[]).status,
        401
    );
}

#[test]
fn a_sign_in_lasts_as_long_as_the_node_says() {
    let lab = lab("sign-in-lasts");
    lab.node
        .sign_ins
        .set_lasting(areyto_server::signins::Lasting {
            most: Some(core::time::Duration::from_secs(90)),
            idle: None,
        });
    let body = sign_in(&lab, "ana", "a long secret phrase").json();
    assert_eq!(body["data"]["seconds"], 90, "{body}");
}
