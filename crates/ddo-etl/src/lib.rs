#[cfg(test)]
#[path = "../tests/fixture/authored_database.rs"]
mod authored_database;
#[cfg(test)]
#[path = "../tests/fixture/input_paths.rs"]
mod input_paths;
#[cfg(test)]
extern crate self as ddo_etl;

mod amount;
pub use amount::{AmountIdentity, AmountRefusal};
mod annotation_source;
pub use annotation_source::AnnotationSource;

pub mod build;
pub mod corrections;
pub mod database_tables;
pub mod delta;
pub mod diff;
pub mod groupings;
pub mod icons;
pub mod import_ddobuilder;
mod in_parallel;
pub mod line_exceptions;
mod loot_sources;
pub mod map;
mod problems;
pub mod tree;
pub mod upstream;
mod vendor_prices;
pub mod wiki;
pub mod xml;
