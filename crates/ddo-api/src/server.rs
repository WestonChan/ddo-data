use crate::docs::ResponseExample;
use crate::state::AppState;
use crate::{cache_policy, documented_v1_routes, etag, routes};
use axum::http::{header, Method};
use axum::response::Redirect;
use axum::routing::get;
use axum::{middleware, Json, Router};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::Arc;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::SmartIpKeyExtractor;
use tower_governor::GovernorLayer;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;
use tower_http::trace::{DefaultMakeSpan, TraceLayer};
use tracing::Level;
use utoipa::openapi::example::ExampleBuilder;
use utoipa::openapi::{OpenApi, RefOr};
use utoipa_axum::router::OpenApiRouter;
use utoipa_scalar::{Scalar, Servable};

fn server_only_routes() -> OpenApiRouter<AppState> {
    routes::v1::dump::router()
}

pub fn server_only_paths() -> BTreeSet<String> {
    server_only_routes().into_openapi().paths.paths.into_keys().collect()
}

fn versioned_api(state: &AppState, api_version: &'static str) -> (Router<AppState>, Value) {
    let (router, mut spec) = documented_v1_routes().merge(server_only_routes()).split_for_parts();
    spec.info.version = format!("{api_version} · dataset {}", state.dataset_version().upstream_sha);
    attach_examples(&mut spec, routes::v1::RESPONSE_EXAMPLES);
    let document = serde_json::to_value(spec).expect("OpenAPI document serializes");
    (router, document)
}

fn attach_examples(spec: &mut OpenApi, examples: &[ResponseExample]) {
    for ResponseExample { route, example_json, name, .. } in examples {
        let example: Value = serde_json::from_str(example_json).unwrap_or_else(|e| panic!("example for {route}: {e}"));
        let path_item = spec.paths.paths.get_mut(*route).unwrap_or_else(|| panic!("example for unknown route {route}"));
        let operation = path_item.get.as_mut().unwrap_or_else(|| panic!("{route} has no GET operation"));
        let Some(RefOr::T(response)) = operation.responses.responses.get_mut("200") else {
            panic!("{route} has no inline 200 response");
        };
        let Some(RefOr::T(json_content)) = response.content.get_mut("application/json") else {
            panic!("{route} 200 response has no inline application/json content");
        };
        if let Some(name) = name {
            json_content.example = None;
            json_content
                .examples
                .insert((*name).to_string(), ExampleBuilder::new().summary(*name).value(Some(example)).into());
        } else {
            json_content.example = Some(example);
        }
    }
}

const LATEST_VERSION: &str = "v1";

const DOCS_PAGE_HTML: &str = include_str!("../res/docs.html");

const RATE_LIMIT_REPLENISH_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);

fn mount_docs(router: Router<AppState>, api_version: &'static str, document: Value) -> Router<AppState> {
    let shared_document = Arc::new(document.clone());
    router.merge(Scalar::with_url(format!("/{api_version}/docs"), document).custom_html(DOCS_PAGE_HTML)).route(
        &format!("/{api_version}/openapi.json"),
        get(move || {
            let shared_document = shared_document.clone();
            async move { Json((*shared_document).clone()) }
        }),
    )
}

pub fn app(state: AppState) -> Router {
    let (api_router, document) = versioned_api(&state, "v1");
    let mut router = mount_docs(api_router, "v1", document);
    if let Some(icons_dir) = state.icons_dir() {
        router = router.nest_service("/icons", ServeDir::new(icons_dir));
    }
    router = router
        .route("/docs", get(|| async { Redirect::permanent(&format!("/{LATEST_VERSION}/docs")) }))
        .route("/openapi.json", get(|| async { Redirect::permanent(&format!("/{LATEST_VERSION}/openapi.json")) }))
        .route("/", get(|| async { Redirect::permanent(&format!("/{LATEST_VERSION}/docs")) }))
        .layer(middleware::from_fn_with_state(state.clone(), etag::apply_etag))
        .layer(CompressionLayer::new())
        .route("/health", get(|| async { ([(header::CACHE_CONTROL, "no-store")], "ok") }));
    if state.is_rate_limited() {
        let rate_limit_config = GovernorConfigBuilder::default()
            .period(RATE_LIMIT_REPLENISH_INTERVAL)
            .burst_size(100)
            .key_extractor(SmartIpKeyExtractor)
            .finish()
            .expect("valid governor config");
        router = router.layer(GovernorLayer::new(rate_limit_config));
    }
    router
        .layer(middleware::from_fn(cache_policy::apply_cache_policy))
        .layer(
            CorsLayer::new()
                .allow_origin(Any)
                .allow_methods([Method::GET, Method::HEAD])
                .allow_headers(Any)
                .expose_headers([header::RETRY_AFTER]),
        )
        .layer(TraceLayer::new_for_http().make_span_with(DefaultMakeSpan::new().level(Level::INFO)))
        .with_state(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query_plans::ServedFixture;
    use tower::ServiceExt;

    #[tokio::test]
    async fn the_browser_serves_every_documented_route_but_the_server_only_ones() {
        let fixture = ServedFixture::build();
        let document = crate::request_paths::json_response(&fixture.router(), "/v1/openapi.json").await.unwrap();
        let documented_paths: BTreeSet<String> = document["paths"].as_object().unwrap().keys().cloned().collect();
        let browser_paths: BTreeSet<String> = documented_v1_routes().into_openapi().paths.paths.into_keys().collect();
        assert_eq!(documented_paths.difference(&browser_paths).cloned().collect::<BTreeSet<_>>(), server_only_paths());

        let browser = crate::browser_app(fixture.state.clone());
        for path in server_only_paths() {
            let request = axum::http::request::Builder::new().uri(&path).body(axum::body::Body::empty()).unwrap();
            let response = browser.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[test]
    fn rate_limit_replenishes_five_requests_per_second() {
        assert_eq!(RATE_LIMIT_REPLENISH_INTERVAL * 5, std::time::Duration::from_secs(1));
    }
}
