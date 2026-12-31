use super::tests::{fixture_database, rebuilt_database};
use super::{database_delta, merge_delta_into, ConflictSubject, RemovalDeclineReason, TableMerge, TABLE_MERGES};
use crate::tree::{annotated_entities, rederive_data_build_tables};
use rusqlite::Connection;
use std::collections::BTreeSet;

fn edited_database(sql: &str) -> Connection {
    let original = fixture_database();
    original.execute_batch(sql).unwrap();
    rebuilt_database(&original)
}

fn assert_foreign_keys(db: &Connection) {
    assert!(!db.prepare("PRAGMA foreign_key_check").unwrap().exists([]).unwrap());
}

#[test]
fn every_socket_link_survives_an_unrelated_socket_change() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("INSERT INTO item_augment_slots SELECT id,1,(SELECT id FROM augment_slot_types WHERE label='blue'),NULL FROM items WHERE name='Fabricator''s Gauntlets'");
    let mut ours = ordinary_fixture_database("");
    let before = crate::database_tables::database_tables(&ours).unwrap();
    merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    let after = crate::database_tables::database_tables(&ours).unwrap();
    for (table, rule) in TABLE_MERGES {
        if matches!(rule, TableMerge::SocketLink { .. }) {
            assert!(!before[*table].rows.is_empty(), "fixture does not exercise {table}");
            assert_eq!(before[*table].rows, after[*table].rows, "{table}");
        }
    }
    assert_foreign_keys(&ours);
}

#[test]
fn socket_link_merge_read_count_does_not_grow_with_links() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SELECT_COUNT: AtomicUsize = AtomicUsize::new(0);
    fn trace(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(statement, _) = event {
            if statement.sql().trim_start().to_uppercase().starts_with("SELECT") {
                SELECT_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    let mut counts = Vec::new();
    for add_link in [false, true] {
        let previous = ordinary_fixture_database("");
        let new = ordinary_fixture_database("");
        let mut ours = ordinary_fixture_database("");
        if add_link {
            ours.execute("INSERT INTO crafting_recipe_upgrade_options SELECT recipe_id,item_id,sort_order,option_set_id,(SELECT id FROM socket_options WHERE set_id=option_set_id AND name='+8 Strength') FROM crafting_recipe_upgrade_options WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring')",[]).unwrap();
            ours = rebuilt_ordinary_database(&ours);
        }
        for db in [&previous, &new, &ours] {
            db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        }
        SELECT_COUNT.store(0, Ordering::SeqCst);
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        counts.push(SELECT_COUNT.load(Ordering::SeqCst));
        assert!(outcome.unplaced_socket_links.is_empty());
        assert_eq!(
            ours.query_row("SELECT COUNT(*) FROM crafting_recipe_upgrade_options", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            if add_link { 3 } else { 2 }
        );
    }
    assert_eq!(counts, [4 * (1 + TABLE_MERGES.len()) + 8; 2]);
}

#[test]
fn a_replaced_socket_array_keeps_links_by_name() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("DELETE FROM item_option_no_recipe_reasons; DELETE FROM crafting_recipe_upgrade_options; DELETE FROM crafting_recipe_upgrades; UPDATE item_augment_slots SET sort_order=sort_order+10 WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); UPDATE item_augment_slots SET sort_order=11-sort_order WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring')");
    let mut ours = ordinary_fixture_database("");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    for table in ["crafting_recipe_upgrades", "crafting_recipe_upgrade_options", "item_option_no_recipe_reasons"] {
        assert_eq!(
            ours.query_row(&format!("SELECT sort_order FROM {table} WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring')"), [], |row| row.get::<_, i64>(0)).unwrap(),
            1,
            "{table}"
        );
    }
    assert_foreign_keys(&ours);
    rederive_data_build_tables(&ours).unwrap();
    let rebuilt = rebuilt_ordinary_database(&ours);
    assert!(database_delta(&ours, &rebuilt).unwrap().is_empty());
}

#[test]
fn a_linked_item_removal_is_declined() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("DELETE FROM item_option_no_recipe_reasons; DELETE FROM crafting_recipe_upgrade_options WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); DELETE FROM crafting_recipe_upgrades WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); DELETE FROM items WHERE name='Celestial Emerald Ring'");
    let mut ours = ordinary_fixture_database("");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.declined_removals.iter().any(|removal| removal.identity=="items/celestial-emerald-ring" && matches!(&removal.reason,RemovalDeclineReason::ReferencedBy(reason) if reason.contains("Choose Constitution") || reason.contains("No recipe"))),"{:?}",outcome.declined_removals);
    assert_foreign_keys(&ours);
}

#[test]
fn an_incoming_retired_socket_type_keeps_the_authored_socket_array() {
    let previous = ordinary_fixture_database("");
    let mut ours = ordinary_fixture_database("");
    let (item_name, original_label): (String, String) = previous.query_row(
        "SELECT i.name,t.label FROM item_augment_slots s JOIN items i ON i.id=s.item_id JOIN augment_slot_types t ON t.id=s.slot_id WHERE i.slug='ethereal-great-crossbow' AND s.sort_order=0",
        [], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    let incoming = ordinary_fixture_database("");
    incoming.execute("INSERT INTO augment_slot_types(label,slug,family,variant) VALUES ('crafting: retired shared','crafting-retired-shared','crafting','retired shared')", []).unwrap();
    incoming.execute(
        "UPDATE item_augment_slots SET option_set_id=NULL,slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: retired shared') WHERE item_id=(SELECT id FROM items WHERE name=?1)",
        [&item_name],
    ).unwrap();
    let new = rebuilt_ordinary_database(&incoming);
    let outcome = super::merge_delta_keeping_item_sockets(
        &mut ours,
        &previous,
        &new,
        &BTreeSet::new(),
        &BTreeSet::from([item_name.clone()]),
    )
    .unwrap();
    assert_eq!(outcome.conflicts.len(), 1);
    assert_eq!(outcome.conflicts[0].subject, ConflictSubject::Array("socket"));
    let label: String = ours.query_row(
        "SELECT t.label FROM item_augment_slots s JOIN items i ON i.id=s.item_id JOIN augment_slot_types t ON t.id=s.slot_id WHERE i.name=?1 ORDER BY s.sort_order LIMIT 1",
        [&item_name], |row| row.get(0),
    ).unwrap();
    assert_eq!(label, original_label);
    assert_foreign_keys(&ours);
}

pub(super) fn crafting_reference_database() -> Connection {
    let db = ordinary_fixture_database("");
    db.execute_batch("INSERT INTO crafting_systems (id,slug,name,page) VALUES (-1,'test-system','Test system','Test'),(-2,'other-system','Other system','Other');
        INSERT INTO crafting_recipe_groups (id,system_id,name,sort_order) VALUES (-1,-1,'Test recipe group',0),(-2,-2,'Test recipe group',0);
        INSERT INTO crafting_recipes (id,system_id,recipe_group_id,tier,option,sort_order) VALUES (-1,-1,-1,'any','Test recipe',0);
        INSERT INTO socket_option_sets (id,slug,name,slot_id) SELECT -1,'test-set','Test set',id FROM augment_slot_types LIMIT 1;
        INSERT INTO socket_option_sets (id,slug,name,slot_id) SELECT -2,'other-set','Other set',slot_id FROM socket_option_sets WHERE id=-1;
        INSERT INTO socket_options (id,set_id,option_order,name) VALUES (-1,-1,0,'Choice'),(-2,-2,0,'Choice');").unwrap();
    db
}

#[test]
fn a_recipe_keeps_its_recipe_group_when_only_the_recipe_array_changes() {
    let previous = crafting_reference_database();
    let new = crafting_reference_database();
    let mut ours = crafting_reference_database();
    new.execute("UPDATE crafting_recipes SET note='Changed recipe' WHERE id=-1", []).unwrap();
    ours.execute_batch("PRAGMA foreign_keys=OFF; UPDATE crafting_recipe_groups SET id=-20 WHERE id=-1; UPDATE crafting_recipes SET recipe_group_id=-20 WHERE recipe_group_id=-1; PRAGMA foreign_keys=ON;").unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    let recipe: (i64, String) = ours
        .query_row("SELECT recipe_group_id,note FROM crafting_recipes WHERE system_id=-1", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(recipe, (-20, "Changed recipe".into()));
    assert_foreign_keys(&ours);
}

fn upgrade_links_by_name(db: &Connection) -> Vec<Vec<Vec<String>>> {
    let mut identities = super::IdentityIndex::from_db(db).unwrap();
    ["crafting_recipe_upgrades", "crafting_recipe_upgrade_options"]
        .into_iter()
        .map(|table| {
            let rows = identities.normalized_rows(db, table).unwrap();
            assert!(!rows.is_empty(), "{table}");
            rows
        })
        .collect()
}

#[test]
fn an_upgrade_survives_an_unrelated_option_change() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database(
        "UPDATE socket_options SET description='Changed other choice' WHERE name='+8 Wisdom'",
    );
    let mut ours = ordinary_fixture_database("");
    let expected = upgrade_links_by_name(&ours);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(outcome.unplaced_socket_links.is_empty());
    assert_eq!(
        ours.query_row("SELECT description FROM socket_options WHERE name='+8 Wisdom'", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "Changed other choice"
    );
    assert_eq!(upgrade_links_by_name(&ours), expected);
    assert_foreign_keys(&ours);
}

#[test]
fn an_upgrade_follows_its_recipe_when_the_recipe_array_is_replaced() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("INSERT INTO crafting_recipe_ingredients(recipe_id,ingredient_id,quantity,sort_order) SELECT recipe.id,ingredient.id,3,0 FROM crafting_recipes recipe,crafting_ingredients ingredient WHERE recipe.option='Choose Constitution' AND ingredient.name='Thread of Fate'");
    let mut ours = ordinary_fixture_database("");
    let before_id: i64 = ours
        .query_row("SELECT id FROM crafting_recipes WHERE option='Choose Constitution'", [], |row| row.get(0))
        .unwrap();
    ours.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
    for table in ["crafting_recipe_upgrade_options", "crafting_recipe_upgrades"] {
        ours.execute(&format!("UPDATE {table} SET recipe_id=900000 WHERE recipe_id=?1"), [before_id]).unwrap();
    }
    ours.execute("UPDATE crafting_recipes SET id=900000 WHERE id=?1", [before_id]).unwrap();
    ours.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    assert_foreign_keys(&ours);
    let expected = upgrade_links_by_name(&ours);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    assert!(outcome.unplaced_socket_links.is_empty());
    assert_eq!(outcome.applied["crafting_systems"].arrays_replaced, 1);
    assert_eq!(ours.query_row("SELECT ingredient.name,line.quantity FROM crafting_recipe_ingredients line JOIN crafting_recipes recipe ON recipe.id=line.recipe_id JOIN crafting_ingredients ingredient ON ingredient.id=line.ingredient_id WHERE recipe.option='Choose Constitution'", [], |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?))).unwrap(), ("Thread of Fate".into(),3));
    assert_ne!(
        ours.query_row("SELECT id FROM crafting_recipes WHERE option='Choose Constitution'", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        900000
    );
    assert_eq!(upgrade_links_by_name(&ours), expected);
    assert_foreign_keys(&ours);
}

#[test]
fn an_upgrade_whose_recipe_changed_is_reported_unplaced() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database(
        "UPDATE crafting_recipes SET note='Changed recipe' WHERE option='Choose Constitution'",
    );
    let mut ours = ordinary_fixture_database("");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert_eq!(
        ours.query_row("SELECT note FROM crafting_recipes WHERE option='Choose Constitution'", [], |row| row
            .get::<_, String>(0))
            .unwrap(),
        "Changed recipe"
    );
    assert_eq!(outcome.unplaced_socket_links.len(), 1);
    let refused = &outcome.unplaced_socket_links[0];
    assert_eq!(refused.owner_table, "crafting_systems");
    for text in [
        "recipe \"Choose Constitution\"; item \"Celestial Emerald Ring\"; option \"+8 Constitution\": no such socketed recipe",
        "item offers: \"+8 Constitution\", \"+8 Strength\", \"+8 Wisdom\"",
    ] {
        assert!(refused.detail.contains(text), "{}", refused.detail);
    }
    let recipes = ours.prepare("SELECT recipe.option FROM crafting_recipe_upgrades upgrade JOIN crafting_recipes recipe ON recipe.id=upgrade.recipe_id ORDER BY recipe.option").unwrap().query_map([], |row| row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(recipes, ["Fabricator's Ingenuity"]);
    let reasons = ours.prepare("SELECT choice.name FROM item_option_no_recipe_reasons reason JOIN socket_options choice ON choice.id=reason.option_id ORDER BY choice.name").unwrap().query_map([], |row| row.get::<_,String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(reasons, ["+8 Strength", "+8 Wisdom", "Purple Augment Slot"]);
    assert_foreign_keys(&ours);
}

#[test]
fn a_kept_recipe_follows_its_replaced_recipe_group_by_identity() {
    let previous = crafting_reference_database();
    let new = crafting_reference_database();
    let mut ours = crafting_reference_database();
    new.execute("UPDATE crafting_recipe_groups SET is_random=1 WHERE id=-1", []).unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(ours
        .query_row(
            "SELECT s.is_random FROM crafting_recipes r JOIN crafting_recipe_groups s ON s.id=r.recipe_group_id WHERE r.id=-1",
            [],
            |row| row.get::<_, bool>(0)
        )
        .unwrap());
    assert_foreign_keys(&ours);
}

#[test]
fn removing_a_recipe_group_referenced_by_a_kept_recipe_is_declined() {
    let previous = crafting_reference_database();
    let new = crafting_reference_database();
    let mut ours = crafting_reference_database();
    for db in [&previous, &new] {
        db.execute("UPDATE crafting_recipes SET recipe_group_id=NULL WHERE id=-1", []).unwrap();
    }
    new.execute("DELETE FROM crafting_recipe_groups WHERE id=-1", []).unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.declined_removals.iter().any(|row| row.table == "crafting_recipe_groups"
        && matches!(&row.reason,RemovalDeclineReason::ReferencedBy(name) if name.contains("Test recipe"))));
    assert_foreign_keys(&ours);
}

#[test]
fn declining_one_recipe_group_removal_preserves_its_whole_array() {
    let previous = crafting_reference_database();
    let new = crafting_reference_database();
    let mut ours = crafting_reference_database();
    for db in [&previous, &new, &ours] {
        db.execute(
            "INSERT INTO crafting_recipe_groups (id,system_id,name,sort_order) VALUES (-3,-1,'Z other recipe group',1)",
            [],
        )
        .unwrap();
    }
    for db in [&previous, &new] {
        db.execute("UPDATE crafting_recipes SET recipe_group_id=NULL WHERE id=-1", []).unwrap();
    }
    new.execute("DELETE FROM crafting_recipe_groups WHERE system_id=-1", []).unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(!outcome.declined_removals.is_empty());
    assert_eq!(
        ours.query_row("SELECT COUNT(*) FROM crafting_recipe_groups WHERE system_id=-1", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_foreign_keys(&ours);
}

#[test]
fn a_reason_is_reported_instead_of_moving_to_another_socket_of_its_item() {
    let second_socket = "INSERT INTO item_augment_slots(item_id,sort_order,slot_id,option_set_id)
         SELECT item.id,2,choices.slot_id,choices.id FROM items item,socket_option_sets choices
         WHERE item.name='Celestial Emerald Ring' AND choices.name='Fabricator''s Gauntlets';";
    let previous = ordinary_fixture_database(second_socket);
    let mut ours = ordinary_fixture_database(second_socket);
    let new = ordinary_fixture_database(&format!(
        "{second_socket}
         DELETE FROM item_option_no_recipe_reasons;
         UPDATE socket_options SET name='Renamed' WHERE name='+8 Wisdom';
         INSERT INTO socket_options(set_id,option_order,name)
         SELECT id,1,'+8 Wisdom' FROM socket_option_sets WHERE name='Fabricator''s Gauntlets';"
    ));
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    let refused = outcome.unplaced_socket_links.iter().map(|link| link.detail.as_str()).collect::<Vec<_>>();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(
        refused[0].contains("option \"+8 Wisdom\"")
            && refused[0].ends_with("option \"+8 Wisdom\" belongs to a different socket, [[socket]] 3"),
        "{refused:?}"
    );
    assert_foreign_keys(&ours);
}

#[test]
fn removing_a_linked_set_reports_the_unplaced_upgrade() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("DELETE FROM item_option_no_recipe_reasons; DELETE FROM crafting_recipe_upgrade_options WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); DELETE FROM crafting_recipe_upgrades WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); UPDATE item_augment_slots SET option_set_id=NULL WHERE item_id=(SELECT id FROM items WHERE name='Celestial Emerald Ring'); DELETE FROM requirements WHERE owner_kind='modifier' AND owner_id IN (SELECT m.id FROM modifiers m JOIN socket_options o ON m.source_kind='socket_option' AND m.source_id=o.id JOIN socket_option_sets s ON s.id=o.set_id WHERE s.name='Celestial Emerald Ring'); DELETE FROM modifiers WHERE source_kind='socket_option' AND source_id IN (SELECT o.id FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id WHERE s.name='Celestial Emerald Ring'); DELETE FROM socket_option_sets WHERE name='Celestial Emerald Ring'");
    let mut ours = ordinary_fixture_database("");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.declined_removals.is_empty(), "{:?}", outcome.declined_removals);
    assert_eq!(outcome.unplaced_socket_links.len(), 3);
    assert_eq!(
        ours.query_row("SELECT COUNT(*) FROM socket_option_sets WHERE name='Celestial Emerald Ring'", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_foreign_keys(&ours);
}

#[test]
fn unlocks_of_a_station_and_a_recipe_with_one_id_number_merge_as_separate_arrays() {
    let build_side = || {
        let db = fixture_database();
        db.execute_batch("INSERT INTO crafting_stations (id,slug,name,kind,sort_order) VALUES (-1,'test-station','Test station','interface',0);
            INSERT INTO crafting_systems (id,slug,name,page) VALUES (-1,'test-system','Test system','Test');
            INSERT INTO crafting_recipes (id,system_id,tier,option,sort_order) VALUES (-1,-1,'any','Test recipe',100);
            INSERT INTO crafting_unlocks (station_id,sort_order,kind,text) VALUES (-1,0,'other','Station gate');
            INSERT INTO crafting_unlocks (recipe_id,sort_order,kind,text) VALUES (-1,0,'other','Recipe gate');").unwrap();
        db
    };
    let previous = build_side();
    let new = build_side();
    let mut ours = build_side();
    new.execute("UPDATE crafting_unlocks SET text='Changed station gate' WHERE station_id=-1", []).unwrap();
    ours.execute("UPDATE crafting_unlocks SET text='Changed recipe gate' WHERE recipe_id=-1", []).unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    let gates = ours
        .prepare("SELECT text FROM crafting_unlocks ORDER BY text")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(gates, ["Changed recipe gate", "Changed station gate"]);
    assert_foreign_keys(&ours);
}

pub(super) fn ordinary_fixture_database(sql: &str) -> Connection {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut original = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(&root.join("data"), &mut original).unwrap();
    original.execute_batch(sql).unwrap();
    rebuilt_ordinary_database(&original)
}

fn rebuilt_ordinary_database(original: &Connection) -> Connection {
    let root = std::env::temp_dir().join(format!("ddo-merge-{}-{:?}", std::process::id(), std::thread::current().id()));
    crate::tree::export_database(original, &root).unwrap();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles");
    crate::icons::export_icons(&fixtures, &root.join("icons")).unwrap();
    std::fs::create_dir_all(root.join("icons/ui")).unwrap();
    std::fs::copy(
        crate::input_paths::input_file(&root, "icons/feats/PowerAttack.png"),
        root.join("icons/ui/Unknown.png"),
    )
    .unwrap();
    let completion = crate::icons::complete_referenced_icons(&root).unwrap();
    assert!(completion.unresolved_case_aliases.is_empty());
    for missing in completion.missing_icons {
        let destination = root.join("icons").join(missing);
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::copy(crate::input_paths::input_file(&root, "icons/ui/Unknown.png"), destination).unwrap();
    }
    crate::icons::place_enhancement_icons_beside_trees(&root).unwrap();
    let mut rebuilt = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(&root, &mut rebuilt).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    rebuilt
}

#[test]
fn merge_columns_preserves_ours_and_accepts_unedited_fields() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancements SET cost_per_rank = '[1]', description = 'His description' WHERE internal_name = 'SDDefenseBoost'");
    let mut ours =
        edited_database("UPDATE enhancements SET cost_per_rank = '[3]' WHERE internal_name = 'SDDefenseBoost'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.conflicts.len(), 1);
    assert_eq!(outcome.conflicts[0].subject, ConflictSubject::Column("cost_per_rank".into()));
    assert_eq!(outcome.conflicts[0].previous, "\"[2]\"");
    assert_eq!(outcome.conflicts[0].new, "\"[1]\"");
    assert_eq!(outcome.conflicts[0].ours, "\"[3]\"");
    let fields: (String, String) = ours
        .query_row(
            "SELECT cost_per_rank, description FROM enhancements WHERE internal_name = 'SDDefenseBoost'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(fields, ("[3]".into(), "His description".into()));
    assert_foreign_keys(&ours);
}

#[test]
fn merge_of_identical_changes_has_no_conflict() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancements SET cost_per_rank = '[1]' WHERE internal_name = 'SDDefenseBoost'");
    let mut ours =
        edited_database("UPDATE enhancements SET cost_per_rank = '[1]' WHERE internal_name = 'SDDefenseBoost'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(outcome.applied.values().all(|counts| counts.changed == 0));
    assert!(database_delta(&ours, &new).unwrap().is_empty());
}

#[test]
fn both_added_entities_report_absent_previous_and_keep_our_arrays() {
    let previous = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let new = fixture_database();
    let mut ours = edited_database("UPDATE feats SET description = 'Our addition' WHERE name = 'Alertness'; DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness')");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome
        .conflicts
        .iter()
        .any(|conflict| conflict.subject == ConflictSubject::Column("description".into())
            && conflict.previous == "absent"));
    assert!(outcome
        .conflicts
        .iter()
        .any(|conflict| conflict.subject == ConflictSubject::Array("modifier") && conflict.previous == "absent"));
    assert!(outcome.inserted.is_empty());
}

#[test]
fn merge_inserts_translate_references_and_pass_the_foreign_key_check() {
    let new = fixture_database();
    let previous = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let mut ours = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.inserted.len(), 1);
    assert!(outcome.conflicts.is_empty());
    assert!(database_delta(&ours, &new).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn merge_lists_changes_to_entities_missing_in_ours() {
    let previous = fixture_database();
    let new = edited_database("UPDATE feats SET description = 'His description' WHERE name = 'Alertness'");
    let mut ours = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.absent_in_ours.len(), 1);
    assert!(outcome.inserted.is_empty());
}

#[test]
fn removal_already_absent_in_ours_takes_no_action() {
    let previous = fixture_database();
    let new = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let mut ours = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.absent_in_ours.is_empty());
    assert!(outcome.applied.is_empty());
    assert!(outcome.conflicts.is_empty());
    assert!(outcome.declined_removals.is_empty());
}

#[test]
fn arrays_merge_as_one_unit() {
    let previous = fixture_database();
    let new = edited_database("UPDATE dcs SET description = 'His check' WHERE icon = 'Knock'");
    let mut unchanged = fixture_database();
    let outcome = merge_delta_into(&mut unchanged, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(database_delta(&unchanged, &new).unwrap().is_empty());
    let mut ours = edited_database("UPDATE dcs SET description = 'Our check' WHERE icon = 'Knock'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.conflicts.len(), 1);
    assert_eq!(outcome.conflicts[0].subject, ConflictSubject::Array("dc"));
    assert!(outcome.conflicts[0].ours.contains("Our check"));
}

#[test]
fn set_options_merge_as_one_array() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database(
        "UPDATE socket_options SET description = 'His socket choice' WHERE id = (SELECT min(id) FROM socket_options)",
    );
    let mut ours = ordinary_fixture_database("");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(database_delta(&ours, &new).unwrap().is_empty());
    assert_foreign_keys(&ours);
    let mut ours = ordinary_fixture_database(
        "UPDATE socket_options SET description = 'Our socket choice' WHERE id = (SELECT min(id) FROM socket_options)",
    );
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.conflicts.len(), 1);
    assert_eq!(outcome.conflicts[0].subject, ConflictSubject::Array("option"));
    assert!(outcome.conflicts[0].ours.contains("Our socket choice"));
    assert_foreign_keys(&ours);
}

#[test]
fn removal_is_declined_when_ours_edited_it() {
    let previous = fixture_database();
    let new = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let mut ours = edited_database("UPDATE feats SET description = 'Our description' WHERE name = 'Alertness'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(outcome.declined_removals.len(), 1);
    assert_eq!(outcome.declined_removals[0].reason, RemovalDeclineReason::EditedByUs);
}

#[test]
fn annotated_removal_is_declined() {
    let previous = fixture_database();
    let new = edited_database("DELETE FROM modifiers WHERE source_kind = 'feat' AND source_id IN (SELECT id FROM feats WHERE name = 'Alertness'); DELETE FROM feats WHERE name = 'Alertness'");
    let mut ours = edited_database("INSERT INTO citations (owner_kind, owner_id, field, url, read) SELECT 'feats', id, 'description', 'https://ddowiki.com/page/Alertness', '2026-10-17' FROM feats WHERE name = 'Alertness'");
    let annotated = annotated_entities(&ours).unwrap();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &annotated).unwrap();
    assert_eq!(outcome.declined_removals.len(), 1);
    assert_eq!(outcome.declined_removals[0].reason, RemovalDeclineReason::Annotated);
}

#[test]
fn removal_is_declined_when_a_surviving_row_references_it() {
    let previous = fixture_database();
    let new = edited_database("DELETE FROM quests; DELETE FROM patrons");
    let mut ours =
        edited_database("UPDATE quests SET flagging = 'Our research' WHERE id = (SELECT min(id) FROM quests)");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome
        .declined_removals
        .iter()
        .any(|removal| removal.table == "patrons" && matches!(removal.reason, RemovalDeclineReason::ReferencedBy(_))));
    assert!(outcome
        .declined_removals
        .iter()
        .any(|removal| removal.table == "quests" && removal.reason == RemovalDeclineReason::EditedByUs));
    assert_foreign_keys(&ours);
    rederive_data_build_tables(&ours).unwrap();
    assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
}

#[test]
fn references_replaced_by_his_change_do_not_protect_a_removal() {
    let previous = fixture_database();
    let new = edited_database("UPDATE quests SET patron_id = NULL; DELETE FROM patrons");
    let mut ours = fixture_database();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.declined_removals.is_empty());
    assert!(database_delta(&ours, &new).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn owned_entities_and_their_arrays_follow_a_declined_owner_removal() {
    let previous = fixture_database();
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
    let root =
        std::env::temp_dir().join(format!("ddo-remove-tree-{}-{:?}", std::process::id(), std::thread::current().id()));
    crate::tree::export_ddobuilder_tree(&previous, &source, &root).unwrap();
    std::fs::remove_dir_all(root.join("characters/enhancements/bombardier")).unwrap();
    let mut new = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(&root, &mut new).unwrap();
    std::fs::remove_dir_all(root).unwrap();
    let mut ours = fixture_database();
    let tree_id: i64 =
        ours.query_row("SELECT id FROM enhancement_trees WHERE name = 'Bombardier'", [], |row| row.get(0)).unwrap();
    let annotated = BTreeSet::from([("enhancement_trees".into(), tree_id)]);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &annotated).unwrap();
    assert!(
        outcome
            .declined_removals
            .iter()
            .any(|removal| removal.table == "enhancements"
                && matches!(removal.reason, RemovalDeclineReason::OwnerKept(_)))
    );
    assert!(outcome.declined_removals.iter().any(|removal| removal.table == "enhancement_selections"
        && matches!(removal.reason, RemovalDeclineReason::OwnerKept(_))));
    assert!(database_delta(&previous, &ours).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn unreferenced_removal_clears_derived_rows_before_foreign_key_check() {
    let previous = fixture_database();
    let new = edited_database("DELETE FROM bonus_type_aliases WHERE bonus_type_id IN (SELECT id FROM bonus_types WHERE name = 'Psionic'); DELETE FROM bonus_types WHERE name = 'Psionic'");
    let mut ours = fixture_database();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.declined_removals.is_empty());
    assert!(outcome.deleted.iter().any(|entity| entity.table == "bonus_types"));
    for (table, rule) in TABLE_MERGES {
        if matches!(rule, TableMerge::Rederived) {
            let count: i64 = ours.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap();
            assert_eq!(count, 0, "{table}");
        }
    }
    assert_foreign_keys(&ours);
    rederive_data_build_tables(&ours).unwrap();
    assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn dangling_reference_stops_the_merge() {
    let previous = edited_database("UPDATE quests SET patron_id = NULL");
    let new = fixture_database();
    let mut ours = edited_database("UPDATE quests SET patron_id = NULL; DELETE FROM patrons");
    let before = crate::database_tables::table_rows(&ours, "entity_identity").unwrap();
    let error = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap_err();
    let message = error.to_string();
    let dangling: usize = new
        .query_row("SELECT count(*) FROM quests WHERE patron_id IS NOT NULL", [], |row| row.get::<_, i64>(0))
        .unwrap()
        .try_into()
        .unwrap();
    assert!(dangling > 1);
    assert_eq!(
        message.lines().filter(|line| line.contains("which the data files no longer have")).count(),
        dangling,
        "{message}"
    );
    assert!(database_delta(&ours, &edited_database("UPDATE quests SET patron_id = NULL; DELETE FROM patrons"))
        .unwrap()
        .is_empty());
    assert_eq!(before, crate::database_tables::table_rows(&ours, "entity_identity").unwrap());
    assert!(ours.pragma_query_value(None, "foreign_keys", |row| row.get::<_, bool>(0)).unwrap());
    assert!(ours.is_autocommit());
}

#[test]
fn renamed_annotated_selection_survives_beside_the_addition() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancement_selections SET name = 'SLA: Vial Smash Acid', slug = 'bomspellvialselection-sla-vial-smash-acid' WHERE slug = 'bomspellvialselection-sla-vial-of-acid'");
    let mut ours = edited_database("INSERT INTO corrections (kind, name, qualifier, field, from_value, to_value, reason, source, read) SELECT 'enhancement', e.name, 'selection \"SLA: Vial of Acid\"', 'description', '\"Upstream prose\"', json_quote(s.description), 'Wiki research', 'https://ddowiki.com/page/Bombardier', '2026-10-17' FROM enhancement_selections s JOIN enhancements e ON e.id = s.enhancement_id WHERE s.slug = 'bomspellvialselection-sla-vial-of-acid'");
    let annotated = annotated_entities(&ours).unwrap();
    let old_id: i64 = ours
        .query_row(
            "SELECT id FROM enhancement_selections WHERE slug = 'bomspellvialselection-sla-vial-of-acid'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(annotated.contains(&("enhancement_selections".into(), old_id)));
    let outcome = merge_delta_into(&mut ours, &previous, &new, &annotated).unwrap();
    assert!(outcome
        .declined_removals
        .iter()
        .any(|removal| removal.ours_id == old_id && removal.table == "enhancement_selections"));
    assert!(outcome.inserted.iter().any(|(table, _)| table == "enhancement_selections"));
    assert!(outcome.declined_removals.iter().any(|removal| removal.ours_id == old_id && removal.position_renumbered));
    let selections = ours.prepare("SELECT name, sort_order FROM enhancement_selections WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection') ORDER BY sort_order").unwrap().query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(selections.iter().map(|(_, position)| *position).collect::<Vec<_>>(), (0..6).collect::<Vec<_>>());
    assert_eq!(selections[1].0, "SLA: Vial Smash Acid");
    assert_eq!(selections[2].0, "SLA: Vial of Acid");
    rederive_data_build_tables(&ours).unwrap();
    assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn selection_reordering_takes_his_order_without_unique_position_collisions() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection'); UPDATE enhancement_selections SET sort_order = sort_order + 5 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')");
    let mut ours = fixture_database();
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    assert!(database_delta(&ours, &new).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

fn selection_names(db: &Connection) -> Vec<String> {
    db.prepare("SELECT name FROM enhancement_selections WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection') ORDER BY sort_order")
        .unwrap().query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
}

fn ordered_selection_database(names: &[&str]) -> Connection {
    let original = fixture_database();
    let selections = original
        .prepare("SELECT id, name FROM enhancement_selections WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')")
        .unwrap().query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))
        .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    original.execute("UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')", []).unwrap();
    for (id, name) in selections {
        if let Some(position) = names.iter().position(|expected| *expected == name) {
            original
                .execute(
                    "UPDATE enhancement_selections SET sort_order = ?1 WHERE id = ?2",
                    (i64::try_from(position).unwrap(), id),
                )
                .unwrap();
        } else {
            original
                .execute("DELETE FROM modifiers WHERE source_kind = 'enhancement_selection' AND source_id = ?1", [id])
                .unwrap();
            original.execute("DELETE FROM enhancement_selections WHERE id = ?1", [id]).unwrap();
        }
    }
    let rebuilt = rebuilt_database(&original);
    assert_eq!(selection_names(&rebuilt), names);
    rebuilt
}

#[test]
fn selection_rename_preserves_our_unrelated_reordering() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancement_selections SET name = 'SLA: Vial Smash Acid', slug = 'bomspellvialselection-sla-vial-smash-acid' WHERE slug = 'bomspellvialselection-sla-vial-of-acid'");
    let mut ours = edited_database("UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection'); UPDATE enhancement_selections SET sort_order = CASE sort_order WHEN -1 THEN 4 WHEN -5 THEN 0 ELSE -sort_order - 1 END WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')");
    let mut expected = selection_names(&ours);
    expected.remove(1);
    expected.push("SLA: Vial Smash Acid".into());
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(selection_names(&ours), expected);
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
}

#[test]
fn selection_two_sided_reordering_keeps_ours_with_one_order_conflict() {
    let previous = fixture_database();
    let new = edited_database("UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection'); UPDATE enhancement_selections SET sort_order = CASE sort_order WHEN -1 THEN 2 WHEN -3 THEN 0 ELSE -sort_order - 1 END WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')");
    let mut ours = edited_database("UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection'); UPDATE enhancement_selections SET sort_order = CASE sort_order WHEN -1 THEN 4 WHEN -5 THEN 0 ELSE -sort_order - 1 END WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')");
    let expected = selection_names(&ours);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(selection_names(&ours), expected);
    assert_eq!(outcome.conflicts.len(), 1);
    assert_eq!(outcome.conflicts[0].identity, "enhancements/bomspellvialselection");
}

#[test]
fn selection_addition_follows_his_neighbour_without_losing_our_order() {
    let previous = edited_database("DELETE FROM modifiers WHERE source_kind = 'enhancement_selection' AND source_id = (SELECT id FROM enhancement_selections WHERE slug = 'bomspellvialselection-sla-vial-of-acid'); DELETE FROM enhancement_selections WHERE slug = 'bomspellvialselection-sla-vial-of-acid'");
    let new = fixture_database();
    let mut ours = edited_database("DELETE FROM modifiers WHERE source_kind = 'enhancement_selection' AND source_id = (SELECT id FROM enhancement_selections WHERE slug = 'bomspellvialselection-sla-vial-of-acid'); DELETE FROM enhancement_selections WHERE slug = 'bomspellvialselection-sla-vial-of-acid'; UPDATE enhancement_selections SET sort_order = -sort_order - 1 WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection'); UPDATE enhancement_selections SET sort_order = CASE sort_order WHEN -1 THEN 4 WHEN -5 THEN 0 ELSE -sort_order - 1 END WHERE enhancement_id = (SELECT id FROM enhancements WHERE internal_name = 'BomSpellVialSelection')");
    let mut expected = selection_names(&ours);
    expected.push("SLA: Vial of Acid".into());
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(selection_names(&ours), expected);
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
}

#[test]
fn selection_head_addition_precedes_his_following_neighbour_in_our_order() {
    let previous = ordered_selection_database(&[
        "SLA: Vial of Acid",
        "SLA: Vial of Flame",
        "SLA: Vial of Frost",
        "SLA: Vial of Sparks",
    ]);
    let new = fixture_database();
    let mut ours = ordered_selection_database(&[
        "SLA: Vial of Sparks",
        "SLA: Vial of Acid",
        "SLA: Vial of Flame",
        "SLA: Vial of Frost",
    ]);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert_eq!(
        selection_names(&ours),
        ["SLA: Vial of Sparks", "SLA: Venom Vial", "SLA: Vial of Acid", "SLA: Vial of Flame", "SLA: Vial of Frost",]
    );
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    rederive_data_build_tables(&ours).unwrap();
    assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
    assert_foreign_keys(&ours);
}

#[test]
fn selection_addition_skips_his_deleted_neighbours_in_our_order() {
    for (previous_names, local_names, expected) in [
        (
            vec!["SLA: Venom Vial", "SLA: Vial of Acid", "SLA: Vial of Flame", "SLA: Vial of Sparks"],
            vec!["SLA: Vial of Acid", "SLA: Venom Vial", "SLA: Vial of Sparks"],
            vec!["SLA: Vial of Acid", "SLA: Vial of Frost", "SLA: Venom Vial", "SLA: Vial of Sparks"],
        ),
        (
            vec!["SLA: Venom Vial", "SLA: Vial of Flame", "SLA: Vial of Frost", "SLA: Vial of Sparks"],
            vec!["SLA: Vial of Sparks", "SLA: Vial of Flame", "SLA: Vial of Frost"],
            vec!["SLA: Vial of Sparks", "SLA: Vial of Acid", "SLA: Vial of Flame", "SLA: Vial of Frost"],
        ),
    ] {
        let previous = ordered_selection_database(&previous_names);
        let new = fixture_database();
        let mut ours = ordered_selection_database(&local_names);
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        assert_eq!(selection_names(&ours), expected);
        assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
        rederive_data_build_tables(&ours).unwrap();
        assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
        assert_foreign_keys(&ours);
    }
}

#[test]
fn selection_position_shifts_do_not_decline_his_removal() {
    for local_names in [
        vec!["SLA: Vial of Sparks", "SLA: Venom Vial", "SLA: Vial of Acid", "SLA: Vial of Flame", "SLA: Vial of Frost"],
        vec!["SLA: Venom Vial", "SLA: Vial of Flame", "SLA: Vial of Frost", "SLA: Vial of Sparks"],
    ] {
        let previous = fixture_database();
        let new = ordered_selection_database(&[
            "SLA: Venom Vial",
            "SLA: Vial of Acid",
            "SLA: Vial of Flame",
            "SLA: Vial of Sparks",
        ]);
        let mut ours = ordered_selection_database(&local_names);
        let expected = local_names.into_iter().filter(|name| *name != "SLA: Vial of Frost").collect::<Vec<_>>();
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        assert!(outcome.declined_removals.is_empty(), "{:?}", outcome.declined_removals);
        assert_eq!(outcome.applied["enhancement_selections"].removed, 1);
        assert_eq!(selection_names(&ours), expected);
        assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
        rederive_data_build_tables(&ours).unwrap();
        assert!(database_delta(&ours, &rebuilt_database(&ours)).unwrap().is_empty());
        assert_foreign_keys(&ours);
    }
}

#[test]
fn answered_amounts_survive_a_correction_first_applied_in_the_new_build() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let scratch = tempfile::tempdir().unwrap();
    for entry in walkdir::WalkDir::new(root.join("data"))
        .into_iter()
        .map(Result::unwrap)
        .filter(|entry| entry.file_type().is_file())
    {
        let path = scratch.path().join(entry.path().strip_prefix(root.join("data")).unwrap());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(entry.path(), path).unwrap();
    }
    let path = crate::input_paths::input_file(scratch.path(), "packs/unsourced/gear/ship-kickers.toml");
    let item = std::fs::read_to_string(&path).unwrap().replace("value = 3", "value = 4");
    std::fs::write(
        path,
        item + r#"
[[ddobuilder_correction]]
kind = "item_effect"
field = "value"
qualifier = 'effect "Riposte"'
upstream = 3
reason = "Reviewed Riposte."
in_game = true
read = "2026-11-11"

[[ddobuilder_correction.answered_amount]]
buff = "Riposte"
effect = "Value1"
amount = "3"
"#,
    )
    .unwrap();
    let mut ours = Connection::open_in_memory().unwrap();
    crate::tree::build_from_data(scratch.path(), &mut ours).unwrap();
    let mut corrections = crate::corrections::Corrections::from_database(&ours).unwrap();
    corrections.entries.retain(|c| c.name == "Ship Kickers");
    let build = |changes: &crate::corrections::Corrections| {
        let mut db = Connection::open_in_memory().unwrap();
        let version =
            ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() };
        crate::build::build_database(
            crate::groupings::fixture_groupings(),
            &root.join("DataFiles"),
            &Default::default(),
            changes,
            &mut db,
            &version,
        )
        .unwrap();
        db
    };
    let previous = build(&Default::default());
    let new = build(&corrections);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty(), "{:?}", outcome.conflicts);
    for db in [&ours, &new] {
        let buff: String = db.query_row("SELECT json_extract(answered_amounts,'$[0].buff') FROM corrections WHERE name='Ship Kickers' AND field='value'", [], |row| row.get(0)).unwrap();
        assert_eq!(buff, "Riposte");
    }
}

#[test]
fn merge_preserves_correction_notes_removed_upstream() {
    let previous = ordinary_fixture_database("INSERT INTO corrections (kind, name, field, from_value, to_value, reason, source, read) SELECT 'feat', name, 'description', '\"Upstream prose\"', json_quote(description), 'Wiki research', 'https://ddowiki.com/page/Power_Attack', '2026-10-17' FROM feats WHERE name = 'Power Attack'");
    let new = ordinary_fixture_database("");
    let mut ours = ordinary_fixture_database("INSERT INTO corrections (kind, name, field, from_value, to_value, reason, source, read) SELECT 'feat', name, 'description', '\"Upstream prose\"', json_quote(description), 'Wiki research', 'https://ddowiki.com/page/Power_Attack', '2026-10-17' FROM feats WHERE name = 'Power Attack'");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(!outcome.kept_corrections.is_empty());
    assert!(database_delta(&previous, &ours).unwrap().is_empty());
}

#[test]
fn superseded_wiki_row_takes_his_columns_and_keeps_our_citation() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("UPDATE items SET description = 'His newly supplied description', provenance = 'maetrim' WHERE name = 'Battle Axe of the Oozing Hunger'");
    let mut ours = ordinary_fixture_database("");
    let axe_citations = |db: &Connection| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM citations WHERE owner_kind = 'items' AND owner_id = (SELECT id FROM items WHERE name = 'Battle Axe of the Oozing Hunger')",
            [],
            |row| row.get(0),
        )
        .unwrap()
    };
    let citations_before = axe_citations(&ours);
    assert!(citations_before > 0);
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    rederive_data_build_tables(&ours).unwrap();
    let rebuilt = rebuilt_ordinary_database(&ours);
    let (description, provenance): (String, String) = rebuilt
        .query_row(
            "SELECT description, provenance FROM items WHERE name = 'Battle Axe of the Oozing Hunger'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(description, "His newly supplied description");
    assert_eq!(provenance, "maetrim");
    assert_eq!(axe_citations(&rebuilt), citations_before);
    assert!(database_delta(&ours, &rebuilt).unwrap().is_empty());
}

#[test]
fn verification_accepts_recomputed_source_provenance() {
    let previous = ordinary_fixture_database("");
    let new = ordinary_fixture_database("UPDATE items SET drop_location = ''");
    let mut ours = ordinary_fixture_database("UPDATE quest_drops SET is_rare = 1 - is_rare");
    let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
    assert!(outcome.conflicts.is_empty());
    rederive_data_build_tables(&ours).unwrap();
    let rebuilt = rebuilt_ordinary_database(&ours);
    let source_provenance = |db: &Connection| {
        db.prepare("SELECT drop_text_segment, source_match FROM quest_drops ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    assert_ne!(source_provenance(&ours), source_provenance(&rebuilt));
    assert!(
        database_delta(&ours, &rebuilt).unwrap().is_empty(),
        "V2 compares authored rows while source provenance is recomputed"
    );
}

#[test]
fn rederivation_is_idempotent_and_preserves_authored_rows() {
    let db = fixture_database();
    let before = TABLE_MERGES
        .iter()
        .map(|(table, _)| ((*table).to_string(), crate::database_tables::table_rows(&db, table).unwrap()))
        .collect::<std::collections::BTreeMap<_, _>>();
    rederive_data_build_tables(&db).unwrap();
    rederive_data_build_tables(&db).unwrap();
    for (table, rows) in before {
        assert_eq!(rows, crate::database_tables::table_rows(&db, &table).unwrap(), "{table}");
    }
}

fn writable_copy(db: &Connection, path: &std::path::Path) -> Connection {
    db.execute("VACUUM INTO ?1", [path.to_str().unwrap()]).unwrap();
    Connection::open(path).unwrap()
}

#[test]
fn merge_read_query_count_does_not_grow_with_rows() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SELECT_COUNT: AtomicUsize = AtomicUsize::new(0);
    fn trace(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(statement, _) = event {
            if statement.sql().trim_start().to_uppercase().starts_with("SELECT") {
                SELECT_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    let mut counts = Vec::new();
    for is_committed in [false, true] {
        let unedited =
            if is_committed { crate::authored_database::read_only_authored_database() } else { fixture_database() };
        let rebuilt_side = |incoming: bool| {
            let scratch = tempfile::tempdir().unwrap();
            let root = scratch.path().join("data");
            if is_committed {
                let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
                for entry in walkdir::WalkDir::new(&source).into_iter().map(Result::unwrap) {
                    if entry.file_type().is_file()
                        && entry.path().extension().is_some_and(|extension| extension == "png")
                    {
                        let destination = root.join(entry.path().strip_prefix(&source).unwrap());
                        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
                        std::fs::copy(entry.path(), destination).unwrap();
                    }
                }
            } else {
                let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
                crate::tree::export_ddobuilder_tree(&unedited, &source, &root).unwrap();
            }
            let original = writable_copy(&unedited, &scratch.path().join("original.db"));
            let columns = crate::database_tables::table_columns(&original, "feats").unwrap();
            let selected = columns
                .iter()
                .map(|column| match column.as_str() {
                    "id" => "-1".to_string(),
                    "name" => if incoming { "'Query count added'" } else { "'Query count removed'" }.into(),
                    "slug" => if incoming { "'query-count-added'" } else { "'query-count-removed'" }.into(),
                    _ => format!("[{column}]"),
                })
                .collect::<Vec<_>>()
                .join(", ");
            original
                .execute(&format!("INSERT INTO feats SELECT {selected} FROM feats WHERE name = 'Alertness'"), [])
                .unwrap();
            if incoming {
                original.execute("UPDATE enhancements SET description = 'A measured column edit' WHERE internal_name = 'SDDefenseBoost'", []).unwrap();
                original.execute("UPDATE modifiers SET amounts = '[7]' WHERE source_kind = 'enhancement' AND source_id IN (SELECT id FROM enhancements WHERE internal_name = 'RavBarbarianPowerAttack')", []).unwrap();
            }
            crate::tree::export_database(&original, &root).unwrap();
            let mut rebuilt = Connection::open_in_memory().unwrap();
            crate::tree::build_from_data(&root, &mut rebuilt).unwrap();
            rebuilt
        };
        let previous = rebuilt_side(false);
        let new = rebuilt_side(true);
        let ours_folder = tempfile::tempdir().unwrap();
        let mut ours = writable_copy(&previous, &ours_folder.path().join("ours.db"));
        new.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        previous.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        ours.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        SELECT_COUNT.store(0, Ordering::SeqCst);
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        assert!(outcome.conflicts.is_empty());
        assert_eq!(outcome.applied["feats"].added, 1);
        assert_eq!(outcome.applied["feats"].removed, 1);
        assert!(outcome.applied["enhancements"].changed >= 1);
        assert!(outcome.applied["enhancements"].arrays_replaced >= 1);
        counts.push(SELECT_COUNT.load(Ordering::SeqCst));
    }
    assert_eq!(counts[0], counts[1]);
    assert_eq!(counts[0], 4 * (1 + TABLE_MERGES.len()) + 8);
}

#[test]
fn unique_positions_follow_entity_or_array_merge_policy() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(ddo_model::ddl()).unwrap();
    for (table, rule) in TABLE_MERGES {
        let mut indexes = db.prepare(&format!("PRAGMA index_list('{table}')")).unwrap();
        let indexes = indexes
            .query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, bool>(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        for (index, is_unique) in indexes {
            if !is_unique {
                continue;
            }
            let mut columns = db.prepare(&format!("PRAGMA index_info('{index}')")).unwrap();
            let columns = columns
                .query_map([], |row| row.get::<_, Option<String>>(2))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            let mut metadata = db.prepare(&format!("PRAGMA table_info('{table}')")).unwrap();
            let scalar_integers = metadata
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, bool>(3)?,
                        row.get::<_, i64>(5)?,
                    ))
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            let mut foreign_keys = db.prepare(&format!("PRAGMA foreign_key_list('{table}')")).unwrap();
            let references = foreign_keys
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<BTreeSet<_>>>()
                .unwrap();
            for position in columns.iter().flatten().filter(|column| {
                !references.contains(*column)
                    && scalar_integers.iter().any(|(name, kind, required, primary)| {
                        name == *column && kind == "INTEGER" && *required && (*primary == 0 || name != "id")
                    })
            }) {
                match rule {
                    TableMerge::SocketLink { .. }
                    | TableMerge::Array { .. }
                    | TableMerge::ArrayOwnedByOneOf { .. }
                    | TableMerge::DatasetArray { .. }
                    | TableMerge::Rederived => {}
                    TableMerge::Entity { owner_column: Some(owner), position_column: Some(declared) } => {
                        assert_eq!(position, declared, "{table} position has no declared group policy");
                        assert!(columns.contains(&Some((*owner).into())), "{table}");
                    }
                    _ => panic!("{table}.{position} has no position merge policy"),
                }
            }
        }
    }
}
