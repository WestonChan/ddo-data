use axum::body::Body;
use axum::http::StatusCode;
use axum::Router;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use tower::ServiceExt;

async fn response(router: &Router, path: &str, parameters: &[(&str, &str)]) -> (StatusCode, Value) {
    let query = serde_urlencoded::to_string(parameters).unwrap();
    let request =
        axum::http::request::Builder::new().method("GET").uri(format!("{path}?{query}")).body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

fn referenced<'document>(document: &'document Value, mut node: &'document Value) -> &'document Value {
    let mut visited = BTreeSet::new();
    while let Some(reference) = node["$ref"].as_str() {
        assert!(visited.insert(reference), "cyclic reference: {reference}");
        node = document.pointer(reference.strip_prefix('#').unwrap()).unwrap();
    }
    node
}

fn has_schema_type(schema: &Value, name: &str) -> bool {
    schema["type"] == name || schema["type"].as_array().is_some_and(|types| types.iter().any(|kind| kind == name))
}

fn string_filter_repeatability(document: &Value, schema: &Value) -> Option<bool> {
    let schema = referenced(document, schema);
    if has_schema_type(schema, "string") {
        return Some(false);
    }
    if has_schema_type(schema, "array") && string_filter_repeatability(document, &schema["items"]) == Some(false) {
        return Some(true);
    }
    ["allOf", "anyOf", "oneOf"]
        .iter()
        .find_map(|key| schema[key].as_array()?.iter().find_map(|branch| string_filter_repeatability(document, branch)))
}

async fn served_request_path(router: &Router, documented_path: &str) -> String {
    ddo_api::request_paths::example_request_path(router, documented_path).await.unwrap()
}

async fn served_values(router: &Router, vocabulary: &Value) -> BTreeSet<String> {
    let path = vocabulary["route"].as_str().unwrap();
    let rows_key = vocabulary["rows_key"].as_str().unwrap();
    let value_key = vocabulary["value_key"].as_str().unwrap();
    let mut accepted = BTreeSet::new();
    let mut offset = 0;
    loop {
        let offset_text = offset.to_string();
        let mut parameters = vec![("limit", "10000"), ("offset", offset_text.as_str())];
        if let Some(fixed) = vocabulary["parameters"].as_object() {
            parameters.extend(fixed.iter().map(|(key, value)| (key.as_str(), value.as_str().unwrap())));
        }
        let (status, page) = response(router, path, &parameters).await;
        assert_eq!(status, StatusCode::OK, "{path}: {page}");
        let rows = page[rows_key].as_array().unwrap();
        let total = page["total"].as_u64().unwrap() as usize;
        assert!(!rows.is_empty() || offset == total, "{path}: empty page before total {total}");
        for row in rows {
            accepted.insert(
                row[value_key].as_str().unwrap_or_else(|| panic!("{path}: missing {value_key}: {row}")).to_string(),
            );
        }
        offset += rows.len();
        if offset == total {
            return accepted;
        }
        assert!(offset < total, "{path}: received more rows than total {total}");
    }
}

fn lists_every_value(listed: &str, accepted: &BTreeSet<String>) -> bool {
    if accepted.is_empty() {
        return listed.is_empty();
    }
    accepted.iter().any(|name| {
        let Some(tail) = listed.strip_prefix(name) else {
            return false;
        };
        if accepted.len() == 1 {
            return tail.is_empty();
        }
        let Some(tail) = tail.strip_prefix(", ") else {
            return false;
        };
        let mut remaining = accepted.clone();
        remaining.remove(name);
        lists_every_value(tail, &remaining)
    })
}

async fn known_value(router: &Router, path: &str, parameter: &str, listed: &str) -> Option<String> {
    for end in listed.match_indices(", ").map(|(offset, _)| offset).chain(std::iter::once(listed.len())) {
        let candidate = &listed[..end];
        let (status, _) = response(router, path, &[(parameter, candidate)]).await;
        if status == StatusCode::OK {
            return Some(candidate.to_string());
        }
    }
    None
}

fn fixture_router() -> (tempfile::TempDir, Router) {
    let directory = tempfile::tempdir().unwrap();
    let database_path = directory.path().join("fixture.db");
    let mut db = Connection::open(&database_path).unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
    ddo_etl::tree::build_from_data(&fixtures, &mut db).unwrap();
    drop(db);
    (directory, app(AppState::open(&database_path).unwrap()))
}

#[tokio::test]
async fn every_string_filter_on_a_list_declares_its_menu() {
    let (_directory, router) = fixture_router();
    let (status, document) = response(&router, "/v1/openapi.json", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let mut checked = 0;
    for (path, methods) in document["paths"].as_object().unwrap() {
        let parameters = methods["get"]["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|p| referenced(&document, p))
            .filter(|p| p["in"] == "query")
            .collect::<Vec<_>>();
        if !["q", "limit"].iter().all(|key| parameters.iter().any(|p| p["name"] == *key)) {
            continue;
        }
        for parameter in parameters {
            let name = parameter["name"].as_str().unwrap();
            if matches!(name, "q" | "sort")
                || parameter.get("x-match-key").is_some()
                || string_filter_repeatability(&document, &parameter["schema"]).is_none()
            {
                continue;
            }
            let excluded = matches!(
                parameter["x-vocabulary"]["name"].as_str(),
                Some("ItemSlugs" | "EffectSlugs" | "SetSlugs" | "RecordViews")
            );
            assert_eq!(parameter["x-filter-menu"].is_object(), !excluded, "{path}?{name}");
            checked += 1;
        }
    }
    assert!(checked > 0);
}

#[tokio::test]
async fn every_vocabulary_filter_rejects_an_unknown_value_naming_its_accepted_values() {
    let (_directory, router) = fixture_router();
    let (status, document) = response(&router, "/v1/openapi.json", &[]).await;
    assert_eq!(status, StatusCode::OK);
    let unknown = "Unknown-Vocabulary-Contract-Value";
    let mut findings = Vec::new();
    let mut operation_count = 0;
    let mut filter_count = 0;
    for (path, methods) in document["paths"].as_object().unwrap() {
        let operation = &methods["get"];
        let serves_json = operation["responses"].as_object().is_some_and(|responses| {
            responses.iter().any(|(status, response)| {
                status.starts_with('2')
                    && referenced(&document, response)["content"].as_object().is_some_and(|content| {
                        content
                            .keys()
                            .any(|media_type| media_type == "application/json" || media_type.ends_with("+json"))
                    })
            })
        });
        if !serves_json {
            continue;
        }
        let query_parameters = operation["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|parameter| referenced(&document, parameter))
            .filter(|parameter| parameter["in"] == "query")
            .collect::<Vec<_>>();
        let documented_names =
            query_parameters.iter().map(|parameter| parameter["name"].as_str().unwrap()).collect::<BTreeSet<_>>();
        operation_count += 1;
        let request_path = served_request_path(&router, path).await;
        let path = request_path.as_str();
        let (status, rejected_key) = response(&router, path, &[(unknown, "1")]).await;
        let accepted_keys = rejected_key["error"]
            .as_str()
            .and_then(|message| message.split_once("; allowed parameters: "))
            .map(|(_, keys)| keys.split(", ").filter(|key| !key.is_empty()).collect::<BTreeSet<_>>());
        let keys_agree = if status == StatusCode::BAD_REQUEST {
            accepted_keys.as_ref() == Some(&documented_names)
        } else {
            status.is_success() && documented_names.is_empty()
        };
        if !keys_agree {
            findings.push(format!("{path}: runtime query keys and OpenAPI parameters disagree: {rejected_key}"));
        }
        for parameter in query_parameters {
            let name = parameter["name"].as_str().unwrap();
            if matches!(name, "q" | "sort") {
                continue;
            }
            if parameter["x-match-key"]
                .as_str()
                .is_some_and(|key| name == format!("{key}_match") && documented_names.contains(key))
            {
                let (status, _) = response(&router, path, &[(name, unknown)]).await;
                if status != StatusCode::BAD_REQUEST {
                    findings.push(format!("{path}?{name}: match control must reject values other than any or all with 400, received {status}"));
                }
                continue;
            }
            let Some(is_repeatable) = string_filter_repeatability(&document, &parameter["schema"]) else {
                continue;
            };
            filter_count += 1;
            let (status, rejected) = response(&router, path, &[(name, unknown)]).await;
            let message = rejected["error"].as_str().unwrap_or_default();
            let prefix = format!("unknown {name} {unknown:?}");
            if parameter["x-effect-name"] == true {
                if status != StatusCode::BAD_REQUEST || message != prefix {
                    findings.push(format!("{path}?{name}: name-resolution exemption returned {status}: {message:?}"));
                }
                continue;
            }
            let Some(vocabulary) = parameter.get("x-vocabulary") else {
                findings
                    .push(format!("{path}?{name}: missing x-vocabulary; unknown value returned {status}: {message:?}"));
                continue;
            };
            assert!(vocabulary["name"].as_str().is_some_and(|name| !name.is_empty()), "{path}?{name}: {vocabulary}");
            if parameter["x-unknown-values"] == "ignore" {
                assert!(matches!(path, "/v1/items" | "/v1/effects" | "/v1/sets") && name == "slug");
                assert!(is_repeatable);
                let rows_key = path.rsplit('/').next().unwrap();
                assert_eq!(status, StatusCode::OK, "{path}: {rejected}");
                assert_eq!(rejected["total"], 0, "{path}: {rejected}");
                assert_eq!(rejected[rows_key], serde_json::json!([]));
                let unfiltered = response(&router, path, &[]).await;
                let known = unfiltered.1[rows_key][0]["slug"].as_str().unwrap();
                let canonical = response(&router, path, &[(name, known)]).await;
                assert_eq!(canonical.0, StatusCode::OK);
                assert_eq!(canonical.1["total"], 1);
                for blank in ["", " \t "] {
                    assert_eq!(response(&router, path, &[(name, blank)]).await, unfiltered);
                }
                assert_eq!(response(&router, path, &[(name, &format!(" {known} "))]).await, canonical);
                assert_eq!(response(&router, path, &[(name, known), (name, unknown)]).await, canonical);
                assert_eq!(response(&router, path, &[(name, &format!(" {unknown} "))]).await.1, rejected);
                continue;
            }
            if vocabulary["lists_accepted_values"] == false {
                assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {rejected}");
                assert_eq!(message, prefix, "{path}");
                let unfiltered = response(&router, path, &[]).await;
                for blank in ["", " \t "] {
                    assert_eq!(response(&router, path, &[(name, blank)]).await, unfiltered);
                }
                assert_eq!(response(&router, path, &[(name, &format!(" {unknown} "))]).await.1, rejected);
                let known = response(&router, "/v1/items", &[("limit", "1")]).await.1;
                let slug = known["items"][0]["slug"].as_str().unwrap();
                let canonical = response(&router, path, &[(name, slug)]).await;
                assert_eq!(canonical.0, StatusCode::OK, "{path}: {}", canonical.1);
                assert_eq!(response(&router, path, &[(name, &format!(" {slug} "))]).await, canonical);
                continue;
            }
            let full_prefix = format!("{prefix}; accepted values: ");
            let Some(listed) = message.strip_prefix(&full_prefix).filter(|_| status == StatusCode::BAD_REQUEST) else {
                findings.push(format!("{path}?{name}: expected 400 {full_prefix:?}, received {status}: {message:?}"));
                continue;
            };
            let known = if vocabulary.get("route").is_some() {
                let accepted = served_values(&router, vocabulary).await;
                assert!(!accepted.contains(unknown), "{path}?{name}: the unknown probe became a vocabulary value");
                if !lists_every_value(listed, &accepted) {
                    findings.push(format!(
                        "{path}?{name}: accepted values differ from {}: {listed:?}; served: {accepted:?}",
                        vocabulary["route"]
                    ));
                }
                for accepted_value in &accepted {
                    let (status, page) = response(&router, path, &[(name, accepted_value)]).await;
                    if status != StatusCode::OK {
                        findings.push(format!(
                            "{path}?{name}={accepted_value:?}: served value rejected with {status}: {page}"
                        ));
                    }
                }
                if vocabulary.get("parameters").is_some() {
                    let mut unfiltered = vocabulary.clone();
                    unfiltered.as_object_mut().unwrap().remove("parameters");
                    let unfiltered_values = served_values(&router, &unfiltered).await;
                    for excluded in unfiltered_values.difference(&accepted) {
                        let (status, rejected) = response(&router, path, &[(name, excluded)]).await;
                        let expected = format!("unknown {name} {excluded:?}; accepted values: ");
                        let reported_values =
                            rejected["error"].as_str().and_then(|error| error.strip_prefix(&expected));
                        if status != StatusCode::BAD_REQUEST
                            || !reported_values.is_some_and(|listed| lists_every_value(listed, &accepted))
                        {
                            findings.push(format!("{path}?{name}={excluded:?}: excluded vocabulary value must return 400 with its accepted values, received {status}: {rejected}"));
                        }
                    }
                }
                accepted.first().cloned()
            } else {
                let known = known_value(&router, path, name, listed).await;
                if !listed.is_empty() && known.is_none() {
                    findings.push(format!("{path}?{name}: no listed value is accepted: {listed:?}"));
                }
                known
            };
            let unfiltered = response(&router, path, &[]).await;
            for blank in ["", " \t "] {
                let ignored = response(&router, path, &[(name, blank)]).await;
                if ignored != unfiltered {
                    findings.push(format!(
                        "{path}?{name}={blank:?}: blank vocabulary value must apply no filter: {}",
                        ignored.0
                    ));
                }
            }
            if let Some(known) = &known {
                let canonical = response(&router, path, &[(name, known)]).await;
                let padded = response(&router, path, &[(name, &format!(" \t{known} \t"))]).await;
                if padded != canonical {
                    findings.push(format!("{path}?{name}: padded vocabulary value must match {known:?}: {}", padded.0));
                }
            }
            let (status, padded_unknown) = response(&router, path, &[(name, &format!(" {unknown} "))]).await;
            if status != StatusCode::BAD_REQUEST || padded_unknown != rejected {
                findings.push(format!(
                    "{path}?{name}: unknown value must be quoted after trimming: {status}: {padded_unknown}"
                ));
            }
            if let Some(known) = known.filter(|_| is_repeatable) {
                let (status, rejected) = response(
                    &router,
                    path,
                    &[(name, &known), (name, unknown), (name, "another-unknown-vocabulary-value")],
                )
                .await;
                if status != StatusCode::BAD_REQUEST || rejected["error"] != message {
                    findings.push(format!("{path}?{name}: mixed known and unknown values must reject the first unknown with the same accepted values: {status}: {rejected}"));
                }
            }
        }
    }
    assert!(operation_count > 0 && filter_count > 0, "no GET filters discovered in OpenAPI");
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}
