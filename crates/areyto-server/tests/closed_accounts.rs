//! An account that cannot be used is closed and told: two accounts with one name or one id both refuse, the list of
//! accounts says why in words that hold no secret, and the others sign in as before.

mod support;

use std::path::PathBuf;
use std::process::Command;

use areyto_core::{DbStore, Settings};
use areyto_server::access::{Access, Account};
use coqui_access_kit::table::Table as _;
use coqui_access_password::AccountRecord;
use coqui_db::Location;

const PHRASE: &str = "a long secret phrase";
const SAME_NAME: &str = "a key account and a password account have this name";
const SAME_ID: &str = "another record has the same id";

/// A state folder whose catalog holds: a key and a password account both named `ana`, the password accounts `cas` and
/// `dot` with one id, and `bo` (a password) and `robot` (a key) as they should be.
struct Catalog {
    folder: support::Folder,
    ana_key: String,
    robot_key: String,
}

impl Catalog {
    fn new(name: &str) -> Catalog {
        let folder = support::Folder::new(name);
        folder.file("areyto.cfg", b"[server]\nstate_dir = \"state\"\n");
        std::fs::create_dir_all(folder.0.join("state")).expect("the state folder");
        let mut catalog = Catalog {
            folder,
            ana_key: String::new(),
            robot_key: String::new(),
        };
        let access = catalog.access();
        catalog.ana_key = access.add_key("ana", &[]).expect("ana's key");
        catalog.robot_key = access.add_key("robot", &[]).expect("robot");
        access.add_password("bo", PHRASE, &[]).expect("bo");
        access.add_password("cas", PHRASE, &["staff"]).expect("cas");
        drop(access);
        // What no account can be made as: written past the check that keeps a name one account's.
        let people = catalog.open().into_people();
        let passwords = people.tables().table::<AccountRecord>("password");
        let cas = passwords.get("cas").expect("read").expect("cas");
        let mut ana = cas.clone();
        ana.name = "ana".to_owned();
        ana.id = "f".repeat(32);
        passwords.put_new(ana).expect("a second ana");
        let mut dot = cas;
        dot.name = "dot".to_owned();
        passwords.put_new(dot).expect("a second of cas's id");
        catalog
    }

    fn file(&self) -> PathBuf {
        self.folder.0.join("state").join("catalog.db")
    }

    fn open(&self) -> DbStore {
        DbStore::open(Location::file(&self.file()), Settings::default()).expect("the catalog")
    }

    fn access(&self) -> Access {
        Access::open(self.open(), None).expect("people")
    }
}

/// `name`, `kind` and why it cannot be used, of each account that cannot.
fn closed(accounts: &[Account]) -> Vec<(&str, &str, &str)> {
    accounts
        .iter()
        .filter_map(|account| {
            let why = account.unreadable_reason.as_deref()?;
            Some((account.name.as_str(), account.kind.as_str(), why))
        })
        .collect()
}

const CLOSED: [(&str, &str, &str); 4] = [
    ("ana", "key", SAME_NAME),
    ("ana", "password", SAME_NAME),
    ("cas", "password", SAME_ID),
    ("dot", "password", SAME_ID),
];

#[test]
fn accounts_sharing_a_name_or_an_id_are_both_closed_and_the_others_sign_in() {
    let catalog = Catalog::new("closed-accounts");
    let access = catalog.access();
    for name in ["ana", "cas", "dot"] {
        assert_eq!(access.by_password(name, PHRASE), Ok(None), "{name}");
    }
    assert_eq!(access.by_key(&catalog.ana_key), Ok(None));
    let why = access.by_name("ana").expect_err("closed, not absent");
    assert!(why.0.contains("cannot be used"), "{why}");

    let bo = access.by_password("bo", PHRASE).expect("read").expect("bo");
    assert_eq!(access.by_person(&bo.person), Ok(Some(bo.clone())));
    let robot = access.by_key(&catalog.robot_key).expect("read");
    assert_eq!(robot.map(|who| who.name), Some("robot".to_owned()));

    let listed = access.accounts().expect("the accounts");
    assert_eq!(closed(&listed), CLOSED);
    let names: Vec<&str> = listed.iter().map(|account| account.name.as_str()).collect();
    assert_eq!(names, ["ana", "ana", "bo", "cas", "dot", "robot"]);
    let said = format!("{listed:?}");
    assert!(!said.contains("argon2"), "{said}");

    // Removing the name takes both records of it, and one made again is whole.
    assert_eq!(access.remove("ana"), Ok(true));
    access.add_password("ana", PHRASE, &[]).expect("ana again");
    assert!(access.by_password("ana", PHRASE).expect("read").is_some());
}

#[test]
fn the_command_and_the_route_say_why_an_account_cannot_be_used() {
    let catalog = Catalog::new("closed-accounts-told");
    let done = Command::new(env!("CARGO_BIN_EXE_areyto"))
        .arg("--config")
        .arg(catalog.folder.0.join("areyto.cfg"))
        .arg("accounts")
        .env_remove("AREYTO_CONFIG")
        .output()
        .expect("areyto");
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let printed = String::from_utf8(done.stdout).expect("UTF-8");
    for line in [
        format!("ana\tkey\t\tcannot be used: {SAME_NAME}"),
        format!("ana\tpassword\tstaff\tcannot be used: {SAME_NAME}"),
        "bo\tpassword\t\tenabled".to_owned(),
        format!("cas\tpassword\t\tcannot be used: {SAME_ID}"),
        format!("dot\tpassword\t\tcannot be used: {SAME_ID}"),
        "robot\tkey\t\tenabled".to_owned(),
    ] {
        assert!(
            printed.lines().any(|held| held == line),
            "{line}: {printed}"
        );
    }
    assert!(!printed.contains("argon2"), "{printed}");

    let lab = support::Lab::over("closed-accounts-route", catalog.access());
    let answer = lab.get("/api/v1/accounts");
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(!answer.text().contains("argon2"), "{}", answer.text());
    let listed = answer.json();
    let why = |name: &str, kind: &str| {
        listed["accounts"]
            .as_array()
            .expect("accounts")
            .iter()
            .find(|account| account["name"] == name && account["kind"] == kind)
            .unwrap_or_else(|| panic!("{name}: {listed}"))["unreadable_reason"]
            .clone()
    };
    for (name, kind, said) in CLOSED {
        assert_eq!(why(name, kind), said, "{name} {kind}");
    }
    assert!(why("bo", "password").is_null());
    // Only for who manages the catalog.
    let refused = lab.get_as("/api/v1/accounts", Some(&catalog.robot_key), &[]);
    assert_eq!(refused.status, 403, "{}", refused.text());
}
