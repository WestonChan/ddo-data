mod server;

use anyhow::{Context, Result};
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    shared: Arc<SharedAppState>,
}

struct SharedAppState {
    server: server::ServerHost,
    dataset_version: DatasetVersion,
    schema_version: i64,
    api_commit: Option<String>,
}

impl AppState {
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
