//! People and rights: bearer keys and password accounts sign in, grants give rights through
//! aliases, a folder keeps both across openings, and nothing shown holds a secret.

use std::path::{Path, PathBuf};

use areyto_server::access::{Access, Grant, Who, rights};

/// A fresh folder under the system's temporary folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("areyto-access-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Folder(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn nobody(groups: &[&str]) -> Who {
    Who {
        person: "p-1".to_owned(),
        name: "someone".to_owned(),
        groups: groups.iter().map(|group| (*group).to_owned()).collect(),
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
    access.add_key("shared", &[]).expect("a key is made");
    let again = access.add_key("shared", &[]);
    assert!(again.is_err(), "a second key for one name is refused");
    let password = access.add_password("shared", "a password", &[]);
    assert!(password.is_err(), "a password for a key's name is refused");
}

#[test]
fn the_fresh_grant_gives_admins_every_right_and_others_none() {
    let access = Access::in_memory();
    assert_eq!(
        access.grants(),
        [Grant {
            subject: "group:admin".to_owned(),
            rights: vec!["full".to_owned()],
        }]
    );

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
fn a_folder_keeps_keys_accounts_and_grants() {
    let folder = Folder::new("persist");
    let key = {
        let access = Access::open(folder.path()).expect("a fresh folder opens");
        access
            .grant("group:staff", &["read", rights::DOWNLOAD])
            .expect("the grant is taken");
        access
            .add_password("reader", "a password", &["staff"])
            .expect("an account is made");
        access.add_key("player", &["staff"]).expect("a key is made")
    };

    let access = Access::open(folder.path()).expect("the folder opens again");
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
    assert_eq!(access.grants().len(), 2);
    assert!(access.allows(&nobody(&["admin"]), rights::MANAGE));
}

#[test]
fn nothing_shown_holds_a_key_or_a_password() {
    let folder = Folder::new("secrets");
    let access = Access::open(folder.path()).expect("a fresh folder opens");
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
    for file in ["keys.json", "passwords.json"] {
        let text = std::fs::read_to_string(folder.path().join(file)).expect("kept");
        assert!(!text.contains(&key) && !text.contains(password), "{file}");
    }

    // A table that no longer reads, quoting what it held.
    std::fs::write(
        folder.path().join("keys.json"),
        format!("{{\"keys\": \"{key} {password}\""),
    )
    .expect("written");
    errors.push(Access::open(folder.path()).expect_err("a broken table is refused"));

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
