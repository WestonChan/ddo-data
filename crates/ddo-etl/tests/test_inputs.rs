#[path = "fixture/input_paths.rs"]
mod input_paths;

use input_paths::input_file;
use std::path::Path;

#[test]
fn every_fixture_file_is_selected_by_its_exact_relative_path() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for directory in ["crates/ddo-etl/tests/fixtures", "crates/ddo-api/tests/fixtures", "data"] {
        let root = workspace.join(directory);
        let mut count = 0;
        for entry in walkdir::WalkDir::new(&root) {
            let entry = entry.unwrap();
            if entry.file_type().is_file() {
                let selected = input_file(&root, entry.path().strip_prefix(&root).unwrap());
                assert_eq!(selected.canonicalize().unwrap(), entry.path().canonicalize().unwrap());
                assert_eq!(std::fs::read(selected).unwrap(), std::fs::read(entry.path()).unwrap());
                count += 1;
            }
        }
        assert!(count > 0, "{} contains no fixture files", root.display());
    }
}

#[test]
fn repeated_basenames_select_the_named_entity_folder() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
    for (relative, name) in [
        ("packs/shared/crafting/catalyst-crafting/crafting.toml", "Catalyst Crafting"),
        ("packs/shared/crafting/test-upgrade-altar/crafting.toml", "Test Upgrade Altar"),
    ] {
        let contents = std::fs::read_to_string(input_file(&root, relative)).unwrap();
        let record: toml::Value = toml::from_str(&contents).unwrap();
        assert_eq!(record["name"].as_str(), Some(name), "{relative}");
    }
}

#[test]
fn missing_file_fails_at_selection_with_its_exact_path() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
    let relative = "packs/shared/crafting/missing-system/crafting.toml";
    let failure = std::panic::catch_unwind(|| input_file(&root, relative)).expect_err("missing input was accepted");
    let message = failure.downcast_ref::<String>().unwrap();
    assert!(message.contains(relative) && message.contains(root.to_str().unwrap()), "{message}");
}

#[test]
fn an_input_file_is_a_relative_file_under_the_root() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
    for relative in [Path::new(""), Path::new("packs"), Path::new("../items.xml"), &root.join("upstream/commit.toml")] {
        assert!(std::panic::catch_unwind(|| input_file(&root, relative)).is_err(), "accepted {relative:?}");
    }
}
