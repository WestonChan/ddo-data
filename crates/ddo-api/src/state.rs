#[cfg(feature = "server")]
mod server;

use crate::error::ApiError;
use anyhow::{ensure, Context, Result};
use ddo_model::{DatasetVersion, SCHEMA_VERSION};
use rusqlite::Connection;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct AppState {
    shared: Arc<SharedAppState>,
}

struct SharedAppState {
    host: ApiHost,
    dataset_version: DatasetVersion,
    schema_version: i64,
    api_commit: Option<String>,
}

enum ApiHost {
    #[cfg(feature = "server")]
    Server(server::ServerHost),
    Browser(Mutex<Connection>),
}

impl AppState {
    pub fn for_browser(db: Connection, api_commit: &str, built_at: &str) -> Result<Self> {
        let schema_version = stored_schema_version(&db)?;
        ensure!(
            schema_version == SCHEMA_VERSION,
            "this API reads database schema {SCHEMA_VERSION}, and this database has schema {schema_version}"
        );
        db.execute_batch("PRAGMA query_only = 1;")?;
        let dataset_version = DatasetVersion { built_at: built_at.to_string(), ..stored_dataset_version(&db)? };
        Ok(Self {
            shared: Arc::new(SharedAppState {
                host: ApiHost::Browser(Mutex::new(db)),
                dataset_version,
                schema_version,
                api_commit: Some(api_commit.to_string()),
            }),
        })
    }

    pub fn with_api_commit(mut self, api_commit: &str) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").api_commit = Some(api_commit.to_string());
        self
    }

    pub fn api_commit(&self) -> Option<&str> {
        self.shared.api_commit.as_deref()
    }

    pub fn dataset_version(&self) -> &DatasetVersion {
        &self.shared.dataset_version
    }

    pub fn schema_version(&self) -> i64 {
        self.shared.schema_version
    }

    pub async fn read_db<T, F>(&self, read: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static,
    {
        match &self.shared.host {
            #[cfg(feature = "server")]
            ApiHost::Server(_) => self.read_pooled_db(read).await,
            ApiHost::Browser(db) => read(&db.lock().expect("database lock")),
        }
    }
}

fn stored_dataset_version(db: &Connection) -> Result<DatasetVersion> {
    db.query_row("SELECT upstream_sha, built_at FROM dataset_version", [], |row| {
        Ok(DatasetVersion { upstream_sha: row.get(0)?, built_at: row.get(1)? })
    })
    .context("reading dataset_version")
}

fn stored_schema_version(db: &Connection) -> Result<i64> {
    db.query_row("SELECT MAX(version) FROM schema_version", [], |row| row.get(0)).context("reading schema_version")
}

#[cfg(test)]
mod tests {
    use super::server::open_read_only_db;
    use super::*;
    use crate::request_paths::json_response;

    fn build_fixture_database(mut db: Connection) -> Connection {
        let fixture_data_dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(std::path::Path::new(fixture_data_dir), &mut db).unwrap();
        db
    }

    fn change_schema_version(db: &Connection, version_change: i64) {
        db.execute("UPDATE schema_version SET version = version + ?1", [version_change]).unwrap();
    }

    #[tokio::test]
    async fn a_browser_state_answers_with_the_facts_it_was_given() {
        let db = build_fixture_database(Connection::open_in_memory().unwrap());
        db.execute("UPDATE dataset_version SET built_at = ''", []).unwrap();
        let upstream_sha = stored_dataset_version(&db).unwrap().upstream_sha;
        let state = AppState::for_browser(db, "a-commit", "2026-12-24T12:00:00Z").unwrap();
        let version = json_response(&crate::browser_app(state), "/v1/version").await.unwrap();
        assert_eq!(version["api_commit"], "a-commit");
        assert_eq!(version["schema_version"], SCHEMA_VERSION);
        assert_eq!(
            version["dataset"],
            serde_json::json!({ "upstream_sha": upstream_sha, "built_at": "2026-12-24T12:00:00Z" })
        );
    }

    #[test]
    fn a_browser_state_refuses_another_schema_version_before_reading_anything_else() {
        for version_change in [-1, 1] {
            let db = build_fixture_database(Connection::open_in_memory().unwrap());
            change_schema_version(&db, version_change);
            db.execute_batch("DROP TABLE dataset_version").unwrap();
            let refusal = AppState::for_browser(db, "a-commit", "").err().expect("the database is refused");
            assert_eq!(
                refusal.to_string(),
                format!(
                    "this API reads database schema {SCHEMA_VERSION}, and this database has schema {}",
                    SCHEMA_VERSION + version_change
                )
            );
        }
    }

    #[tokio::test]
    async fn a_browser_state_cannot_change_its_database() {
        let db = build_fixture_database(Connection::open_in_memory().unwrap());
        let state = AppState::for_browser(db, "a-commit", "").unwrap();
        let deletion = state.read_db(|db| Ok(db.execute("DELETE FROM items", [])?)).await;
        assert!(format!("{deletion:?}").contains("readonly"), "{deletion:?}");
    }

    #[test]
    fn a_server_state_still_opens_another_schema_version() {
        let scratch = tempfile::tempdir().unwrap();
        let db_path = scratch.path().join("older.db");
        change_schema_version(&build_fixture_database(Connection::open(&db_path).unwrap()), -1);
        assert_eq!(AppState::open(&db_path).unwrap().schema_version(), SCHEMA_VERSION - 1);
    }

    #[test]
    fn sqlite_build_disables_global_memory_tracking() {
        let scratch = tempfile::tempdir().unwrap();
        let db_path = scratch.path().join("compile-options.db");
        Connection::open(&db_path).unwrap().close().unwrap();
        let db = open_read_only_db(&db_path).unwrap();
        let compile_options: Vec<String> = db
            .prepare("PRAGMA compile_options")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();

        assert!(
            !compile_options.iter().any(|option| option == "ENABLE_MEMORY_MANAGEMENT")
                && compile_options.iter().any(|option| option == "DEFAULT_MEMSTATUS=0"),
            "SQLite must omit ENABLE_MEMORY_MANAGEMENT and set DEFAULT_MEMSTATUS=0: {compile_options:?}"
        );
    }
}
