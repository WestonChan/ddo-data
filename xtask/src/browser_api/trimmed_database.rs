use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

const TABLES_NOT_SERVED: &[&str] = &[
    "citations",
    "corrections",
    "excluded_items",
    "known_hand_ins",
    "pack_exceptions",
    "removed_entities",
    "source_aliases",
    "verification_request_sources",
];

pub fn write_trimmed_database(full_database: &Path, trimmed_database: &Path) -> Result<()> {
    write_database_without(TABLES_NOT_SERVED, full_database, trimmed_database)
}

fn write_database_without(tables_to_drop: &[&str], full_database: &Path, trimmed_database: &Path) -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let working_copy = scratch.path().join("working-copy.db");
    let full_db = Connection::open_with_flags(full_database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("opening {}", full_database.display()))?;
    vacuum_into(&full_db, &working_copy)?;

    let db = Connection::open(&working_copy)?;
    db.execute_batch("PRAGMA foreign_keys = OFF")?;
    for table in tables_to_drop {
        db.execute_batch(&format!("DROP TABLE {table}")).with_context(|| format!("leaving out the table {table}"))?;
    }
    blank_build_times(&db)?;
    require_readable_views(&db)?;
    if trimmed_database.exists() {
        std::fs::remove_file(trimmed_database)?;
    }
    vacuum_into(&db, trimmed_database)
}

fn vacuum_into(db: &Connection, destination: &Path) -> Result<()> {
    let destination = destination.to_str().context("a database path is not UTF-8")?;
    db.execute("VACUUM INTO ?1", [destination]).with_context(|| format!("writing {destination}"))?;
    Ok(())
}

fn blank_build_times(db: &Connection) -> Result<()> {
    db.execute_batch("UPDATE dataset_version SET built_at = ''; UPDATE schema_version SET applied_at = '';")
        .context("blanking the build times")
}

fn require_readable_views(db: &Connection) -> Result<()> {
    let mut statement = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'view' ORDER BY name")?;
    let views = statement.query_map([], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for view in views {
        db.prepare(&format!("SELECT * FROM {view}"))
            .with_context(|| format!("the view {view} reads a table that is left out"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    struct Databases {
        folder: tempfile::TempDir,
    }

    impl Databases {
        fn with_fixture_at(file_name: &str) -> Self {
            let databases = Self { folder: tempfile::tempdir().unwrap() };
            databases.build_fixture(file_name);
            databases
        }

        fn path(&self, file_name: &str) -> std::path::PathBuf {
            self.folder.path().join(file_name)
        }

        fn open(&self, file_name: &str) -> Connection {
            Connection::open(self.path(file_name)).unwrap()
        }

        fn build_fixture(&self, file_name: &str) {
            let fixture_data = crate::workspace_root().join("crates/ddo-etl/tests/fixtures/data");
            ddo_etl::tree::build_from_data(&fixture_data, &mut self.open(file_name)).unwrap();
        }
    }

    fn table_names(db: &Connection) -> BTreeSet<String> {
        let mut statement = db.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'").unwrap();
        let names = statement.query_map([], |row| row.get(0)).unwrap();
        names.collect::<rusqlite::Result<_>>().unwrap()
    }

    #[test]
    fn a_table_nobody_named_is_kept_with_its_rows() {
        let databases = Databases::with_fixture_at("full.db");
        databases
            .open("full.db")
            .execute_batch("CREATE TABLE added_later (word TEXT); INSERT INTO added_later VALUES ('kept')")
            .unwrap();
        write_trimmed_database(&databases.path("full.db"), &databases.path("trimmed.db")).unwrap();

        let trimmed = databases.open("trimmed.db");
        let full_tables = table_names(&databases.open("full.db"));
        let left_out: BTreeSet<_> = full_tables.difference(&table_names(&trimmed)).cloned().collect();
        assert_eq!(left_out, TABLES_NOT_SERVED.iter().map(ToString::to_string).collect());
        let word: String = trimmed.query_row("SELECT word FROM added_later", [], |row| row.get(0)).unwrap();
        assert_eq!(word, "kept");
    }

    #[test]
    fn a_name_that_is_no_table_fails() {
        let databases = Databases::with_fixture_at("full.db");
        let outcome = write_database_without(&["citation"], &databases.path("full.db"), &databases.path("trimmed.db"));
        assert!(format!("{:#}", outcome.unwrap_err()).contains("leaving out the table citation"));
        assert!(!databases.path("trimmed.db").exists());
    }

    #[test]
    fn a_table_a_view_reads_cannot_be_left_out() {
        let databases = Databases::with_fixture_at("full.db");
        let outcome =
            write_database_without(&["effect_aliases"], &databases.path("full.db"), &databases.path("trimmed.db"));
        assert!(format!("{:#}", outcome.unwrap_err()).contains("reads a table that is left out"));
        assert!(!databases.path("trimmed.db").exists());
    }

    #[test]
    fn builds_of_the_same_data_at_different_times_trim_to_the_same_bytes() {
        let databases = Databases::with_fixture_at("first.db");
        databases.build_fixture("second.db");
        databases
            .open("second.db")
            .execute_batch(
                "UPDATE dataset_version SET built_at = '2001-01-01T00:00:00Z';
                 UPDATE schema_version SET applied_at = '2001-01-01 00:00:00'",
            )
            .unwrap();
        let [first, second] = ["first.db", "second.db"].map(|file_name| {
            write_trimmed_database(&databases.path(file_name), &databases.path("trimmed.db")).unwrap();
            std::fs::read(databases.path("trimmed.db")).unwrap()
        });
        assert!(first == second, "two builds of the same data trim to different bytes");
    }
}
