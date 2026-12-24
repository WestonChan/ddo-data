use axum::body::Body;
use axum::http::{header, StatusCode};
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use std::fs::File;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::ServiceExt;

const SHORT_TIME_LIMIT: Duration = Duration::from_secs(1);
const ITEMS_PAST_SHORT_LIMIT: u64 = 100_000_000;
const ITEMS_PAST_SERVER_LIMIT: u64 = 1_000_000_000;
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const LISTENING_MESSAGE: &str = "listening on http://";
const STOPPED_QUERY_MESSAGE: &str = "stopped a query at its time limit";
const REFUSED_READ_MESSAGE: &str = "refused a read that waited too long for a place";
const COUNT_NUMBERED_ITEMS: &str = "SELECT COUNT(*) FROM items";
const COUNT_TEN_THOUSAND_STEPS: &str = "WITH RECURSIVE counter(step) AS \
     (VALUES (1) UNION ALL SELECT step + 1 FROM counter WHERE step < 10000) SELECT COUNT(*) FROM counter";

fn write_database_with_numbered_items(directory: &Path, item_count: u64) -> PathBuf {
    let database_path = directory.join("numbered-items.db");
    Connection::open(&database_path)
        .unwrap()
        .execute_batch(&format!(
            "CREATE TABLE dataset_version (upstream_sha TEXT, built_at TEXT);
             INSERT INTO dataset_version VALUES ('0123456789abcdef', '2026-12-23T00:00:00Z');
             CREATE TABLE schema_version (version INTEGER);
             INSERT INTO schema_version VALUES (1);
             CREATE VIEW items AS
                 WITH RECURSIVE numbered(id) AS (VALUES (1) UNION ALL SELECT id + 1 FROM numbered WHERE id < {item_count})
                 SELECT id, 0 AS is_legacy FROM numbered;",
        ))
        .unwrap();
    database_path
}

fn state_with_short_time_limit(directory: &Path) -> AppState {
    AppState::open(&write_database_with_numbered_items(directory, ITEMS_PAST_SHORT_LIMIT))
        .unwrap()
        .with_query_time_limit(SHORT_TIME_LIMIT)
}

async fn response_to_get(state: AppState, path: &str) -> axum::response::Response {
    let request = axum::http::request::Builder::new().method("GET").uri(path).body(Body::empty()).unwrap();
    tokio::time::timeout(LONGEST_WAIT, app(state).oneshot(request)).await.expect("the request ends").unwrap()
}

fn fly_config_value(line_start: &str) -> String {
    let fly_config = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fly.toml")).unwrap();
    let values: Vec<&str> =
        fly_config.lines().filter_map(|line| line.trim().strip_prefix(line_start)?.strip_suffix('"')).collect();
    assert_eq!(values.len(), 1, "fly.toml sets {line_start} once");
    values[0].to_string()
}

fn health_check_path() -> String {
    fly_config_value("path = \"")
}

fn deployed_log_filter() -> String {
    fly_config_value("RUST_LOG = \"")
}

#[tokio::test]
async fn a_request_past_the_time_limit_answers_503() {
    let directory = tempfile::tempdir().unwrap();
    let response = response_to_get(state_with_short_time_limit(directory.path()), "/v1/version").await;
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers().get(header::RETRY_AFTER), None);
    let body: Value = serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["error"], "the query ran past its 1s limit and was stopped; ask for less in one request");
}

#[tokio::test]
async fn a_query_stops_after_its_caller_leaves() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_with_short_time_limit(directory.path());
    let (query_started, mut started_query) = tokio::sync::mpsc::unbounded_channel();
    let (query_ended, mut ended_query) = tokio::sync::mpsc::unbounded_channel();
    let caller = tokio::spawn(async move {
        state
            .read_db(move |db| {
                query_started.send(()).unwrap();
                let counted_items = db.query_row(COUNT_NUMBERED_ITEMS, [], |row| row.get::<_, i64>(0));
                query_ended.send(counted_items).unwrap();
                Ok(())
            })
            .await
    });
    started_query.recv().await.unwrap();
    caller.abort();
    assert!(caller.await.unwrap_err().is_cancelled());
    let counted_items = tokio::time::timeout(LONGEST_WAIT, ended_query.recv()).await.expect("the query ends").unwrap();
    assert_eq!(counted_items.unwrap_err().sqlite_error_code(), Some(rusqlite::ErrorCode::OperationInterrupted));
}

#[tokio::test]
async fn a_read_that_ignores_its_stopped_query_still_fails() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_with_short_time_limit(directory.path());
    let read_result = state
        .read_db(|db| {
            let first_count = db.query_row(COUNT_NUMBERED_ITEMS, [], |row| row.get::<_, i64>(0));
            let next_count = db.query_row(COUNT_TEN_THOUSAND_STEPS, [], |row| row.get::<_, i64>(0));
            assert!(first_count.is_err() && next_count.is_err(), "{first_count:?}, {next_count:?}");
            Ok(first_count.unwrap_or(0))
        })
        .await;
    assert!(matches!(read_result, Err(ddo_api::error::ApiError::QueryTimedOut(SHORT_TIME_LIMIT))), "{read_result:?}");
}

#[tokio::test]
async fn a_read_after_a_stopped_query_gets_its_own_time_limit() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_with_short_time_limit(directory.path());
    let stopped_count =
        state.read_db(|db| Ok(db.query_row(COUNT_NUMBERED_ITEMS, [], |row| row.get::<_, i64>(0))?)).await;
    assert!(stopped_count.is_err());
    let next_count =
        state.read_db(|db| Ok(db.query_row(COUNT_TEN_THOUSAND_STEPS, [], |row| row.get::<_, i64>(0))?)).await.unwrap();
    assert_eq!(next_count, 10_000);
}

#[tokio::test]
async fn the_health_check_answers_without_reading_the_database() {
    let directory = tempfile::tempdir().unwrap();
    let state = state_with_short_time_limit(directory.path());
    let response = response_to_get(state, &health_check_path()).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

struct RunningServer {
    process: Child,
    port: u16,
    log_path: PathBuf,
}

impl RunningServer {
    async fn start(directory: &Path) -> Self {
        let database_path = write_database_with_numbered_items(directory, ITEMS_PAST_SERVER_LIMIT);
        let log_path = directory.join("server.log");
        let process = Command::new(env!("CARGO_BIN_EXE_ddo-api"))
            .env("DDO_DB_PATH", database_path)
            .env("PORT", "0")
            .env("RUST_LOG", format!("{},tower_http::trace::on_request=debug", deployed_log_filter()))
            .env("NO_COLOR", "1")
            .env_remove("ICONS_DIR")
            .stdout(File::create(&log_path).unwrap())
            .spawn()
            .unwrap();
        let mut server = Self { process, port: 0, log_path };
        let listening_line = server.awaited_log_line(LISTENING_MESSAGE).await;
        server.port = listening_line.rsplit(':').next().unwrap().trim().parse().unwrap();
        server
    }

    async fn sent_request(&self, path: &str) -> TcpStream {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).await.unwrap();
        let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        stream
    }

    async fn status_line(&self, path: &str) -> String {
        let mut stream = self.sent_request(path).await;
        let mut response = Vec::new();
        tokio::time::timeout(LONGEST_WAIT, stream.read_to_end(&mut response))
            .await
            .expect("the server answers")
            .unwrap();
        String::from_utf8_lossy(&response).lines().next().unwrap_or_default().to_string()
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log_path).unwrap()
    }

    fn log_line_with(&self, message: &str) -> Option<String> {
        self.log().split_inclusive('\n').find(|line| line.contains(message) && line.ends_with('\n')).map(str::to_string)
    }

    async fn awaited_log_line(&self, message: &str) -> String {
        tokio::time::timeout(LONGEST_WAIT, async {
            loop {
                if let Some(log_line) = self.log_line_with(message) {
                    return log_line;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the server never logged {message:?}; its log:\n{}", self.log()))
    }

    async fn request_with_running_query(&self) -> TcpStream {
        let earlier_request_count = self.started_request_count();
        let request = self.sent_request("/v1/version").await;
        tokio::time::timeout(LONGEST_WAIT, async {
            while self.started_request_count() == earlier_request_count {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the server never started the request; its log:\n{}", self.log()));
        request
    }

    fn started_request_count(&self) -> usize {
        self.log().matches("started processing request").count()
    }
}

impl Drop for RunningServer {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[tokio::test]
async fn the_server_stops_a_query_that_never_finishes() {
    let directory = tempfile::tempdir().unwrap();
    let server = RunningServer::start(directory.path()).await;
    assert_eq!(server.status_line("/v1/version").await, "HTTP/1.1 503 Service Unavailable");
}

#[tokio::test]
async fn the_server_logs_which_request_it_stopped_after_the_caller_left() {
    let directory = tempfile::tempdir().unwrap();
    let server = RunningServer::start(directory.path()).await;
    drop(server.request_with_running_query().await);
    let log_line = server.awaited_log_line(STOPPED_QUERY_MESSAGE).await;
    assert!(log_line.contains("uri=/v1/version"), "{log_line}");
}

#[tokio::test]
async fn the_health_check_answers_while_a_query_is_running() {
    let directory = tempfile::tempdir().unwrap();
    let server = RunningServer::start(directory.path()).await;
    let _running_request = server.request_with_running_query().await;
    assert_eq!(server.status_line(&health_check_path()).await, "HTTP/1.1 200 OK");
    assert_eq!(server.log_line_with(STOPPED_QUERY_MESSAGE), None);
}

#[tokio::test]
async fn the_server_makes_a_third_request_wait_while_two_queries_run() {
    let directory = tempfile::tempdir().unwrap();
    let server = RunningServer::start(directory.path()).await;
    let _running_requests = [server.request_with_running_query().await, server.request_with_running_query().await];
    server.status_line("/v1/races").await;
    assert!(
        server.log_line_with(STOPPED_QUERY_MESSAGE).is_some() || server.log_line_with(REFUSED_READ_MESSAGE).is_some(),
        "the third request read the database beside two running queries; the server's log:\n{}",
        server.log()
    );
}

#[test]
fn the_deployed_server_keeps_one_memory_pool() {
    assert_eq!(fly_config_value("MALLOC_ARENA_MAX = \""), "1");
}
