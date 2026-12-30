#![allow(dead_code)]
#[path = "../../../ddo-etl/tests/fixture/input_paths.rs"]
mod input_paths;
pub(crate) use input_paths::input_file;

use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub(crate) fn copy_files(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_files(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

pub(crate) fn copy_fixture_data(fixtures: &Path, root: &Path) -> Connection {
    copy_files(&fixtures.join("data"), root);
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(root, &mut db).unwrap();
    db
}

pub(crate) fn fixture_db_path_with_data_edits(database_name: &str, edit: impl FnOnce(&Path)) -> PathBuf {
    let root = std::env::temp_dir().join(format!("ddo-{database_name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    copy_files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data"), &data_dir);
    edit(&data_dir);
    let path = root.join("fixture.db");
    ddo_etl::tree::build_from_data(&data_dir, &mut Connection::open(&path).unwrap()).unwrap();
    path
}

pub(crate) fn add_spell_clickie(root: &Path) {
    let path = input_file(root, "packs/unsourced/gear/epic-ring-of-master-artifice.toml");
    let input = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, input.replace("name = \"Reconstruct\"", "name = \"Lionheart\"\nspell = \"Lionheart\""))
        .unwrap();
}

pub(crate) fn add_note_fixtures(root: &Path) {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"));
    copy_files(&workspace.join("../ddo-etl/tests/fixtures/verification-notes/data"), root);
    let captured = workspace.join("tests/fixtures/notes");
    copy_files(&captured.join("data"), root);
    for name in ["clickies", "augment-slot-types"] {
        let path = input_file(root, format!("effects/{name}.toml"));
        let original = std::fs::read_to_string(&path).unwrap();
        let additional = std::fs::read_to_string(input_file(&captured, format!("append/effects/{name}.toml"))).unwrap();
        std::fs::write(path, format!("{original}\n{additional}")).unwrap();
    }
}
