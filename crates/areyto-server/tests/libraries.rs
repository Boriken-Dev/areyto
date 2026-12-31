//! A library removed through the API, or a source taken from it: its items go, another library's stay, the files
//! and the sources stay; refused while it is scanned, and to anyone without `manage`. What a source says of all it
//! holds reaches its items, filters and counts them, and changes without a scan.

mod support;

use areyto_api::guatiao::Map;
use areyto_core::Store;
use serde_json::json;
use support::Lab;

/// Two sources over folders of their own, `one` and `two`, each with captures, and the libraries `lab` over `one`
/// and `two`, and `other` over `two`, scanned.
fn two_libraries(name: &str) -> Lab {
    let lab = Lab::empty(name);
    for (source, file) in [("one", "a.pcap"), ("one", "b.pcap"), ("two", "c.pcap")] {
        lab.media
            .file(&format!("{source}/{file}"), &support::capture(true));
    }
    for source in ["one", "two"] {
        let root = lab.media.0.join(source).to_string_lossy().into_owned();
        let put = lab.put(
            &format!("/api/v1/sources/{source}"),
            &json!({ "provider": "areyto_source_fs", "settings": { "root": root } }),
        );
        assert_eq!(put.status, 204, "{}", put.text());
    }
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["one", "two"] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    lab.scan();
    let put = lab.put(
        "/api/v1/libraries/other",
        &json!({ "id": "other", "name": "Other", "sources": ["two"] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    lab
}

/// Every item of `library` read from a file, in view or not: not the parts cut from them.
fn held(lab: &Lab, library: &str) -> Vec<String> {
    lab.ids(&format!("library:{library} visibility:any -part:exists"))
}

#[test]
fn a_library_removed_takes_its_items_and_leaves_the_sources_the_files_and_another_library() {
    let lab = two_libraries("remove-library");
    assert_eq!(held(&lab, "lab").len(), 3);
    // `other` names `two` too; after `lab` goes its scan reads `two` as its own.
    let gone = lab.delete_as("/api/v1/libraries/lab", Some(&lab.admin));
    assert_eq!(gone.status, 204, "{}", gone.text());
    assert!(held(&lab, "lab").is_empty());
    assert!(
        lab.ids("library:lab visibility:any").is_empty(),
        "nor their parts"
    );
    assert_eq!(lab.get("/api/v1/libraries/lab").status, 404);
    {
        let store = lab.node.store();
        assert!(
            store.entries("one").expect("entries").is_empty(),
            "no other library names it"
        );
        let kept = store.entries("two").expect("entries");
        assert_eq!(kept.len(), 1, "another library names it");
        assert!(
            kept[0].item.is_none(),
            "cleared for the other library: {kept:?}"
        );
        assert!(
            store
                .jobs(None)
                .expect("jobs")
                .iter()
                .all(|j| !j.item.starts_with("lab:"))
        );
    }
    let sources = lab.get("/api/v1/sources").json();
    assert!(sources["sources"]["one"].is_object() && sources["sources"]["two"].is_object());
    assert!(
        lab.media.0.join("one/a.pcap").is_file(),
        "files are never touched"
    );

    let scan = lab.post("/api/v1/libraries/other/scans", &json!({}));
    assert_eq!(scan.status, 202, "{}", scan.text());
    let location = scan.header("location").expect("a task").to_string();
    wait(&lab, &location, "done");
    assert_eq!(held(&lab, "other").len(), 1);

    // Asked again: it is gone.
    let again = lab.delete_as("/api/v1/libraries/lab", Some(&lab.admin));
    assert_eq!(again.status, 404, "{}", again.text());
}

#[test]
fn a_library_is_not_removed_while_it_is_scanned_nor_without_manage() {
    let lab = two_libraries("remove-refused");
    let mut about = Map::new();
    about.set("library", "lab");
    lab.node.task_started("held", "scan", about);
    let refused = lab.delete_as("/api/v1/libraries/lab", Some(&lab.admin));
    assert_eq!(refused.status, 409, "{}", refused.text());
    // Nor a source taken from it while it is scanned.
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["two"] }),
    );
    assert_eq!(put.status, 409, "{}", put.text());
    assert_eq!(held(&lab, "lab").len(), 3, "nothing went");
    lab.node
        .task_finished("held", Ok(areyto_api::guatiao::Value::null()));

    assert_eq!(lab.delete_as("/api/v1/libraries/lab", None).status, 401);
    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read"])
        .expect("a grant");
    let forbidden = lab.delete_as("/api/v1/libraries/lab", Some(&guest));
    assert_eq!(forbidden.status, 403, "{}", forbidden.text());
    assert_eq!(held(&lab, "lab").len(), 3, "nothing went");
    assert_eq!(
        lab.delete_as("/api/v1/libraries/lab", Some(&lab.admin))
            .status,
        204
    );
}

#[test]
fn a_scan_waiting_while_a_library_goes_does_not_bring_it_back() {
    let lab = two_libraries("remove-waiting-scan");
    let held_scans = lab.node.scanning();
    let scan = lab.post("/api/v1/libraries/lab/scans", &json!({ "full": true }));
    assert_eq!(scan.status, 202, "{}", scan.text());
    let location = scan.header("location").expect("a task").to_string();
    // What the removal does while it holds the scans: the items, then the setting.
    {
        let library = lab.node.library("lab").expect("the library");
        let built = lab.node.built();
        let mut store = lab.node.store();
        areyto_core::library::forget(
            &mut *store,
            built.providers(),
            &library,
            areyto_core::library::Gone::Library,
            &["two".to_string()],
        )
        .expect("forgotten");
        store
            .remove_setting("library", "lab")
            .expect("the setting removed");
    }
    drop(held_scans);
    wait(&lab, &location, "failed");
    assert!(held(&lab, "lab").is_empty());
}

#[test]
fn a_source_taken_from_a_library_takes_its_items_with_it() {
    let lab = two_libraries("drop-source");
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": ["two"] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let left = held(&lab, "lab");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].contains(":two:"), "{left:?}");
    assert!(lab.node.store().entries("one").expect("entries").is_empty());
    // A rescan finds the files of the source it still names only.
    lab.scan();
    assert_eq!(held(&lab, "lab").len(), 1);
}

#[test]
fn an_item_whose_file_is_gone_says_so_and_goes_when_cleared() {
    let lab = two_libraries("missing-files");
    let missing = "/api/v1/libraries/lab/missing";
    assert_eq!(lab.get(missing).json()["count"], 0);
    std::fs::remove_file(lab.media.0.join("one/a.pcap")).expect("removed");
    lab.scan();
    assert_eq!(held(&lab, "lab").len(), 3, "a scan takes nothing away");
    let said = lab.get(missing).json();
    assert_eq!(said["count"], 1, "{said}");
    assert_eq!(said["items"][0]["source"], "one");
    assert_eq!(said["items"][0]["key"], "a.pcap");
    assert!(said["items"][0]["gone"].as_i64().is_some_and(|at| at > 0));
    let page = format!(
        "/api/v1/items/{}",
        said["items"][0]["ref"].as_str().expect("a ref")
    );
    let notices = |path: &str| lab.get(path).json()["notices"].to_string();
    assert!(
        notices(&page).contains("file is gone"),
        "{}",
        notices(&page)
    );

    let guest = lab.node.access.add_key("guest", &["staff"]).expect("a key");
    lab.node
        .access
        .grant("group:staff", &["read"])
        .expect("a grant");
    assert_eq!(lab.delete_as(missing, Some(&guest)).status, 403);
    let cleared = lab.delete_as(missing, Some(&lab.admin));
    assert_eq!(cleared.status, 204, "{}", cleared.text());
    assert_eq!(lab.get(&page).status, 404);
    assert_eq!(lab.get(missing).json()["count"], 0);
    let left = held(&lab, "lab");
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(
        lab.media.0.join("one/b.pcap").is_file(),
        "no file is touched"
    );
    lab.scan();
    assert_eq!(held(&lab, "lab").len(), 2);
}

#[test]
fn what_a_source_says_reaches_its_items_filters_them_and_changes_without_a_scan() {
    let lab = two_libraries("source-values");
    let root = lab.media.0.join("one").to_string_lossy().into_owned();
    let say = |values: serde_json::Value| {
        lab.put(
            "/api/v1/sources/one",
            &json!({ "provider": "areyto_source_fs", "settings": { "root": root }, "values": values }),
        )
    };
    let put = say(json!([{ "facet": "genre", "value": "kids" }]));
    assert_eq!(put.status, 204, "{}", put.text());
    let kids = lab.ids("genre:kids");
    assert_eq!(kids.len(), 2, "{kids:?}");
    assert!(kids.iter().all(|id| id.contains(":one:")), "{kids:?}");
    let counted = lab.get("/api/v1/items?counts=true").json();
    let count = counted["counts"]
        .as_array()
        .expect("counts")
        .iter()
        .find(|c| c["facet"] == "genre" && c["value"] == "kids")
        .cloned()
        .unwrap_or_else(|| panic!("a count in {counted}"));
    assert_eq!(count["count"], 2);
    // The setting reads back with them.
    let sources = lab.get("/api/v1/sources").json();
    assert_eq!(sources["sources"]["one"]["values"][0]["value"], "kids");

    let changed = say(json!([{ "facet": "genre", "value": "family" }]));
    assert_eq!(changed.status, 204, "{}", changed.text());
    assert!(lab.ids("genre:kids").is_empty());
    assert_eq!(lab.ids("genre:family").len(), 2);

    // A new file is read with them.
    lab.media.file("one/d.pcap", &support::capture(false));
    lab.scan();
    assert_eq!(lab.ids("genre:family").len(), 3);

    let emptied = say(json!([]));
    assert_eq!(emptied.status, 204, "{}", emptied.text());
    assert!(lab.ids("genre:family").is_empty());

    let unknown = say(json!([{ "facet": "no-such-facet", "value": "x" }]));
    assert_eq!(unknown.status, 400, "{}", unknown.text());
    assert!(
        unknown.text().contains("no-such-facet"),
        "{}",
        unknown.text()
    );
}

#[test]
fn a_source_kept_without_values_reads_as_it_did() {
    let lab = two_libraries("source-before");
    // What the node says of its own libraries, whatever the source's setting.
    let before = lab.node.built().notices.clone();
    // A setting as a build before kept it: no `values`.
    {
        let mut kept = Map::new();
        kept.set("provider", "areyto_source_fs");
        let mut settings = Map::new();
        settings.set(
            "root",
            lab.media.0.join("one").to_string_lossy().into_owned(),
        );
        kept.set("settings", settings);
        lab.node
            .store()
            .put_setting("source", "one", &kept.into())
            .expect("kept");
    }
    lab.node.rebuild().expect("built");
    assert_eq!(lab.node.built().notices, before);
    let report = lab.scan();
    assert_eq!(report["unchanged"], 3, "{report}");
}

#[test]
fn a_library_says_what_its_last_scan_reported_and_forgets_it_when_removed() {
    let lab = two_libraries("last-scan");
    let after = lab.get("/api/v1/libraries/lab/scans").json();
    assert_eq!(after["scanning"], false, "{after}");
    assert_eq!(after["last"]["new"], 3, "{after}");
    assert!(after["last"]["error"].is_null(), "{after}");
    assert!(
        after["last"]["at"].as_i64().is_some_and(|at| at > 0),
        "{after}"
    );
    // Nothing scanned it yet.
    let other = lab.get("/api/v1/libraries/other/scans").json();
    assert!(other["last"].is_null(), "{other}");

    assert_eq!(
        lab.delete_as("/api/v1/libraries/lab", Some(&lab.admin))
            .status,
        204
    );
    assert_eq!(lab.get("/api/v1/libraries/lab/scans").status, 404);
    let put = lab.put(
        "/api/v1/libraries/lab",
        &json!({ "id": "lab", "name": "Lab", "sources": [] }),
    );
    assert_eq!(put.status, 204, "{}", put.text());
    let again = lab.get("/api/v1/libraries/lab/scans").json();
    assert!(again["last"].is_null(), "{again}");
}

#[test]
fn a_folder_that_is_not_there_is_refused_by_the_name_of_its_field() {
    let lab = Lab::empty("no-folder");
    let root = lab.media.0.join("nowhere").to_string_lossy().into_owned();
    let put = lab.put(
        "/api/v1/sources/one",
        &json!({ "provider": "areyto_source_fs", "settings": { "root": root } }),
    );
    assert_eq!(put.status, 400, "{}", put.text());
    assert!(put.text().contains("`root`"), "{}", put.text());
}

/// Waits for the task at `location` to reach `state`.
fn wait(lab: &Lab, location: &str, state: &str) {
    let started = std::time::Instant::now();
    loop {
        let task = lab.get(location).json();
        match task["state"].as_str() {
            Some("running") => {
                assert!(
                    started.elapsed() < core::time::Duration::from_secs(60),
                    "still running"
                );
                std::thread::sleep(core::time::Duration::from_millis(20));
            }
            Some(s) if s == state => return,
            _ => panic!("the task is not {state}: {task}"),
        }
    }
}
