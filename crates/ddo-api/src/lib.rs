#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_support;

mod cache_policy;
mod db;
mod docs;
pub mod drop_validation;
mod effect_names;
pub mod entity_slugs;
pub mod error;
mod etag;
mod query;
#[cfg(test)]
mod query_plans;
pub mod reference_slugs;
pub mod request_paths;
mod routes;
pub mod schema_validation;
pub mod state;

pub use db::{bonus_type_line_word, served_effect_lines, BonusTypeWording};
pub use docs::ResponseExample;
pub use state::AppState;

use axum::http::{header, Method};
use axum::response::Redirect;
use axum::routing::get;
use axum::{middleware, Json, Router};
use serde_json::Value;
use std::sync::Arc;
use tower_governor::governor::GovernorConfigBuilder;
use tower_governor::key_extractor::SmartIpKeyExtractor;
use tower_governor::GovernorLayer;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::services::ServeDir;
use tower_http::trace::{DefaultMakeSpan, TraceLayer};
use tracing::Level;
use utoipa_axum::router::OpenApiRouter;
use utoipa_scalar::{Scalar, Servable};

fn versioned_api(state: &AppState, api_version: &'static str) -> (Router<AppState>, Value) {
    let (router, mut spec) =
        OpenApiRouter::with_openapi(routes::v1::openapi()).merge(routes::v1::router()).split_for_parts();
    spec.info.version = format!("{api_version} · dataset {}", state.dataset_version().upstream_sha);
    docs::attach_examples(&mut spec, routes::v1::RESPONSE_EXAMPLES);
    let document = serde_json::to_value(spec).expect("OpenAPI document serializes");
    (router, document)
}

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

pub fn v1_response_examples() -> &'static [ResponseExample] {
    routes::v1::RESPONSE_EXAMPLES
}

pub fn app(state: AppState) -> Router {
    let (api_router, document) = versioned_api(&state, "v1");
    let mut router = mount_docs(api_router, "v1", document);
    if let Some(icons_dir) = state.icons_dir() {
        router = router.nest_service("/icons", ServeDir::new(icons_dir));
    }
    let latest_version = routes::LATEST_VERSION;
    router = router
        .route("/docs", get(move || async move { Redirect::permanent(&format!("/{latest_version}/docs")) }))
        .route(
            "/openapi.json",
            get(move || async move { Redirect::permanent(&format!("/{latest_version}/openapi.json")) }),
        )
        .route("/", get(move || async move { Redirect::permanent(&format!("/{latest_version}/docs")) }))
        .route("/health", get(|| async { ([(header::CACHE_CONTROL, "no-store")], "ok") }))
        .layer(middleware::from_fn_with_state(state.clone(), etag::apply_etag))
        .layer(CompressionLayer::new());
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
    #[test]
    fn rate_limit_replenishes_five_requests_per_second() {
        assert_eq!(super::RATE_LIMIT_REPLENISH_INTERVAL * 5, std::time::Duration::from_secs(1));
    }
}
