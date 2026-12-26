mod fixture;

use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn bytes_by_relative_path(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .map(Result::unwrap)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| {
            let relative = entry.path().strip_prefix(root).unwrap().to_owned();
            (relative, std::fs::read(entry.path()).unwrap())
        })
        .collect()
}

fn assert_failed_export_preserves_files(db: &Connection, expected_error: &str) {
    let output = tempfile::tempdir().unwrap();
    let root = output.path();
    for (relative, contents) in [
        ("redirects.toml", "[[redirect]]\nfrom = 'old'\nto = 'new'\n"),
        ("characters/optional-buffs.toml", "[[row]]\nname = 'Buff'\n"),
        ("effects/bonus-types.toml", "[[row]]\nname = 'Insight'\n"),
        (".schemas/obsolete.json", "{}\n"),
        ("stray.toml", "keep = true\n"),
    ] {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    std::fs::create_dir(root.join("icons")).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles");
    std::fs::copy(fixture::input_file(&fixtures, "AugmentImages/Lamordia.png"), root.join("icons/keep.png")).unwrap();
    let before = bytes_by_relative_path(root);
    let error = ddo_etl::tree::export_database(db, root).unwrap_err();
    assert!(format!("{error:#}").contains(expected_error), "expected {expected_error:?}, got {error:#}");
    let after = bytes_by_relative_path(root);
    let changed: Vec<_> = before.keys().filter(|path| after.get(*path) != before.get(*path)).collect();
    assert!(changed.is_empty(), "export changed {changed:?} before failing: {error:#}");
    assert_eq!(after.len(), before.len(), "export added files before failing: {error:#}");
}

#[test]
fn export_from_an_unfinished_database_preserves_every_file() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(ddo_model::ddl()).unwrap();
    assert_failed_export_preserves_files(
        &db,
        "export requires a dataset version from a completed build: Query returned no rows",
    );
}

#[test]
fn export_preserves_every_file_when_a_late_query_fails() {
    let db = fixture::database(|_| {});
    db.execute_batch("ALTER TABLE crafting_stations RENAME COLUMN place TO missing_place").unwrap();
    assert_failed_export_preserves_files(&db, "no such column: place");
}
