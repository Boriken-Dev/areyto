//! `areyto records list|drop` on the configured catalog: the tables providers keep, one a line, and dropping one by
//! either name; and `areyto password`, which makes an account from a password on standard input, never an argument.

mod support;

use std::io::Write as _;
use std::process::{Command, Output, Stdio};

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use areyto_api::models::RecordDecl;
use areyto_core::{DbStore, Settings, Store as _};
use areyto_server::access::Access;

#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
struct Shot {
    width: Option<u32>,
}

/// A configuration whose catalog is `state/catalog.db` beside it.
fn config(state: &support::Folder) -> std::path::PathBuf {
    state.file("areyto.cfg", b"[server]\nstate_dir = \"state\"\n")
}

fn areyto(config: &std::path::Path, args: &[&str], input: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
    command
        .arg("--config")
        .arg(config)
        .args(args)
        .env_remove("AREYTO_CONFIG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("areyto ran");
    let mut stdin = child.stdin.take().expect("its input");
    if let Some(input) = input {
        stdin.write_all(input.as_bytes()).expect("written");
    }
    drop(stdin);
    child.wait_with_output().expect("areyto ended")
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

#[test]
fn records_lists_the_tables_and_drops_one_by_either_name() {
    let state = support::Folder::new("records-cli");
    let config = config(&state);
    let listed = areyto(&config, &["records", "list"], None);
    assert!(listed.status.success(), "{}", said(&listed));
    assert!(listed.stdout.is_empty(), "no tables yet: {}", said(&listed));
    let file = state.0.join("state").join("catalog.db");
    {
        let mut store = DbStore::open(coqui_db::Location::file(&file), Settings::default())
            .expect("the catalog");
        for layer in ["type:one", "type:two"] {
            let decl = RecordDecl::of::<Shot>("shot").expect("a schema");
            store.declare_records(layer, &[decl]).expect("declared");
        }
    }
    let listed = areyto(&config, &["records", "list"], None);
    assert!(listed.status.success(), "{}", said(&listed));
    let text = String::from_utf8(listed.stdout).expect("UTF-8");
    let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines[0][..2],
        ["r_type_one_shot", "areyto:type:one/shot"],
        "{text}"
    );
    assert_eq!(
        lines[1][..2],
        ["r_type_two_shot", "areyto:type:two/shot"],
        "{text}"
    );
    assert_eq!(
        lines[0].len(),
        4,
        "table, name, version, generation: {text}"
    );
    let dropped = areyto(&config, &["records", "drop", "r_type_one_shot"], None);
    assert!(dropped.status.success(), "{}", said(&dropped));
    let dropped = areyto(&config, &["records", "drop", "areyto:type:two/shot"], None);
    assert!(dropped.status.success(), "{}", said(&dropped));
    let listed = areyto(&config, &["records", "list"], None);
    assert!(listed.stdout.is_empty(), "{}", said(&listed));
    let missing = areyto(&config, &["records", "drop", "r_type_one_shot"], None);
    assert!(!missing.status.success());
    assert!(
        said(&missing).contains("r_type_one_shot"),
        "{}",
        said(&missing)
    );
}

#[test]
fn records_check_names_a_table_that_went() {
    let state = support::Folder::new("records-check");
    let config = config(&state);
    let checked = areyto(&config, &["records", "check"], None);
    assert!(checked.status.success(), "{}", said(&checked));
    let file = state.0.join("state").join("catalog.db");
    coqui_db::Database::builder(coqui_db::Location::file(&file))
        .open()
        .expect("the database")
        .write(|tx| tx.execute("DROP TABLE playlists", &[]))
        .expect("dropped by hand");
    let checked = areyto(&config, &["records", "check"], None);
    assert!(!checked.status.success(), "{}", said(&checked));
    assert!(said(&checked).contains("playlists"), "{}", said(&checked));
}

#[test]
fn password_makes_an_account_from_standard_input_and_removes_it() {
    let state = support::Folder::new("password-cli");
    let config = config(&state);
    let made = areyto(
        &config,
        &["password", "ana", "--group", "admin"],
        Some("a long secret phrase\n"),
    );
    assert!(made.status.success(), "{}", said(&made));
    assert!(
        !said(&made).contains("a long secret phrase"),
        "the password is never shown"
    );
    let file = state.0.join("state").join("catalog.db");
    let open = || {
        let store = DbStore::open(coqui_db::Location::file(&file), Settings::default())
            .expect("the catalog");
        Access::open(store, None).expect("the accounts")
    };
    let who = open()
        .by_password("ana", "a long secret phrase")
        .expect("checked")
        .expect("signed in");
    assert_eq!(who.groups, ["admin"]);
    assert!(
        open()
            .by_password("ana", "a long secret phrase\n")
            .expect("checked")
            .is_none(),
        "the line's end is not the password's"
    );
    let empty = areyto(&config, &["password", "ben"], Some(""));
    assert!(!empty.status.success(), "{}", said(&empty));
    let taken = areyto(&config, &["password", "ana"], Some("another one\n"));
    assert!(!taken.status.success(), "{}", said(&taken));
    let removed = areyto(&config, &["password", "--remove", "ana"], None);
    assert!(removed.status.success(), "{}", said(&removed));
    assert!(
        open()
            .by_password("ana", "a long secret phrase")
            .expect("checked")
            .is_none()
    );
    let again = areyto(&config, &["password", "--remove", "ana"], None);
    assert!(!again.status.success(), "{}", said(&again));
}
