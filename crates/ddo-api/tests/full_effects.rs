mod common;

use axum::body::Body;
use axum::http::StatusCode;
use axum::Router;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

fn fixture_state(scratch: &tempfile::TempDir) -> AppState {
    let path = scratch.path().join("full-effects.db");
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
    ddo_etl::tree::build_from_data(&fixtures, &mut Connection::open(&path).unwrap()).unwrap();
    AppState::open(&path).unwrap()
}

async fn response(router: &Router, path: &str) -> Value {
    let request = axum::http::request::Builder::new().uri(path).body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[tokio::test]
async fn full_effect_query_count_is_independent_of_rows_kinds_and_carriers() {
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let scratch = tempfile::tempdir().unwrap();
    let state = fixture_state(&scratch);
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|event| {
                    if let TraceEvent::Stmt(_, _) = event {
                        QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let router = app(state);
    const PAGE_STATEMENTS: usize = 27;
    for query in [
        "limit=1",
        "limit=50",
        "offset=100000",
        "kind=stat",
        "kind=group",
        "kind=effect",
        "items_limit=0&augments_limit=0&set_tiers_limit=0",
        "sort=-item_count&items_limit=10000&include_legacy=true",
    ] {
        QUERY_COUNT.store(0, Ordering::SeqCst);
        let page = response(&router, &format!("/v1/effects?view=full&{query}")).await;
        let kind_validation = usize::from(query.starts_with("kind="));
        assert_eq!(QUERY_COUNT.load(Ordering::SeqCst), PAGE_STATEMENTS + kind_validation, "{query}");
        let rows = page["effects"].as_array().unwrap();
        assert_eq!(rows.is_empty(), query.starts_with("offset="), "{query}");
        if let Some(kind) = query.strip_prefix("kind=") {
            assert!(rows.iter().all(|effect| effect["kind"] == kind));
        }
        if let Some(limit) = query.strip_prefix("limit=") {
            assert_eq!(rows.len(), limit.parse::<usize>().unwrap());
        }
    }
}

#[tokio::test]
async fn full_effect_rows_match_their_details_with_paged_carriers() {
    let scratch = tempfile::tempdir().unwrap();
    let router = app(fixture_state(&scratch));
    for carriers in [
        "items_limit=2&items_offset=1&augments_limit=1&augments_offset=1&set_tiers_limit=3&set_tiers_offset=1&include_legacy=true",
        "items_limit=10001&items_offset=-1&augments_limit=0&set_tiers_limit=-1&include_legacy=false",
    ] {
        let mut kinds = std::collections::BTreeSet::new();
        let mut offset = 0;
        loop {
            let path = format!("/v1/effects?view=full&sort=-item_count&limit=50&offset={offset}&{carriers}");
            let page = response(&router, &path).await;
            let effects = page["effects"].as_array().unwrap();
            assert!(!effects.is_empty(), "{path}");
            for effect in effects {
                let slug = effect["slug"].as_str().unwrap();
                let detail = response(&router, &format!("/v1/effects/{slug}?{carriers}")).await;
                assert_eq!(effect, &detail, "{slug} on {path}");
                kinds.insert(effect["kind"].as_str().unwrap().to_owned());
            }
            offset += effects.len();
            if offset == page["total"].as_u64().unwrap() as usize {
                break;
            }
        }
        assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["effect", "group", "stat"]);
    }
}

#[tokio::test]
async fn a_shared_line_keeps_only_the_matched_groups_bonuses_on_the_group() {
    let scratch = tempfile::tempdir().unwrap();
    let router = app(fixture_state(&scratch));
    let page = response(&router, "/v1/effects?view=full&slug=command&slug=charisma-skills").await;
    let effects = page["effects"].as_array().unwrap();
    let command = effects.iter().find(|effect| effect["slug"] == "command").unwrap();
    let group = effects.iter().find(|effect| effect["slug"] == "charisma-skills").unwrap();
    let plate = |effect: &Value| {
        effect["items"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["slug"] == "grudgebearers-plate")
            .unwrap()
            .clone()
    };
    let command_carrier = plate(command);
    let group_carrier = plate(group);
    assert_eq!(command_carrier["line"], group_carrier["line"]);
    assert_eq!(command_carrier["bonuses"], command_carrier["line"]["bonuses"]);
    let bonuses = command_carrier["bonuses"].as_array().unwrap();
    assert!(bonuses.iter().any(|bonus| bonus["stat"]["name"] == "Hide" && bonus["value"] == -6));
    let skills = bonuses.iter().filter(|bonus| bonus["group"]["slug"] == group["slug"]).cloned().collect::<Vec<_>>();
    assert_eq!(skills.len(), 6);
    for skill in &skills {
        for key in ["id", "slug", "name"] {
            assert_eq!(skill["group"][key], group[key]);
        }
    }
    assert_eq!(group_carrier["bonuses"], Value::Array(skills));
}

#[tokio::test]
async fn tied_search_results_keep_the_summary_page_order_in_full_view() {
    let scratch = tempfile::tempdir().unwrap();
    let router = app(fixture_state(&scratch));
    let path = "/v1/effects?q=power&sort=-matched_alias&limit=50";
    let summary = response(&router, path).await;
    let full = response(&router, &format!("{path}&view=full&items_limit=0&augments_limit=0&set_tiers_limit=0")).await;
    let ids = |page: &Value| {
        page["effects"].as_array().unwrap().iter().map(|effect| effect["id"].as_i64().unwrap()).collect::<Vec<_>>()
    };
    assert!(ids(&summary).len() > 1);
    assert_eq!(ids(&full), ids(&summary));
}

#[tokio::test]
async fn a_stat_granted_twice_by_one_link_follows_the_effect_bonus_order() {
    let path = common::fixture_db_path_with_data_edits("command-bluff", |root| {
        let path = common::input_file(root, "effects/command.toml");
        let command = std::fs::read_to_string(&path).unwrap();
        let direct = "
[[bonus]]
amount_from = 2
bonus_type = 'Penalty'
rounding = 'down'
scale = 1.0
target = 'Bluff'
";
        std::fs::write(path, format!("{command}{direct}")).unwrap();
    });
    let router = app(AppState::open(&path).unwrap());
    let page = response(&router, "/v1/effects?view=full&slug=bluff&slug=command").await;
    let bluff = page["effects"].as_array().unwrap().iter().find(|effect| effect["slug"] == "bluff").unwrap();
    let plate =
        bluff["items"]["items"].as_array().unwrap().iter().find(|item| item["slug"] == "grudgebearers-plate").unwrap();
    let lines = plate["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["bonus_type"], "Insight");
    assert_eq!(lines[0]["value"], 2);
    assert_eq!(lines[1]["bonus_type"], "Penalty");
    assert_eq!(lines[1]["value"], -6);
    assert_eq!(lines[0]["line"], lines[1]["line"]);
    let bonuses = lines[0]["line"]["bonuses"].as_array().unwrap();
    let bluff_types = bonuses
        .iter()
        .filter(|bonus| bonus["stat"]["name"] == "Bluff")
        .map(|bonus| bonus["bonus_type"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bluff_types, ["Insight", "Penalty"]);
    for (field, value) in lines[0].as_object().unwrap() {
        assert_eq!(plate.get(field), Some(value), "{field}");
    }
}

#[tokio::test]
async fn a_fractional_carrier_link_order_returns_an_internal_error() {
    let scratch = tempfile::tempdir().unwrap();
    let state = fixture_state(&scratch);
    let db = Connection::open(state.db_path()).unwrap();
    let changed = db.execute(
        "UPDATE item_effects SET sort_order = 9.5 WHERE effect_id = (SELECT id FROM effects WHERE slug = 'command')",
        [],
    ).unwrap();
    assert!(changed > 0);
    let router = ddo_api::browser_app(AppState::for_browser(db, "test", "2026-12-24T12:00:00Z").unwrap());
    let request =
        axum::http::request::Builder::new().uri("/v1/effects?view=full&slug=command").body(Body::empty()).unwrap();
    let response = router.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
