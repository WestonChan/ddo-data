mod fixture;
use fixture::input_file;

use ddo_etl::upstream::data_files_dir_for;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn assert_build_fails_without_upstream_commit(output_dir: &Path) {
    let incomplete = tempfile::tempdir().unwrap();
    fixture::copy_directory(&fixtures_dir().join("data"), incomplete.path());
    std::fs::remove_file(input_file(incomplete.path(), "upstream/commit.toml")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ddo-etl"))
        .current_dir(output_dir)
        .args(["build", "--out", "ddo.db", "--data"])
        .arg(incomplete.path())
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(error.contains("data directory has no upstream/commit.toml"), "{error}");
}

#[test]
fn failed_build_leaves_no_database_or_temporary_files() {
    let output = tempfile::tempdir().unwrap();
    assert_build_fails_without_upstream_commit(output.path());
    assert!(!output.path().join("ddo.db").exists(), "failed build left ddo.db at --out");
    let leftovers: Vec<_> = std::fs::read_dir(output.path()).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert!(leftovers.is_empty(), "failed build left {leftovers:?} beside --out");
}

#[test]
fn failed_build_preserves_the_previous_database() {
    let output = tempfile::tempdir().unwrap();
    let database = output.path().join("ddo.db");
    let mut db = rusqlite::Connection::open(&database).unwrap();
    ddo_etl::tree::build_from_data(&fixtures_dir().join("data"), &mut db).unwrap();
    drop(db);
    let before = std::fs::read(&database).unwrap();
    assert_build_fails_without_upstream_commit(output.path());
    assert!(std::fs::read(&database).unwrap() == before, "failed build changed the previous database");
    assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 1);
}

#[test]
fn data_files_dir_comes_from_ddo_upstream_when_set() {
    let checkout_root = Path::new("/work/ddo-data");
    assert_eq!(
        data_files_dir_for(Some(OsString::from("/shared/upstream")), checkout_root),
        Path::new("/shared/upstream/Output/DataFiles")
    );
    assert_eq!(data_files_dir_for(None, checkout_root), Path::new("/work/ddo-data/upstream/Output/DataFiles"));
    assert_eq!(
        data_files_dir_for(Some(OsString::new()), checkout_root),
        Path::new("/work/ddo-data/upstream/Output/DataFiles")
    );
}

#[test]
fn build_and_icons_default_to_the_data_tree_even_when_upstream_exists() {
    let work_dir = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(fixtures_dir().join("data"), work_dir.path().join("data")).unwrap();
    let upstream = work_dir.path().join("upstream");
    std::fs::create_dir_all(upstream.join("Output")).unwrap();
    std::os::unix::fs::symlink(fixtures_dir().join("DataFiles"), upstream.join("Output/DataFiles")).unwrap();
    let resolved = data_files_dir_for(Some(upstream.as_os_str().to_owned()), work_dir.path());
    assert!(input_file(&resolved, "Items/Alabaster of the Twelve.item").is_file());
    let db_path = work_dir.path().join("ddo.db");
    let build_output = Command::new(env!("CARGO_BIN_EXE_ddo-etl"))
        .args(["build", "--out"])
        .arg(&db_path)
        .current_dir(work_dir.path())
        .env("DDO_UPSTREAM", &upstream)
        .output()
        .unwrap();
    assert!(build_output.status.success(), "{}", String::from_utf8_lossy(&build_output.stderr));
    let db = rusqlite::Connection::open(&db_path).unwrap();
    let mut expected = rusqlite::Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&fixtures_dir().join("data"), &mut expected).unwrap();
    let tables = ddo_etl::database_tables::table_names(&expected).unwrap();
    assert_eq!(tables, ddo_etl::database_tables::table_names(&db).unwrap());
    for table in tables {
        assert_eq!(
            ddo_etl::database_tables::table_columns(&expected, &table).unwrap(),
            ddo_etl::database_tables::table_columns(&db, &table).unwrap(),
            "{table} columns"
        );
        assert_eq!(
            fixture::stable_table_rows(&expected, &table),
            fixture::stable_table_rows(&db, &table),
            "{table}: default build read upstream"
        );
    }

    let icons_output = Command::new(env!("CARGO_BIN_EXE_ddo-etl"))
        .args(["icons", "--out"])
        .arg(work_dir.path().join("icons"))
        .current_dir(work_dir.path())
        .env("DDO_UPSTREAM", &upstream)
        .output()
        .unwrap();
    assert!(icons_output.status.success(), "{}", String::from_utf8_lossy(&icons_output.stderr));
    assert_eq!(
        std::fs::read(input_file(work_dir.path(), "icons/items/Quarterstaff_6a.png")).unwrap(),
        std::fs::read(input_file(&fixtures_dir(), "data/icons/items/Quarterstaff_6a.png")).unwrap()
    );
}

#[test]
fn served_dataset_commands_expose_only_canonical_inputs() {
    let output = Command::new(env!("CARGO_BIN_EXE_ddo-etl")).arg("--help").output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    let commands = help
        .split_once("Commands:\n")
        .unwrap()
        .1
        .split_once("\nOptions:")
        .unwrap()
        .0
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        commands,
        ["prune-redirects", "import-ddobuilder", "build", "export", "find", "icons", "diff", "help"]
            .into_iter()
            .collect(),
        "unexpected supported subcommands: {help}"
    );
    for (command, absent) in [
        ("build", vec!["--source", "--wiki", "--corrections", "--sha"]),
        ("export", vec!["--source"]),
        ("icons", vec!["--source"]),
        ("import-ddobuilder", vec!["--wiki", "--corrections"]),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_ddo-etl")).args([command, "--help"]).output().unwrap();
        assert!(output.status.success());
        let help = String::from_utf8(output.stdout).unwrap();
        for flag in absent {
            assert!(!help.contains(flag), "{command} still accepts {flag}: {help}");
        }
    }
}
