//! What an administrator does about people through the API: an account added, signed in with, turned off and
//! refused; the last way to `manage` kept; and grants set in the configuration only read.

extern crate alloc;

mod support;

use areyto_core::{DbStore, Settings};
use areyto_server::access::{Access, Grant};
use serde_json::{Value as Json, json};
use support::{Answer, Lab};

const PASSWORD: &str = "a long secret phrase";

fn sign_in(lab: &Lab, password: &str) -> Answer {
    lab.request(
        "POST",
        "/api/v1/sign-in",
        None,
        &[],
        &json!({ "name": "ana", "password": password }),
    )
}

fn patch(lab: &Lab, name: &str, body: &Json) -> Answer {
    let path = format!("/api/v1/accounts/{name}");
    lab.request("PATCH", &path, Some(&lab.admin), &[], body)
}

fn remove(lab: &Lab, path: &str) -> Answer {
    lab.delete_as(path, Some(&lab.admin))
}

fn account(lab: &Lab, name: &str) -> Json {
    let listed = lab.get("/api/v1/accounts").json();
    listed["accounts"]
        .as_array()
        .expect("accounts")
        .iter()
        .find(|account| account["name"] == name)
        .cloned()
        .unwrap_or(Json::Null)
}

#[test]
fn an_account_is_added_signed_in_with_turned_off_and_refused() {
    let lab = Lab::empty("people");
    let new =
        json!({ "name": "ana", "kind": "password", "password": PASSWORD, "groups": ["family"] });
    let added = lab.post("/api/v1/accounts", &new);
    assert_eq!(added.status, 201, "{}", added.text());
    assert_eq!(added.json()["key"], Json::Null);
    assert_eq!(account(&lab, "ana")["groups"], json!(["family"]));

    let taken = lab.post("/api/v1/accounts", &new);
    assert_eq!(taken.status, 409, "{}", taken.text());
    assert!(taken.text().contains("`name`: "), "{}", taken.text());
    let empty = lab.post(
        "/api/v1/accounts",
        &json!({ "name": "bo", "kind": "password", "password": "" }),
    );
    assert_eq!(empty.status, 400, "{}", empty.text());
    assert!(empty.text().contains("`password`: "), "{}", empty.text());

    let signed = sign_in(&lab, PASSWORD);
    assert_eq!(signed.status, 200, "{}", signed.text());
    let token = signed.json()["data"]["token"]
        .as_str()
        .expect("a token")
        .to_owned();
    let who = || lab.get_as("/api/v1/account", Some(&token), &[]).status;
    assert_eq!(who(), 200);

    let ended = remove(&lab, "/api/v1/accounts/ana/sign-ins");
    assert_eq!(ended.status, 204, "{}", ended.text());
    assert_eq!(who(), 401, "a sign-in ended");

    let off = patch(&lab, "ana", &json!({ "disabled": true }));
    assert_eq!(off.status, 204, "{}", off.text());
    assert_eq!(sign_in(&lab, PASSWORD).status, 401);
    assert_eq!(account(&lab, "ana")["disabled"], true);

    let on = patch(&lab, "ana", &json!({ "disabled": false }));
    assert_eq!(on.status, 204, "{}", on.text());
    let changed = patch(&lab, "ana", &json!({ "password": "another long phrase" }));
    assert_eq!(changed.status, 204, "{}", changed.text());
    assert_eq!(sign_in(&lab, PASSWORD).status, 401, "the old password");
    assert_eq!(sign_in(&lab, "another long phrase").status, 200);
    assert_eq!(account(&lab, "ana")["groups"], json!(["family"]));

    assert_eq!(remove(&lab, "/api/v1/accounts/ana").status, 204);
    assert_eq!(account(&lab, "ana"), Json::Null);
    assert_eq!(remove(&lab, "/api/v1/accounts/ana").status, 404);
}

#[test]
fn an_account_with_a_key_is_given_it_once() {
    let lab = Lab::empty("people-key");
    let added = lab.post(
        "/api/v1/accounts",
        &json!({ "name": "tablet", "kind": "key" }),
    );
    assert_eq!(added.status, 201, "{}", added.text());
    let key = added.json()["key"].as_str().expect("a key").to_owned();
    assert_eq!(lab.get_as("/api/v1/account", Some(&key), &[]).status, 200);
    assert!(!lab.get("/api/v1/accounts").text().contains(&key));

    let refused = patch(&lab, "tablet", &json!({ "password": PASSWORD }));
    assert_eq!(refused.status, 400, "{}", refused.text());
    // Changing what says nothing about the key leaves it.
    let grouped = patch(&lab, "tablet", &json!({ "groups": ["family"] }));
    assert_eq!(grouped.status, 204, "{}", grouped.text());
    assert_eq!(lab.get_as("/api/v1/account", Some(&key), &[]).status, 200);
}

#[test]
fn nobody_takes_away_their_own_last_way_to_manage() {
    let lab = Lab::empty("people-last");
    let refused = |answer: Answer| {
        assert_eq!(answer.status, 409, "{}", answer.text());
        assert!(answer.text().contains("last way"), "{}", answer.text());
    };
    refused(remove(&lab, "/api/v1/accounts/admin"));
    refused(patch(&lab, "admin", &json!({ "disabled": true })));
    refused(patch(&lab, "admin", &json!({ "groups": [] })));
    refused(remove(&lab, "/api/v1/grants/group:admin"));
    refused(lab.put("/api/v1/grants/group:admin", &json!({ "rights": ["view"] })));
    assert_eq!(lab.get("/api/v1/accounts").status, 200);

    // With a grant of their own, the group's may go.
    let own = lab.put(
        "/api/v1/grants/account:admin",
        &json!({ "rights": ["manage"] }),
    );
    assert_eq!(own.status, 204, "{}", own.text());
    assert_eq!(remove(&lab, "/api/v1/grants/group:admin").status, 204);
    assert_eq!(lab.get("/api/v1/accounts").status, 200);
    refused(remove(&lab, "/api/v1/grants/account:admin"));

    let listed = lab.get("/api/v1/grants").json();
    assert_eq!(listed["configured"], false);
    assert_eq!(listed["grants"][0]["subject"], "account:admin");
    assert!(
        listed["rights"]
            .as_array()
            .expect("rights")
            .iter()
            .any(|right| right["name"] == "manage" && right["about"] != ""),
        "{listed}"
    );
}

#[test]
fn grants_set_in_the_configuration_are_only_read() {
    let configured = [Grant {
        subject: "group:admin".to_owned(),
        rights: vec!["full".to_owned()],
    }];
    let store = DbStore::in_memory(Settings::default()).expect("a catalog");
    let access = Access::open(store, Some(&configured)).expect("people and rights");
    let lab = Lab::over("people-configured", access);
    let listed = lab.get("/api/v1/grants").json();
    assert_eq!(listed["configured"], true);
    assert_eq!(listed["grants"][0]["subject"], "group:admin");
    for answer in [
        lab.put(
            "/api/v1/grants/group:family",
            &json!({ "rights": ["view"] }),
        ),
        remove(&lab, "/api/v1/grants/group:admin"),
    ] {
        assert_eq!(answer.status, 409, "{}", answer.text());
        assert!(answer.text().contains("areyto.cfg"), "{}", answer.text());
    }
}
