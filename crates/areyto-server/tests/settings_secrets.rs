//! Settings with a secret in them: `GET /api/v1/providers/{id}/form` and `GET /api/v1/sources` hide it, what comes back
//! with it hidden keeps the stored one unless where it is sent to changed, and every field is checked as its schema says.

extern crate alloc;

mod support;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Provider, Schema, ToValue, Value};
use areyto_api::kinds::source::{ByteStream, EntryPage, Source, SourceInfo};
use areyto_api::kinds::vocabulary::{TermPage, Vocabulary, VocabularyInfo};
use areyto_core::Store as _;
use areyto_server::node::family;
use areyto_server::plugins::PluginHost;
use areyto_server::settings::HIDDEN;
use serde_json::{Value as Json, json};
use support::Lab;

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Service {
    #[schema(destination)]
    address: String,
    #[schema(sensitive)]
    token: Option<String>,
    at_once: Option<u8>,
}

/// Terms asked of a service.
#[derive(Debug, Clone, Provider)]
#[provider(Vocabulary, crate = ::areyto_api::guatiao, id = "test_terms", name = "Terms", config = Service)]
struct Terms;

impl TryFrom<Service> for Terms {
    type Error = ProviderError;

    fn try_from(_: Service) -> Result<Terms, ProviderError> {
        Ok(Terms)
    }
}

impl Vocabulary for Terms {
    fn describe(&self) -> Result<Vec<VocabularyInfo>, ProviderError> {
        Ok(Vec::new())
    }

    fn terms(&self, _: &str, _: &str) -> Result<TermPage, ProviderError> {
        Ok(TermPage::default())
    }
}

/// Files kept by a service.
#[derive(Debug, Clone, Provider)]
#[provider(Source, crate = ::areyto_api::guatiao, id = "test_files", name = "Files", config = Service)]
struct Files;

impl TryFrom<Service> for Files {
    type Error = ProviderError;

    fn try_from(_: Service) -> Result<Files, ProviderError> {
        Ok(Files)
    }
}

impl Source for Files {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Ok(SourceInfo::default())
    }

    fn list(&self, _: &str) -> Result<EntryPage, ProviderError> {
        Ok(EntryPage::default())
    }

    fn open(&self, key: &str, _: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        Err(areyto_api::error::gone(key))
    }
}

/// The same, by somebody else.
#[derive(Debug, Clone, Provider)]
#[provider(Source, crate = ::areyto_api::guatiao, id = "test_other_files", name = "Other files", config = Service)]
struct Others;

impl TryFrom<Service> for Others {
    type Error = ProviderError;

    fn try_from(_: Service) -> Result<Others, ProviderError> {
        Ok(Others)
    }
}

impl Source for Others {
    fn describe(&self) -> Result<SourceInfo, ProviderError> {
        Files.describe()
    }

    fn list(&self, cursor: &str) -> Result<EntryPage, ProviderError> {
        Files.list(cursor)
    }

    fn open(&self, key: &str, offset: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        Files.open(key, offset)
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-settings-tests",
    version = "0.0.0",
    providers = [Terms, Files, Others]
);

fn link(host: &mut PluginHost) {
    host.register_local("settings-tests", library)
        .expect("linked");
}

/// The token kept in `family`'s record `id`: at its top for a provider, under `settings` for a source.
fn kept(lab: &Lab, family: &str, id: &str) -> Service {
    let value = lab.node.store().setting(family, id).expect("a store");
    let value = value.expect("a record");
    let settings = <&areyto_api::guatiao::Map>::try_from(&value)
        .ok()
        .and_then(|map| map.get("settings"))
        .unwrap_or(&value);
    Service::from_value(settings).expect("as it is set up")
}

const TERMS: &str = "/api/v1/providers/test_terms/settings";

fn terms_shown(lab: &Lab) -> Json {
    lab.get("/api/v1/providers/test_terms/form").json()["settings"].clone()
}

#[test]
fn a_providers_secret_is_hidden_and_kept_when_it_comes_back_hidden() {
    let lab = Lab::linking("secret-provider", link);
    assert_eq!(terms_shown(&lab), Json::Null, "none set yet");
    let set = |body: Json| lab.put(TERMS, &body);
    let first = set(json!({"address": "one.example", "token": "t0p"}));
    assert_eq!(first.status, 204, "{}", first.text());

    let mut shown = terms_shown(&lab);
    assert_eq!(shown["address"], "one.example");
    assert_eq!(shown["token"], HIDDEN);
    shown["at_once"] = json!(3);
    let again = set(shown.clone());
    assert_eq!(again.status, 204, "{}", again.text());
    let now = kept(&lab, family::PROVIDER, "test_terms");
    assert_eq!(now.token.as_deref(), Some("t0p"));
    assert_eq!(now.at_once, Some(3));

    // Not sent to an address somebody else may have put there.
    shown["address"] = json!("two.example");
    let moved = set(shown.clone());
    assert_eq!(moved.status, 400, "{}", moved.text());
    assert!(moved.text().contains("token"), "{}", moved.text());
    assert_eq!(kept(&lab, family::PROVIDER, "test_terms"), now);
    shown["token"] = json!("new");
    assert_eq!(set(shown).status, 204);
    let now = kept(&lab, family::PROVIDER, "test_terms");
    assert_eq!(
        (now.address.as_str(), now.token.as_deref()),
        ("two.example", Some("new"))
    );
}

#[test]
fn a_value_its_schema_refuses_is_named_and_not_kept() {
    let lab = Lab::linking("secret-refused", link);
    for (body, named) in [
        (json!({"address": "a", "at_once": 300}), "at_once"),
        (json!({"address": 7}), "address"),
        (json!({"token": "t0p"}), "address"),
        (json!({"address": "a", "colour": "red"}), "colour"),
        (json!({"address": "a", "token": HIDDEN}), "token"),
    ] {
        let answer = lab.put(TERMS, &body);
        assert_eq!(answer.status, 400, "{body}: {}", answer.text());
        assert!(answer.text().contains(named), "{body}: {}", answer.text());
    }
    assert_eq!(terms_shown(&lab), Json::Null);
}

#[test]
fn a_sources_secret_is_hidden_and_goes_to_no_other_provider() {
    let lab = Lab::linking("secret-source", link);
    let set = |body: &Json| lab.put("/api/v1/sources/shelf", body);
    let shown = || lab.get("/api/v1/sources").json()["sources"]["shelf"].clone();
    let first = set(&json!({
        "provider": "test_files", "settings": {"address": "one.example", "token": "t0p"}
    }));
    assert_eq!(first.status, 204, "{}", first.text());
    let mut form = shown();
    assert_eq!(form["provider"], "test_files");
    assert_eq!(form["settings"]["address"], "one.example");
    assert_eq!(form["settings"]["token"], HIDDEN);

    let again = set(&form);
    assert_eq!(again.status, 204, "{}", again.text());
    let now = kept(&lab, family::SOURCE, "shelf");
    assert_eq!(now.token.as_deref(), Some("t0p"));

    form["provider"] = json!("test_other_files");
    let moved = set(&form);
    assert_eq!(moved.status, 400, "{}", moved.text());
    assert!(moved.text().contains("token"), "{}", moved.text());
    assert_eq!(shown()["provider"], "test_files");
}

#[test]
fn what_no_schema_describes_is_not_shown() {
    let lab = Lab::linking("secret-unknown", link);
    // Kept by a library that is no longer here.
    let left = Service {
        address: "one.example".to_string(),
        token: Some("t0p".to_string()),
        at_once: None,
    };
    let value: Value = left.to_value().expect("a value");
    lab.node
        .store()
        .put_setting(family::PROVIDER, "test_gone", &value)
        .expect("kept");
    let shown = lab.node.shown_provider("test_gone").expect("shown");
    assert!(!format!("{shown:?}").contains("t0p"));
}
