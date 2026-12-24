use super::{stored_dataset_version, stored_schema_version, ApiHost, AppState, SharedAppState};
use crate::error::ApiError;
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const POOL_CAPACITY: usize = 16;
const NOT_A_SERVER: &str = "only a state from AppState::open has a server's settings";
const SQLITE_STEPS_BETWEEN_TIME_CHECKS: i32 = 1_000;

pub(super) struct ServerHost {
    db_path: PathBuf,
    pool: Mutex<Vec<Connection>>,
    is_rate_limited: bool,
    query_time_limit: Option<Duration>,
    read_limit: Option<ReadLimit>,
    icons_dir: Option<PathBuf>,
}

impl AppState {
    pub fn open(db_path: &Path) -> Result<Self> {
        let db = open_read_only_db(db_path)?;
        let dataset_version = stored_dataset_version(&db)?;
        let schema_version = stored_schema_version(&db)?;
        Ok(Self {
            shared: Arc::new(SharedAppState {
                host: ApiHost::Server(ServerHost {
                    db_path: db_path.to_path_buf(),
                    pool: Mutex::new(vec![db]),
                    is_rate_limited: false,
                    query_time_limit: None,
                    read_limit: None,
                    icons_dir: None,
                }),
                dataset_version,
                schema_version,
                api_commit: option_env!("DDO_API_COMMIT").map(str::to_string),
            }),
        })
    }

    pub fn with_rate_limit(mut self) -> Self {
        self.unshared_server_mut().is_rate_limited = true;
        self
    }

    pub fn with_query_time_limit(mut self, query_time_limit: Duration) -> Self {
        self.unshared_server_mut().query_time_limit = Some(query_time_limit);
        self
    }

    pub fn with_read_limit(mut self, concurrent_read_limit: usize, longest_wait: Duration) -> Self {
        self.unshared_server_mut().read_limit =
            Some(ReadLimit { free_places: Arc::new(Semaphore::new(concurrent_read_limit)), longest_wait });
        self
    }

    pub fn with_icons_dir(mut self, icons_dir: &Path) -> Self {
        self.unshared_server_mut().icons_dir = Some(icons_dir.to_path_buf());
        self
    }

    pub fn icons_dir(&self) -> Option<&Path> {
        self.shared.server().icons_dir.as_deref()
    }

    pub fn is_rate_limited(&self) -> bool {
        self.shared.server().is_rate_limited
    }

    pub fn db_path(&self) -> &Path {
        &self.shared.server().db_path
    }

    fn unshared_server_mut(&mut self) -> &mut ServerHost {
        Arc::get_mut(&mut self.shared).expect("state not yet shared").server_mut()
    }

    pub(super) async fn read_pooled_db<T, F>(&self, read: F) -> Result<T, ApiError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, ApiError> + Send + 'static,
    {
        let shared = self.shared.clone();
        let request_span = tracing::Span::current();
        let place = match &shared.server().read_limit {
            Some(read_limit) => Some(read_limit.acquire_place().await?),
            None => None,
        };
        tokio::task::spawn_blocking(move || {
            let _place_until_read_ends = place;
            let _entered_request_span = request_span.enter();
            let server = shared.server();
            let db = match server.pool.lock().expect("pool lock").pop() {
                Some(pooled_db) => pooled_db,
                None => open_read_only_db(&server.db_path).map_err(ApiError::from)?,
            };
            let read_result = match server.query_time_limit {
                Some(query_time_limit) => read_within_time_limit(&db, query_time_limit, read),
                None => read(&db),
            };
            let mut pool = server.pool.lock().expect("pool lock");
            if pool.len() < POOL_CAPACITY {
                pool.push(db);
            }
            read_result
        })
        .await
        .map_err(|e| ApiError::Internal(anyhow::anyhow!("query task failed: {e}")))?
    }
}

impl SharedAppState {
    fn server(&self) -> &ServerHost {
        match &self.host {
            ApiHost::Server(server) => server,
            ApiHost::Browser(_) => panic!("{NOT_A_SERVER}"),
        }
    }

    fn server_mut(&mut self) -> &mut ServerHost {
        match &mut self.host {
            ApiHost::Server(server) => server,
            ApiHost::Browser(_) => panic!("{NOT_A_SERVER}"),
        }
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

pub(super) fn open_read_only_db(db_path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .with_context(|| format!("opening {}", db_path.display()))?;
    db.execute_batch("PRAGMA query_only = 1;")?;
    Ok(db)
}
