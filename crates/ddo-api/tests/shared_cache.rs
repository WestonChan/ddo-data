mod common;

use axum::body::Body;
use axum::http::{header, StatusCode};
use axum::response::Response;
use axum::Router;
use ddo_api::{app, AppState};
use tower::ServiceExt;

const HEALTH_PATH: &str = "/health";
const SHARED_CACHE_CONTROL_HEADER: &str = "vercel-cdn-cache-control";
const SHARED_CACHE_TAG_HEADER: &str = "vercel-cache-tag";

fn fixture_state() -> AppState {
    AppState::open(&common::fixture_db_path_with_data_edits("shared-cache", |_| {})).unwrap()
}

async fn response_to_get(router: &Router, path: &str, request_headers: &[(&str, &str)]) -> Response {
    let mut request = axum::http::request::Builder::new().method("GET").uri(path);
    for (name, value) in request_headers {
        request = request.header(*name, *value);
    }
    router.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap()
}

fn assert_never_stored(response: &Response, answer: &str) {
    for name in [SHARED_CACHE_CONTROL_HEADER, SHARED_CACHE_TAG_HEADER] {
        assert_eq!(response.headers().get(name), None, "{name} of {answer}");
    }
    let browser_rule = response.headers()[header::CACHE_CONTROL].to_str().unwrap();
    assert!(["no-store", "no-cache"].contains(&browser_rule), "{browser_rule} on {answer}");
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
