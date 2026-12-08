use fixture::input_file;

mod fixture;

use rusqlite::Connection;

#[test]
fn recipe_items_and_reasons_round_trip_in_authored_order() {
    let db = fixture::database(|root| {
        let system = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        fixture::append_to_file(&system, "\n[[recipe]]\noption='Make rings'\ntier='heroic'\n[[recipe.item]]\nname='Test Cannith Crafted Ring'\n[[recipe.item]]\nname='Second Test Crafted Ring'\n");
    });
    let exported = tempfile::tempdir().unwrap();
    ddo_etl::tree::export_database(&db, exported.path()).unwrap();
    let rebuilt = fixture::database(|root| {
        ddo_etl::tree::export_database(&db, root).unwrap();
    });
    for database in [&db, &rebuilt] {
        let names = database.prepare("SELECT item.name FROM crafting_recipe_items link JOIN crafting_recipes recipe ON recipe.id=link.recipe_id JOIN items item ON item.id=link.item_id WHERE recipe.option='Make rings' ORDER BY link.sort_order").unwrap()
            .query_map([], |row| row.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(names, ["Test Cannith Crafted Ring", "Second Test Crafted Ring"]);
        assert_eq!(database.query_row("SELECT no_recipe_reason FROM crafting_outputs WHERE owner_kind='item' AND owner_id=(SELECT id FROM items WHERE name='Thunder-Forged Orb')", [], |row| row.get::<_, String>(0)).unwrap(), "This orb receives upgrades at the forge.");
    }
    let second_export = tempfile::tempdir().unwrap();
    ddo_etl::tree::export_database(&rebuilt, second_export.path()).unwrap();
    for path in [
        "packs/shared/crafting/test-upgrade-altar/crafting.toml",
        "packs/shared/crafting/thunder-forged/gear/thunder-forged-orb.toml",
    ] {
        assert_eq!(
            std::fs::read(input_file(exported.path(), path)).unwrap(),
            std::fs::read(input_file(second_export.path(), path)).unwrap(),
            "{path}"
        );
    }
}

#[test]
fn recipe_item_references_reject_missing_and_duplicate_outputs() {
    for name in ["Missing crafted ring", "Test Cannith Crafted Ring"] {
        let error = fixture::data_build_error(|root| {
            fixture::append_to_file(input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml"), format!("\n[[recipe]]\noption='Make rings'\ntier='heroic'\n[[recipe.item]]\nname='Test Cannith Crafted Ring'\n[[recipe.item]]\nname='{name}'\n"));
        });
        assert!(error.contains("crafting/test-upgrade-altar/crafting.toml"), "{error}");
        if name.starts_with("Missing") {
            assert!(error.contains(name), "{error}");
        } else {
            assert!(error.contains("UNIQUE constraint failed"), "{error}");
        }
    }
}

#[test]
fn recipe_item_links_have_real_foreign_keys() {
    let db = fixture::database(|_| {});
    db.pragma_update(None, "foreign_keys", true).unwrap();
    let insert = |database: &Connection, recipe, item| {
        database
            .execute("INSERT INTO crafting_recipe_items(recipe_id,item_id,sort_order) VALUES (?1,?2,0)", [recipe, item])
    };
    let recipe: i64 = db.query_row("SELECT MIN(id) FROM crafting_recipes", [], |row| row.get(0)).unwrap();
    let item: i64 = db.query_row("SELECT MIN(id) FROM items", [], |row| row.get(0)).unwrap();
    assert_eq!(insert(&db, recipe, item).unwrap(), 1);
    for (recipe, item) in [(-1, item), (recipe, -1)] {
        assert!(insert(&db, recipe, item).unwrap_err().to_string().contains("FOREIGN KEY constraint failed"));
    }
}

#[test]
fn recipe_reasons_reject_blank_text_and_noncrafting_sources() {
    for (kind, name, reason, expected) in [
        ("crafting_system", "Test Upgrade Altar", " ", "CHECK constraint failed"),
        ("quest", "Redemption", "Receives upgrades here.", "only an item crafting source"),
    ] {
        let error = fixture::data_build_error(|root| {
            std::fs::write(root.join("packs/unsourced/gear/reason-probe.toml"), format!("name='Reason Probe'\nitem_category='Jewelry'\nminimum_level=1\nslot='Ring'\ncitation=[]\n[[source]]\nkind='{kind}'\nname='{name}'\nno_recipe_reason='{reason}'\n")).unwrap();
        });
        assert!(error.contains("reason-probe.toml"), "{error}");
        assert!(error.contains(expected), "expected {expected:?}, got {error:?}");
    }
}

#[test]
fn system_upgrade_reasons_are_rejected_by_name() {
    let error = fixture::data_build_error(|root| {
        let path = input_file(root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("upgrades_items='Upgrades existing equipment.'\n{original}")).unwrap();
    });
    for expected in ["test-upgrade-altar/crafting.toml", "unknown field", "upgrades_items"] {
        assert!(error.contains(expected), "expected {expected:?}, got {error:?}");
    }
}
