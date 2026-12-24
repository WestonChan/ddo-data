use crate::error::ApiError;
use anyhow::{Context, Result};
use ddo_model::DatasetVersion;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const POOL_CAPACITY: usize = 16;
const SQLITE_STEPS_BETWEEN_TIME_CHECKS: i32 = 1_000;

#[derive(Clone)]
pub struct AppState {
    shared: Arc<SharedAppState>,
}

struct SharedAppState {
    db_path: PathBuf,
    pool: Mutex<Vec<Connection>>,
    dataset_version: DatasetVersion,
    schema_version: i64,
    is_rate_limited: bool,
    query_time_limit: Option<Duration>,
    read_limit: Option<ReadLimit>,
    icons_dir: Option<PathBuf>,
    api_commit: Option<String>,
}

impl AppState {
    pub fn open(db_path: &Path) -> Result<Self> {
        let db = open_read_only_db(db_path)?;
        let dataset_version = db
            .query_row("SELECT upstream_sha, built_at FROM dataset_version", [], |row| {
                Ok(DatasetVersion { upstream_sha: row.get(0)?, built_at: row.get(1)? })
            })
            .context("reading dataset_version")?;
        let schema_version: i64 = db
            .query_row("SELECT MAX(version) FROM schema_version", [], |row| row.get(0))
            .context("reading schema_version")?;
        Ok(Self {
            shared: Arc::new(SharedAppState {
                db_path: db_path.to_path_buf(),
                pool: Mutex::new(vec![db]),
                dataset_version,
                schema_version,
                is_rate_limited: false,
                query_time_limit: None,
                read_limit: None,
                icons_dir: None,
                api_commit: option_env!("DDO_API_COMMIT").map(str::to_string),
            }),
        })
    }

    pub fn with_rate_limit(mut self) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").is_rate_limited = true;
        self
    }

    pub fn with_query_time_limit(mut self, query_time_limit: Duration) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").query_time_limit = Some(query_time_limit);
        self
    }

    pub fn with_read_limit(mut self, concurrent_read_limit: usize, longest_wait: Duration) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").read_limit =
            Some(ReadLimit { free_places: Arc::new(Semaphore::new(concurrent_read_limit)), longest_wait });
        self
    }

    pub fn with_icons_dir(mut self, icons_dir: &Path) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").icons_dir = Some(icons_dir.to_path_buf());
        self
    }

    pub fn with_api_commit(mut self, api_commit: &str) -> Self {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").api_commit = Some(api_commit.to_string());
        self
    }

    pub fn api_commit(&self) -> Option<&str> {
        self.shared.api_commit.as_deref()
    }

    pub fn icons_dir(&self) -> Option<&Path> {
        self.shared.icons_dir.as_deref()
    }

    pub fn is_rate_limited(&self) -> bool {
        self.shared.is_rate_limited
    }

    pub fn dataset_version(&self) -> &DatasetVersion {
        &self.shared.dataset_version
    }

    pub fn schema_version(&self) -> i64 {
        self.shared.schema_version
    }

    pub fn db_path(&self) -> &Path {
        &self.shared.db_path
    }

    pub async fn read_db<T, F>(&self, read: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static,
    {
        let shared = self.shared.clone();
        let request_span = tracing::Span::current();
        let place = match &shared.read_limit {
            Some(read_limit) => Some(read_limit.acquire_place().await?),
            None => None,
        };
        tokio::task::spawn_blocking(move || {
            let _place_until_read_ends = place;
            let _entered_request_span = request_span.enter();
            let db = match shared.pool.lock().expect("pool lock").pop() {
                Some(pooled_db) => pooled_db,
                None => open_read_only_db(&shared.db_path).map_err(ApiError::from)?,
            };
            let read_result = match shared.query_time_limit {
                Some(query_time_limit) => read_within_time_limit(&db, query_time_limit, read),
                None => read(&db),
            };
            let mut pool = shared.pool.lock().expect("pool lock");
            if pool.len() < POOL_CAPACITY {
                pool.push(db);
            }
            read_result
        })
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("query task failed: {e}")))?
    }
}

struct ReadLimit {
    free_places: Arc<Semaphore>,
    longest_wait: Duration,
}

impl ReadLimit {
    async fn acquire_place(&self) -> Result<OwnedSemaphorePermit, ApiError> {
        match tokio::time::timeout(self.longest_wait, self.free_places.clone().acquire_owned()).await {
            Ok(place) => Ok(place.expect("places are never closed")),
            Err(_) => {
                tracing::warn!(longest_wait = ?self.longest_wait, "refused a read that waited too long for a place");
                Err(ApiError::ServerBusy(self.longest_wait))
            }
        }
    }
}

fn read_within_time_limit<T>(
    db: &Connection,
    query_time_limit: Duration,
    read: impl FnOnce(&Connection) -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let deadline = Instant::now() + query_time_limit;
    let has_stopped_query = Arc::new(AtomicBool::new(false));
    let stopped_query_flag = has_stopped_query.clone();
    db.progress_handler(
        SQLITE_STEPS_BETWEEN_TIME_CHECKS,
        Some(move || {
            let is_past_deadline = Instant::now() >= deadline;
            if is_past_deadline {
                stopped_query_flag.store(true, Ordering::Relaxed);
            }
            is_past_deadline
        }),
    )?;
    let read_result = read(db);
    db.progress_handler(0, None::<fn() -> bool>)?;
    if has_stopped_query.load(Ordering::Relaxed) {
        tracing::warn!(?query_time_limit, "stopped a query at its time limit");
        Err(ApiError::QueryTimedOut(query_time_limit))
    } else {
        read_result
    }
}

fn open_read_only_db(db_path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("opening {}", db_path.display()))?;
    db.execute_batch("PRAGMA query_only = 1;")?;
    Ok(db)
}

#[cfg(test)]
mod tests {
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
