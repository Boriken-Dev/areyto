//! Signing in through an LDAP directory, a stand-in on loopback: a person there signs in with their password and
//! groups, a catalog's own accounts come first and keep their names, a removed person's sign-ins end, and the search
//! account's password is read from a file and never shown.

mod support;

use areyto_server::access::Access;
use areyto_server::config::{self, Ldap};
use areyto_server::directory;
use support::ldap::{BASE, Directory, Entry, SEARCH};

const BEA: Entry = Entry {
    name: "bea",
    password: "her password",
    group: "readers",
};

fn settings(url: &str) -> Ldap {
    Ldap {
        url: url.to_owned(),
        start_tls: false,
        ca_file: None,
        base: BASE.to_owned(),
        bind: Some(SEARCH.0.to_owned()),
        bind_password_file: None,
        user_filter: None,
        object_filter: None,
        name_attribute: None,
        group_attribute: None,
        group_filter: None,
        group_base: None,
        nested_groups: false,
        timeout_s: Some(5),
    }
}

/// People and rights over `directory`, asked anew by every value (a lookup is kept for a few seconds).
fn access(directory: &Directory) -> Access {
    let accounts = directory::open(&settings(&directory.url()), None, Some(SEARCH.1.to_owned()))
        .expect("a directory");
    Access::in_memory().with_directory(accounts)
}

#[test]
fn a_person_in_the_directory_signs_in_with_their_password_and_groups() {
    let directory = Directory::start(&[BEA]);
    let access = access(&directory);
    let who = access
        .by_password("bea", BEA.password)
        .expect("asked")
        .expect("the password is right");
    assert_eq!(who.name, "bea");
    assert_eq!(who.person, BEA.dn());
    assert_eq!(who.groups, ["readers"]);
    assert_eq!(access.by_person(&who.person).expect("asked"), Some(who));
    for (name, password) in [("bea", "wrong"), ("bea", ""), ("nobody", BEA.password)] {
        assert_eq!(
            access.by_password(name, password).expect("asked"),
            None,
            "{name}"
        );
    }
}

#[test]
fn an_account_here_answers_for_its_name_and_the_directory_is_not_asked() {
    let directory = Directory::start(&[BEA]);
    let access = access(&directory);
    access
        .add_password("bea", "a phrase kept here", &["admin"])
        .expect("an account");
    let who = access
        .by_password("bea", "a phrase kept here")
        .expect("asked")
        .expect("this account's password");
    assert_eq!(who.groups, ["admin"]);
    assert_eq!(
        access.by_password("bea", BEA.password).expect("asked"),
        None,
        "the directory's password does not open an account here"
    );
    // The directory finds "BEA (bea)" by the name typed and calls it `bea`, which an account here holds.
    assert_eq!(
        access.by_password("bea ", BEA.password).expect("asked"),
        None
    );
    assert_eq!(access.by_person(&BEA.dn()).expect("asked"), None);
    let keyed = Access::in_memory().with_directory(
        directory::open(&settings(&directory.url()), None, Some(SEARCH.1.to_owned()))
            .expect("a directory"),
    );
    keyed.add_key("bea", &[]).expect("a key");
    let before = directory.binds_as(&BEA.dn());
    assert_eq!(keyed.by_password("bea", BEA.password).expect("asked"), None);
    assert_eq!(directory.binds_as(&BEA.dn()), before, "nobody was bound as");
}

#[test]
fn a_person_removed_from_the_directory_is_nobody() {
    let directory = Directory::start(&[BEA]);
    let who = access(&directory)
        .by_password("bea", BEA.password)
        .expect("asked")
        .expect("signed in");
    directory.set_people(&[]);
    assert_eq!(
        access(&directory).by_person(&who.person).expect("asked"),
        None
    );
}

#[test]
fn a_directory_that_does_not_answer_is_an_error_and_no_refusal() {
    let directory = Directory::start(&[BEA]);
    let access = access(&directory);
    drop(directory);
    let why = access
        .by_password("bea", BEA.password)
        .expect_err("could not find out")
        .to_string();
    assert!(why.contains("directory"), "{why}");
    assert!(
        !why.contains(SEARCH.1) && !why.contains(BEA.password),
        "{why}"
    );
}

#[test]
fn the_search_accounts_password_is_read_from_a_file_only_its_owner_opens() {
    let folder = support::Folder::new("ldap-config");
    let directory = Directory::start(&[BEA]);
    let secret = folder.file("ldap.password", format!("{}\n", SEARCH.1).as_bytes());
    let text = format!(
        "[access.ldap]\nurl = \"{}\"\nbase = \"{BASE}\"\nbind = \"{}\"\nbind_password_file = \"ldap.password\"\n",
        directory.url(),
        SEARCH.0
    );
    let file = folder.file("areyto.cfg", text.as_bytes());
    let loaded = config::load(Some(&file)).expect("a configuration");
    if cfg!(unix) {
        support::mode(&secret, 0o644);
        let why = loaded.ldap().expect_err("refused").to_string();
        assert!(
            why.contains("[access.ldap]") && why.contains("ldap.password"),
            "{why}"
        );
        assert!(!why.contains(SEARCH.1), "{why}");
    }
    support::mode(&secret, 0o600);
    let accounts = loaded.ldap().expect("read").expect("a directory");
    let access = Access::in_memory().with_directory(accounts);
    assert!(
        access
            .by_password("bea", BEA.password)
            .expect("asked")
            .is_some()
    );

    for (change, says) in [
        ("bind_password = \"inline\"\n", "bind_password"),
        ("user_filter = \"not a filter\"\n", "filter"),
        ("ca_file = \"nowhere.pem\"\n", "nowhere.pem"),
    ] {
        let file = folder.file("other.cfg", format!("{text}{change}").as_bytes());
        let why = config::load(Some(&file))
            .and_then(|loaded| loaded.ldap().map(drop))
            .expect_err("refused")
            .to_string();
        assert!(why.contains(says), "{change}: {why}");
        assert!(!why.contains("inline"), "{why}");
    }
    let clear = directory::open(
        &settings("ldap://directory.example.org"),
        None,
        Some(SEARCH.1.to_owned()),
    )
    .expect_err("a password in clear text");
    assert!(!clear.contains(SEARCH.1), "{clear}");
}
