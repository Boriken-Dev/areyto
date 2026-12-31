//! What a person does about their own account through the API: what it may do, said; the password changed with the
//! present one, the other sign-ins ended; a new key in place of the old; a record of their own settings.

extern crate alloc;

mod support;

use serde_json::{Value, json};
use support::{Answer, Lab};

const PASSWORD: &str = "a long secret phrase";
const NEW: &str = "another long secret phrase";

/// A node with the password account `ana`, of the group `readers`, which may view.
fn lab(name: &str) -> Lab {
    let lab = Lab::empty(name);
    lab.node
        .access
        .add_password("ana", PASSWORD, &["readers"])
        .expect("an account");
    lab.node
        .access
        .grant("group:readers", &["view"])
        .expect("a grant");
    lab
}

fn sign_in(lab: &Lab, password: &str) -> Answer {
    lab.request(
        "POST",
        "/api/v1/sign-in",
        None,
        &[],
        &json!({ "name": "ana", "password": password }),
    )
}

fn token(lab: &Lab) -> String {
    let answer = sign_in(lab, PASSWORD);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let token = answer.json()["data"]["token"].clone();
    token.as_str().expect("a token").to_owned()
}

fn account(lab: &Lab, by: &str) -> Answer {
    lab.get_as("/api/v1/account", Some(by), &[])
}

fn change(lab: &Lab, by: &str, present: &str, new: &str) -> Answer {
    let body = json!({ "password": present, "new_password": new });
    lab.send_as("PUT", "/api/v1/account/password", by, &body)
}

fn new_key(lab: &Lab, by: &str) -> Answer {
    lab.send_as("POST", "/api/v1/account/key", by, &Value::Null)
}

fn refused_at(answer: &Answer, field: &str) {
    assert_eq!(answer.status, 400, "{}", answer.text());
    let said = answer.json()["error"].clone();
    let said = said.as_str().expect("why");
    assert!(said.starts_with(&format!("`{field}`: ")), "{said}");
}

#[test]
fn an_account_says_its_groups_where_it_is_kept_and_what_it_may_do() {
    let lab = lab("own-account");
    let ana = account(&lab, &token(&lab)).json();
    assert_eq!(ana["kind"], "password", "{ana}");
    assert_eq!(ana["groups"], json!(["readers"]), "{ana}");
    assert_eq!(ana["rights"], json!(["view"]), "{ana}");
    assert_eq!(
        ana["may"],
        json!(["Open an item's page and its details"]),
        "{ana}"
    );
    assert_eq!(account(&lab, &lab.admin).json()["kind"], "key");
}

#[test]
fn a_password_is_changed_with_the_present_one_and_the_other_sign_ins_end() {
    let lab = lab("own-password");
    let (here, elsewhere) = (token(&lab), token(&lab));
    refused_at(&change(&lab, &here, "not it", NEW), "password");
    refused_at(&change(&lab, &here, PASSWORD, ""), "new_password");
    assert_eq!(account(&lab, &elsewhere).status, 200);

    let changed = change(&lab, &here, PASSWORD, NEW);
    assert_eq!(changed.status, 204, "{}", changed.text());
    assert_eq!(account(&lab, &here).status, 200);
    assert_eq!(account(&lab, &elsewhere).status, 401);
    assert_eq!(sign_in(&lab, PASSWORD).status, 401);
    assert_eq!(sign_in(&lab, NEW).status, 200);

    let keyed = change(&lab, &lab.admin, PASSWORD, NEW);
    assert_eq!(keyed.status, 409, "{}", keyed.text());
}

#[test]
fn a_key_account_is_given_a_new_key_once_and_the_old_one_stops() {
    let lab = lab("own-key");
    let old = lab.admin.clone();
    let made = new_key(&lab, &old);
    assert_eq!(made.status, 200, "{}", made.text());
    let key = made.json()["key"].clone();
    let key = key.as_str().expect("a key");
    assert_eq!(account(&lab, &old).status, 401);
    assert_eq!(account(&lab, key).status, 200);

    let password = new_key(&lab, &token(&lab));
    assert_eq!(password.status, 409, "{}", password.text());
}

#[test]
fn a_node_with_no_certificates_says_it_takes_none() {
    let lab = lab("own-certificates");
    let listed = lab.get_as("/api/v1/account/certificates", Some(&token(&lab)), &[]);
    assert_eq!(listed.json(), json!({ "taken": false, "certificates": [] }));
}

#[test]
fn an_account_keeps_its_own_record_and_never_reads_anothers() {
    let lab = lab("own-record");
    let (here, elsewhere) = (token(&lab), token(&lab));
    let route = "/api/v1/account/settings";
    let read = |by: &str| lab.get_as(route, Some(by), &[]).json();
    assert_eq!(read(&here), json!({}), "nothing set yet");

    let record = json!({ "play": { "tongue": "ja", "often": true, "n": 3 } });
    let put = lab.send_as("PUT", route, &here, &record);
    assert_eq!(put.status, 204, "{}", put.text());
    assert_eq!(read(&elsewhere), record, "signed in elsewhere");
    assert_eq!(read(&lab.admin), json!({}), "another account's");

    let other = json!({ "play": { "tongue": "es" } });
    assert_eq!(lab.send_as("PUT", route, &lab.admin, &other).status, 204);
    assert_eq!(read(&here), record);
    assert_eq!(read(&lab.admin), other);

    let list = lab.send_as("PUT", route, &here, &json!([1]));
    assert_eq!(list.status, 400, "{}", list.text());
    assert_eq!(lab.get_as(route, None, &[]).status, 401);
}
