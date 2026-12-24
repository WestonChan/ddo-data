mod common;

use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Router;
use ddo_api::request_paths::example_request_path;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, OnceLock};
use tower::ServiceExt;

const VERSION_PATH: &str = "/v1/version";
const HEALTH_PATH: &str = "/health";
const BROWSER_CACHE_CONTROL: &str = "public, max-age=0, must-revalidate";
const SHARED_CACHE_CONTROL: &str = "public, max-age=86400, stale-while-revalidate=604800";
const SHARED_CACHE_CONTROL_HEADER: &str = "vercel-cdn-cache-control";
const SHARED_CACHE_TAG_HEADER: &str = "vercel-cache-tag";
const PROXY_ADDRESS: &str = "198.51.100.1";
const REQUESTS_PAST_THE_ALLOWANCE: usize = 200;

fn fixture_state() -> AppState {
    static DATABASE_PATH: OnceLock<PathBuf> = OnceLock::new();
    AppState::open(DATABASE_PATH.get_or_init(|| {
        common::fixture_db_path_with_data_edits("shared-cache", |data_dir| {
            std::fs::write(
                data_dir.join("redirects.toml"),
                "[[redirect]]\nkind = \"items\"\nfrom = \"former-cloak\"\nto = \"legendary-cloak-of-winter\"\n\
                 since = \"2026-12-23\"\n",
            )
            .unwrap();
        })
    }))
    .unwrap()
}

async fn response_to_get(router: &Router, path: &str, request_headers: &[(&str, &str)]) -> Response {
    let mut request = axum::http::request::Builder::new().method("GET").uri(path);
    for (name, value) in request_headers {
        request = request.header(*name, *value);
    }
    router.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap()
}

async fn response_through_proxy(router: &Router, visitor_address: &str) -> Response {
    let forwarded_for = format!("{visitor_address}, {PROXY_ADDRESS}");
    response_to_get(router, HEALTH_PATH, &[("x-forwarded-for", &forwarded_for)]).await
}

async fn rate_limited_response(router: &Router, visitor_address: &str) -> Response {
    for _ in 0..REQUESTS_PAST_THE_ALLOWANCE {
        let response = response_through_proxy(router, visitor_address).await;
        if response.status() == StatusCode::TOO_MANY_REQUESTS {
            return response;
        }
    }
    panic!("{REQUESTS_PAST_THE_ALLOWANCE} requests in a row stayed within the allowance");
}

fn assert_stored_until_the_next_deploy(headers: &HeaderMap, answer: &str) {
    for (name, expected) in [
        (header::CACHE_CONTROL.as_str(), BROWSER_CACHE_CONTROL),
        (SHARED_CACHE_CONTROL_HEADER, SHARED_CACHE_CONTROL),
        (SHARED_CACHE_TAG_HEADER, "game-data"),
    ] {
        let values: Vec<_> = headers.get_all(name).iter().collect();
        assert_eq!(values, [expected], "{name} of {answer}");
    }
}

fn assert_never_stored(response: &Response, answer: &str) {
    for name in [SHARED_CACHE_CONTROL_HEADER, SHARED_CACHE_TAG_HEADER] {
        assert_eq!(response.headers().get(name), None, "{name} of {answer}");
    }
    let browser_rule = response.headers()[header::CACHE_CONTROL].to_str().unwrap();
    assert!(["no-store", "no-cache"].contains(&browser_rule), "{browser_rule} on {answer}");
}

#[tokio::test]
async fn every_data_route_is_stored_until_the_next_deploy() {
    let router = app(fixture_state());
    let document = response_to_get(&router, "/v1/openapi.json", &[]).await.into_body().collect().await.unwrap();
    let document: Value = serde_json::from_slice(&document.to_bytes()).unwrap();
    let data_routes: Vec<&String> = document["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(route, methods)| methods.get("get").is_some() && *route != VERSION_PATH)
        .map(|(route, _)| route)
        .collect();
    assert!(!data_routes.is_empty());
    for route in data_routes {
        let path = example_request_path(&router, route).await.unwrap();
        let response = response_to_get(&router, &path, &[]).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_stored_until_the_next_deploy(response.headers(), &path);
    }
}

#[tokio::test]
async fn a_304_and_a_renamed_slug_redirect_are_stored_too() {
    let router = app(fixture_state());
    let path = "/v1/items/legendary-cloak-of-winter";
    let first_response = response_to_get(&router, path, &[]).await;
    let etag = first_response.headers()[header::ETAG].to_str().unwrap();
    let unchanged_response = response_to_get(&router, path, &[("if-none-match", etag)]).await;
    assert_eq!(unchanged_response.status(), StatusCode::NOT_MODIFIED);
    assert_stored_until_the_next_deploy(unchanged_response.headers(), "a 304");

    let redirect = response_to_get(&router, "/v1/items/former-cloak", &[]).await;
    assert_eq!(redirect.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(redirect.headers()[header::LOCATION], path);
    assert_stored_until_the_next_deploy(redirect.headers(), "a renamed slug's redirect");
}

#[tokio::test]
async fn errors_and_the_version_are_never_stored() {
    let router = app(fixture_state());
    for (path, request_headers, expected_status) in [
        ("/v1/items/unknown-slug", &[][..], StatusCode::NOT_FOUND),
        ("/v1/items?sort=bogus", &[], StatusCode::BAD_REQUEST),
        ("/no-such-route", &[], StatusCode::NOT_FOUND),
        (VERSION_PATH, &[], StatusCode::OK),
        (VERSION_PATH, &[("if-none-match", "*")], StatusCode::NOT_MODIFIED),
    ] {
        let response = response_to_get(&router, path, request_headers).await;
        assert_eq!(response.status(), expected_status, "{path}");
        assert_never_stored(&response, path);
    }

    let rate_limited_router = app(fixture_state().with_rate_limit());
    assert_never_stored(&rate_limited_response(&rate_limited_router, "203.0.113.7").await, "a 429");
    let response_without_client_address = response_to_get(&rate_limited_router, "/v1/items", &[]).await;
    assert_eq!(response_without_client_address.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_never_stored(&response_without_client_address, "the rate limiter's 500");
}

#[tokio::test]
async fn the_health_check_is_never_stored() {
    let router = app(fixture_state());
    for request_headers in [&[][..], &[("if-none-match", "*")]] {
        let response = response_to_get(&router, HEALTH_PATH, request_headers).await;
        assert_eq!(response.status(), StatusCode::OK, "{request_headers:?}");
        assert_never_stored(&response, HEALTH_PATH);
    }
}

#[tokio::test]
async fn visitors_behind_one_proxy_have_separate_allowances() {
    let router = app(fixture_state().with_rate_limit());
    rate_limited_response(&router, "203.0.113.7").await;
    assert_eq!(response_through_proxy(&router, "203.0.113.8").await.status(), StatusCode::OK);
}

const DEPLOY_JOB: &str = "build-and-deploy";
const CLEAR_JOB: &str = "clear-shared-cache";
const CLEAR_TOKEN: &str = "token-for-the-stand-in";
const UNREACHABLE_ADDRESS: &str = "http://127.0.0.1:1";
const REQUESTS_TO_A_FAILING_LIVE_API: usize = 4;
const STAND_IN_BODY: &str = r#"{"answered_by":"the stand-in"}"#;

fn deploy_workflow() -> (String, String) {
    let workflow =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/deploy.yml"))
            .unwrap();
    let (settings, jobs) = workflow.split_once("\njobs:\n").expect("deploy.yml lists its jobs");
    (settings.to_string(), jobs.to_string())
}

fn deploy_workflow_job(job_name: &str) -> String {
    yaml_block(&deploy_workflow().1, &format!("{job_name}:"))
}

fn yaml_block(yaml: &str, opening_line: &str) -> String {
    let openings: Vec<_> = yaml.match_indices(&format!("{opening_line}\n")).collect();
    assert_eq!(openings.len(), 1, "one {opening_line:?} in:\n{yaml}");
    let block_lines: Vec<&str> = yaml[openings[0].0..].lines().skip(1).collect();
    let indentation_of = |line: &str| line.len() - line.trim_start().len();
    let block_indentation = indentation_of(block_lines[0]);
    block_lines
        .iter()
        .take_while(|line| line.trim().is_empty() || indentation_of(line) >= block_indentation)
        .map(|line| format!("{}\n", line.get(block_indentation..).unwrap_or_default()))
        .collect()
}

fn job_setting<'job>(job: &'job str, setting: &str) -> Option<&'job str> {
    job.lines().find_map(|line| line.strip_prefix(setting)?.strip_prefix(':')).map(str::trim)
}

struct ApiStandIn {
    address: String,
    received_requests: Arc<Mutex<Vec<String>>>,
}

impl ApiStandIn {
    fn answering(status_lines: &[&str]) -> Self {
        Self::sending(status_lines.iter().map(|status_line| stand_in_answer(status_line)).collect())
    }

    fn sending(answers: Vec<String>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let received_requests = Arc::new(Mutex::new(Vec::new()));
        let recorded_requests = received_requests.clone();
        std::thread::spawn(move || {
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                recorded_requests.lock().unwrap().push(received_request(&mut stream));
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        Self { address, received_requests }
    }

    fn received_requests(&self) -> Vec<String> {
        self.received_requests.lock().unwrap().clone()
    }
}

fn stand_in_answer(status_line: &str) -> String {
    let body_length = STAND_IN_BODY.len();
    format!("HTTP/1.1 {status_line}\r\nContent-Length: {body_length}\r\nConnection: close\r\n\r\n{STAND_IN_BODY}")
}

fn received_request(stream: &mut TcpStream) -> String {
    let mut request = String::new();
    let mut reader = BufReader::new(stream);
    while !request.ends_with("\r\n\r\n") {
        assert_ne!(reader.read_line(&mut request).unwrap(), 0, "the request ended early:\n{request}");
    }
    let body_length = request_header(&request, "content-length").map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; body_length];
    reader.read_exact(&mut body).unwrap();
    request + std::str::from_utf8(&body).unwrap()
}

fn request_header<'request>(request: &'request str, header_name: &str) -> Option<&'request str> {
    let (head, _) = request.split_once("\r\n\r\n")?;
    head.lines().filter_map(|line| line.split_once(": ")).find_map(|(name, value)| {
        let is_wanted = name.eq_ignore_ascii_case(header_name);
        is_wanted.then_some(value)
    })
}

fn output_of_the_clear(live_api_address: &str, cache_api_address: &str, token: &str) -> Output {
    let job = deploy_workflow_job(CLEAR_JOB);
    let environment = yaml_block(&deploy_workflow().0, "env:") + &yaml_block(&job, "env:");
    let environment = environment.lines().filter(|line| !line.is_empty()).map(|line| {
        let (name, declared_value) = line.split_once(": ").unwrap();
        match declared_value {
            "https://ddo-data.fly.dev" => (name, live_api_address),
            "https://api.vercel.com" => (name, cache_api_address),
            "${{ secrets.VERCEL_CACHE_TOKEN }}" => (name, token),
            "always" => (name, declared_value),
            _ => panic!("no stand-in value for {line}"),
        }
    });
    let script = yaml_block(&job, "run: |");
    assert!(!script.contains("https://"), "the clear names an address of its own:\n{script}");
    let output = Command::new("bash")
        .args(["-e", "-c", &script])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .envs(environment)
        .output()
        .unwrap();
    for printed in [&output.stdout, &output.stderr] {
        assert!(!String::from_utf8_lossy(printed).contains(CLEAR_TOKEN), "the clear printed its token");
    }
    output
}

fn output_of_the_clear_with_a_live_api(cache_api_address: &str, token: &str) -> Output {
    output_of_the_clear(&ApiStandIn::answering(&["200 OK"]).address, cache_api_address, token)
}

#[tokio::test]
async fn the_deploy_clears_the_tag_every_stored_answer_carries() {
    let stored_response = response_to_get(&app(fixture_state()), "/v1/races", &[]).await;
    let stored_tag = stored_response.headers()[SHARED_CACHE_TAG_HEADER].to_str().unwrap();

    let cache_api = ApiStandIn::answering(&["200 OK"]);
    let live_api = ApiStandIn::answering(&["200 OK"]);
    let clear = output_of_the_clear(&live_api.address, &cache_api.address, CLEAR_TOKEN);
    assert!(clear.status.success(), "{clear:?}");
    let live_requests = live_api.received_requests();
    assert_eq!(live_requests.len(), 1, "{live_requests:?}");
    assert_eq!(live_requests[0].lines().next(), Some("GET /v1/version HTTP/1.1"));
    let requests = cache_api.received_requests();
    assert_eq!(requests.len(), 1, "{requests:?}");
    assert_eq!(
        requests[0].lines().next(),
        Some("POST /v1/edge-cache/dangerously-delete-by-tags?projectIdOrName=ddo-tools HTTP/1.1")
    );
    assert_eq!(request_header(&requests[0], "authorization"), Some(format!("Bearer {CLEAR_TOKEN}").as_str()));
    assert_eq!(request_header(&requests[0], "content-type"), Some("application/json"));
    let body: Value = serde_json::from_str(requests[0].split_once("\r\n\r\n").unwrap().1).unwrap();
    assert_eq!(body, serde_json::json!({ "tags": [stored_tag] }));
}

#[test]
fn a_refused_or_unconfigured_clear_fails_the_deploy() {
    for status_line in ["202 Accepted", "302 Found", "308 Permanent Redirect", "403 Forbidden", "410 Gone"] {
        let refusing_cache_api = ApiStandIn::answering(&[status_line]);
        let refused_clear = output_of_the_clear_with_a_live_api(&refusing_cache_api.address, CLEAR_TOKEN);
        assert!(!refused_clear.status.success(), "{status_line}: {refused_clear:?}");
        assert_eq!(refusing_cache_api.received_requests().len(), 1, "{status_line}");
        let log = String::from_utf8(refused_clear.stdout).unwrap();
        assert!(log.contains(&status_line[..3]) && log.contains(STAND_IN_BODY), "{status_line}: {log:?}");
    }

    let mut cut_off_answer = stand_in_answer("200 OK");
    cut_off_answer.pop();
    let interrupted_cache_api = ApiStandIn::sending(vec![cut_off_answer]);
    let interrupted_clear = output_of_the_clear_with_a_live_api(&interrupted_cache_api.address, CLEAR_TOKEN);
    assert!(!interrupted_clear.status.success(), "{interrupted_clear:?}");

    let unused_cache_api = ApiStandIn::answering(&["200 OK"]);
    let unconfigured_clear = output_of_the_clear_with_a_live_api(&unused_cache_api.address, "");
    assert!(!unconfigured_clear.status.success(), "{unconfigured_clear:?}");
    let message = String::from_utf8(unconfigured_clear.stderr).unwrap();
    assert!(message.contains("VERCEL_CACHE_TOKEN"), "{message:?}");
    assert_eq!(unused_cache_api.received_requests(), [""; 0]);

    let unreachable_clear = output_of_the_clear_with_a_live_api(UNREACHABLE_ADDRESS, CLEAR_TOKEN);
    assert!(!unreachable_clear.status.success(), "{unreachable_clear:?}");
}

#[test]
fn a_clear_that_fails_briefly_is_tried_again() {
    let recovering_cache_api = ApiStandIn::answering(&["503 Service Unavailable", "200 OK"]);
    let clear = output_of_the_clear_with_a_live_api(&recovering_cache_api.address, CLEAR_TOKEN);
    assert!(clear.status.success(), "{clear:?}");
    assert_eq!(recovering_cache_api.received_requests().len(), 2);
}

#[test]
fn stored_answers_are_kept_while_the_live_api_cannot_replace_them() {
    let failing_live_api = ApiStandIn::answering(&["503 Service Unavailable"; 2 * REQUESTS_TO_A_FAILING_LIVE_API]);
    std::thread::scope(|scope| {
        for live_api_address in [UNREACHABLE_ADDRESS, &failing_live_api.address] {
            scope.spawn(move || {
                let cache_api = ApiStandIn::answering(&["200 OK"]);
                let clear = output_of_the_clear(live_api_address, &cache_api.address, CLEAR_TOKEN);
                assert_eq!(cache_api.received_requests(), [""; 0], "{clear:?}");
                assert!(!clear.status.success(), "{clear:?}");
                let message = String::from_utf8(clear.stderr).unwrap();
                assert!(message.contains("not answering") && message.contains("kept"), "{message:?}");
            });
        }
    });
    assert_eq!(failing_live_api.received_requests().len(), REQUESTS_TO_A_FAILING_LIVE_API);
}

#[test]
fn a_live_api_that_fails_once_is_asked_again() {
    for first_answer in [stand_in_answer("503 Service Unavailable"), String::new()] {
        let live_api = ApiStandIn::sending(vec![first_answer, stand_in_answer("200 OK")]);
        let cache_api = ApiStandIn::answering(&["200 OK"]);
        let clear = output_of_the_clear(&live_api.address, &cache_api.address, CLEAR_TOKEN);
        assert!(clear.status.success(), "{clear:?}");
        assert_eq!(live_api.received_requests().len(), 2);
        assert_eq!(cache_api.received_requests().len(), 1);
    }
}

#[test]
fn the_clear_runs_however_the_deploy_job_ended() {
    let clear_job = deploy_workflow_job(CLEAR_JOB);
    assert_eq!(job_setting(&clear_job, "needs"), Some(DEPLOY_JOB));
    assert_eq!(job_setting(&clear_job, "if"), Some("${{ !cancelled() }}"));
    let clear_steps = yaml_block(&clear_job, "steps:");
    assert!(!clear_steps.contains("if:"), "{clear_steps}");
    for job in [clear_job, deploy_workflow_job(DEPLOY_JOB)] {
        assert!(!job.contains("continue-on-error:"), "{job}");
    }
}
