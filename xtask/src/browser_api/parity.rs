use super::parity_requests::parity_requests;
use anyhow::{Context, Result};
use axum::body::Body;
use axum::http::header;
use axum::Router;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::Path;
use tower::ServiceExt;

const EXCERPT_BYTE_COUNT: usize = 80;

#[derive(Debug, PartialEq)]
pub(super) struct Answer {
    pub(super) status: u16,
    pub(super) location: Option<String>,
    pub(super) body: Vec<u8>,
}

impl Answer {
    fn to_a_route_that_is_not_served() -> Self {
        Self { status: 404, location: None, body: Vec::new() }
    }
}

pub(super) struct ExpectedAnswer {
    pub(super) request: String,
    pub(super) answer: Answer,
}

pub(super) struct ServerSide {
    pub(super) document: Value,
    pub(super) expected_answers: Vec<ExpectedAnswer>,
}

impl ServerSide {
    pub(super) async fn over(full_database: &Path, api_commit: &str) -> Result<Self> {
        let server = app(AppState::open(full_database)?.with_api_commit(api_commit));
        let document = serde_json::from_slice(&router_answer(&server, "/v1/openapi.json").await?.body)?;
        let mut requests = parity_requests(&document, &server).await?;
        requests.push(redirected_address(full_database, &document)?);
        let server_only_paths = ddo_api::server_only_paths();
        let mut expected_answers = Vec::with_capacity(requests.len());
        for request in requests {
            let answer = if server_only_paths.contains(&request) {
                Answer::to_a_route_that_is_not_served()
            } else {
                router_answer(&server, &request).await?
            };
            expected_answers.push(ExpectedAnswer { request, answer });
        }
        Ok(Self { document, expected_answers })
    }
}

fn redirected_address(database: &Path, document: &Value) -> Result<String> {
    let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = db.prepare(
        "SELECT '/v1/' || kind, from_slug FROM served_redirects
         UNION ALL SELECT '/v1/effects', slug FROM effect_aliases WHERE slug IS NOT NULL ORDER BY 1, 2",
    )?;
    let former_addresses = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<Vec<(String, String)>>>()?;
    former_addresses
        .into_iter()
        .find(|(list_route, _)| document["paths"].get(format!("{list_route}/{{slug}}")).is_some())
        .map(|(list_route, former_slug)| format!("{list_route}/{former_slug}"))
        .context("the database has no former slug to ask for")
}

pub(super) async fn router_answer(router: &Router, path_and_query: &str) -> Result<Answer> {
    let request = axum::http::request::Builder::new().uri(path_and_query).body(Body::empty())?;
    let response = router.clone().oneshot(request).await?;
    let location = response.headers().get(header::LOCATION).map(|location| location.to_str()).transpose()?;
    Ok(Answer {
        status: response.status().as_u16(),
        location: location.map(str::to_string),
        body: response.into_body().collect().await?.to_bytes().to_vec(),
    })
}

pub(super) fn answer_differences(expected_answers: &[ExpectedAnswer], browser_answers: &[Answer]) -> Vec<String> {
    if expected_answers.len() != browser_answers.len() {
        return vec![format!("{} requests got {} browser answers", expected_answers.len(), browser_answers.len())];
    }
    expected_answers
        .iter()
        .zip(browser_answers)
        .filter(|(expected, browser_answer)| expected.answer != **browser_answer)
        .map(|(expected, browser_answer)| {
            let position = expected.answer.body.iter().zip(&browser_answer.body).take_while(|(a, b)| a == b).count();
            format!(
                "GET {}\n  expected {}\n  browser  {}",
                expected.request,
                answer_summary(&expected.answer, position),
                answer_summary(browser_answer, position)
            )
        })
        .collect()
}

fn answer_summary(answer: &Answer, excerpt_start: usize) -> String {
    let excerpt_end = answer.body.len().min(excerpt_start + EXCERPT_BYTE_COUNT);
    let excerpt = String::from_utf8_lossy(&answer.body[excerpt_start..excerpt_end]);
    let location = answer.location.as_deref().unwrap_or("none");
    format!("{}, location {location}, {} bytes, from byte {excerpt_start}: {excerpt}", answer.status, answer.body.len())
}

#[cfg(test)]
mod tests {
    use super::super::write_trimmed_database;
    use super::*;
    use ddo_api::browser_app;
    use rusqlite::MAIN_DB;
    use serde_json::json;
    use std::sync::OnceLock;
    use tokio::runtime::Runtime;

    const API_COMMIT: &str = "a-commit";

    struct Sides {
        server: ServerSide,
        trimmed_database: Vec<u8>,
        built_at: String,
    }

    fn sides() -> &'static Sides {
        static SIDES: OnceLock<Sides> = OnceLock::new();
        SIDES.get_or_init(|| {
            let folder = tempfile::tempdir().unwrap();
            let [full, trimmed] = ["full.db", "trimmed.db"].map(|file_name| folder.path().join(file_name));
            let mut db = Connection::open(&full).unwrap();
            let fixture_data = crate::workspace_root().join("crates/ddo-etl/tests/fixtures/data");
            ddo_etl::tree::build_from_data(&fixture_data, &mut db).unwrap();
            db.execute_batch(
                "INSERT INTO redirects SELECT 'items', 'a-former-slug', MIN(slug), '2026-12-24' FROM items",
            )
            .unwrap();
            write_trimmed_database(&full, &trimmed).unwrap();
            Sides {
                server: Runtime::new().unwrap().block_on(ServerSide::over(&full, API_COMMIT)).unwrap(),
                trimmed_database: std::fs::read(trimmed).unwrap(),
                built_at: db.query_row("SELECT built_at FROM dataset_version", [], |row| row.get(0)).unwrap(),
            }
        })
    }

    fn browser_over_the_fixture_after(change_database: &str) -> Router {
        let Sides { trimmed_database, built_at, .. } = sides();
        let mut db = Connection::open_in_memory().unwrap();
        let byte_count = trimmed_database.len();
        db.deserialize_read_exact(MAIN_DB, trimmed_database.as_slice(), byte_count, false).unwrap();
        db.execute_batch(change_database).unwrap();
        browser_app(AppState::for_browser(db, API_COMMIT, built_at).unwrap())
    }

    fn differences_after(change_database: &str) -> Vec<String> {
        let sides = sides();
        let browser = browser_over_the_fixture_after(change_database);
        let browser_answers = Runtime::new().unwrap().block_on(async {
            let mut answers = Vec::new();
            for expected in &sides.server.expected_answers {
                answers.push(router_answer(&browser, &expected.request).await.unwrap());
            }
            answers
        });
        answer_differences(&sides.server.expected_answers, &browser_answers)
    }

    #[test]
    fn the_browser_answers_every_request_from_the_trimmed_database_as_the_server_does() {
        let differences = differences_after("");
        assert!(differences.is_empty(), "{}", differences.join("\n"));
    }

    #[test]
    fn a_served_table_missing_from_the_trimmed_database_is_reported() {
        let differences = differences_after("PRAGMA foreign_keys = OFF; DROP TABLE feats;");
        assert!(differences.iter().any(|difference| difference.starts_with("GET /v1/feats\n")), "{differences:?}");
    }

    #[test]
    fn every_documented_route_is_asked_for_and_every_kind_of_answer_is_compared() {
        let server = &sides().server;
        for route in server.document["paths"].as_object().unwrap().keys() {
            let fixed_part = route.split("{slug}").next().unwrap();
            assert!(
                server.expected_answers.iter().any(|expected| expected.request.starts_with(fixed_part)),
                "{route} is not asked for"
            );
        }
        for status in [200, 308, 400, 404] {
            assert!(server.expected_answers.iter().any(|expected| expected.answer.status == status), "no {status}");
        }
    }

    #[test]
    fn a_parameter_no_rule_covers_stops_the_comparison_and_is_named() {
        let mut document = sides().server.document.clone();
        let parameters = document["paths"]["/v1/feats"]["get"]["parameters"].as_array_mut().unwrap();
        parameters.push(json!({ "name": "weight", "in": "query", "schema": { "type": "number" } }));
        let router = browser_over_the_fixture_after("");
        let outcome = Runtime::new().unwrap().block_on(parity_requests(&document, &router));
        let message = format!("{:#}", outcome.unwrap_err());
        assert!(message.contains("\"weight\" of /v1/feats"), "{message}");
    }

    #[test]
    fn a_missing_answer_is_a_difference() {
        assert_eq!(answer_differences(&sides().server.expected_answers, &[]).len(), 1);
    }
}
