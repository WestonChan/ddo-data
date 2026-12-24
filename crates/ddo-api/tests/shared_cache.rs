mod common;

use axum::body::Body;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::Router;
use ddo_api::request_paths::example_request_path;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;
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
