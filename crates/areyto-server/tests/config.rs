//! `areyto.cfg`: found as the search says, read as TOML or JSON, and refused naming the key.

use std::path::{Path, PathBuf};
use std::process::Command;

use areyto_server::access::Grant;
use areyto_server::config::{self, Config, Loaded};

/// A fresh folder under the system's temporary folder, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let path =
            std::env::temp_dir().join(format!("areyto-config-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a temporary folder");
        Folder(path)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).expect("a written file");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const TOML: &str = r#"
[database]
path = "lab.db"

[server]
listen = "127.0.0.1:0"
state_dir = "state"

[plugins]
path = ["libs", "/opt/areyto/plugins"]

[[node.devices]]
device = "cpu"
concurrency = 4
"#;

const JSON: &str = r##"#!json
{
  "database": { "path": "lab.db" },
  "server": { "listen": "127.0.0.1:0", "state_dir": "state" },
  "plugins": { "path": ["libs", "/opt/areyto/plugins"] },
  "node": { "devices": [{ "device": "cpu", "concurrency": 4 }] }
}
"##;

#[test]
fn a_json_cfg_reads_the_same_as_its_toml_twin() {
    let toml = config::parse(Path::new("areyto.cfg"), TOML).expect("TOML");
    let json = config::parse(Path::new("areyto.cfg"), JSON).expect("JSON");
    assert_eq!(toml, json);
    assert_eq!(toml.server.listen, "127.0.0.1:0");
    assert_eq!(toml.node.devices.len(), 1);
    assert_eq!(toml.node.devices[0].concurrency, 4);
    let by_extension = config::parse(
        Path::new("areyto.json"),
        JSON.trim_start_matches("#!json\n"),
    )
    .expect("JSON by extension");
    assert_eq!(by_extension, toml);
}

#[test]
fn a_misspelled_key_is_refused_naming_the_key_and_never_the_value() {
    let text = "[server]\nlisten = \"127.0.0.1:0\"\nstate_dri = \"hunter2-is-a-secret\"\n";
    let error = config::parse(Path::new("areyto.cfg"), text).expect_err("refused");
    let words = error.to_string();
    assert!(words.contains("state_dri"), "{words}");
    assert!(!words.contains("hunter2"), "{words}");
    let section = config::parse(Path::new("areyto.cfg"), "[sever]\nlisten = \"x\"\n")
        .expect_err("an unknown section");
    assert!(section.to_string().contains("sever"), "{section}");
}

#[test]
fn a_value_of_the_wrong_kind_is_refused_without_quoting_it() {
    let text = "[server]\nlisten = 8650\n";
    let words = config::parse(Path::new("areyto.cfg"), text)
        .expect_err("refused")
        .to_string();
    assert!(words.contains("listen"), "{words}");
    let text = "[database]\npath = [\"hunter2-is-a-secret\"]\n";
    let words = config::parse(Path::new("areyto.cfg"), text)
        .expect_err("refused")
        .to_string();
    assert!(!words.contains("hunter2"), "{words}");
}

#[test]
fn another_extension_is_refused_listing_the_accepted_ones() {
    let words = config::parse(Path::new("areyto.yaml"), "a: 1\n")
        .expect_err("refused")
        .to_string();
    assert!(words.contains("cfg, toml, json"), "{words}");
}

#[test]
fn an_empty_file_is_every_default() {
    assert_eq!(
        config::parse(Path::new("areyto.cfg"), "").expect("empty"),
        Config::default()
    );
    assert_eq!(Config::default().server.listen, config::LISTEN);
}

#[test]
fn relative_paths_are_taken_from_the_files_folder() {
    let folder = Folder::new("relative");
    let file = folder.file("areyto.cfg", TOML);
    let loaded = config::load(Some(&file)).expect("loaded");
    assert_eq!(loaded.file.as_deref(), Some(file.as_path()));
    assert_eq!(loaded.state_dir(), folder.0.join("state"));
    assert_eq!(loaded.database(), folder.0.join("state").join("lab.db"));
    let path = loaded.plugin_path(Path::new("/usr/bin/areyto"));
    assert_eq!(path[0], folder.0.join("libs"));
    // Rooted: as it is on Unix, on the file's own drive on Windows.
    assert!(
        path[1].is_absolute()
            && path[1].ends_with("opt/areyto/plugins")
            && !path[1].starts_with(&folder.0),
        "{}",
        path[1].display()
    );
}

#[test]
fn without_a_plugin_path_the_executables_folder_is_searched() {
    let folder = Folder::new("exe");
    let loaded = Loaded::default();
    let exe = folder.0.join("areyto");
    assert_eq!(loaded.plugin_path(&exe), vec![folder.0.clone()]);
    std::fs::create_dir(folder.0.join("plugins")).expect("plugins");
    assert_eq!(
        loaded.plugin_path(&exe),
        vec![folder.0.clone(), folder.0.join("plugins")]
    );
    assert_eq!(loaded.database(), loaded.state_dir().join(config::CATALOG));
}

fn check(args: &[&str], variable: Option<&Path>) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_areyto"));
    command.args(args).env_remove(config::VARIABLE);
    if let Some(path) = variable {
        command.env(config::VARIABLE, path);
    }
    let out = command.output().expect("areyto ran");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn the_variable_names_the_file_and_the_flag_wins_over_it() {
    let folder = Folder::new("search");
    let by_variable = folder.file("a.cfg", "[server]\nlisten = \"127.0.0.1:1\"\n");
    let by_flag = folder.file("b.cfg", "[server]\nlisten = \"127.0.0.1:2\"\n");
    let (ok, text) = check(&["check"], Some(&by_variable));
    assert!(ok && text.contains("listen: 127.0.0.1:1"), "{text}");
    let flag = by_flag.to_str().expect("a UTF-8 path");
    let (ok, text) = check(&["--config", flag, "check"], Some(&by_variable));
    assert!(ok && text.contains("listen: 127.0.0.1:2"), "{text}");
}

#[test]
fn a_named_file_that_is_missing_is_an_error_naming_it() {
    let folder = Folder::new("missing");
    let missing = folder.0.join("nowhere.cfg");
    let (ok, text) = check(
        &["--config", missing.to_str().expect("UTF-8"), "check"],
        None,
    );
    assert!(!ok);
    assert!(text.contains("nowhere.cfg"), "{text}");
    let (ok, text) = check(&["check"], Some(&missing));
    assert!(!ok);
    assert!(
        text.contains("nowhere.cfg") && text.contains(config::VARIABLE),
        "{text}"
    );
}

#[test]
fn a_refused_file_stops_the_binary_naming_the_key() {
    let folder = Folder::new("refused");
    let file = folder.file("areyto.cfg", "[plugins]\npaths = [\"x\"]\n");
    let (ok, text) = check(&["--config", file.to_str().expect("UTF-8"), "check"], None);
    assert!(!ok);
    assert!(text.contains("paths"), "{text}");
}

#[test]
fn the_node_section_names_this_node_and_its_lease() {
    let text = r#"
[node]
id = "odin"
networks = ["lan"]
converters = ["ffmpeg"]
lease_s = 30

[[node.interfaces]]
name = "eth1"
networks = ["lab"]
"#;
    let parsed = config::parse(Path::new("areyto.cfg"), text).expect("parsed");
    let node = parsed.node.identity();
    assert_eq!(node.id, "odin");
    assert_eq!(node.interfaces[0].name, "eth1");
    assert_eq!(node.interfaces[0].networks, ["lab"]);
    assert_eq!(
        (node.networks.as_slice(), node.converters.as_slice()),
        (
            ["lan".to_string()].as_slice(),
            ["ffmpeg".to_string()].as_slice()
        )
    );
    assert_eq!(parsed.node.lease(), core::time::Duration::from_secs(30));
    // Unset: the host's name, claims of a minute.
    let empty = config::parse(Path::new("areyto.cfg"), "").expect("parsed");
    assert_eq!(empty.node.identity().id, config::default_node_id());
    assert!(!empty.node.identity().id.is_empty());
    assert_eq!(empty.node.lease(), core::time::Duration::from_secs(60));
}

#[test]
fn a_worker_names_its_server_key_file_and_own_sources() {
    let text = r#"
[node]
id = "gpu-box"

[[node.sources]]
id = "media"
provider = "areyto_source_fs"
settings = { root = "/mnt/media" }

[worker]
server = "http://media.lan:8650"
key_file = "worker.key"
"#;
    let parsed = config::parse(Path::new("areyto.cfg"), text).expect("parsed");
    assert_eq!(
        parsed.worker.server.as_deref(),
        Some("http://media.lan:8650")
    );
    assert_eq!(parsed.node.sources[0].provider, "areyto_source_fs");
    // The node reaches the sources it names; the key file is taken from the file's folder.
    assert_eq!(parsed.node.identity().sources, ["media"]);
    let loaded = config::Loaded {
        file: Some(std::path::PathBuf::from("/etc/areyto/areyto.cfg")),
        config: parsed,
    };
    assert_eq!(
        loaded.worker_key_file(),
        Some(std::path::PathBuf::from("/etc/areyto/worker.key"))
    );
}

#[test]
fn a_location_names_the_catalog_and_a_relative_file_is_beside_the_configuration() {
    use areyto_core::store::Location;
    let folder = Folder::new("location");
    let file = folder.file(
        "areyto.cfg",
        "[server]\nstate_dir = \"state\"\n\n[database]\nlocation = \"sqlite:lab.db\"\n",
    );
    let loaded = config::load(Some(&file)).expect("loaded");
    assert_eq!(
        loaded.catalog().expect("a location").file_path(),
        Some(folder.0.join("lab.db").as_path())
    );
    let file = folder.file(
        "pg.cfg",
        "[database]\nlocation = \"postgres://areyto:hunter2@db.lan:5432/areyto\"\n",
    );
    let loaded = config::load(Some(&file)).expect("loaded");
    let catalog = loaded.catalog().expect("a location");
    assert_eq!(
        catalog,
        Location::parse("postgres://areyto:hunter2@db.lan:5432/areyto").expect("a location")
    );
    assert!(
        !catalog.redacted().contains("hunter2"),
        "{}",
        catalog.redacted()
    );
    let (ok, text) = check(&["--config", file.to_str().expect("UTF-8"), "check"], None);
    assert!(ok, "{text}");
    assert!(
        text.contains("db.lan") && !text.contains("hunter2"),
        "{text}"
    );
    assert_eq!(
        Loaded::default()
            .catalog()
            .expect("the default")
            .file_path(),
        Some(Loaded::default().database().as_path())
    );
}

#[test]
fn a_path_names_a_file_in_the_state_directory() {
    let folder = Folder::new("path");
    let file = folder.file(
        "areyto.cfg",
        "[server]\nstate_dir = \"state\"\n\n[database]\npath = \"lab.db\"\n",
    );
    let loaded = config::load(Some(&file)).expect("loaded");
    assert_eq!(
        loaded.catalog().expect("a path").file_path(),
        Some(folder.0.join("state").join("lab.db").as_path())
    );
}

#[test]
fn a_path_and_a_location_together_are_refused_naming_both() {
    let words = config::parse(
        Path::new("areyto.cfg"),
        "[database]\npath = \"a.db\"\nlocation = \"postgres://db.lan/areyto\"\n",
    )
    .expect_err("refused")
    .to_string();
    assert!(
        words.contains("path") && words.contains("location"),
        "{words}"
    );
}

#[test]
fn the_password_file_is_read_trimmed_from_beside_the_file() {
    let folder = Folder::new("password");
    folder.file("db.password", "s3cret\n");
    let file = folder.file(
        "areyto.cfg",
        "[database]\nlocation = \"postgres://areyto@db.lan/areyto\"\npassword_file = \"db.password\"\n",
    );
    let loaded = config::load(Some(&file)).expect("loaded");
    assert_eq!(
        loaded.database_password().expect("read"),
        Some("s3cret".to_string())
    );
    assert_eq!(Loaded::default().database_password().expect("none"), None);
    let file = folder.file(
        "missing.cfg",
        "[database]\nlocation = \"postgres://areyto@db.lan/areyto\"\npassword_file = \"nowhere\"\n",
    );
    let loaded = config::load(Some(&file)).expect("loaded");
    let words = loaded
        .database_password()
        .expect_err("no such file")
        .to_string();
    assert!(words.contains("nowhere"), "{words}");
}

#[test]
fn roles_default_to_both_and_an_unknown_or_no_role_is_refused_by_name() {
    assert_eq!(Config::default().server.roles, ["web", "worker"]);
    let web = config::parse(Path::new("areyto.cfg"), "[server]\nroles = [\"web\"]\n").expect("web");
    assert_eq!(web.server.roles, ["web"]);
    let words = config::parse(
        Path::new("areyto.cfg"),
        "[server]\nroles = [\"web\", \"janitor\"]\n",
    )
    .expect_err("refused")
    .to_string();
    assert!(
        words.contains("janitor") && words.contains("worker"),
        "{words}"
    );
    let words = config::parse(Path::new("areyto.cfg"), "[server]\nroles = []\n")
        .expect_err("refused")
        .to_string();
    assert!(words.contains("roles"), "{words}");
}

#[test]
fn an_access_folder_is_refused_as_an_unknown_setting() {
    let words = config::parse(
        Path::new("areyto.cfg"),
        "[server]\nstate_dir = \"state\"\naccess_dir = \"shared/access\"\n",
    )
    .expect_err("refused")
    .to_string();
    assert!(words.contains("access_dir"), "{words}");
}

#[test]
fn grants_in_the_file_are_read_and_checked() {
    let text = "[[access.grants]]\nsubject = \"group:admin\"\nrights = [\"full\"]\n\n\
                [[access.grants]]\nsubject = \"any\"\nrights = [\"read\", \"play.stream\"]\n";
    let read = config::parse(Path::new("areyto.cfg"), text).expect("grants");
    assert_eq!(
        read.access.grants,
        Some(vec![
            Grant {
                subject: "group:admin".to_string(),
                rights: vec!["full".to_string()],
            },
            Grant {
                subject: "any".to_string(),
                rights: vec!["read".to_string(), "play.stream".to_string()],
            },
        ])
    );
    let none = config::parse(Path::new("areyto.cfg"), "[access]\ngrants = []\n").expect("none");
    assert_eq!(
        none.access.grants,
        Some(Vec::new()),
        "none given is none granted"
    );
    assert_eq!(
        Config::default().access.grants,
        None,
        "absent: the catalog's"
    );

    for (text, named) in [
        (
            "[[access.grants]]\nsubject = \"group:staff\"\nrights = [\"fly\"]\n",
            "fly",
        ),
        (
            "[[access.grants]]\nsubject = \"crowd:staff\"\nrights = [\"read\"]\n",
            "crowd:staff",
        ),
        (
            "[[access.grants]]\nsubject = \"any\"\nrights = [\"read\"]\nwho = \"me\"\n",
            "who",
        ),
    ] {
        let words = config::parse(Path::new("areyto.cfg"), text)
            .expect_err("refused")
            .to_string();
        assert!(words.contains(named), "{words}");
    }
}

#[test]
fn a_sign_in_lasts_the_seconds_given_and_never_none() {
    config::parse(Path::new("areyto.cfg"), "[access]\nsign_in_s = 3600\n").expect("an hour");
    let words = config::parse(Path::new("areyto.cfg"), "[access]\nsign_in_s = 0\n")
        .expect_err("refused")
        .to_string();
    assert!(
        words.contains("sign_in_s") && words.contains("at least 1"),
        "{words}"
    );
}

#[test]
fn the_sizes_films_are_offered_in_are_read_highest_first_and_a_wrong_one_is_refused_by_name() {
    let size = |name: &str, height: &str, rate: &str| {
        format!("[[convert.sizes]]\nname = \"{name}\"\nheight = {height}\nrate_kbps = {rate}\n")
    };
    let read = |text: &str| {
        config::parse(Path::new("areyto.cfg"), text).map(|config| config.convert.sizes)
    };
    let sizes = read(
        &[
            size("small", "480", "1200"),
            size("full", "1080", "8000"),
            size("half", "720", "2000"),
            size("half, better", "720", "3000"),
        ]
        .concat(),
    )
    .expect("read");
    let names: Vec<&str> = sizes.iter().map(|size| size.name.as_str()).collect();
    assert_eq!(names, ["full", "half, better", "half", "small"]);
    assert_eq!((sizes[1].height, sizes[1].rate_kbps), (720, 3_000));
    assert!(read("").expect("read").is_empty(), "none unless set");

    let whole = size("half", "720", "3000");
    for (text, named) in [
        (
            [whole.as_str(), &size("half", "480", "1200")].concat(),
            "half",
        ),
        (size("half", "0", "3000"), "height"),
        (size("half", "720", "0"), "rate_kbps"),
        (size("half", "-1", "3000"), "height"),
        (size(" ", "720", "3000"), "name"),
        (size("a\\nb", "720", "3000"), "name"),
        (
            "[[convert.sizes]]\nname = \"half\"\nheight = 720\n".to_string(),
            "rate_kbps",
        ),
        (format!("{whole}width = 1280\n"), "width"),
    ] {
        let words = read(&text).expect_err(&text).to_string();
        assert!(words.contains(named), "{words}");
    }
}
