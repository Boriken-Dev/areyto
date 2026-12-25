//! The plugin host: every provider library loads once from the plugin path, and builds.

mod support;

extern crate alloc;

use alloc::collections::BTreeMap;

use areyto_api::guatiao::{Map, Value};
use areyto_api::{ContentType, Source};
use areyto_server::plugins::{PluginError, PluginHost};

/// The provider libraries in this workspace, one per `providers/*/*/plugin` crate.
const LIBRARIES: usize = 23;

#[test]
fn every_provider_library_loads_from_the_plugin_path() {
    let folder = support::every_plugin("all");
    let host = PluginHost::scan(core::slice::from_ref(&folder.0));
    let summary = host.summary();
    assert_eq!(summary.loaded.len(), LIBRARIES, "{summary:#?}");
    assert!(summary.failed.is_empty(), "{summary:#?}");
    let ids: Vec<String> = host.providers().into_iter().map(|p| p.id).collect();
    for id in [
        "areyto_content_games",
        "areyto_content_pcap",
        "areyto_content_video",
        "areyto_enricher_pcap_dissect",
        "areyto_source_fs",
        "areyto_target_replay",
        "areyto_target_wireshark",
        "areyto_target_export",
        "areyto_tiles_pmtiles",
        "areyto_tiles_xyz",
        "areyto_metadata_emby",
        "areyto_metadata_tmdb",
        "areyto_metadata_cinemeta",
    ] {
        assert!(ids.contains(&id.to_string()), "{id} in {ids:?}");
    }
}

#[test]
fn a_copy_under_another_name_is_reported_as_already_loaded_never_doubled() {
    let folder = support::every_plugin("copy");
    let original = std::fs::read_dir(&folder.0)
        .expect("the folder")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.to_string_lossy().contains("content_pcap"))
        .expect("the pcap library");
    let copies = support::Folder::new("copy-renamed");
    let extension = original
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("so");
    let renamed = copies
        .0
        .join(format!("libareyto_pcap_again_plugin.{extension}"));
    std::fs::copy(&original, &renamed).expect("a copy");
    let host = PluginHost::scan(&[folder.0.clone(), copies.0.clone()]);
    let summary = host.summary();
    assert_eq!(summary.loaded.len(), LIBRARIES, "{summary:#?}");
    let skipped: Vec<_> = summary
        .skipped
        .iter()
        .filter(|s| s.file.contains("pcap_again"))
        .collect();
    assert_eq!(skipped.len(), 1, "{summary:#?}");
    let mut ids: Vec<String> = host.providers().into_iter().map(|p| p.id).collect();
    let all = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all, "a provider listed twice");
}

#[test]
fn providers_assemble_and_one_without_its_settings_is_a_notice() {
    let folder = support::plugins("assemble");
    let host = PluginHost::scan(core::slice::from_ref(&folder.0));
    let assembled = host.assemble(&BTreeMap::new());
    // The core files each provider under the id it describes, not its library's provider id.
    let p = &assembled.providers;
    assert!(p.content_type("pcap").is_some());
    assert!(p.enricher("pcap-dissect").is_some());
    assert!(p.target("replay").is_some());
    assert!(p.target("export").is_some());
    assert!(p.metadata_provider("nfo").is_some());
    assert_eq!(assembled.vocabularies.len(), 1);
    // GeoNames and PMTiles need a file each; without settings they are left out, by name.
    for id in ["areyto_geocoder_geonames", "areyto_tiles_pmtiles"] {
        assert!(
            assembled.notices.iter().any(|n| n.starts_with(id)),
            "{id}: {:?}",
            assembled.notices
        );
    }
    // The online map needs nothing set up: with no settings it is the one tile set.
    let tiles: Vec<&str> = assembled.tiles.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(tiles, ["areyto_tiles_xyz"], "{:?}", assembled.notices);
    // Turned off by its settings, it is left out without a notice.
    let off = host.assemble(&BTreeMap::from([(
        "areyto_tiles_xyz".to_string(),
        Value::from({
            let mut settings = Map::new();
            settings.set("enabled", false);
            settings
        }),
    )]));
    assert!(off.tiles.is_empty());
    assert!(!assembled.off.iter().any(|id| id == "areyto_tiles_xyz"));
    assert!(
        off.off.iter().any(|id| id == "areyto_tiles_xyz"),
        "{:?}",
        off.off
    );
    assert!(
        !off.notices
            .iter()
            .any(|n| n.starts_with("areyto_tiles_xyz")),
        "{:?}",
        off.notices
    );
    let configured: Vec<String> = host
        .providers()
        .into_iter()
        .filter(|p| p.configured)
        .map(|p| p.id)
        .collect();
    assert!(
        configured.contains(&"areyto_source_fs".to_string()),
        "{configured:?}"
    );
    assert!(
        !configured.contains(&"areyto_content_pcap".to_string()),
        "{configured:?}"
    );
}

#[test]
fn a_source_builds_from_its_settings_and_the_wrong_kind_is_refused() {
    let folder = support::plugins("build");
    let host = PluginHost::scan(core::slice::from_ref(&folder.0));
    let root = support::Folder::new("build-root");
    root.file("a.txt", b"hello");
    let mut settings = Map::new();
    settings.set("root", root.0.to_string_lossy().into_owned());
    let settings: Value = settings.into();
    let source = host
        .build::<dyn Source>("areyto_source_fs", Some(&settings))
        .expect("the fs source");
    assert_eq!(source.describe().expect("its description").scheme, "file");
    assert!(matches!(
        host.build::<dyn Source>("areyto_source_fs", None),
        Err(PluginError::Unavailable(_))
    ));
    assert!(matches!(
        host.build::<dyn ContentType>("areyto_source_fs", None),
        Err(PluginError::WrongKind(_))
    ));
    assert!(matches!(
        host.build::<dyn ContentType>("areyto_nothing", None),
        Err(PluginError::NotFound(_))
    ));
}

#[test]
fn a_types_reader_version_crosses_the_loader() {
    let lab = support::Lab::empty("readers");
    let built = lab.node.built();
    for id in ["books", "audio", "games"] {
        let declared = built
            .providers()
            .content_types
            .iter()
            .find(|t| t.info.id == id)
            .unwrap_or_else(|| panic!("the type {id}"))
            .info
            .reader_version;
        assert!(declared >= Some(1), "{id}: {declared:?}");
    }
}
