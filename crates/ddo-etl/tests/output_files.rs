mod fixture;

use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn etl_command(working_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ddo-etl"));
    command.current_dir(working_dir);
    command
}

fn build_fixture_database(path: &Path) -> Connection {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
    let mut db = Connection::open(path).unwrap();
    ddo_etl::tree::build_from_data(&source, &mut db).unwrap();
    db
}

#[test]
fn export_reports_a_missing_database_without_creating_anything() {
    let work = tempfile::tempdir().unwrap();
    let output = etl_command(work.path()).args(["export", "--db", "typo.db", "--out", "out"]).output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains("typo.db"), "{error}");
    assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 0);
}

fn assert_diff_reports_missing_databases(existing_database: Option<&str>) {
    let work = tempfile::tempdir().unwrap();
    if let Some(path) = existing_database {
        build_fixture_database(&work.path().join(path));
    }
    let before = bytes_by_relative_path(work.path());
    let output = etl_command(work.path()).args(["diff", "--db", "built.db", "--legacy", "legacy.db"]).output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{error}");
    for path in ["built.db", "legacy.db"] {
        assert_eq!(error.contains(path), Some(path) != existing_database, "{error}");
    }
    assert!(bytes_by_relative_path(work.path()) == before, "diff changed files");
}

#[test]
fn diff_reports_only_the_missing_built_database() {
    assert_diff_reports_missing_databases(Some("legacy.db"));
}

#[test]
fn diff_reports_only_the_missing_legacy_database() {
    assert_diff_reports_missing_databases(Some("built.db"));
}

#[test]
fn diff_reports_both_missing_databases() {
    assert_diff_reports_missing_databases(None);
}

#[test]
fn export_and_diff_preserve_the_built_database() {
    let work = tempfile::tempdir().unwrap();
    build_fixture_database(&work.path().join("ddo.db"));
    let before = bytes_by_relative_path(work.path());
    let exported = tempfile::tempdir().unwrap();
    let export =
        etl_command(work.path()).args(["export", "--db", "ddo.db", "--out"]).arg(exported.path()).output().unwrap();
    assert!(export.status.success(), "{}", String::from_utf8_lossy(&export.stderr));
    assert!(exported.path().join("upstream/commit.toml").is_file());
    assert!(bytes_by_relative_path(work.path()) == before, "export changed files beside or in the database");

    let diff = etl_command(work.path()).args(["diff", "--db", "ddo.db", "--legacy", "ddo.db"]).output().unwrap();
    assert!(diff.status.success(), "{}", String::from_utf8_lossy(&diff.stderr));
    assert!(bytes_by_relative_path(work.path()) == before, "diff changed files beside or in the database");
}

#[test]
fn export_and_diff_leave_committed_changes_in_the_write_ahead_log() {
    let source = tempfile::tempdir().unwrap();
    let writer = build_fixture_database(&source.path().join("ddo.db"));
    writer.execute_batch("PRAGMA journal_mode = WAL; UPDATE dataset_version SET upstream_sha = 'updated';").unwrap();

    let work = tempfile::tempdir().unwrap();
    let inputs = ["export", "built", "legacy"];
    for input in inputs {
        fixture::copy_directory(source.path(), &work.path().join(input));
    }
    let before = bytes_by_relative_path(source.path());
    drop(writer);

    let export = etl_command(work.path()).args(["export", "--db", "export/ddo.db", "--out", "out"]).output().unwrap();
    assert!(export.status.success(), "{}", String::from_utf8_lossy(&export.stderr));
    let diff =
        etl_command(work.path()).args(["diff", "--db", "built/ddo.db", "--legacy", "legacy/ddo.db"]).output().unwrap();
    assert!(diff.status.success(), "{}", String::from_utf8_lossy(&diff.stderr));

    let mut changed = Vec::new();
    for name in ["ddo.db", "ddo.db-wal"] {
        let expected = &before[Path::new(name)];
        assert!(!expected.is_empty(), "empty fixture file: {name}");
        for input in inputs {
            let path = Path::new(input).join(name);
            if std::fs::read(work.path().join(&path)).ok().as_ref() != Some(expected) {
                changed.push(path);
            }
        }
    }
    assert!(changed.is_empty(), "changed or removed database files: {changed:?}");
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
