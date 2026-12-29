use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use ddo_api::{app, AppState};
use http_body_util::BodyExt;
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use tower::ServiceExt;

fn fixture_state(scratch: &tempfile::TempDir) -> AppState {
    let path = scratch.path().join("full-effects.db");
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
    ddo_etl::tree::build_from_data(&fixtures, &mut Connection::open(&path).unwrap()).unwrap();
    AppState::open(&path).unwrap()
}

async fn response(router: &Router, path: &str) -> Value {
    let request = Request::builder().uri(path).body(Body::empty()).unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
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
