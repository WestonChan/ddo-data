mod fixture;

use ddo_etl::import_ddobuilder::amounts::KnownAmounts;
use fixture::authored_database::read_only_authored_database;
use std::path::Path;

#[test]
fn known_amounts_are_ordered_unique_assigned_and_have_owners() -> anyhow::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("data/known_amounts.toml");
    let record = KnownAmounts::parse(&std::fs::read_to_string(path)?)?;
    record.verify_owners(&read_only_authored_database())
}
