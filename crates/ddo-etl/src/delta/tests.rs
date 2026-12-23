use super::{database_delta, table_merge, IdentityIndex, TableMerge, REBUILT_COLUMNS, TABLE_MERGES};
use crate::database_tables::{table_columns, table_names, table_rows_by_rowid};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::path::Path;

pub(super) fn fixture_database() -> Connection {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
    let mut original = Connection::open_in_memory().unwrap();
    crate::build::build_database(
        crate::groupings::fixture_groupings(),
        &source,
        &crate::wiki::WikiOverrides::default(),
        &crate::corrections::Corrections::default(),
        &mut original,
        &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
    )
    .unwrap();
    rebuilt_database(&original)
}

pub(super) fn rebuilt_database(original: &Connection) -> Connection {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
    let root = std::env::temp_dir().join(format!("ddo-delta-{}-{:?}", std::process::id(), std::thread::current().id()));
    crate::tree::export_ddobuilder_tree(original, &source, &root).unwrap();
    let mut rebuilt = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(&root, &mut rebuilt).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    rebuilt
}

#[test]
fn every_table_has_one_merge_rule() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(ddo_model::ddl()).unwrap();
    let declared: BTreeSet<_> = TABLE_MERGES.iter().map(|(table, _)| table.to_string()).collect();
    assert_eq!(declared.len(), TABLE_MERGES.len());
    assert_eq!(declared, table_names(&db).unwrap());
    for &(table, column) in REBUILT_COLUMNS {
        assert!(table_columns(&db, table).unwrap().contains(&column.to_string()), "{table}.{column}");
    }
}

#[test]
fn delta_of_two_builds_of_the_same_files_is_empty() {
    let previous = fixture_database();
    let new = fixture_database();
    let delta = database_delta(&previous, &new).unwrap();
    assert!(delta.is_empty(), "{delta}");
    assert_eq!(delta.previous_upstream_sha, "fixture");
    assert_eq!(delta.new_upstream_sha, "fixture");
}

#[test]
fn socket_link_comparisons_use_names_instead_of_socket_positions() {
    let previous = super::merge_tests::ordinary_fixture_database("");
    let reordered = super::merge_tests::ordinary_fixture_database("");
    reordered.execute_batch(
        "PRAGMA foreign_keys=OFF;
         UPDATE item_augment_slots SET sort_order=sort_order+10 WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring');
         UPDATE item_augment_slots SET sort_order=11-sort_order WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring');
         UPDATE crafting_recipe_upgrades SET sort_order=1 WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring');
         UPDATE crafting_recipe_upgrade_options SET sort_order=1 WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring');
         UPDATE item_option_no_recipe_reasons SET sort_order=1 WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring');
         PRAGMA foreign_keys=ON;",
    ).unwrap();
    let delta = database_delta(&previous, &reordered).unwrap();
    assert!(!delta.arrays.keys().any(|key| key.array == "recipe"), "{delta}");
    let mut before = IdentityIndex::from_db(&previous).unwrap();
    let mut after = IdentityIndex::from_db(&reordered).unwrap();
    for (table, rule) in TABLE_MERGES {
        if matches!(rule, TableMerge::SocketLink { .. }) {
            assert_eq!(
                before.normalized_rows(&previous, table).unwrap(),
                after.normalized_rows(&reordered, table).unwrap(),
                "{table}"
            );
        }
    }
    reordered.execute("UPDATE crafting_recipe_upgrade_options SET option_id=(SELECT id FROM socket_options WHERE set_id=option_set_id AND name='+8 Strength') WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring')",[]).unwrap();
    let delta = database_delta(&previous, &reordered).unwrap();
    let changed = delta.arrays.iter().filter(|(key, _)| key.array == "recipe").collect::<Vec<_>>();
    assert_eq!(changed.len(), 1, "{delta}");
    assert!(changed[0].1.previous.iter().any(|row| row.contains("+8 Constitution")));
    assert!(changed[0].1.new.iter().any(|row| row.contains("+8 Strength")));
}

#[test]
fn entity_identities_are_unique() {
    let db = fixture_database();
    let mut index = IdentityIndex::from_db(&db).unwrap();
    for &(table, ref rule) in TABLE_MERGES {
        if !matches!(rule, TableMerge::Entity { .. }) {
            continue;
        }
        let columns = table_columns(&db, table).unwrap();
        let id_column = columns.iter().position(|column| column == "id").unwrap();
        let mut identities = BTreeSet::new();
        for (_, row) in table_rows_by_rowid(&db, table).unwrap() {
            let rusqlite::types::Value::Integer(id) = row[id_column] else { panic!("{table} id") };
            assert!(identities.insert(index.identity(table, id).unwrap()), "{table} {id}");
        }
    }
}

#[test]
fn every_array_row_resolves_its_owner() {
    let db = super::merge_tests::ordinary_fixture_database("");
    let index = IdentityIndex::from_db(&db).unwrap();
    for &(table, ref rule) in TABLE_MERGES {
        let owner_columns = match rule {
            TableMerge::SocketLink { owner_column, .. } | TableMerge::Array { owner_column, .. } => vec![*owner_column],
            TableMerge::ArrayOwnedByOneOf { owner_columns, .. } => owner_columns.to_vec(),
            _ => continue,
        };
        let columns = table_columns(&db, table).unwrap();
        for (_, row) in table_rows_by_rowid(&db, table).unwrap() {
            let fields: super::RowFields = columns.iter().cloned().zip(row).collect();
            let owners = owner_columns
                .iter()
                .filter(|column| matches!(fields.get(**column), Some(rusqlite::types::Value::Integer(_))))
                .collect::<Vec<_>>();
            assert_eq!(owners.len(), 1, "{table}");
            let owner_column = *owners[0];
            let target = index.reference_target(table, owner_column, &fields).unwrap();
            let rusqlite::types::Value::Integer(id) = fields[owner_column] else { panic!("{table} owner") };
            assert!(index.row(&target, id).is_some(), "{table} -> {target}/{id}");
            assert!(matches!(
                table_merge(&target),
                Some(
                    TableMerge::SocketLink { .. }
                        | TableMerge::Array { .. }
                        | TableMerge::ArrayOwnedByOneOf { .. }
                        | TableMerge::Entity { .. }
                )
            ));
        }
    }
}

#[test]
fn delta_rejects_different_schema_versions() {
    let previous = fixture_database();
    let new = fixture_database();
    new.execute("UPDATE schema_version SET version = version + 1", []).unwrap();
    assert!(database_delta(&previous, &new).unwrap_err().to_string().contains("schema version"));
}

fn assert_array_reference_contract(db: &Connection) {
    let mut snapshot = super::compute::DatabaseSnapshot::from_database(db).unwrap();
    let mut array_identities = std::collections::BTreeMap::<String, Vec<i64>>::new();
    for ((table, id), address) in &snapshot.rows_by_id {
        if snapshot.array_keys.contains_key(address) {
            let identity = snapshot.index.identity(table, *id).unwrap();
            array_identities.entry(identity).or_default().push(*id);
        }
    }
    for (table, contents) in &snapshot.tables {
        if !matches!(
            table_merge(table),
            Some(
                TableMerge::SocketLink { .. }
                    | TableMerge::Array { .. }
                    | TableMerge::ArrayOwnedByOneOf { .. }
                    | TableMerge::Entity { .. }
            )
        ) {
            continue;
        }
        for row_index in 0..contents.rows.len() {
            let address = super::compute::RowAddress { table: table.clone(), row_index };
            for column in contents.columns.iter().filter(|column| column.as_str() != "id") {
                let Some(target) = snapshot.reference(&address, column).unwrap() else { continue };
                match table_merge(&target.table).unwrap() {
                    TableMerge::Entity { .. } => {}
                    TableMerge::Array { .. } | TableMerge::ArrayOwnedByOneOf { .. } => {
                        let target_id = snapshot.id(&target).unwrap();
                        let identity = snapshot.index.identity(&target.table, target_id).unwrap();
                        assert_eq!(
                            array_identities[&identity],
                            [target_id],
                            "{table}.{column}: ambiguous array identity {identity}"
                        );
                    }
                    rule => panic!("{table}.{column} references {rule:?}"),
                }
            }
        }
    }
}

#[test]
fn references_resolve_by_identity() {
    assert_array_reference_contract(&super::merge_tests::crafting_reference_database());
}

#[test]
fn referenced_array_rows_have_unique_identities() {
    assert_referenced_array_identities(&super::merge_tests::crafting_reference_database());
}

#[test]
fn ordinary_array_references_to_sockets_still_fail_the_identity_guard() {
    let db = super::merge_tests::crafting_reference_database();
    db.execute(
        "ALTER TABLE item_effects ADD COLUMN forbidden_socket INTEGER REFERENCES item_augment_slots(sort_order)",
        [],
    )
    .unwrap();
    let rejected = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| assert_referenced_array_identities(&db)));
    let panic = rejected.expect_err("an ordinary array reference to a socket must be rejected");
    let message = panic.downcast_ref::<String>().expect("the identity guard names the referenced table");
    assert!(message.contains("item_augment_slots: referenced array has no row identity"), "{message}");
}

fn assert_referenced_array_identities(db: &Connection) {
    let mut snapshot = super::compute::DatabaseSnapshot::from_database(db).unwrap();
    let mut targets = BTreeSet::new();
    for table in snapshot.tables.keys() {
        if matches!(table_merge(table), Some(TableMerge::SocketLink { .. })) {
            continue;
        }
        let mut statement = db.prepare(&format!("PRAGMA foreign_key_list('{table}')")).unwrap();
        for target in statement.query_map([], |row| row.get::<_, String>(2)).unwrap() {
            let target = target.unwrap();
            if matches!(
                table_merge(&target),
                Some(TableMerge::SocketLink { .. } | TableMerge::Array { .. } | TableMerge::ArrayOwnedByOneOf { .. })
            ) {
                targets.insert(target);
            }
        }
    }
    for target in targets {
        assert!(
            snapshot.tables[&target].columns.iter().any(|column| column == "id"),
            "{target}: referenced array has no row identity"
        );
        let mut identities = BTreeSet::new();
        for (table, id) in snapshot.rows_by_id.keys().filter(|(table, _)| table == &target) {
            let identity = snapshot.index.identity(table, *id).unwrap();
            assert!(identities.insert(identity.clone()), "{target}: duplicate identity {identity}");
        }
    }
}

#[test]
fn delta_reports_columns_and_ordered_arrays_separately() {
    let previous = fixture_database();
    let new = fixture_database();
    new.execute("UPDATE enhancements SET cost_per_rank = '[3]' WHERE internal_name = 'SDDefenseBoost'", []).unwrap();
    new.execute("UPDATE dcs SET description = 'Updated check' WHERE icon = 'Knock'", []).unwrap();
    let new = rebuilt_database(&new);
    let delta = database_delta(&previous, &new).unwrap();
    let changes = &delta.entities["enhancements"].changed;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].column, "cost_per_rank");
    assert_eq!(changes[0].previous, "text:\"[2]\"");
    assert_eq!(changes[0].new, "text:\"[3]\"");
    assert_eq!(delta.arrays.len(), 1);
    let (key, change) = delta.arrays.first_key_value().unwrap();
    assert_eq!(key.array, "dc");
    assert!(key.owner.starts_with("enhancements/"));
    assert_eq!(change.previous.len(), change.new.len());
    assert!(change.new.iter().any(|row| row.contains("Updated check")));
}

#[test]
fn delta_ignores_rebuilt_columns_and_build_times() {
    let previous = fixture_database();
    let new = fixture_database();
    new.execute("UPDATE quest_chains SET provenance = 'wiki'", []).unwrap();
    new.execute("UPDATE dataset_version SET built_at = 'later'", []).unwrap();
    new.execute("UPDATE schema_version SET applied_at = 'later'", []).unwrap();
    assert!(database_delta(&previous, &new).unwrap().is_empty());
}

#[test]
fn delta_query_count_does_not_grow_with_rows() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
    let mut fixture = fixture_database();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let mut committed = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(&root, &mut committed).unwrap();
    let mut counts = Vec::new();
    for db in [&mut fixture, &mut committed] {
        db.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|event| {
                if let TraceEvent::Stmt(_, _) = event {
                    QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                }
            }),
        );
        QUERY_COUNT.store(0, Ordering::SeqCst);
        assert_array_reference_contract(db);
        counts.push(QUERY_COUNT.load(Ordering::SeqCst));
        db.trace_v2(TraceEventCodes::empty(), None);
    }
    assert_eq!(counts[0], counts[1]);
    assert_eq!(counts[0], 1 + 3 * TABLE_MERGES.len());
}
