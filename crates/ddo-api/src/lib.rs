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
mod server;
pub mod state;

pub use db::{bonus_type_line_word, served_effect_lines, BonusTypeWording};
pub use docs::ResponseExample;
pub use server::app;
pub use state::AppState;

pub fn v1_response_examples() -> &'static [ResponseExample] {
    routes::v1::RESPONSE_EXAMPLES
}
