pub mod bonus_type_wording;
pub mod effect_amount;
pub mod effect_line;
pub mod effect_names;
pub mod enums;
pub mod identity;
pub mod schema;
pub mod search_words;
pub mod seeds;
pub mod sources;
pub mod stats;

pub use schema::{ddl, SCHEMA_VERSION};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DatasetVersion {
    pub upstream_sha: String,
    pub built_at: String,
}
