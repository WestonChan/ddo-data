use common::input_file;

#[path = "../../crates/ddo-api/tests/common/mod.rs"]
mod common;

use rusqlite::Connection;
use std::path::Path;
use xtask::diff_db::{compare_tables, diff_databases, diff_databases_by_slug, DiffReport};

fn fixture_database(path: &Path) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ddo-etl/tests/fixtures");
    let mut db = rusqlite::Connection::open(path).unwrap();
    ddo_etl::tree::build_from_data(&fixtures.join("data"), &mut db).unwrap();
}

#[test]
fn database_comparison_exposes_no_difference_allowance() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_xtask")).args(["diff-db", "--help"]).output().unwrap();
    assert!(output.status.success());
    let help = String::from_utf8(output.stdout).unwrap();
    for flag in ["--allow-list", "--write-allow-list"] {
        assert!(!help.contains(flag), "retired allowance {flag}: {help}");
    }
    for flag in ["--by-slug", "--against-api"] {
        assert!(help.contains(flag), "missing comparison mode {flag}: {help}");
    }
}

#[test]
fn equal_databases_have_no_table_or_served_response_difference() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();

    let report = diff_databases(&first, &second).unwrap();
    assert!(report.is_equal(), "{report}");
    assert!(report.compared_tables > 80);
    assert!(report.compared_responses > 30);
}

#[test]
fn a_changed_cell_names_its_table() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    Connection::open(&second)
        .unwrap()
        .execute(
            "UPDATE items SET description = 'Edited' WHERE id = (SELECT MIN(id) FROM items WHERE is_legacy = 0)",
            [],
        )
        .unwrap();

    let mut report = DiffReport::default();
    compare_tables(&Connection::open(&first).unwrap(), &Connection::open(&second).unwrap(), &mut report).unwrap();
    assert!(
        report
            .table_differences
            .iter()
            .any(|difference| difference.contains("table items:") && difference.contains("column description:")),
        "{report}"
    );
}

#[test]
fn schema_changes_preserve_shared_column_comparisons() {
    let first = Connection::open_in_memory().unwrap();
    let second = Connection::open_in_memory().unwrap();
    first
        .execute_batch(
            "CREATE TABLE records (id INTEGER, old TEXT, value TEXT); INSERT INTO records VALUES (1,'old','before')",
        )
        .unwrap();
    second
        .execute_batch(
            "CREATE TABLE records (value TEXT, id INTEGER, new TEXT); INSERT INTO records VALUES ('after',1,'new')",
        )
        .unwrap();
    let mut report = DiffReport::default();
    compare_tables(&first, &second, &mut report).unwrap();
    assert!(
        report
            .table_differences
            .iter()
            .any(|line| line.contains("column value:") && line.contains("before") && line.contains("after")),
        "{report}"
    );
    assert!(
        report
            .table_differences
            .iter()
            .any(|line| line.contains("added columns: [\"new\"]") && line.contains("removed columns: [\"old\"]")),
        "{report}"
    );
    second.execute("UPDATE records SET value='before'", []).unwrap();
    let mut report = DiffReport::default();
    compare_tables(&first, &second, &mut report).unwrap();
    assert_eq!(report.table_differences.len(), 1, "{report}");
}

#[test]
fn schema_comparison_without_shared_columns_reports_the_schema() {
    let first = Connection::open_in_memory().unwrap();
    let second = Connection::open_in_memory().unwrap();
    first.execute_batch("CREATE TABLE records (old TEXT); INSERT INTO records VALUES ('before')").unwrap();
    second.execute_batch("CREATE TABLE records (new TEXT)").unwrap();
    let mut report = DiffReport::default();
    compare_tables(&first, &second, &mut report).unwrap();
    assert_eq!(report.compared_tables, 1);
    assert!(
        report
            .table_differences
            .iter()
            .any(|line| line.contains("added columns: [\"new\"]") && line.contains("removed columns: [\"old\"]")),
        "{report}"
    );
}

#[test]
fn a_missing_row_names_its_table() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    Connection::open(&second)
        .unwrap()
        .execute("DELETE FROM bonus_type_aliases WHERE rowid = (SELECT MIN(rowid) FROM bonus_type_aliases)", [])
        .unwrap();

    let mut report = DiffReport::default();
    compare_tables(&Connection::open(&first).unwrap(), &Connection::open(&second).unwrap(), &mut report).unwrap();
    assert!(
        report.table_differences.iter().any(|difference| difference.contains("table bonus_type_aliases:")),
        "{report}"
    );
}

#[test]
fn a_changed_served_field_names_its_route() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    Connection::open(&second)
        .unwrap()
        .execute(
            "UPDATE items SET description = 'Edited' WHERE id = (SELECT MIN(id) FROM items WHERE is_legacy = 0)",
            [],
        )
        .unwrap();

    let report = diff_databases(&first, &second).unwrap();
    assert!(report.response_differences.iter().any(|difference| difference.contains("/v1/items")), "{report}");
}

#[test]
fn by_slug_compares_a_renumbered_patron_and_its_quest_references() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    let db = Connection::open(&second).unwrap();
    db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    let old_id: i64 = db.query_row("SELECT MIN(id) FROM patrons", [], |row| row.get(0)).unwrap();
    let new_id = old_id + 1_000_000;
    db.execute("UPDATE quests SET patron_id = ?1 WHERE patron_id = ?2", [new_id, old_id]).unwrap();
    db.execute("UPDATE patrons SET id = ?1 WHERE id = ?2", [new_id, old_id]).unwrap();
    db.execute("UPDATE entity_identity SET entity_id = ?1 WHERE kind = 'patrons' AND entity_id = ?2", [new_id, old_id])
        .unwrap();
    drop(db);

    let report = diff_databases_by_slug(&first, &second).unwrap();
    assert!(report.is_equal(), "{report}");
}

#[test]
fn by_slug_still_reports_a_changed_served_field() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    Connection::open(&second)
        .unwrap()
        .execute(
            "UPDATE items SET description = 'Edited' WHERE id = (SELECT MIN(id) FROM items WHERE is_legacy = 0)",
            [],
        )
        .unwrap();

    let report = diff_databases_by_slug(&first, &second).unwrap();
    assert!(!report.is_equal());
    assert!(report.table_differences.iter().any(|difference| difference.contains("table items:")), "{report}");
    assert!(report.response_differences.iter().any(|difference| difference.contains("/v1/items")), "{report}");
}

#[test]
fn by_slug_reports_each_changed_detail_in_slug_order_around_a_renamed_one() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    let db = Connection::open(&second).unwrap();
    db.execute("UPDATE items SET description = 'Edited ' || slug || '.'", []).unwrap();
    let mut changed_slugs = db
        .prepare("SELECT slug FROM items WHERE is_legacy = 0 ORDER BY slug")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert!(changed_slugs.len() > 40, "more items than are read ahead at once");
    let renamed_slug = changed_slugs.remove(changed_slugs.len() / 2);
    db.execute("UPDATE items SET slug = slug || '-renamed' WHERE slug = ?1", [&renamed_slug]).unwrap();

    let report = diff_databases_by_slug(&first, &second).unwrap();
    let detail_differences = report
        .response_differences
        .iter()
        .filter(|difference| difference.starts_with("route /v1/items/{"))
        .collect::<Vec<_>>();
    assert_eq!((report.removed_details, report.added_details), (1, 1), "{report}");
    assert_eq!(detail_differences.len(), changed_slugs.len(), "{report}");
    for (difference, slug) in detail_differences.iter().zip(&changed_slugs) {
        assert!(
            difference.starts_with(&format!("route /v1/items/{{items/{slug}}}: "))
                && difference.contains(&format!("Edited {slug}.")),
            "{slug}: {difference}"
        );
    }
}

#[test]
fn by_slug_distinguishes_costs_with_the_same_name_and_different_variants() {
    let scratch = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ddo-etl/tests/fixtures");
    let root = scratch.path().join("data");
    common::copy_files(&fixtures.join("data"), &root);
    let ingredients = root.join("packs/shared/crafting/test-upgrade-altar/ingredients");
    std::fs::create_dir_all(&ingredients).unwrap();
    for (variant, tier) in [("Heroic", "heroic"), ("Legendary", "legendary")] {
        std::fs::write(
            ingredients.join(format!("abyssal-catalyst-{}.toml", variant.to_ascii_lowercase())),
            format!("name='Abyssal Catalyst'\nvariant='{variant}'\ntier='{tier}'\ncitation=[]\n"),
        )
        .unwrap();
    }
    let crafting_path = input_file(&root, "packs/shared/crafting/test-upgrade-altar/crafting.toml");
    let mut original = std::fs::read_to_string(&crafting_path).unwrap();
    original.push_str("\n[[recipe]]\noption='Both catalysts'\ntier='any'\n");
    for variant in ["Heroic", "Legendary"] {
        original.push_str(&format!(
            "\n[[recipe.ingredient]]\ningredient='Abyssal Catalyst'\nvariant='{variant}'\nquantity=1\n"
        ));
    }
    let mut builds = Vec::new();
    for variant in ["Heroic", "Legendary"] {
        let text = original.replacen(
            "[[recipe.ingredient]]\ningredient = \"Test Upgrade Token\"",
            &format!("[[recipe.ingredient]]\ningredient = \"Abyssal Catalyst\"\nvariant = \"{variant}\""),
            1,
        );
        assert_ne!(text, original);
        std::fs::write(&crafting_path, text).unwrap();
        let path = scratch.path().join(format!("{variant}.db"));
        let mut db = Connection::open(&path).unwrap();
        ddo_etl::tree::build_from_data(&root, &mut db).unwrap();
        builds.push(path);
    }
    for build in &builds {
        let report = diff_databases_by_slug(build, build).unwrap();
        assert!(report.is_equal(), "{report}");
    }
    let report = diff_databases_by_slug(&builds[0], &builds[1]).unwrap();
    assert!(
        report.table_differences.iter().any(|line| line.contains("table crafting_recipe_ingredients:")),
        "{report}"
    );
    assert!(
        report.response_differences.iter().any(|line| {
            line.contains("/v1/crafting-systems/")
                && line.contains("test-upgrade-altar")
                && line.contains("slug")
                && line.contains("abyssal-catalyst-heroic")
                && line.contains("abyssal-catalyst-legendary")
        }),
        "{report}"
    );
}

#[test]
fn by_slug_reports_reordered_nested_rows() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    Connection::open(&second)
        .unwrap()
        .execute(
            "UPDATE race_ability_modifiers SET sort_order = 2 - sort_order
             WHERE race_id = (SELECT id FROM races WHERE name = 'Bladeforged')",
            [],
        )
        .unwrap();

    let report = diff_databases_by_slug(&first, &second).unwrap();
    assert!(
        report.table_differences.iter().any(|difference| difference.contains("table race_ability_modifiers:")),
        "{report}"
    );
    assert!(report.response_differences.iter().any(|difference| difference.contains("/v1/races/")), "{report}");
}

#[test]
fn by_slug_compares_a_renumbered_modifier_and_its_requirements() {
    let work_dir = tempfile::tempdir().unwrap();
    let first = work_dir.path().join("first.db");
    let second = work_dir.path().join("second.db");
    fixture_database(&first);
    std::fs::copy(&first, &second).unwrap();
    let db = Connection::open(&second).unwrap();
    let old_id: i64 = db.query_row("SELECT MIN(id) FROM modifiers", [], |row| row.get(0)).unwrap();
    let new_id = old_id + 1_000_000;
    db.execute(
        "UPDATE requirements SET owner_id = ?1 WHERE owner_kind = 'modifier' AND owner_id = ?2",
        [new_id, old_id],
    )
    .unwrap();
    db.execute("UPDATE modifiers SET id = ?1 WHERE id = ?2", [new_id, old_id]).unwrap();
    drop(db);

    let report = diff_databases_by_slug(&first, &second).unwrap();
    assert!(report.is_equal(), "{report}");
}
