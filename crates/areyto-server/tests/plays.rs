//! The log of plays over the API: a person reads and removes their own sittings, nobody else does, and a device's
//! play is logged with its target.

mod support;

use std::sync::Mutex;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Map, Provider};
use areyto_api::kinds::output::OutputAsk;
use areyto_api::kinds::play_target::{
    Command, Destination, Fit, PlayEvents, PlayRequest, PlaySession, PlayTarget, SessionState,
    TargetInfo,
};
use areyto_api::names;
use areyto_server::plugins::PluginHost;
use serde_json::json;
use support::{Lab, item_ref};

/// The events of the last session the device opened.
static EVENTS: Mutex<Option<Object<dyn PlayEvents>>> = Mutex::new(None);

#[derive(Debug, Clone, Default, Provider)]
#[provider(PlayTarget, crate = ::areyto_api::guatiao, id = "test_device", name = "A device")]
struct Device;

struct Playing;

impl PlaySession for Playing {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(SessionState::new(names::state::PLAYING))
    }
    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        let _ = command;
        Ok(())
    }
}

impl PlayTarget for Device {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: "device".to_string(),
            title: "device".to_string(),
            mode: names::mode::CAST.to_string(),
            runs_in: names::runs_in::SERVER.to_string(),
            right: names::right::CAST.to_string(),
            ..TargetInfo::default()
        })
    }
    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(Vec::new())
    }
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let _ = (item, destination);
        Ok(Fit {
            ask: Some(OutputAsk::taking(["*"])),
            ..Fit::default()
        })
    }
    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let _ = request;
        *EVENTS.lock().expect("the events") = Some(events);
        Ok(Playing.into_object())
    }
}

areyto_api::guatiao::local_providers!(
    id = "areyto-play-log-tests",
    version = "0.0.0",
    providers = [Device]
);

fn link(host: &mut PluginHost) {
    host.register_local("play-log-tests", library)
        .expect("linked");
}

fn lab(name: &str) -> (Lab, String) {
    let lab = Lab::linking(name, link);
    lab.library(&[("one.pcap", &support::capture(true))]);
    lab.scan();
    let id = lab.ids("kind:capture").remove(0);
    (lab, id)
}

fn plays(lab: &Lab, key: &str) -> serde_json::Value {
    let answer = lab.get_as("/api/v1/plays", Some(key), &[]);
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()
}

#[test]
fn a_person_reads_and_removes_their_own_log_and_nobody_elses() {
    let (lab, id) = lab("plays-own");
    let other = lab.node.access.add_key("ana", &["readers"]).expect("a key");
    lab.node
        .access
        .grant("group:readers", &["read"])
        .expect("a grant");
    let place = format!("/api/v1/items/{}/state/place", item_ref(&id));
    let kept = lab.put(&place, &json!({ "position_ms": 1200 }));
    assert_eq!(kept.status, 200, "{}", kept.text());

    let mine = plays(&lab, &lab.admin);
    assert_eq!(mine["total"], 1, "{mine}");
    let play = &mine["plays"][0];
    assert_eq!(play["item"], id.as_str());
    assert_eq!(play["ref"], item_ref(&id));
    assert_eq!(play["position_ms"], 1200);
    assert_eq!(play["finished"], false);
    assert!(play["target"].is_null(), "{play}");
    assert_eq!(lab.ids("played-within:30d"), core::slice::from_ref(&id));

    assert_eq!(plays(&lab, &other)["total"], 0);
    let one = format!("/api/v1/plays/{}", play["id"]);
    assert_eq!(lab.delete_as(&one, Some(&other)).status, 404);
    assert_eq!(lab.delete_as("/api/v1/plays", Some(&other)).status, 204);
    assert_eq!(plays(&lab, &lab.admin)["total"], 1, "still theirs");

    assert_eq!(lab.delete_as(&one, Some(&lab.admin)).status, 204);
    assert_eq!(plays(&lab, &lab.admin)["total"], 0);
    assert_eq!(lab.delete_as(&one, Some(&lab.admin)).status, 404);
    assert!(lab.ids("played-within:30d").is_empty());

    lab.put(&place, &json!({ "finished": true }));
    assert_eq!(plays(&lab, &lab.admin)["plays"][0]["finished"], true);
    assert_eq!(lab.delete_as("/api/v1/plays", Some(&lab.admin)).status, 204);
    assert_eq!(plays(&lab, &lab.admin)["total"], 0);
}

#[test]
fn a_play_on_a_device_is_logged_with_its_target() {
    let (lab, id) = lab("plays-device");
    let started = lab.post(
        &format!("/api/v1/items/{}/play", item_ref(&id)),
        &json!({ "target": "device" }),
    );
    assert_eq!(started.status, 201, "{}", started.text());
    let mut events = EVENTS.lock().expect("the events").take().expect("opened");
    events.progress(700, 1000).expect("told");
    events.ended().expect("told");
    let log = plays(&lab, &lab.admin);
    assert_eq!(log["total"], 1, "{log}");
    let play = &log["plays"][0];
    assert_eq!(play["target"], "device");
    assert_eq!(play["position_ms"], 700);
    assert_eq!(play["finished"], true);
}
