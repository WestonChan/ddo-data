use axum::body::Body;
use axum::http::StatusCode;
use axum::Router;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use tower::ServiceExt;

const REPEATED_VALUE_LIMIT: usize = 100;

fn fixture_router(scratch: &tempfile::TempDir) -> Router {
    let database_path = scratch.path().join("repeated-parameters.db");
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
    ddo_etl::tree::build_from_data(&fixtures, &mut Connection::open(&database_path).unwrap()).unwrap();
    app(AppState::open(&database_path).unwrap())
}

async fn response(router: &Router, path_and_query: &str) -> (StatusCode, Value) {
    let request = axum::http::request::Builder::new().uri(path_and_query).body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

fn repeated_query(parameter: &str, value: &str, count: usize) -> String {
    serde_urlencoded::to_string(vec![(parameter, value); count]).unwrap()
}

fn limit_error(parameter: &str, count: usize) -> Value {
    serde_json::json!({
        "error": format!("too many {parameter} values: {count}; a repeated parameter takes at most {REPEATED_VALUE_LIMIT}")
    })
}

fn repeatable_parameters(document: &Value) -> Vec<(&str, &Value)> {
    let mut repeatable = Vec::new();
    for (path, methods) in document["paths"].as_object().unwrap() {
        for parameter in methods["get"]["parameters"].as_array().into_iter().flatten() {
            if parameter["in"] == "query" && parameter["schema"]["type"] == "array" {
                repeatable.push((path.as_str(), parameter));
            }
        }
    }
    repeatable
}

#[tokio::test]
async fn every_repeatable_parameter_rejects_more_values_than_the_limit() {
    let scratch = tempfile::tempdir().unwrap();
    let router = fixture_router(&scratch);
    let (_, document) = response(&router, "/v1/openapi.json").await;
    let repeatable = repeatable_parameters(&document);
    for expected_name in ["bonus", "slug", "sort", "slot", "item"] {
        assert!(repeatable.iter().any(|(_, parameter)| parameter["name"] == expected_name), "{expected_name}");
    }
    let mut findings = Vec::new();
    for (documented_path, parameter) in repeatable {
        let name = parameter["name"].as_str().unwrap();
        if parameter["schema"]["maxItems"] != REPEATED_VALUE_LIMIT {
            findings.push(format!("{documented_path} {name}: documents no limit"));
        }
        let path = ddo_api::request_paths::example_request_path(&router, documented_path).await.unwrap();
        for value in ["", "any-value"] {
            let too_many = REPEATED_VALUE_LIMIT + 1;
            let rejected = response(&router, &format!("{path}?{}", repeated_query(name, value, too_many))).await;
            if rejected != (StatusCode::BAD_REQUEST, limit_error(name, too_many)) {
                findings
                    .push(format!("{documented_path} {name}: {too_many} values of {value:?} answered {}", rejected.0));
            }
            let (_, answer) =
                response(&router, &format!("{path}?{}", repeated_query(name, value, REPEATED_VALUE_LIMIT))).await;
            if answer["error"].as_str().is_some_and(|error| error.starts_with("too many")) {
                findings.push(format!("{documented_path} {name}: rejected {REPEATED_VALUE_LIMIT} values of {value:?}"));
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[tokio::test]
async fn the_introduction_states_the_limit() {
    let scratch = tempfile::tempdir().unwrap();
    let (_, document) = response(&fixture_router(&scratch), "/v1/openapi.json").await;
    let introduction = document["info"]["description"].as_str().unwrap();
    assert!(introduction.contains(&format!("takes at most {REPEATED_VALUE_LIMIT} values")), "{introduction}");
}

#[tokio::test]
async fn the_limit_counts_each_parameter_by_itself() {
    let scratch = tempfile::tempdir().unwrap();
    let router = fixture_router(&scratch);
    let (_, slots) = response(&router, "/v1/equipment-slots?limit=1").await;
    let slot = slots["equipment_slots"][0]["name"].as_str().unwrap();
    let full_query = [
        repeated_query("slot", slot, REPEATED_VALUE_LIMIT),
        repeated_query("slug", "unknown-item", REPEATED_VALUE_LIMIT),
        repeated_query("sort", "name", REPEATED_VALUE_LIMIT),
    ]
    .join("&");

    let (status, page) = response(&router, &format!("/v1/items?{full_query}")).await;
    assert_eq!(status, StatusCode::OK, "{page}");

    let one_more_slot = repeated_query("slot", slot, 1).replacen("slot", "sl%6Ft", 1);
    let answer = response(&router, &format!("/v1/items?{full_query}&{one_more_slot}")).await;
    assert_eq!(answer, (StatusCode::BAD_REQUEST, limit_error("slot", REPEATED_VALUE_LIMIT + 1)));
}
