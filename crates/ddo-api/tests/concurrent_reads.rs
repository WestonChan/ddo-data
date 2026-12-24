use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use ddo_api::error::ApiError;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tokio::task::JoinHandle;
use tower::ServiceExt;

const CONCURRENT_READ_LIMIT: usize = 2;
const SHORT_WAIT: Duration = Duration::from_millis(100);
const LONG_WAIT: Duration = Duration::from_secs(60);
const TEST_PATIENCE: Duration = Duration::from_secs(60);
const QUERY_TIME_LIMIT: Duration = Duration::from_secs(1);
const COUNT_WITHOUT_END: &str = "WITH RECURSIVE counter(step) AS \
     (VALUES (1) UNION ALL SELECT step + 1 FROM counter) SELECT COUNT(*) FROM counter";
const COUNT_TEN_THOUSAND_STEPS: &str = "WITH RECURSIVE counter(step) AS \
     (VALUES (1) UNION ALL SELECT step + 1 FROM counter WHERE step < 10000) SELECT COUNT(*) FROM counter";

fn state_over_small_database(directory: &Path) -> AppState {
    let database_path = directory.join("small.db");
    Connection::open(&database_path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE dataset_version (upstream_sha TEXT, built_at TEXT);
             INSERT INTO dataset_version VALUES ('0123456789abcdef', '2026-12-23T00:00:00Z');
             CREATE TABLE schema_version (version INTEGER);
             INSERT INTO schema_version VALUES (1);",
        )
        .unwrap();
    AppState::open(&database_path).unwrap()
}

fn schema_version(db: &Connection) -> Result<i64, ApiError> {
    Ok(db.query_row("SELECT version FROM schema_version", [], |row| row.get(0))?)
}

struct HeldRead {
    caller: JoinHandle<Result<(), ApiError>>,
    release: mpsc::Sender<()>,
}

impl HeldRead {
    async fn start(state: &AppState) -> Self {
        let (release, released) = mpsc::channel();
        let (read_started, mut started_read) = tokio::sync::mpsc::unbounded_channel();
        let state = state.clone();
        let caller = tokio::spawn(async move {
            state
                .read_db(move |_| {
                    read_started.send(()).unwrap();
                    let _ = released.recv();
                    Ok(())
                })
                .await
        });
        tokio::time::timeout(TEST_PATIENCE, started_read.recv()).await.expect("the held read starts").unwrap();
        Self { caller, release }
    }

    async fn finish(self) {
        self.release.send(()).unwrap();
        self.caller.await.unwrap().unwrap();
    }
}

async fn held_reads_at_the_limit(state: &AppState) -> Vec<HeldRead> {
    let mut held_reads = Vec::new();
    for _ in 0..CONCURRENT_READ_LIMIT {
        held_reads.push(HeldRead::start(state).await);
    }
    held_reads
}

#[tokio::test]
async fn reads_over_the_limit_wait_for_a_place_and_all_answer() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_over_small_database(directory.path()).with_read_limit(CONCURRENT_READ_LIMIT, LONG_WAIT);
    let held_reads = held_reads_at_the_limit(&state).await;
    let running_count = Arc::new(AtomicUsize::new(CONCURRENT_READ_LIMIT));
    let highest_running_count = Arc::new(AtomicUsize::new(0));
    let mut waiting_reads: Vec<_> = (0..CONCURRENT_READ_LIMIT * 10)
        .map(|_| {
            let (state, running_count, highest_running_count) =
                (state.clone(), running_count.clone(), highest_running_count.clone());
            tokio::spawn(async move {
                state
                    .read_db(move |db| {
                        let running_count_now = running_count.fetch_add(1, Ordering::SeqCst) + 1;
                        highest_running_count.fetch_max(running_count_now, Ordering::SeqCst);
                        let version = schema_version(db);
                        running_count.fetch_sub(1, Ordering::SeqCst);
                        version
                    })
                    .await
            })
        })
        .collect();
    let early_answer = tokio::time::timeout(SHORT_WAIT, &mut waiting_reads[0]).await;
    assert!(early_answer.is_err(), "a read ran while every place was held: {early_answer:?}");
    for held_read in held_reads {
        running_count.fetch_sub(1, Ordering::SeqCst);
        held_read.finish().await;
    }
    for waiting_read in waiting_reads {
        let version = tokio::time::timeout(TEST_PATIENCE, waiting_read).await.expect("the read answers").unwrap();
        assert_eq!(version.unwrap(), 1);
    }
    assert!(
        highest_running_count.load(Ordering::SeqCst) <= CONCURRENT_READ_LIMIT,
        "{highest_running_count:?} reads ran at once"
    );
}

#[tokio::test]
async fn a_request_that_waits_too_long_for_a_place_answers_503_until_one_is_free() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_over_small_database(directory.path()).with_read_limit(CONCURRENT_READ_LIMIT, SHORT_WAIT);
    let response_to_get = |path: &'static str| {
        let request = axum::http::request::Builder::new().uri(path).body(Body::empty()).unwrap();
        app(state.clone()).oneshot(request)
    };
    let held_reads = held_reads_at_the_limit(&state).await;

    let refused = response_to_get("/v1/version").await.unwrap();
    assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(refused.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(refused.headers()[header::RETRY_AFTER], "1");
    let body: Value = serde_json::from_slice(&refused.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body, serde_json::json!({"error": "the server is busy with other requests; retry after a short wait"}));
    assert_eq!(response_to_get("/health").await.unwrap().status(), StatusCode::OK);

    for held_read in held_reads {
        held_read.finish().await;
    }
    assert_eq!(state.read_db(schema_version).await.unwrap(), 1);
}

#[tokio::test]
async fn a_read_keeps_its_place_after_its_caller_leaves() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_over_small_database(directory.path()).with_read_limit(1, SHORT_WAIT);
    let abandoned_read = HeldRead::start(&state).await;
    abandoned_read.caller.abort();
    assert!(abandoned_read.caller.await.unwrap_err().is_cancelled());
    let refused = state.read_db(schema_version).await;
    assert!(matches!(refused, Err(ApiError::ServerBusy(SHORT_WAIT))), "{refused:?}");

    abandoned_read.release.send(()).unwrap();
    let version = tokio::time::timeout(TEST_PATIENCE, async {
        loop {
            if let Ok(version) = state.read_db(schema_version).await {
                return version;
            }
        }
    });
    assert_eq!(version.await.expect("the abandoned read frees its place"), 1);
}

#[tokio::test]
async fn a_stopped_query_frees_its_place_for_a_read_that_waited_past_the_time_limit() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_over_small_database(directory.path())
        .with_query_time_limit(QUERY_TIME_LIMIT)
        .with_read_limit(1, LONG_WAIT);
    let endless_read = state.read_db(|db| Ok(db.query_row(COUNT_WITHOUT_END, [], |row| row.get::<_, i64>(0))?));
    let waiting_read = state.read_db(|db| Ok(db.query_row(COUNT_TEN_THOUSAND_STEPS, [], |row| row.get::<_, i64>(0))?));
    let (endless_count, waiting_count) = tokio::join!(endless_read, waiting_read);
    assert!(matches!(endless_count, Err(ApiError::QueryTimedOut(QUERY_TIME_LIMIT))), "{endless_count:?}");
    assert_eq!(waiting_count.unwrap(), 10_000);
}

#[test]
fn a_busy_server_asks_to_retry_after_as_long_as_the_request_waited() {
    let refused = ApiError::ServerBusy(Duration::from_secs(10)).into_response();
    assert_eq!(refused.headers()[header::RETRY_AFTER], "10");
}
