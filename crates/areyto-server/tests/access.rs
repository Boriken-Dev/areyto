//! People and rights: bearer keys and password accounts sign in, grants give rights through
//! aliases, the catalog keeps both, every `Access` on one catalog sees another's keys, removals and
//! grants, a name is one account even when two connections make it at once, grants from the
//! configuration cannot be changed, a pinned certificate is its account's alone and no other's of that name, and nothing
//! shown holds a secret.
//!
//! The catalog is a SQLite file, or a schema of the test's own on the PostgreSQL server
//! `AREYTO_TEST_POSTGRES_URL` names.

extern crate alloc;

mod support;

use core::net::IpAddr;
use std::path::PathBuf;
use std::sync::Barrier;

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_core::{DbStore, Settings};
use areyto_server::access::{Access, Grant, Judged, PinError, Who, kinds, rights};
use areyto_server::caller::Presented;
use coqui_access_key::KeyRecord;
use coqui_access_kit::table::{Keyed, Table};
use coqui_access_mtls::PeerRecord;
use coqui_access_password::AccountRecord;
use coqui_db::testing::TestSchema;
use coqui_peer_tls::{CertificateFields, Identity};
use support::ldap::{Directory, Entry};

/// One catalog for a test, connected to again by each `open`.
struct Catalog {
    file: PathBuf,
    // Dropped after every connection the test opened: they go before the test's end.
    schema: Option<TestSchema>,
}

impl Catalog {
    fn new(name: &str) -> Catalog {
        let file =
            std::env::temp_dir().join(format!("areyto-access-{}-{name}.db", std::process::id()));
        let schema = std::env::var("AREYTO_TEST_POSTGRES_URL")
            .ok()
            .filter(|url| !url.is_empty())
            .map(|url| TestSchema::create(&url).expect("a test schema"));
        let catalog = Catalog { file, schema };
        catalog.remove();
        catalog
    }

    fn open(&self) -> DbStore {
        match &self.schema {
            Some(schema) => DbStore::open(schema.location(), Settings::default())
                .expect("a catalog on PostgreSQL"),
            None => DbStore::open(coqui_db::Location::file(&self.file), Settings::default())
                .expect("a catalog file"),
        }
    }

    fn access(&self) -> Access {
        Access::open(self.open(), None).expect("people and rights in the catalog")
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut path = self.file.clone().into_os_string();
            path.push(suffix);
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for Catalog {
    fn drop(&mut self) {
        self.remove();
    }
}

/// A record of no provider's shape, under a name.
#[derive(Debug, Clone, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Foreign {
    name: String,
    note: String,
}

impl Keyed for Foreign {
    fn key(&self) -> alloc::borrow::Cow<'_, str> {
        alloc::borrow::Cow::Borrowed(&self.name)
    }
}

fn nobody(groups: &[&str]) -> Who {
    Who {
        person: "p-1".to_owned(),
        name: "someone".to_owned(),
        groups: groups.iter().map(|group| (*group).to_owned()).collect(),
    }
}

fn grant(subject: &str, rights: &[&str]) -> Grant {
    Grant {
        subject: subject.to_owned(),
        rights: rights.iter().map(|right| (*right).to_owned()).collect(),
    }
}

/// The same key with its last character changed.
fn altered(key: &str) -> String {
    let mut altered = key.to_owned();
    let last = altered.pop().expect("a key is not empty");
    altered.push(if last == 'A' { 'B' } else { 'A' });
    altered
}

#[test]
fn a_key_signs_in_to_its_account_and_an_altered_one_does_not() {
    let access = Access::in_memory();
    let key = access.add_key("player", &["staff"]).expect("a key is made");

    let who = access
        .by_key(&key)
        .expect("the keys are read")
        .expect("the key is known");
    assert_eq!(who.name, "player");
    assert_eq!(who.groups, ["staff"]);
    assert!(!who.person.is_empty());

    assert_eq!(
        access.by_key(&altered(&key)).expect("the keys are read"),
        None
    );
    assert_eq!(access.by_key("").expect("the keys are read"), None);
}

#[test]
fn a_password_signs_in_and_a_wrong_one_does_not() {
    let access = Access::in_memory();
    access
        .add_password("reader", "correct horse", &["staff", "family"])
        .expect("an account is made");

    let who = access
        .by_password("reader", "correct horse")
        .expect("the accounts are read")
        .expect("the password is right");
    assert_eq!(who.name, "reader");
    assert_eq!(who.groups, ["staff", "family"]);

    let refused = access
        .by_password("reader", "correct horse!")
        .expect("the accounts are read");
    assert_eq!(refused, None);
    let unknown = access
        .by_password("nobody", "correct horse")
        .expect("the accounts are read");
    assert_eq!(unknown, None);
}

#[test]
fn a_name_is_one_account() {
    let access = Access::in_memory();
    let key = access.add_key("shared", &[]).expect("a key is made");
    let again = access.add_key("shared", &[]).expect_err("a second key");
    assert!(again.to_string().contains("taken"), "{again}");
    assert!(
        access.by_key(&key).expect("read").is_some(),
        "a refused second key leaves the first one"
    );
    let password = access
        .add_password("shared", "a password", &[])
        .expect_err("a password for a key's name");
    assert!(password.to_string().contains("taken"), "{password}");
    access
        .add_password("reader", "a password", &[])
        .expect("an account");
    let again = access
        .add_password("reader", "another password", &[])
        .expect_err("a second account");
    assert!(again.to_string().contains("taken"), "{again}");
    assert!(
        access
            .by_password("reader", "a password")
            .expect("read")
            .is_some(),
        "a refused second account leaves the first one's password"
    );
}

#[test]
fn a_removed_account_signs_in_no_more_and_its_name_is_free() {
    let access = Access::in_memory();
    let key = access.add_key("gone", &[]).expect("a key");
    assert!(access.remove("gone").expect("removed"));
    assert!(!access.remove("gone").expect("none left"));
    assert_eq!(access.by_key(&key).expect("read"), None);
    access
        .add_password("gone", "a password", &[])
        .expect("the name is free again");
}

#[test]
fn the_fresh_grant_gives_admins_every_right_and_others_none() {
    let access = Access::in_memory();
    assert!(!access.grants_configured());
    assert_eq!(access.grants(), [grant("group:admin", &["full"])]);

    let admin = nobody(&["admin"]);
    assert_eq!(access.rights(&admin), rights::ALL);
    assert!(access.allows(&admin, rights::MANAGE));
    assert!(access.allows(&admin, "read"));

    let other = nobody(&["staff"]);
    assert!(access.rights(&other).is_empty());
    assert!(!access.allows(&other, rights::LIST));
    assert!(!access.allows(&nobody(&[]), rights::VIEW));
}

#[test]
fn read_is_list_view_and_play() {
    let access = Access::in_memory();
    access
        .grant("group:staff", &["read"])
        .expect("the grant is taken");

    let staff = nobody(&["staff"]);
    assert_eq!(
        access.rights(&staff),
        [rights::LIST, rights::VIEW, rights::PLAY]
    );
    assert!(access.allows(&staff, rights::PLAY));
    assert!(!access.allows(&staff, rights::REPLAY));
    assert!(!access.allows(&staff, rights::MANAGE));
    assert!(!access.allows(&staff, "no such right"));
}

#[test]
fn subjects_name_a_person_an_account_or_anyone_signed_in() {
    let access = Access::in_memory();
    access.grant("person:p-1", &[rights::CAST]).expect("taken");
    access
        .grant("account:someone", &[rights::EXPORT])
        .expect("taken");
    access.grant("any", &[rights::LIST]).expect("taken");

    assert_eq!(
        access.rights(&nobody(&[])),
        [rights::LIST, rights::CAST, rights::EXPORT]
    );
    let anonymous = Who {
        person: String::new(),
        name: String::new(),
        groups: Vec::new(),
    };
    assert!(access.rights(&anonymous).is_empty());
}

#[test]
fn an_unknown_right_or_subject_is_refused_by_name() {
    let access = Access::in_memory();
    let error = access
        .grant("group:staff", &["list", "fly"])
        .expect_err("an unknown right is refused");
    assert!(error.to_string().contains("fly"), "{error}");

    let error = access
        .grant("crowd:staff", &["list"])
        .expect_err("an unknown subject is refused");
    assert!(error.to_string().contains("crowd:staff"), "{error}");

    assert_eq!(access.grants().len(), 1, "nothing refused is kept");
}

#[test]
fn the_catalog_keeps_keys_accounts_and_grants() {
    let catalog = Catalog::new("persist");
    let key = {
        let access = catalog.access();
        access
            .grant("group:staff", &["read", rights::DOWNLOAD])
            .expect("the grant is taken");
        access
            .add_password("reader", "a password", &["staff"])
            .expect("an account is made");
        access.add_key("player", &["staff"]).expect("a key is made")
    };

    let access = catalog.access();
    let who = access
        .by_key(&key)
        .expect("the keys are read")
        .expect("the key is kept");
    assert_eq!(who.name, "player");
    let reader = access
        .by_password("reader", "a password")
        .expect("the accounts are read")
        .expect("the account is kept");
    assert_eq!(
        access.rights(&reader),
        [rights::LIST, rights::VIEW, rights::PLAY, rights::DOWNLOAD]
    );
    assert_eq!(access.grants().len(), 2, "the first grant is made once");
    assert!(access.allows(&nobody(&["admin"]), rights::MANAGE));
}

#[test]
fn a_key_made_through_one_access_signs_in_through_another_and_its_removal_reaches_it() {
    let catalog = Catalog::new("two");
    let one = catalog.access();
    let two = catalog.access();
    assert_eq!(two.by_key("ck_nothing").expect("read"), None);

    let key = one.add_key("player", &["staff"]).expect("a key");
    one.add_password("reader", "a password", &[])
        .expect("an account");
    let who = two
        .by_key(&key)
        .expect("read")
        .expect("the other's key signs in");
    assert_eq!(who.name, "player");
    assert!(
        two.by_password("reader", "a password")
            .expect("read")
            .is_some()
    );

    assert!(one.remove("player").expect("removed"));
    assert!(one.remove("reader").expect("removed"));
    assert_eq!(two.by_key(&key).expect("read"), None, "a removed key");
    assert_eq!(
        two.by_password("reader", "a password").expect("read"),
        None,
        "a removed account"
    );
}

#[test]
fn a_key_removed_through_one_access_signs_in_no_more_through_another() {
    let catalog = Catalog::new("remove-key");
    let one = catalog.access();
    let two = catalog.access();
    let key = one.add_key("leaked", &["admin"]).expect("a key");
    assert!(two.by_key(&key).expect("read").is_some());

    assert!(one.remove_key("leaked").expect("removed"));
    assert_eq!(two.by_key(&key).expect("read"), None, "a removed key");
    assert!(!one.remove_key("leaked").expect("none left"));
    two.add_key("leaked", &[]).expect("the name is free again");
}

#[test]
fn a_rotated_key_replaces_the_old_one_for_the_same_account_and_groups() {
    let catalog = Catalog::new("rotate-key");
    let one = catalog.access();
    let two = catalog.access();
    let old = one.add_key("player", &["staff", "admin"]).expect("a key");
    let before = two.by_key(&old).expect("read").expect("the old key");

    let new = one
        .rotate_key("player")
        .expect("rotated")
        .expect("the account has a key");
    assert!(new.starts_with("ck_"), "a bearer key");
    assert_ne!(new, old);
    assert_eq!(two.by_key(&old).expect("read"), None, "the old key");
    let after = two.by_key(&new).expect("read").expect("the new key");
    assert_eq!(after, before, "the same account, its groups kept");
    assert!(two.allows(&after, rights::MANAGE));
}

#[test]
fn a_name_with_no_key_has_none_to_remove_or_rotate() {
    let catalog = Catalog::new("no-key");
    let access = catalog.access();
    assert!(!access.remove_key("nobody").expect("read"));
    assert_eq!(access.rotate_key("nobody").expect("read"), None);
    access
        .add_password("nobody", "a password", &[])
        .expect("rotating an unknown name made no account");

    // A password account is not a key: neither touches it.
    assert!(!access.remove_key("nobody").expect("read"));
    assert_eq!(access.rotate_key("nobody").expect("read"), None);
    assert!(
        access
            .by_password("nobody", "a password")
            .expect("read")
            .is_some(),
        "the password account is left alone"
    );
}

#[test]
fn a_name_taken_through_one_access_cannot_be_made_through_another_even_at_once() {
    let catalog = Catalog::new("race");
    let one = catalog.access();
    let two = catalog.access();
    one.add_key("shared", &[]).expect("a key");
    let refused = two
        .add_password("shared", "a password", &[])
        .expect_err("the other's name");
    assert!(refused.to_string().contains("taken"), "{refused}");

    let accesses: Vec<Access> = (0..6).map(|_| catalog.access()).collect();
    for round in 0..4 {
        let name = format!("name-{round}");
        let ready = Barrier::new(accesses.len());
        let made: Vec<Result<(), String>> = std::thread::scope(|scope| {
            let tries: Vec<_> = accesses
                .iter()
                .enumerate()
                .map(|(n, access)| {
                    let (ready, name) = (&ready, &name);
                    scope.spawn(move || {
                        ready.wait();
                        let made = if n % 2 == 0 {
                            access.add_key(name, &[]).map(drop)
                        } else {
                            access.add_password(name, "a password", &[])
                        };
                        made.map_err(|e| e.to_string())
                    })
                })
                .collect();
            tries
                .into_iter()
                .map(|t| t.join().expect("a try"))
                .collect()
        });
        assert_eq!(
            made.iter().filter(|m| m.is_ok()).count(),
            1,
            "round {round}: {made:?}"
        );
        assert!(
            made.iter()
                .filter_map(|m| m.as_ref().err())
                .all(|why| why.contains("taken")),
            "round {round}: {made:?}"
        );
    }
}

#[test]
fn grants_changed_through_one_access_are_seen_by_another_and_the_first_is_made_once() {
    let catalog = Catalog::new("grants");
    let one = catalog.access();
    let two = catalog.access();
    assert_eq!(two.grants(), [grant("group:admin", &["full"])]);
    let staff = nobody(&["staff"]);
    assert!(two.rights(&staff).is_empty());
    one.grant("group:staff", &["read"]).expect("a grant");
    assert_eq!(
        two.rights(&staff),
        [rights::LIST, rights::VIEW, rights::PLAY]
    );
    let three = catalog.access();
    assert_eq!(three.grants().len(), 2, "the first grant is not made again");
}

#[test]
fn grants_from_the_configuration_are_the_grants_and_cannot_be_changed() {
    let catalog = Catalog::new("configured");
    let configured = [grant("group:staff", &["read"])];
    let access = Access::open(catalog.open(), Some(&configured)).expect("opened");
    assert!(access.grants_configured());
    assert_eq!(access.grants(), configured);
    assert!(
        access.rights(&nobody(&["admin"])).is_empty(),
        "no grant of the catalog's"
    );
    assert_eq!(
        access.rights(&nobody(&["staff"])),
        [rights::LIST, rights::VIEW, rights::PLAY]
    );
    let refused = access
        .grant("group:admin", &["full"])
        .expect_err("the configuration owns the grants");
    assert!(refused.to_string().contains("areyto.cfg"), "{refused}");
    assert_eq!(access.grants(), configured);

    let refused = Access::open(catalog.open(), Some(&[grant("group:staff", &["fly"])]))
        .expect_err("an unknown right");
    assert!(refused.to_string().contains("fly"), "{refused}");
}

#[test]
fn nothing_shown_holds_a_key_or_a_password() {
    let catalog = Catalog::new("secrets");
    let access = catalog.access();
    let key = access.add_key("player", &["staff"]).expect("a key is made");
    let password = "planted-password-7f3a";
    access
        .add_password("reader", password, &["staff"])
        .expect("an account is made");

    let mut errors = Vec::new();
    errors.push(access.add_key("player", &[]).expect_err("taken name"));
    errors.push(
        access
            .add_password("player", password, &[])
            .expect_err("taken name"),
    );
    errors.push(
        access
            .add_password("long", &password.repeat(400), &[])
            .expect_err("too long"),
    );
    let debug = format!("{access:?}");
    drop(access);

    let people = catalog.open().into_people();
    let keys = people.tables().table::<KeyRecord>(kinds::KEY).load();
    let accounts = people
        .tables()
        .table::<AccountRecord>(kinds::PASSWORD)
        .load();
    let kept = format!(
        "{:?} {:?}",
        keys.expect("kept")
            .records
            .iter()
            .map(ToValue::to_value)
            .collect::<Vec<_>>(),
        accounts
            .expect("kept")
            .records
            .iter()
            .map(ToValue::to_value)
            .collect::<Vec<_>>()
    );
    assert!(!kept.contains(&key) && !kept.contains(password), "{kept}");

    // A record that does not read, holding what it should not.
    people
        .tables()
        .table::<Foreign>(kinds::KEY)
        .put(Foreign {
            name: "broken".to_owned(),
            note: format!("{key} {password}"),
        })
        .expect("written");
    let access = Access::open(catalog.open(), None).expect("opened beside it");
    errors.push(
        access
            .by_name("broken")
            .expect_err("a broken record is not known to be nobody"),
    );
    errors.push(
        access
            .add_password("broken", password, &[])
            .expect_err("its name is held"),
    );

    assert!(
        !debug.contains(&key) && !debug.contains(password),
        "{debug}"
    );
    for error in errors {
        let shown = format!("{error} {error:?}");
        assert!(!shown.contains(&key), "{shown}");
        assert!(!shown.contains(password), "{shown}");
    }
}

/// A certificate as a trusted proxy forwards it.
fn presented(identity: &Identity) -> Presented {
    let der = identity.certificate_der().to_vec();
    Presented {
        leaf: CertificateFields::parse(&der).expect("a certificate"),
        chain: vec![der],
        verified: false,
    }
}

fn certificate() -> Presented {
    presented(&Identity::generate().expect("a certificate"))
}

fn from(address: &str) -> Option<IpAddr> {
    Some(address.parse().expect("an address"))
}

#[test]
fn a_pinned_certificate_signs_in_to_its_account_in_every_process_and_an_unpinned_one_waits() {
    let catalog = Catalog::new("certificates");
    let (one, two) = (catalog.access(), catalog.access());
    one.add_password("ana", "a long phrase", &["staff"])
        .expect("an account");
    let shown = certificate();
    let judged = two.by_certificate(&shown, from("203.0.113.9"));
    assert_eq!(judged, Ok(Judged::Unpinned));
    let waiting = one.waiting().expect("the list");
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].shown, shown.fingerprint());
    assert_eq!(waiting[0].peer.as_deref(), Some("203.0.113.9"));

    let pinned = one.pin("ana", &shown.fingerprint()).expect("pinned");
    assert_eq!(pinned.fingerprint, shown.fingerprint());
    assert_eq!(one.pin("ana", &shown.fingerprint()), Ok(pinned.clone()));
    assert_eq!(two.pins(None).expect("the pins"), [pinned]);
    assert_eq!(two.waiting().expect("the list"), [], "it waits no more");
    let Ok(Judged::Account(who)) = two.by_certificate(&shown, from("203.0.113.9")) else {
        panic!("the pinned certificate signs in");
    };
    assert_eq!(
        (who.name.as_str(), &who.groups[..]),
        ("ana", &["staff".to_owned()][..])
    );
    assert_eq!(
        two.holds_certificate(&who.person, &shown.fingerprint()),
        Ok(true)
    );
    assert_eq!(
        two.holds_certificate("another", &shown.fingerprint()),
        Ok(false)
    );

    assert_eq!(one.unpin("ana", Some(&shown.fingerprint())), Ok(true));
    assert_eq!(one.unpin("ana", Some(&shown.fingerprint())), Ok(false));
    assert_eq!(
        two.by_certificate(&shown, from("203.0.113.9")),
        Ok(Judged::Unpinned)
    );
    assert_eq!(
        two.holds_certificate(&who.person, &shown.fingerprint()),
        Ok(false)
    );
}

#[test]
fn an_account_made_again_inherits_no_certificate() {
    let catalog = Catalog::new("certificates-again");
    let access = catalog.access();
    access
        .add_password("ana", "one phrase", &[])
        .expect("an account");
    let shown = certificate();
    access.pin("ana", &shown.fingerprint()).expect("pinned");
    let people = catalog.open().into_people();
    let pins = people.tables().table::<PeerRecord>(kinds::CERTIFICATE);
    let kept = pins.load().expect("the records").records;
    assert_eq!(kept.len(), 1);

    assert!(access.remove("ana").expect("removed"));
    assert_eq!(
        access.pins(None).expect("the pins"),
        [],
        "its pins went with it"
    );
    access
        .add_password("ana", "another phrase", &[])
        .expect("an account");
    // A pin left behind, as by a process stopped between the two removals.
    pins.put(kept[0].clone()).expect("written");
    assert_eq!(access.pins(None).expect("the pins").len(), 1);
    assert_eq!(access.by_certificate(&shown, None), Ok(Judged::Unpinned));

    let own = certificate();
    access.pin("ana", &own.fingerprint()).expect("pinned");
    assert_eq!(access.by_certificate(&shown, None), Ok(Judged::Unpinned));
    assert!(matches!(
        access.by_certificate(&own, None),
        Ok(Judged::Account(_))
    ));
    assert_eq!(
        access.pins(Some("ana")).expect("the pins").len(),
        1,
        "the left pin is gone"
    );

    let key = access.add_key("robot", &[]).expect("a key");
    access.pin("robot", &shown.fingerprint()).expect("pinned");
    assert!(
        matches!(access.by_certificate(&shown, None), Ok(Judged::Account(who)) if who.name == "robot")
    );
    assert!(access.remove_key("robot").expect("removed"));
    assert_eq!(access.pins(Some("robot")).expect("the pins"), []);
    assert_eq!(access.by_key(&key).expect("read"), None);
}

#[test]
fn a_certificate_is_one_accounts_and_an_account_holds_a_few() {
    let catalog = Catalog::new("certificates-few");
    let access = catalog.access();
    access
        .add_password("ana", "one phrase", &[])
        .expect("an account");
    access
        .add_password("ben", "two phrases", &[])
        .expect("an account");
    let shown = certificate().fingerprint();
    assert_eq!(
        access.pin("eva", &shown),
        Err(PinError::NoAccount("eva".to_owned()))
    );
    for bad in ["", "sha256:12", "not a pin"] {
        assert_eq!(access.pin("ana", bad), Err(PinError::NotAFingerprint));
    }
    access.pin("ana", &shown).expect("pinned");
    assert!(
        matches!(access.pin("ben", &shown), Err(PinError::Refused(why)) if why.contains("another account"))
    );
    let more: Vec<_> = (0..3).map(|_| certificate().fingerprint()).collect();
    for fingerprint in &more {
        access.pin("ana", fingerprint).expect("pinned");
    }
    let fifth = certificate().fingerprint();
    assert!(
        matches!(access.pin("ana", &fifth), Err(PinError::Refused(why)) if why.contains("at most 4"))
    );
    assert_eq!(access.unpin("ana", Some(&shown)), Ok(true));
    access.pin("ana", &fifth).expect("there is room");
    let who = access.by_name("ana").expect("read").expect("ana");
    let mut held = access.pins_of(&who.person).expect("the pins");
    held.sort();
    let mut wanted = [&more[..], &[fifth]].concat();
    wanted.sort();
    assert_eq!(held, wanted);
    assert_eq!(access.unpin("ana", None), Ok(true));
    assert_eq!(access.pins(None).expect("the pins"), []);
}

#[test]
fn a_certificate_outside_its_dates_is_refused_even_when_pinned() {
    let access = Access::in_memory();
    access
        .add_password("ana", "one phrase", &[])
        .expect("an account");
    let now = std::time::SystemTime::now();
    let day = core::time::Duration::from_secs(24 * 60 * 60);
    for (from, to) in [(now - day * 3, now - day), (now + day, now + day * 3)] {
        let identity = Identity::builder()
            .not_before(from)
            .not_after(to)
            .generate()
            .expect("a certificate");
        let shown = presented(&identity);
        access.pin("ana", &shown.fingerprint()).expect("pinned");
        assert_eq!(access.by_certificate(&shown, None), Ok(Judged::Expired));
    }
    assert_eq!(access.waiting().expect("the list"), []);
}

#[test]
fn an_account_made_again_under_an_old_name_holds_nothing_of_the_old_one() {
    let catalog = Catalog::new("made-again");
    let access = catalog.access();
    let key = access.add_key("ana", &["staff"]).expect("a key");
    let old = access.by_key(&key).expect("read").expect("signs in");
    access
        .grant("account:ana", &[rights::MANAGE])
        .expect("granted");
    access
        .grant(&format!("person:{}", old.person), &[rights::DOWNLOAD])
        .expect("granted");
    let shown = certificate();
    access.pin("ana", &shown.fingerprint()).expect("pinned");
    let generation = access.generation_made("ana").expect("a generation");
    assert_eq!(access.generation_made("ana"), Ok(generation), "made once");

    assert!(access.remove("ana").expect("removed"));
    assert_eq!(access.by_key(&key), Ok(None), "its key goes");
    assert_eq!(access.generation("ana"), Ok(None), "its generation goes");
    access
        .add_password("ana", "a long phrase", &[])
        .expect("the name is free again");
    let again = access
        .by_password("ana", "a long phrase")
        .expect("read")
        .expect("signs in");
    assert_ne!(again.person, old.person);
    assert_ne!(
        access.generation_made("ana"),
        Ok(generation),
        "no mark or sign-in of the old one's matches"
    );
    assert_eq!(access.rights(&again), Vec::<String>::new());
    assert_eq!(access.pins(None).expect("the pins"), []);
    assert_eq!(access.by_certificate(&shown, None), Ok(Judged::Unpinned));
    assert_eq!(
        access
            .grants()
            .iter()
            .map(|grant| grant.subject.as_str())
            .collect::<Vec<_>>(),
        ["group:admin"]
    );
}

#[test]
fn a_record_that_cannot_be_read_is_an_account_there_and_refused() {
    let catalog = Catalog::new("unreadable");
    let bea = Entry {
        name: "broken",
        password: "her password",
        group: "readers",
    };
    let cy = Entry {
        name: "broken-key",
        password: "his password",
        group: "readers",
    };
    let directory = Directory::start(&[bea.clone(), cy.clone()]);
    let access = catalog.access();
    let key = access.add_key("player", &["staff"]).expect("a key");
    access
        .add_password("reader", "correct horse", &[])
        .expect("an account");
    let reader = access
        .by_password("reader", "correct horse")
        .expect("read")
        .expect("signs in");
    let shown = certificate();
    access.pin("reader", &shown.fingerprint()).expect("pinned");
    let people = catalog.open().into_people();
    for (kind, name) in [
        (kinds::PASSWORD, "broken"),
        (kinds::KEY, "broken-key"),
        (kinds::CERTIFICATE, "broken-pin"),
    ] {
        people
            .tables()
            .table::<Foreign>(kind)
            .put(Foreign {
                name: name.to_owned(),
                note: "not a record".to_owned(),
            })
            .expect("written");
    }
    let access = Access::open(catalog.open(), None)
        .expect("opened beside it")
        .with_directory(support::ldap::accounts(&directory.url()));

    assert_eq!(
        access.by_password("broken", bea.password),
        Ok(None),
        "refused, and its name is never the directory's"
    );
    assert_eq!(
        access.by_password("broken-key", cy.password),
        Ok(None),
        "a key that cannot be read holds its name too"
    );
    assert_eq!(directory.people_bound(), 0, "the directory was not asked");
    assert!(access.by_name("broken").is_err(), "nobody's to judge");
    assert!(access.add_password("broken", "another", &[]).is_err());

    assert_eq!(
        access.by_key(&key).expect("judged").map(|who| who.name),
        Some("player".to_owned()),
        "a key that reads signs in"
    );
    assert_eq!(access.by_key(&altered(&key)), Ok(None), "refused");
    assert_eq!(
        access.by_person(&reader.person),
        Ok(Some(reader.clone())),
        "an account that reads goes on"
    );
    assert_eq!(
        access.by_person("0123456789abcdef0123456789abcdef"),
        Ok(None),
        "an id no record that reads has may be the broken one's: refused"
    );
    assert_eq!(
        access.by_certificate(&certificate(), None),
        Ok(Judged::Unpinned)
    );
    assert_eq!(
        access.holds_certificate(&reader.person, &certificate().fingerprint()),
        Ok(false)
    );
    assert_eq!(
        access.by_certificate(&shown, None),
        Ok(Judged::Account(reader.clone())),
        "a pin that reads signs in"
    );
}

#[test]
fn ending_sign_ins_raises_the_generation_for_every_process() {
    let catalog = Catalog::new("generations");
    let (one, two) = (catalog.access(), catalog.access());
    assert_eq!(one.generation("Ana"), Ok(None));
    let first = one.generation_made("Ana").expect("made");
    assert_eq!(
        two.generation(" ana "),
        Ok(Some(first)),
        "as a mark names it"
    );
    two.end_sign_ins("ana").expect("raised");
    assert_eq!(one.generation("Ana"), Ok(Some(first.wrapping_add(1))));
    one.end_sign_ins("bea").expect("raised");
    assert!(two.generation("bea").expect("read").is_some());
}

#[test]
fn tries_are_counted_together_where_processes_share_the_catalog() {
    use areyto_server::config;
    use areyto_server::gate::Gate;
    use coqui_access_kit::throttle::{Origin, Subject};

    let catalog = Catalog::new("tries");
    let (one, two) = (catalog.access(), catalog.access());
    let shared = catalog.schema.is_some();
    assert_eq!(
        one.tries().is_some(),
        shared,
        "a file is one process's alone"
    );
    let gate = |access: &Access| {
        Gate::new(&config::Access::default())
            .expect("a gate")
            .over(&[7; 32], &[9; 32], access.tries())
            .expect("keyed")
    };
    let (first, second) = (gate(&one), gate(&two));
    let origin = Origin::new(from("10.0.0.9"));
    for _ in 0..5 {
        drop(
            first
                .throttle()
                .begin(origin, Subject::Account("ana"))
                .expect("let by"),
        );
    }
    assert_eq!(
        second
            .throttle()
            .begin(origin, Subject::Account("ana"))
            .is_err(),
        shared,
        "the other process counts them only where they share the catalog"
    );
}
