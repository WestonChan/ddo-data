#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod test_support;

#[cfg(feature = "server")]
mod cache_policy;
mod db;
mod docs;
pub mod drop_validation;
mod effect_names;
pub mod entity_slugs;
pub mod error;
#[cfg(feature = "server")]
mod etag;
mod query;
#[cfg(test)]
mod query_plans;
pub mod reference_slugs;
pub mod request_paths;
mod routes;
pub mod schema_validation;
mod searched_text;
pub mod served_names;
#[cfg(feature = "server")]
mod server;
pub mod state;
mod word_groups;

pub use db::{bonus_type_line_word, served_effect_lines, BonusTypeWording};
pub use docs::ResponseExample;
pub use searched_text::{write_search_texts, SearchNames};
#[cfg(feature = "server")]
pub use server::{app, server_only_paths};
pub use state::AppState;

use axum::Router;
use utoipa_axum::router::OpenApiRouter;

pub fn browser_app(state: AppState) -> Router {
    let (router, _document) = documented_v1_routes().split_for_parts();
    router.with_state(state)
}

fn documented_v1_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(routes::v1::openapi()).merge(routes::v1::router())
}

pub fn v1_response_examples() -> &'static [ResponseExample] {
    routes::v1::RESPONSE_EXAMPLES
}
