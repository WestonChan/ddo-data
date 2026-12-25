#[cfg(test)]
#[path = "../../crates/ddo-etl/tests/fixture/input_paths.rs"]
mod input_paths;

pub mod browser_api;
pub mod changed_checks;
pub mod data_file_lints;
pub mod diff_db;
pub mod golden_refresh;
pub mod home_types;
pub mod integrity;
pub mod maetrim_notice;
pub mod redirect_checks;
pub mod repository_checks;
pub mod response_examples;
pub mod round_trip;
pub mod upstream_parity;
pub mod wiki_tooltips;

use std::path::{Path, PathBuf};

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf()
}
pub mod api_validation;
