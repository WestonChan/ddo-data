#[path = "../../crates/ddo-etl/tests/fixture/input_paths.rs"]
mod input_paths;
use input_paths::input_file;

use rusqlite::Connection;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;
use xtask::integrity::{integrity_report, CheckStatus, IntegrityOptions, Severity, INTEGRITY_CHECKS};

const TABLES_EMPTY_IN_FIXTURES: [&str; 3] = ["effect_damage", "race_feat_slots", "removed_entities"];
const PACK_QUEST_OVERLAP_SQL: &str =
    "INSERT INTO pack_drops (owner_kind, pack_id, owner_id, loot_type, chest, is_rare)
     SELECT CASE WHEN s.item_id IS NOT NULL THEN 'item' ELSE 'augment' END, q.pack_id, COALESCE(s.item_id, s.augment_id), s.loot_type, s.chest, s.is_rare
     FROM sources s JOIN quests q ON q.id = s.quest_id
     WHERE s.kind = 'quest' AND s.loot_type <> 'reward' AND q.pack_id IS NOT NULL
       AND NOT EXISTS (SELECT 1 FROM sources p WHERE p.kind = 'adventure_pack'
                       AND p.pack_id = q.pack_id AND p.item_id IS s.item_id AND p.augment_id IS s.augment_id)
     LIMIT 1";

#[test]
fn commentary_markers_match_words_without_rejecting_game_names() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let mut mismatches = Vec::new();
    for (table, column, text, expected) in [
        ("crafting_unlocks", "text", "You must have completed Turn the Page to use the station.", CheckStatus::Passed),
        ("augment_slot_types", "not_crafting_reason", "Ruby of Force/Untyped Spell Power", CheckStatus::Passed),
        ("crafting_ingredients", "source", "Dropped by the Surveyor in the Harbor", CheckStatus::Passed),
        ("crafting_unlocks", "text", "The page does not say which altar.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Page says the altar is in the Twelve.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Page box: requires the pack.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Main page body: minimum level 26.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "The survey rows match.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "In the data this label is on one ring.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Not a station for the data's rows.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Level unclear (verification request).", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Proposed, from the item page only.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Station as in stormreaver-monument.toml.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Costs from the table (typed).", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Cost of the level step not stated.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "The wiki does not say which.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Presumably makes a Sovereign Rune.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "The reader saw no screenshot.", CheckStatus::Failed),
        ("augment_slot_types", "not_crafting_reason", "A random roll; modelled by ddo-data#76.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Opens with ddo-tools#7.", CheckStatus::Failed),
        ("crafting_unlocks", "text", "Waits for #81.", CheckStatus::Failed),
        ("crafting_ingredients", "source", "Wondrous Balm #1", CheckStatus::Passed),
        ("item_option_no_recipe_reasons", "no_recipe_reason", "The page gives no recipe.", CheckStatus::Failed),
        ("item_option_no_recipe_reasons", "no_recipe_reason", "Not known to any crafter.", CheckStatus::Passed),
    ] {
        db.execute_batch("SAVEPOINT commentary_probe").unwrap();
        assert_eq!(
            db.execute(&format!("UPDATE {table} SET {column}=?1 WHERE rowid=(SELECT MIN(rowid) FROM {table})"), [text])
                .unwrap(),
            1
        );
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("crafting_text_has_no_reader_commentary").unwrap();
        if outcome.status != expected {
            mismatches.push(format!("{text:?}: expected {expected:?}, found {:?}", outcome.status));
        }
        db.execute_batch("ROLLBACK TO commentary_probe; RELEASE commentary_probe").unwrap();
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn a_kept_set_file_without_its_socket_fails_the_carrier_check() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let path = input_file(&tree, "packs/unsourced/gear/celestial-emerald-ring.toml");
    let mut ring: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    ring["socket"]
        .as_array_mut()
        .unwrap()
        .retain(|socket| socket["slot"].as_str() != Some("crafting: nearly finished"));
    std::fs::write(path, toml::to_string(&ring).unwrap()).unwrap();
    let system_path = input_file(&tree, "packs/shared/crafting/nearly-finished/crafting.toml");
    let mut system: toml::Value = toml::from_str(&std::fs::read_to_string(&system_path).unwrap()).unwrap();
    system["recipe"].as_array_mut().unwrap().retain(|recipe| {
        recipe.get("upgrade").is_none_or(|options| !options.to_string().contains("Celestial Emerald Ring"))
    });
    std::fs::write(system_path, toml::to_string(&system).unwrap()).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let set: i64 = db
        .query_row(
            "SELECT id FROM socket_option_sets WHERE slug='crafting-nearly-finished-celestial-emerald-ring'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("socket_option_sets_have_a_carrier").unwrap();
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), 1);
    let offender = &outcome.offenders[0];
    assert_eq!(offender.id, Some(set));
    assert_eq!(offender.name, "Celestial Emerald Ring");
    assert_eq!(offender.detail, "unreferenced: crafting-nearly-finished-celestial-emerald-ring");
}

#[test]
fn carrierless_sets_fail_and_name_every_referrer() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let set: i64 = db
        .query_row("SELECT id FROM socket_option_sets WHERE name='Fabricator''s Gauntlets'", [], |row| row.get(0))
        .unwrap();
    db.execute("DELETE FROM crafting_recipe_upgrade_options WHERE option_set_id=?1", [set]).unwrap();
    db.execute("DELETE FROM crafting_recipe_upgrades WHERE item_id IN (SELECT item_id FROM item_augment_slots WHERE option_set_id=?1)", [set]).unwrap();
    db.execute("UPDATE item_augment_slots SET option_set_id=NULL WHERE option_set_id=?1", [set]).unwrap();
    let offenders = || {
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("socket_option_sets_have_a_carrier").unwrap();
        assert_eq!(outcome.status, CheckStatus::Failed);
        assert!(outcome.offenders.iter().all(|row| row.name == "Fabricator's Gauntlets" && row.id == Some(set)));
        outcome.offenders.iter().map(|row| row.detail.clone()).collect::<Vec<_>>()
    };
    assert_eq!(offenders(), ["unreferenced: crafting-nearly-finished-fabricators-gauntlets"]);
    db.execute("INSERT INTO corrections (kind,name,qualifier,field,from_value,to_value,reason,source,read) SELECT 'socket_option',s.slug,o.name,'name',json_quote('Old'),json_quote(o.name),'Fixture reference','https://ddowiki.com/page/Test','2026-11-11' FROM socket_option_sets s JOIN socket_options o ON o.set_id=s.id WHERE s.id=?1 LIMIT 1", [set]).unwrap();
    let corrected = offenders();
    assert_eq!(corrected.len(), 1);
    assert!(corrected[0].contains("socket_option"), "{corrected:?}");
    db.execute(
        "DELETE FROM corrections WHERE kind='socket_option' AND name=(SELECT slug FROM socket_option_sets WHERE id=?1)",
        [set],
    )
    .unwrap();
    assert_eq!(offenders(), ["unreferenced: crafting-nearly-finished-fabricators-gauntlets"]);
}

#[test]
fn description_templates_reject_spaces_before_closing_parentheses() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    for (description, fails) in [
        (None, false),
        (Some(""), false),
        (Some("Grants healing (Enhancement bonus)."), false),
        (Some("Grants healing (Enhancement bonus )."), true),
        (Some("Grants healing (Enhancement bonus  )."), true),
        (Some("Grants healing (Enhancement bonus) ."), false),
    ] {
        db.execute("UPDATE effects SET description_template=?1 WHERE name='Strength'", [description]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report
            .outcome("effect_descriptions_have_no_space_before_closing_parentheses")
            .expect("description-spacing HARD check");
        assert_eq!(outcome.status == CheckStatus::Failed, fails, "{description:?}: {outcome}");
        assert_eq!(outcome.offenders.iter().any(|offender| offender.name == "Strength"), fails);
    }
}

fn insert_crafting_effect_owners(db: &Connection) {
    db.execute_batch("INSERT INTO crafting_recipe_groups (id,system_id,name,sort_order) SELECT -1,id,'Test step',0 FROM crafting_systems LIMIT 1;
        INSERT INTO socket_option_sets (id,slug,slot_id,name) SELECT -1,'test-choices',id,'Test choices' FROM augment_slot_types LIMIT 1;
        INSERT INTO socket_options (id,set_id,option_order,name) VALUES (-1,-1,0,'Test choice');
        INSERT INTO crafting_recipe_group_effects (recipe_group_id,effect_id,bonus_type_id,value,sort_order) SELECT -1,effect_id,bonus_type_id,value,0 FROM item_effects LIMIT 1;
        INSERT INTO socket_option_effects (option_id,effect_id,bonus_type_id,value,sort_order) SELECT -1,effect_id,bonus_type_id,value,0 FROM item_effects LIMIT 1;").unwrap();
}

#[test]
fn routed_stat_check_rejects_gear_links_but_keeps_sets_and_feats() {
    for (table, owner_column, eligible) in [
        ("crafting_recipe_group_effects", "recipe_group_id", true),
        ("item_effects", "item_id", true),
        ("augment_effects", "augment_id", true),
        ("socket_option_effects", "option_id", true),
        ("set_bonus_tier_effects", "tier_id", false),
        ("feat_effects", "feat_id", false),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
        insert_crafting_effect_owners(&db);
        let owner: i64 =
            db.query_row(&format!("SELECT {owner_column} FROM {table} LIMIT 1"), [], |row| row.get(0)).unwrap();
        db.execute(&format!("UPDATE {table} SET effect_id=(SELECT id FROM effects WHERE name='Armor Class'), bonus_type_id=(SELECT id FROM bonus_types WHERE name='Deflection'),value=8,value2=NULL,alias=NULL WHERE {owner_column}=?1"), [owner]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("stat_links_at_routed_types").expect("declared routing HARD check");
        let has_owner =
            outcome.offenders.iter().any(|offender| offender.detail.contains(&format!("{table} owner {owner},")));
        assert_eq!(has_owner, eligible, "{table}: {outcome}");
    }
}

#[test]
fn routed_stat_lines_render_the_existing_effect_wording() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let owners = ddo_api::served_effect_lines(&db, "augment_effects", "augment_id").unwrap();
    for (suffix, effect) in [
        ("Deflection", "Protection"),
        ("Shield", "Shield Bonus"),
        ("Armor", "Armor Bonus"),
        ("Natural Armor", "Natural Armor Bonus"),
        ("Quality", "Quality Shield Bonus"),
        ("Healing", "Equipped Healing Amplification"),
        ("Saves", "Resistance"),
        ("Implement", "Spellcasting Implement"),
    ] {
        let owner: i64 = db
            .query_row("SELECT id FROM augments WHERE name=?1", [format!("Fixture Routed {suffix}")], |row| row.get(0))
            .unwrap();
        let lines = &owners[&owner];
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].1["name"], effect);
        assert_eq!(lines[0].1["verbose_name"], format!("{effect} +8"));
    }
}

#[test]
fn routed_stat_reader_query_count_does_not_grow_with_owners() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SELECT_COUNT: AtomicUsize = AtomicUsize::new(0);
    fn trace(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(statement, _) = event {
            if statement.sql().trim_start().starts_with("SELECT") {
                SELECT_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    for owner_count in [1, 50] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
        let columns = db
            .prepare("PRAGMA table_info(augments)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let selected = columns
            .iter()
            .map(|column| match column.as_str() {
                "id" => "?1".to_string(),
                "name" | "slug" => format!("{column} || ?1"),
                _ => column.clone(),
            })
            .collect::<Vec<_>>()
            .join(",");
        for position in 1..=owner_count {
            db.execute(
                &format!("INSERT INTO augments SELECT {selected} FROM augments WHERE name='Fixture Routed Deflection'"),
                [-position],
            )
            .unwrap();
            db.execute("INSERT INTO augment_effects(augment_id,effect_id,bonus_type_id,value,sort_order) SELECT ?1,e.id,b.id,8,0 FROM effects e,bonus_types b WHERE e.name='Armor Class' AND b.name='Deflection'",[-position]).unwrap();
        }
        db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        SELECT_COUNT.store(0, Ordering::SeqCst);
        let routes = ddo_etl::build::stat_links_at_routed_types(&db).unwrap();
        assert_eq!(routes.len(), usize::try_from(owner_count).unwrap());
        assert_eq!(SELECT_COUNT.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn template_name_check_reads_search_aliases_without_hiding_unrelated_titles() {
    let mut db = Connection::open_in_memory().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
    ddo_etl::tree::build_from_data(&root, &mut db).unwrap();
    let report = integrity_report(&db, &IntegrityOptions { allowed_empty_tables: Vec::new() }).unwrap();
    let names = ["Reflex Save", "Fortitude Save", "Will Save", "Enchantment Save", "Illusion Save", "Spell Save"];
    let outcome = report.outcome("effect_templates_disagree_with_names").unwrap();
    assert!(
        !outcome.offenders.iter().any(|offender| names.contains(&offender.name.as_str())),
        "declared search-only aliases name the stat-wide templates: {outcome}"
    );
    for template in ["%b1 Unrelated Save +{1}", "%b1 Reflex 3 +{1}"] {
        db.execute("UPDATE effects SET verbose_name_template=?1 WHERE name='Reflex Save'", [template]).unwrap();
        if template.contains('3') {
            db.execute("UPDATE effect_aliases SET name='Reflex 3' WHERE name='Reflex'", []).unwrap();
        }
        let report = integrity_report(&db, &IntegrityOptions { allowed_empty_tables: Vec::new() }).unwrap();
        let outcome = report.outcome("effect_templates_disagree_with_names").unwrap();
        assert!(outcome.offenders.iter().any(|offender| offender.name == "Reflex Save"), "{template}: {outcome}");
    }
}

#[test]
fn a_name_with_a_qualifier_may_print_without_it_and_nothing_else() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(
        scratch.path(),
        "INSERT INTO effects (name, verbose_name_template, slug)
         VALUES ('Flaming (Legendary Green Steel)', 'Flaming', 'flaming-legendary-green-steel');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 999);",
    ))
    .unwrap();
    for (template, is_listed) in [
        ("Flaming", false),
        ("Flaming (Legendary Green Steel)", false),
        ("Frost", true),
        ("Legendary Green Steel", true),
    ] {
        db.execute(
            "UPDATE effects SET verbose_name_template = ?1 WHERE slug = 'flaming-legendary-green-steel'",
            [template],
        )
        .unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_templates_disagree_with_names").unwrap();
        let listed = outcome.offenders.iter().any(|offender| offender.name == "Flaming (Legendary Green Steel)");
        assert_eq!(listed, is_listed, "{template}: {outcome}");
    }
}

#[test]
fn an_amount_that_counts_toward_no_total_is_no_stat_mapping_candidate() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(
        scratch.path(),
        "INSERT INTO effects (name, verbose_name_template, slug)
         VALUES ('Enhancement Bonus', '+{1} Enhancement Bonus', 'enhancement-bonus'),
                ('Integrity Probe Bonus', '+{1} Integrity Probe Bonus', 'integrity-probe-bonus');",
    ))
    .unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effects_text_only_with_item_values").unwrap();
    let is_listed = |name| outcome.offenders.iter().any(|offender| offender.name == name);
    assert!(is_listed("Integrity Probe Bonus"), "{outcome}");
    assert!(!is_listed("Enhancement Bonus"), "{outcome}");
}

#[test]
fn repeated_words_are_rejected_on_every_rendered_owner_kind() {
    for (table, owner_column) in [
        ("crafting_recipe_group_effects", "recipe_group_id"),
        ("item_effects", "item_id"),
        ("augment_effects", "augment_id"),
        ("set_bonus_tier_effects", "tier_id"),
        ("feat_effects", "feat_id"),
        ("socket_option_effects", "option_id"),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
        insert_crafting_effect_owners(&db);
        let (owner_id, effect_id): (i64, i64) = db
            .query_row(&format!("SELECT {owner_column}, effect_id FROM {table} LIMIT 1"), [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        db.execute("UPDATE effects SET verbose_name_template='Echo eCHO: +{1}', set_bonus_line_template='Echo eCHO: +{1}' WHERE id=?1", [effect_id]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("served_effect_lines_repeat_words").expect("rendered-line HARD check");
        assert_eq!(outcome.status, CheckStatus::Failed, "{table}: {outcome}");
        assert!(
            outcome.offenders.iter().any(|offender| offender.detail.contains(&format!("{table} owner {owner_id},"))
                && offender.detail.contains("Echo eCHO")
                && offender.id == Some(effect_id)),
            "{table}: {outcome}"
        );
        db.execute("UPDATE effects SET verbose_name_template='Empower, Empower Heal +{1}', set_bonus_line_template='Empower, Empower Heal +{1}' WHERE id=?1", [effect_id]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("served_effect_lines_repeat_words").unwrap();
        assert!(
            !outcome.offenders.iter().any(|offender| offender.id == Some(effect_id)),
            "list punctuation separates the words: {outcome}"
        );
    }
}

#[test]
fn declared_stat_homes_do_not_need_a_tiebreaker() {
    let directory = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(directory.path())).unwrap();
    db.execute_batch("UPDATE effects SET home_bonus_type_id=NULL WHERE name='Abjuration Focus'; DELETE FROM effect_vocabulary_bonus_types WHERE kind='stat' AND id=(SELECT id FROM effects WHERE name='Abjuration Focus'); INSERT INTO effect_vocabulary_bonus_types(kind,id,bonus_type_id,item_count) SELECT 'stat', (SELECT id FROM effects WHERE name='Abjuration Focus'), id, 1 FROM bonus_types WHERE name IN ('Equipment','Insight');").unwrap();
    let report = integrity_report(&db, &IntegrityOptions { allowed_empty_tables: Vec::new() }).unwrap();
    let check = report.outcome("effects_with_tied_home_bonus_types").unwrap();
    assert!(
        !check.offenders.iter().any(|offender| offender.name == "Abjuration Focus"),
        "Abjuration Focus was listed despite its declared home"
    );
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/ddo-etl/tests/fixtures")
}

fn fixture_db_built_once() -> &'static Path {
    static FIXTURE_DB: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, db_path) = FIXTURE_DB.get_or_init(|| {
        let work_dir = tempfile::tempdir().unwrap();
        let db_path = work_dir.path().join("fixture.db");
        let mut db = Connection::open(&db_path).unwrap();
        let tree = work_dir.path().join("data");
        copy_fixture_tree(&tree);
        let production = fixtures_dir().join("../../../../data/effects");
        for name in ["shadow-striker", "baphomets-tactics", "stat-groups/combat-mastery"] {
            let contents = std::fs::read_to_string(input_file(&production, format!("{name}.toml"))).unwrap();
            let contents = if name == "shadow-striker" { contents.replace("+20%", "+15%") } else { contents };
            std::fs::write(tree.join(format!("effects/{name}.toml")), contents).unwrap();
        }
        let carrier = input_file(&tree, "packs/vault-of-night/quests/plane-of-night/gear/kundarak-delving-boots.toml");
        let mut contents = std::fs::read_to_string(&carrier).unwrap();
        contents.push_str("\n[[effect]]\nname = \"Shadow Striker\"\n\n[[effect]]\nname = \"Baphomet's Tactics\"\n");
        std::fs::write(carrier, contents).unwrap();
        ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
        (work_dir, db_path)
    });
    db_path
}

fn authored_db_built_once() -> &'static Path {
    static AUTHORED_DB: OnceLock<(tempfile::TempDir, PathBuf)> = OnceLock::new();
    let (_, path) = AUTHORED_DB.get_or_init(|| {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("authored.db");
        let mut db = Connection::open(&path).unwrap();
        ddo_etl::tree::build_from_data(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../data"), &mut db).unwrap();
        (directory, path)
    });
    path
}

#[test]
fn slot_order_check_lists_exactly_the_unstated_systems() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let names = |sql: &str| {
        db.prepare(sql)
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    for statements in ["UPDATE crafting_systems SET slot_order=NULL;", "UPDATE crafting_systems SET slot_order='any' WHERE slug='catalyst-crafting'; UPDATE crafting_systems SET slot_order='sequential' WHERE slug='heroic-green-steel';", "UPDATE crafting_systems SET slot_order='any';"] {
        db.execute_batch(statements).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("crafting_systems_state_slot_order").expect("slot order check is registered");
        let expected = names("SELECT s.name FROM crafting_systems s JOIN crafting_system_slot_orders orders ON orders.system_id=s.id WHERE orders.slot_order IS NULL ORDER BY s.name");
        assert_eq!(outcome.status, if expected.is_empty() { CheckStatus::Passed } else { CheckStatus::Failed });
        assert_eq!(outcome.offenders.iter().map(|row| row.name.clone()).collect::<Vec<_>>(), expected);
    }
}

#[test]
fn slot_order_check_fails_on_a_newly_reachable_group() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.execute_batch(
        "INSERT INTO augment_slot_types(id,slug,label,family,variant) VALUES
        (-1,'structural-first','crafting: structural first','crafting','structural first'),
        (-2,'structural-second','crafting: structural second','crafting','structural second');
        INSERT INTO crafting_recipe_groups(id,system_id,sort_order,name,slot_id)
        SELECT -1,id,10,'Structural first',-1 FROM crafting_systems WHERE slug='catalyst-crafting';
        INSERT INTO crafting_recipe_groups(id,system_id,sort_order,name,slot_id)
        SELECT -2,id,11,'Structural second',-2 FROM crafting_systems WHERE slug='catalyst-crafting';
        INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
        SELECT id,100,-1 FROM items WHERE slug='second-test-crafted-ring';",
    )
    .unwrap();
    for (grant, expected) in [(false, false), (true, true)] {
        if grant {
            db.execute_batch(
                "INSERT INTO crafting_recipes(system_id,recipe_group_id,sort_order,tier,option,grants_slot_id)
                SELECT id,-1,100,'any','Grant second group',-2 FROM crafting_systems WHERE slug='catalyst-crafting';",
            )
            .unwrap();
        }
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("crafting_systems_state_slot_order").unwrap();
        assert_eq!(
            outcome.offenders.iter().any(|row| row.name == "Catalyst Crafting"),
            expected,
            "grant={grant}: {report}"
        );
        if grant {
            assert_eq!(
                outcome.status,
                CheckStatus::Failed,
                "Catalyst Crafting must fail when its second group is reachable"
            );
        }
    }
}

#[test]
fn thunder_forged_granted_slots_have_their_crafting_system() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let item: i64 = db
        .query_row(
            "SELECT id FROM items WHERE name='Thunder-Forged Alloy Bastard Sword' AND minimum_level=22",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let slot: i64 = db
        .query_row("SELECT id FROM augment_slot_types WHERE label='crafting: thunderforged tier 2'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM item_augment_slots WHERE item_id=?1 AND slot_id=?2", [item, slot], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM item_reachable_slot_types WHERE item_id=?1 AND slot_id=?2",
            [item, slot],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(db.query_row("SELECT k.kind,s.slug FROM slot_type_kinds k JOIN crafting_systems s ON s.id=k.crafting_system_id WHERE k.slot_id=?1", [slot], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap(), ("crafting_slot".into(),"thunder-forged".into()));
}

const EXTRA_ON_ACID_RUNE_ARM: &str = "INSERT INTO augment_slot_types(slug,label,family,variant)
     VALUES('crafting-cannith-rune-arm-extra','crafting: cannith rune arm extra','crafting','cannith rune arm extra');
     INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
     SELECT i.id,2,t.id FROM items i,augment_slot_types t
     WHERE i.slug='acid-rune-arm' AND t.slug='crafting-cannith-rune-arm-extra';";

#[test]
fn rune_arm_extra_socket_check_uses_the_minimum_level() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(scratch.path(), EXTRA_ON_ACID_RUNE_ARM)).unwrap();
    db.execute_batch(
        "INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
         SELECT i.id,100,t.id FROM items i,augment_slot_types t
         WHERE i.slug='1-starter-heavy-steel-shield' AND t.slug='crafting-cannith-rune-arm-extra';",
    )
    .unwrap();
    for (level, item_type, expected) in [
        (Some(10), Some("Rune Arm"), CheckStatus::Failed),
        (Some(10), None, CheckStatus::Failed),
        (Some(11), None, CheckStatus::Passed),
        (None, Some("Rune Arm"), CheckStatus::Passed),
    ] {
        db.execute(
            "UPDATE items SET minimum_level=?1, item_type=?2 WHERE slug='acid-rune-arm'",
            rusqlite::params![level, item_type],
        )
        .unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome =
            report.outcome("rune_arm_extra_slots_require_level_eleven").expect("rune arm check is registered");
        assert_eq!(outcome.status, expected, "{level:?} {item_type:?}: {:?}", outcome.offenders);
        if expected == CheckStatus::Failed {
            assert_eq!(outcome.offenders.len(), 1);
            assert_eq!(outcome.offenders[0].name, "Acid Rune Arm");
        }
    }
}

#[test]
fn lamordia_socket_check_accepts_only_the_allowed_item_categories_and_rune_arms() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(
        scratch.path(),
        "INSERT INTO augment_slot_types(slug,label,family,variant,qualifier)
         VALUES('lamordia-dolorous-weapon','lamordia: dolorous (weapon)','lamordia','dolorous','weapon');
         UPDATE items SET item_type=NULL WHERE slug='acid-rune-arm';
         UPDATE items SET item_category='Unknown' WHERE slug='echoes-of-night';",
    ))
    .unwrap();
    let mut expected = Vec::new();
    for (slug, allowed) in [
        ("acid-rune-arm", &["weapon", "armor"][..]),
        ("nightmothers-great-crossbow", &["weapon"]),
        ("1-starter-heavy-steel-shield", &["weapon"]),
        ("grudgebearers-plate", &["armor", "accessory"]),
        ("minos-legens", &["accessory"]),
        ("epic-ring-of-master-artifice", &["accessory"]),
        ("echoes-of-night", &[]),
    ] {
        for (order, variant, qualifier) in
            [(100, "dolorous", "weapon"), (101, "miserable", "accessory"), (102, "melancholic", "armor")]
        {
            let id: i64 = db
                .query_row(
                    "INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
                     SELECT i.id,?2,t.id FROM items i,augment_slot_types t
                     WHERE i.slug=?1 AND t.family='lamordia' AND t.variant=?3 AND t.qualifier=?4
                     RETURNING item_id",
                    rusqlite::params![slug, order, variant, qualifier],
                    |row| row.get(0),
                )
                .unwrap();
            if !allowed.contains(&qualifier) {
                expected.push((id, format!("({qualifier})")));
            }
        }
    }
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("lamordia_sockets_fit_their_items").expect("Lamordia check is registered");
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), expected.len(), "{:?}", outcome.offenders);
    for (id, qualifier) in expected {
        assert!(
            outcome.offenders.iter().any(|row| row.id == Some(id) && row.detail.contains(&qualifier)),
            "{id}: {qualifier}"
        );
    }
}

#[test]
fn rolled_slot_types_cannot_be_granted() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.execute("UPDATE augment_slot_types SET is_rolled_on_drop=1 WHERE label='crafting: variant'", []).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(
        report.outcome("slot_types_have_one_kind").expect("slot classification check is registered").status,
        CheckStatus::Passed
    );
    db.execute_batch("INSERT INTO augment_socket_grants(augment_id,sort_order,slot_id)
        SELECT fits.augment_id,COALESCE((SELECT MAX(sort_order)+1 FROM augment_socket_grants WHERE augment_id=fits.augment_id),0),
               (SELECT id FROM augment_slot_types WHERE label='crafting: variant')
        FROM augment_slots fits JOIN item_augment_slots socket ON socket.slot_id=fits.slot_id
        JOIN items item ON item.id=socket.item_id WHERE NOT item.is_legacy LIMIT 1;").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("slot_types_have_one_kind").unwrap();
    assert_eq!(outcome.status, CheckStatus::Failed, "{report}");
    assert!(
        outcome.offenders.iter().any(|row| row.name == "crafting: variant" && row.detail.contains("grant")),
        "{report}"
    );
}

#[test]
fn crafting_system_item_facts_match_the_recorded_table() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let expected = [
        ("alchemical-crafting", 1, 1, 1, 0, 67),
        ("augmentation-altar", 1, 1, 1, 0, 22),
        ("catalyst-crafting", 1, 1, 1, 0, 84),
        ("cauldron-of-cadence", 1, 1, 1, 0, 84),
        ("cauldron-of-sora-katra", 1, 1, 1, 0, 130),
        ("dampened", 1, 1, 1, 0, 5),
        ("deck-of-many-curses", 0, 1, 1, 1, 0),
        ("dinosaur-bone-crafting", 1, 1, 1, 0, 123),
        ("dragonscale-armor", 1, 1, 1, 0, 30),
        ("dragontouched-armor", 1, 1, 1, 0, 6),
        ("dusty-old-treasure-of-crystal-cove", 1, 1, 1, 0, 24),
        ("epic-crafting", 1, 1, 1, 0, 218),
        ("esoteric-table", 1, 1, 1, 0, 10),
        ("essence-crafting", 1, 1, 1, 0, 63),
        ("eveningstar-challenge-crafting", 1, 1, 1, 0, 9),
        ("eveningstar-commendations", 1, 1, 1, 0, 1),
        ("fountain-of-necrotic-might", 1, 1, 1, 0, 46),
        ("green-steel-items", 1, 1, 1, 0, 47),
        ("handwraps-to-collar-conversion", 0, 1, 1, 1, 0),
        ("incredible-potential", 1, 1, 1, 0, 31),
        ("legendary-crafting", 1, 1, 1, 0, 217),
        ("legendary-green-steel-items", 1, 1, 1, 0, 48),
        ("lost-purpose", 1, 1, 1, 0, 44),
        ("mikrom-sum", 1, 1, 1, 0, 29),
        ("nearly-complete", 1, 1, 1, 0, 150),
        ("nearly-finished", 1, 1, 1, 0, 65),
        ("nebula-fragment-crafting", 1, 1, 1, 0, 15),
        ("reaper-forge", 0, 1, 1, 1, 0),
        ("restored-dragoncraft-armor", 1, 0, 1, 0, 5),
        ("restored-elfcraft-armor", 1, 0, 1, 0, 5),
        ("restored-giantcraft-armor", 1, 0, 1, 0, 5),
        ("ritual-table", 1, 1, 1, 0, 91),
        ("rune-arm-reset", 0, 1, 1, 1, 0),
        ("schism-shard-crafting", 1, 1, 1, 0, 9),
        ("sealed-altar", 1, 0, 1, 0, 90),
        ("shield-of-legend", 1, 0, 1, 0, 7),
        ("slave-lords-crafting", 1, 1, 1, 0, 27),
        ("soulforge", 0, 1, 0, 0, 0),
        ("stone-of-change", 1, 1, 1, 1, 6),
        ("stormreaver-monument", 1, 1, 1, 0, 24),
        ("suppressed-power", 1, 1, 1, 0, 20),
        ("syranian-forged-weaponry", 1, 0, 1, 0, 80),
        ("thieves-tools-construction", 0, 1, 0, 1, 0),
        ("thunder-forged", 1, 1, 1, 0, 50),
        ("tome-of-untold-legends", 1, 0, 1, 0, 8),
        ("trace-of-madness", 1, 1, 1, 0, 27),
        ("trapmaking", 0, 0, 0, 0, 0),
        ("treasure-of-crystal-cove-hat-upgrades", 1, 1, 1, 0, 5),
        ("unholy-defiler-of-the-hidden-hand", 1, 0, 1, 0, 114),
        ("vaults-of-the-artificers", 1, 1, 1, 0, 140),
        ("viktranium-experiment-crafting", 1, 1, 1, 0, 349),
        ("weaponry-of-the-golden-age", 1, 0, 1, 0, 100),
        ("zhentarim-attuned", 1, 1, 1, 0, 6),
    ];
    let mut query = db
        .prepare(
            "SELECT system.slug, facts.has_items, facts.has_item_input, facts.has_item_output,
                facts.can_apply_to_any_item,
                (SELECT COUNT(*) FROM crafting_system_items members
                 JOIN items item ON item.id = members.item_id
                 WHERE members.crafting_system_id = system.id AND NOT item.is_legacy)
         FROM crafting_systems system
         JOIN crafting_system_item_facts facts ON facts.crafting_system_id = system.id
         ORDER BY system.slug",
        )
        .unwrap();
    let actual = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let expected = expected
        .into_iter()
        .map(|(slug, has_items, input, output, any_item, count)| {
            (slug.to_string(), has_items, input, output, any_item, count)
        })
        .collect::<Vec<_>>();
    assert_eq!(actual, expected);
}

#[test]
fn authored_cost_lines_replace_equipment_placeholders() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    for (table, expected) in [
        ("crafting_recipes", 3751),
        ("crafting_ingredients", 417),
        ("crafting_recipe_ingredients", 7223),
        ("vendor_offer_costs", 647),
        ("item_lists", 4),
        ("item_list_members", 104),
        ("item_rules", 6),
        ("item_rule_alternatives", 7),
        ("item_rule_conditions", 9),
    ] {
        let count: i64 = db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap();
        assert_eq!(count, expected, "{table}");
    }
    let marked = db.prepare("SELECT ingredient.name,COUNT(*) FROM crafting_recipe_ingredients cost JOIN crafting_ingredients ingredient ON ingredient.id=cost.ingredient_id WHERE ingredient.is_item_placeholder GROUP BY ingredient.id ORDER BY ingredient.name").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(
        marked.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(),
        ["Epic item", "Heroic base item", "Legendary base item"]
    );
    assert_eq!(marked.iter().map(|(_, count)| count).sum::<i64>(), 448);
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM crafting_ingredients WHERE is_item_placeholder", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        3
    );
    for (column, expected) in [("ingredient_id", 6460), ("item_id", 750), ("item_list_id", 2), ("item_rule_id", 11)] {
        let count: i64 = db
            .query_row(
                &format!("SELECT COUNT(*) FROM crafting_recipe_ingredients WHERE {column} IS NOT NULL"),
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, expected, "{column}");
    }
    let granted: String = db.query_row("SELECT slot.label FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id JOIN augment_slot_types slot ON slot.id=recipe.grants_slot_id WHERE system.name='Fountain of Necrotic Might' AND recipe.option='Convert to the Update 12 upgradeable version'", [], |row| row.get(0)).unwrap();
    assert_eq!(granted, "crafting: upgradeable item (black abbot)");
    let pairs = db.prepare("SELECT recipe.option,item.name FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id JOIN crafting_recipe_ingredients cost ON cost.recipe_id=recipe.id JOIN items item ON item.id=cost.item_id WHERE system.name='Ritual Table' AND recipe.option LIKE '% of the Undying Age' ORDER BY recipe.sort_order").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(pairs.len(), 50);
    for (output, input) in pairs {
        assert_eq!(
            input,
            format!("Legendary {} of the Golden Age", output.strip_suffix(" of the Undying Age").unwrap())
        );
    }
}

#[test]
fn authored_dampened_recipes_name_their_matching_items() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let inputs = db.prepare("SELECT recipe.option,item.name,cost.quantity FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id JOIN crafting_recipe_ingredients cost ON cost.recipe_id=recipe.id JOIN items item ON item.id=cost.item_id WHERE system.name='Dampened' ORDER BY recipe.option").unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    let expected = [
        ("Cacophonic Verge (Wand)", "Dampened Cacophonic Verge"),
        ("Frozen Plate (Full Plate)", "Dampened Frozen Plate"),
        ("Greatclub of the Scrag (Greatclub)", "Dampened Greatclub of the Scrag"),
        ("Robe of Dissonance (Robe)", "Dampened Robe of Dissonance"),
        ("Shatterbow (Longbow)", "Dampened Shatterbow"),
    ]
    .map(|(output, input)| (output.to_string(), input.to_string(), 1));
    assert_eq!(inputs, expected);
}

#[test]
fn authored_item_rules_and_lists_accept_the_recorded_items() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    for (name, expected) in [
        ("Equipable Items", 8063),
        ("Attuned Items", 8063),
        ("Attuned Weapons", 3605),
        ("Attuned Armor", 1029),
        ("Attuned Shields or Orbs", 429),
        ("Attuned Jewelry", 1607),
    ] {
        let count: i64 = db.query_row("SELECT COUNT(*) FROM accepted_items accepted JOIN item_rules rule ON rule.id=accepted.item_rule_id JOIN items item ON item.id=accepted.item_id WHERE rule.name=?1 AND NOT item.is_legacy", [name], |row| row.get(0)).unwrap();
        assert_eq!(count, expected, "{name}");
    }
    for (name, expected) in [
        ("Epic or Legendary Demon Scale Armor", ["Epic Demon Scale Armor", "Legendary Demon Scale Armor"]),
        (
            "Epic or Legendary Torc of Prince Raiyum-de II",
            ["Epic Torc of Prince Raiyum-de II", "Legendary Torc of Prince Raiyum-de II"],
        ),
    ] {
        let members = db.prepare("SELECT item.name FROM item_list_members member JOIN item_lists list ON list.id=member.list_id JOIN items item ON item.id=member.item_id WHERE list.name=?1 ORDER BY item.name").unwrap()
            .query_map([name], |row| row.get::<_, String>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(members, expected, "{name}");
    }
    for (name, level) in [("Heroic Shining Reliquary Weapons", 18), ("Legendary Shining Reliquary Weapons", 32)] {
        let members = db.prepare("SELECT member.item_id FROM item_list_members member JOIN item_lists list ON list.id=member.list_id WHERE list.name=?1 ORDER BY member.item_id").unwrap()
            .query_map([name], |row| row.get::<_, i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        let offered = db.prepare("SELECT offer.owner_id FROM vendor_offers offer JOIN vendors vendor ON vendor.id=offer.vendor_id JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id WHERE vendor.name='Steps Obliss' AND item.minimum_level=?1 AND item.item_category='Weapon' ORDER BY offer.owner_id").unwrap()
            .query_map([level], |row| row.get::<_, i64>(0)).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        assert_eq!(members.len(), 50);
        assert_eq!(members, offered, "{name}");
    }
}

#[test]
fn authored_steps_obliss_prices_follow_the_weapon_tier() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let offers = db.prepare("SELECT offer.id,item.name,item.minimum_level,item.item_category FROM vendor_offers offer JOIN vendors vendor ON vendor.id=offer.vendor_id JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id WHERE vendor.name='Steps Obliss' ORDER BY item.name").unwrap()
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(offers.len(), 101);
    for (offer, name, level, category) in offers {
        let costs = db.prepare("SELECT cost.quantity,list.name,ingredient.name FROM vendor_offer_costs cost LEFT JOIN item_lists list ON list.id=cost.item_list_id LEFT JOIN crafting_ingredients ingredient ON ingredient.id=cost.ingredient_id WHERE cost.offer_id=?1 ORDER BY cost.sort_order").unwrap()
            .query_map([offer], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, Option<String>>(2)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
        if name == "Steps' Lenses of Seein' Hidden Hand Secrets" {
            assert!(costs.is_empty());
        } else {
            assert_eq!(category, "Weapon");
            let (quantity, list, relic_quantity, relic) = match level {
                18 => (2, "Heroic Shining Reliquary Weapons", 10, "Esoteric Relic"),
                32 => (3, "Legendary Shining Reliquary Weapons", 30, "Legendary Esoteric Relic"),
                _ => panic!("unexpected weapon tier: {name}, level {level}"),
            };
            assert_eq!(
                costs,
                [(quantity, Some(list.into()), None), (relic_quantity, None, Some(relic.into()))],
                "{name}"
            );
        }
    }
}

#[test]
fn authored_wands_keep_their_spell_charges_and_sources() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    for (name, caster_level, source_kind) in
        [("Dampened Cacophonic Verge", 4, "quest"), ("Cacophonic Verge", 8, "crafting_system")]
    {
        let item_id: i64 = db.query_row("SELECT id FROM items WHERE name=?1 AND provenance='wiki' AND item_category='Weapon' AND item_type='Wand' AND minimum_level=5", [name], |row| row.get(0)).unwrap();
        assert!(item_id >= 1_000_000);
        let clickie: (Option<i64>, String) = db.query_row("SELECT link.clickie_id,spell.name FROM item_clickies link JOIN spells spell ON spell.id=link.spell_id WHERE link.item_id=?1", [item_id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        assert_eq!(clickie, (None, "Sonic Blast".into()));
        let amounts: String = db.query_row("SELECT amounts FROM modifiers WHERE source_kind='item' AND source_id=?1 AND amount_type='SLA' AND effect_type='ItemClickie'", [item_id], |row| row.get(0)).unwrap();
        assert_eq!(serde_json::from_str::<Vec<i64>>(&amounts).unwrap(), [caster_level, 50, 50]);
        let source: (String, String, String) = db
            .query_row("SELECT kind,drop_text_segment,source_match FROM sources WHERE item_id=?1", [item_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .unwrap();
        assert_eq!(source.0, source_kind);
        assert!(!source.1.is_empty() && !source.2.is_empty());
    }
}

#[test]
fn authored_crafting_systems_derive_or_state_complete_item_facts() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let report = integrity_report(&db, &IntegrityOptions { allowed_empty_tables: Vec::new() }).unwrap();
    let outcome = report.outcome("crafting_systems_derive_or_state_item_facts").expect("item fact check is registered");
    assert_eq!(outcome.status, CheckStatus::Passed, "{outcome}");
}

fn copy_fixture_tree(destination: &Path) {
    let source = fixtures_dir().join("data");
    for entry in walkdir::WalkDir::new(&source) {
        let entry = entry.unwrap();
        if entry.file_type().is_file() {
            let target = destination.join(entry.path().strip_prefix(&source).unwrap());
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn fixture_db_copy_in(work_dir: &Path) -> PathBuf {
    let db_path = work_dir.join("fixture-copy.db");
    std::fs::copy(fixture_db_built_once(), &db_path).unwrap();
    db_path
}

fn fixture_db_copy_with(work_dir: &Path, injected_sql: &str) -> PathBuf {
    let db_path = fixture_db_copy_in(work_dir);
    let db = Connection::open(&db_path).unwrap();
    db.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON;").unwrap();
    db.execute_batch(injected_sql).unwrap_or_else(|e| panic!("{injected_sql}: {e}"));
    db_path
}

fn fixture_options() -> IntegrityOptions {
    IntegrityOptions { allowed_empty_tables: TABLES_EMPTY_IN_FIXTURES.iter().map(|table| table.to_string()).collect() }
}

#[test]
fn mixed_fixed_and_link_bonus_types_require_an_owner_type() {
    let scratch = tempfile::tempdir().unwrap();
    let path = fixture_db_copy_in(scratch.path());
    let db = Connection::open(&path).unwrap();
    let command_id: i64 = db.query_row("SELECT id FROM effects WHERE name='Command'", [], |row| row.get(0)).unwrap();
    let command_findings = || {
        integrity_report(&db, &fixture_options())
            .unwrap()
            .outcome("effect_bonus_type_sources")
            .unwrap()
            .offenders
            .iter()
            .filter(|offender| offender.id == Some(command_id))
            .map(|offender| offender.detail.clone())
            .collect::<Vec<_>>()
    };
    assert!(command_findings().is_empty(), "a fixed Hide penalty may accompany link-typed Charisma skills");
    db.execute("UPDATE item_effects SET bonus_type_id=NULL WHERE effect_id=?1", [command_id]).unwrap();
    assert!(command_findings().iter().any(|finding| finding.contains("wrong type source")));
    db.execute(
        "UPDATE item_effects SET bonus_type_id=(SELECT id FROM bonus_types WHERE name='Insight') WHERE effect_id=?1",
        [command_id],
    )
    .unwrap();
    db.execute("UPDATE effect_bonuses SET bonus_type_id=(SELECT id FROM bonus_types WHERE name='Insight') WHERE effect_id=?1 AND bonus_type_id IS NULL", [command_id]).unwrap();
    assert!(command_findings().iter().any(|finding| finding.contains("fixed stat type conflicts")));
}

#[test]
fn open_verification_requests_list_each_target_once_and_remain_warnings() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let path = input_file(&tree, "packs/shared/gear/alabaster-of-the-twelve.toml");
    let original = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        format!(
            r#"{original}
[[effect]]
name = "Charisma"
bonus_type = "Penalty"
value = -4
[[verification_request]]
kind = "item_bonus"
field = "value"
qualifier = "Charisma / Penalty"
question = "Does the recorded penalty apply?"
assumed = -4
raised = "2026-10-23"
[[verification_request.source]]
url = "https://ddowiki.com/page/Item:Alabaster_of_the_Twelve"
read = "2026-10-23"
says = "The typed list says minus four."
[[verification_request.source]]
in_game = true
read = "2026-10-23"
says = "The screenshot says minus four."
[[verification_request]]
question = "Is this the current item version?"
assumed = "As recorded"
raised = "2026-10-23"
[[verification_request.source]]
in_game = true
read = "2026-10-23"
says = "The item appears unchanged."
"#
        ),
    )
    .unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("open_verification_requests").expect("verification queue is registered");
    assert_eq!(outcome.status, CheckStatus::Warned);
    assert!(report.failed_hard_check_names().is_empty(), "{report}");
    assert_eq!(outcome.offenders.len(), 2);
    let owner_id: i64 =
        db.query_row("SELECT id FROM items WHERE name = 'Alabaster of the Twelve'", [], |row| row.get(0)).unwrap();
    for offender in &outcome.offenders {
        assert_eq!(offender.name, "Alabaster of the Twelve");
        assert_eq!(offender.id, Some(owner_id));
    }
    assert!(outcome.offenders.iter().any(|offender| offender.detail
        == "item_bonus value Charisma / Penalty: Does the recorded penalty apply?; assumed: -4"));
    assert!(
        outcome
            .offenders
            .iter()
            .any(|offender| offender.detail
                == "whole entity: Is this the current item version?; assumed: \"As recorded\"")
    );
    let check = INTEGRITY_CHECKS.iter().find(|check| check.name == "open_verification_requests").unwrap();
    assert_eq!(check.severity, Severity::Warn);
    assert!(check.description.contains("to-check queue"));
    std::fs::write(path, original).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("open_verification_requests").unwrap();
    assert_eq!(outcome.status, CheckStatus::Passed);
    assert!(outcome.offenders.is_empty());
}

fn template_violations() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("T1", "Doublestrike and Doubleshot", "UPDATE effects SET description_template = REPLACE(description_template, '{1}', '5') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T2", "Doublestrike and Doubleshot", "UPDATE effects SET verbose_name_template = REPLACE(verbose_name_template, '{1}', '5') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T2", "Doublestrike and Doubleshot", "UPDATE effects SET verbose_name_template = REPLACE(verbose_name_template, '{1}', '{2}') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T3", "Doublestrike and Doubleshot", "UPDATE effects SET description_template = REPLACE(description_template, '%b1', 'Enhancement') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T3", "Doublestrike and Doubleshot", "UPDATE effects SET set_bonus_line_template = REPLACE(set_bonus_line_template, '%b1', 'Enhancement') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T4", "Command", "UPDATE effects SET description_template = REPLACE(description_template, 'penalty', '') WHERE name = 'Command'"),
        ("T5", "Doublestrike and Doubleshot", "UPDATE effects SET description_template = REPLACE(description_template, '{1}%', '{1}') WHERE name = 'Doublestrike and Doubleshot'"),
        ("T6", "Shadow Striker", "UPDATE effects SET description_template = REPLACE(description_template, '+15% Enhancement Bonus to Ranged', '+20% Enhancement Bonus to Ranged') WHERE name = 'Shadow Striker'"),
        ("T7", "Unmodelled Amount", "INSERT INTO effects (name, slug, verbose_name_template) VALUES ('Unmodelled Amount', 'unmodelled-amount', 'Unmodelled Amount +7%'); INSERT INTO item_effects (item_id, effect_id, sort_order) SELECT (SELECT MIN(id) FROM items), id, 9999 FROM effects WHERE name = 'Unmodelled Amount'"),
    ]
}

#[test]
fn omitted_bonus_type_exempts_only_title_type_checks() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let templates = "effect_templates_without_their_placeholders";
    for marked in [false, true] {
        db.execute("UPDATE effects SET omits_bonus_type=?1 WHERE name='Command'", [marked]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let findings = &report.outcome(templates).unwrap().offenders;
        let command = findings.iter().find(|finding| finding.name == "Command");
        if marked {
            assert!(
                command.is_none_or(|finding| !finding.detail.contains("T3:") && !finding.detail.contains("T4:")),
                "{command:?}"
            );
        } else {
            assert!(command.is_some_and(|finding| finding.detail.contains("T3:")), "{command:?}");
        }
    }
    for (owner, template, expected) in
        [("Shadow Striker", "Shadow Striker +99%", "T6:"), ("True Seeing", "True Seeing +5", "T7:")]
    {
        db.execute(
            "UPDATE effects SET omits_bonus_type=1,verbose_name_template=?2 WHERE name=?1",
            rusqlite::params![owner, template],
        )
        .unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert!(
            report
                .outcome(templates)
                .unwrap()
                .offenders
                .iter()
                .any(|finding| finding.name == owner && finding.detail.contains(expected)),
            "{owner}: {report}"
        );
    }
    db.execute("INSERT INTO effect_aliases (effect_id,name,verbose_name_template,sort_order) SELECT id,'Quiet Command','Quiet Command +{1}',0 FROM effects WHERE name='Command'", []).unwrap();
    for marked in [false, true] {
        db.execute("UPDATE effect_aliases SET omits_bonus_type=?1 WHERE name='Quiet Command'", [marked]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let finding =
            report.outcome(templates).unwrap().offenders.iter().find(|finding| finding.name == "Quiet Command");
        assert_eq!(
            finding.is_some_and(|finding| finding.detail.contains("T3:") || finding.detail.contains("T4:")),
            !marked,
            "{finding:?}"
        );
    }
    db.execute("UPDATE effects SET verbose_name_template='Command +2' WHERE name='Command'", []).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert!(report
        .outcome(templates)
        .unwrap()
        .offenders
        .iter()
        .any(|finding| finding.name == "Command" && finding.detail.contains("T2:")));
    db.execute("UPDATE effects SET verbose_name_template='Command +{1}',description_template=REPLACE(description_template,'%b1','Insightful') WHERE name='Command'", []).unwrap();
    db.execute("UPDATE item_effects SET bonus_type_id=(SELECT id FROM bonus_types WHERE name='Competence') WHERE effect_id=(SELECT id FROM effects WHERE name='Command')", []).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert!(
        report
            .outcome("effect_descriptions_without_their_amounts")
            .unwrap()
            .offenders
            .iter()
            .any(|finding| finding.detail.contains("type missing") && finding.detail.contains("Command")),
        "{report}"
    );
}

#[test]
fn alias_templates_share_line_amount_and_type_checks() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.execute("INSERT INTO effect_aliases (effect_id, name, slug, sort_order) SELECT id, 'Search Only', 'search-only', 0 FROM effects WHERE name='Spot'", []).unwrap();
    for (owner, name, template, cause) in [
        ("Doublestrike and Doubleshot", "Alias Slot", "%b1 Alias Slot +8%", "T2"),
        ("Doublestrike and Doubleshot", "Alias Type", "Alias Type +{1}%", "T3"),
        ("Command", "Alias Fixed Type", "Alias Fixed Type", "T4"),
        ("Shadow Striker", "Alias Constant", "Alias Constant +99%", "T6"),
        ("True Seeing", "Alias Unmodelled", "Alias Unmodelled +5", "T7"),
        ("Spot", "Alias Stat", "Alias Stat +{1}", "T3"),
    ] {
        let changed = db.execute("INSERT INTO effect_aliases (effect_id, name, slug, verbose_name_template, sort_order) SELECT id, ?2, ?3, ?4, (SELECT COUNT(*) FROM effect_aliases WHERE effect_id=effects.id) FROM effects WHERE name=?1",
            rusqlite::params![owner, name, ddo_model::identity::slug(name), template]).unwrap();
        assert_eq!(changed, 1, "{owner}");
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
        assert!(
            outcome.offenders.iter().any(|finding| finding.name == name && finding.detail.contains(cause)),
            "{name}: {outcome}"
        );
    }
    db.execute_batch("UPDATE effect_aliases SET verbose_name_template = '%b1 Alias Type +{1}%' WHERE name = 'Alias Type'; UPDATE effect_aliases SET verbose_name_template = '%b1 Alias Stat +{1}' WHERE name = 'Alias Stat'").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
    assert!(
        !outcome.offenders.iter().any(|finding| matches!(finding.name.as_str(), "Alias Type" | "Alias Stat")),
        "{outcome}"
    );
}

#[test]
fn template_check_reports_each_injected_cause() {
    let mut missing = Vec::new();
    for (cause, effect_name, injected_sql) in template_violations() {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
        let findings = outcome.offenders.iter().filter(|offender| offender.name == effect_name).collect::<Vec<_>>();
        if findings.len() != 1 || !findings[0].detail.contains(cause) {
            missing.push(format!("{cause}: {effect_name}: {findings:?}"));
        }
        if cause == "T5" {
            let rendered = report.outcome("effect_descriptions_without_their_amounts").unwrap();
            assert!(!rendered.offenders.iter().any(|offender| offender.name == effect_name), "{rendered}");
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn constant_literals_use_declared_units_and_matching_values() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let has_constant_finding = |name: &str| {
        integrity_report(&db, &fixture_options())
            .unwrap()
            .outcome("effect_templates_without_their_placeholders")
            .unwrap()
            .offenders
            .iter()
            .any(|offender| offender.name == name && offender.detail.contains("T6"))
    };
    assert!(!has_constant_finding("Shadow Striker"));
    assert!(!has_constant_finding("Baphomet's Tactics"));
    db.execute("UPDATE effects SET description_template = REPLACE(description_template, '+3%', '+3') WHERE name = 'Shadow Striker'", []).unwrap();
    assert!(has_constant_finding("Shadow Striker"));
    db.execute("UPDATE effects SET description_template = REPLACE(description_template, '+3 ', '+3% ') WHERE name = 'Shadow Striker'", []).unwrap();
    assert!(!has_constant_finding("Shadow Striker"));
    db.execute("UPDATE effects SET description_template = REPLACE(description_template, '+15% Enhancement Bonus to Ranged', '+20% Enhancement Bonus to Ranged') WHERE name = 'Shadow Striker'", []).unwrap();
    assert!(has_constant_finding("Shadow Striker"));
    db.execute("UPDATE effects SET description_template = REPLACE(description_template, '+20% Enhancement Bonus to Ranged', '+15% Enhancement Bonus to Ranged') WHERE name = 'Shadow Striker'", []).unwrap();
    assert!(!has_constant_finding("Shadow Striker"));
}

#[test]
fn mixed_unit_templates_state_each_unit_without_renderer_restoration() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let production = fixtures_dir().join("../../../../data/effects/stat-groups");
    let names = ["dodge-and-dodge-cap", "melee-power-and-doublestrike", "fire-cold-electric-acid-and-sonic-spell-lore"];
    let mut group_names = Vec::new();
    for slug in names {
        let path = input_file(&production, format!("{slug}.toml"));
        let contents = std::fs::read_to_string(&path).unwrap();
        let parsed: toml::Value = toml::from_str(&contents).unwrap();
        group_names.push(parsed["name"].as_str().unwrap().to_string());
        std::fs::copy(path, tree.join(format!("effects/stat-groups/{slug}.toml"))).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
    let incorrect =
        outcome.offenders.iter().filter(|offender| group_names.contains(&offender.name)).collect::<Vec<_>>();
    assert!(incorrect.is_empty(), "{incorrect:?}");
}

#[test]
fn set_lines_state_their_raw_bonus_type() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    std::fs::write(
        tree.join("packs/shared/sets/insight-lines.toml"),
        r#"name = "Insight Lines"
[[tier]]
equipped_count = 2
[[tier.effect]]
effect = "Melee Threat Generation"
bonus_type = "Insight"
value = 20
[[tier.effect]]
effect = "Saving Throws"
bonus_type = "Insight"
value = 3
[[tier.effect]]
effect = "Sneak Attack Hit"
bonus_type = "Insight"
value = 4
[[tier.effect]]
effect = "Sneak Attack Damage"
bonus_type = "Insight"
value = 4
"#,
    )
    .unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let owner: i64 = db
        .query_row(
            "SELECT t.id FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id WHERE s.name='Insight Lines'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let lines = ddo_api::served_effect_lines(&db, "set_bonus_tier_effects", "tier_id").unwrap();
    assert_eq!(lines[&owner].len(), 4);
    for (_, line) in &lines[&owner] {
        assert!(line["description"].is_null());
        assert!(line["verbose_name"].as_str().unwrap().contains("Insight Bonus"));
    }
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
    let incorrect = outcome
        .offenders
        .iter()
        .filter(|finding| {
            finding.detail.contains(&format!("set_bonus_tier_effects owner {owner},"))
                && finding.detail.contains("type missing")
        })
        .collect::<Vec<_>>();
    assert!(incorrect.is_empty(), "{incorrect:?}");
}

#[test]
fn fixed_bonus_types_fill_rendering_tokens_without_a_home_or_link_type() {
    let scratch = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_in(scratch.path());
    let db = Connection::open(db_path).unwrap();
    let home: Option<i64> = db
        .query_row("SELECT home_bonus_type_id FROM effects WHERE name='Firestorm Lore'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(home, None);
    db.execute("UPDATE effects SET description_template='{1}% %b1 bonus to Fire and Electric Spell Lore.' WHERE name='Firestorm Lore'", []).unwrap();
    db.execute(
        "INSERT INTO item_effects (item_id, effect_id, sort_order, value)
        SELECT (SELECT MIN(id) FROM items),id,995,4 FROM effects WHERE name='Firestorm Lore'",
        [],
    )
    .unwrap();
    let lines = ddo_api::served_effect_lines(&db, "item_effects", "item_id").unwrap();
    let line = lines.values().flatten().find(|(_, line)| line["name"] == "Firestorm Lore").unwrap();
    assert!(line.1["description"].as_str().unwrap().contains("Equipment"));
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_line_rendering_tokens").unwrap();
    assert!(!outcome.offenders.iter().any(|finding| finding.name == "Firestorm Lore"), "{:?}", outcome.offenders);
}

#[test]
fn template_amount_literals_need_a_definition_but_ranks_and_context_numbers_do_not() {
    let scratch = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_in(scratch.path());
    let db = Connection::open(db_path).unwrap();
    for (name, template) in [
        ("Unmodelled Amount", "Unmodelled Amount +7%"),
        ("Rank Probe 7", "Rank Probe 7"),
        ("Roman Probe VI", "Roman Probe VI"),
        ("Dice Probe", "Dice Probe 15d6"),
        ("DC Probe", "DC Probe DC +25"),
        ("Level Probe", "Level Probe level +25"),
        ("Time Probe", "Time Probe for +10 seconds"),
    ] {
        db.execute(
            "INSERT INTO effects (name,slug,verbose_name_template) VALUES (?1,?2,?3)",
            [name, &name.to_ascii_lowercase().replace(" ", "-"), template],
        )
        .unwrap();
    }
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
    let finding = outcome.offenders.iter().find(|finding| finding.name == "Unmodelled Amount");
    assert!(finding.is_some_and(|finding| finding.detail.contains("T7")), "{:?}", outcome.offenders);
    for name in ["Rank Probe 7", "Roman Probe VI", "Dice Probe", "DC Probe", "Level Probe", "Time Probe"] {
        assert!(!outcome.offenders.iter().any(|finding| finding.name == name), "{name}: {:?}", outcome.offenders);
    }
}

#[test]
fn digit_warnings_classify_unmodelled_numbers_without_duplicate_literal_findings() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let cases = [
        (
            "Acidic 3",
            Some("Acidic 3"),
            Some("Deals 3d6 Acid damage."),
            None,
            Some("rank-named step, nothing modelled"),
            None,
        ),
        ("Rank With Type 3", Some("%b1 Rank With Type 3"), None, None, Some("rank-named step, nothing modelled"), None),
        ("DR 5/-", Some("DR 5/-"), None, None, Some("unmodelled mechanic number"), None),
        ("On Hit Reduction", Some("Reduce resistance by 10"), None, None, Some("unmodelled mechanic number"), None),
        ("Charges", Some("Absorb Spells - 5 Charges"), None, None, Some("unmodelled mechanic number"), None),
        ("Dice Ammunition", Some("Deals 8d6 Fire damage"), None, None, Some("unmodelled mechanic number"), None),
        ("3rd Degree Burns", Some("3rd Degree Burns"), None, None, Some("unmodelled mechanic number"), None),
        ("Difficulty Class", Some("DC +25"), None, None, Some("unmodelled mechanic number"), None),
        ("Level Threshold", Some("level 25%"), None, None, Some("unmodelled mechanic number"), None),
        ("Challenge Rating", Some("CR 4"), None, None, Some("unmodelled mechanic number"), None),
        ("Rank Threshold", Some("rank +3"), None, None, Some("unmodelled mechanic number"), None),
        ("Tier Threshold", Some("tier +2"), None, None, Some("unmodelled mechanic number"), None),
        ("Duration", Some("Lasts +10 seconds"), None, None, Some("unmodelled mechanic number"), None),
        (
            "Dragon's Edge 7",
            Some("Dragon's Edge 7 +22"),
            Some("Grants +21 Damage."),
            Some(21),
            Some("rank-named step beside a modelled constant"),
            Some("T6"),
        ),
        (
            "Constant Charges",
            Some("Constant Charges 5"),
            Some("Grants +5 Damage."),
            Some(5),
            Some("number beside a modelled constant"),
            None,
        ),
        ("Constant Amount", Some("Constant Amount +5"), Some("Grants +5 Damage."), Some(5), None, None),
        ("+2 Charges of Something 3", Some("+2 Charges of Something 3"), None, None, None, Some("T7")),
        ("Negative Literal", Some("Rank 3 -2"), None, None, None, Some("T7")),
        ("Unsigned Percent", Some("Rank 3 2%"), None, None, None, Some("T7")),
        ("Description Dice", Some("Description Dice"), Some("Deals 3d6 Fire damage."), None, None, None),
        ("Line Slot", Some("Line Slot {1} 3"), None, None, None, None),
        ("Description Slot", Some("Description Slot 3"), Some("Grants {1}."), None, None, None),
        ("Empty Line", Some(""), None, None, None, None),
        ("Roman VI", Some("Roman VI"), None, None, None, None),
        ("Type Token", Some("%b1 Type Token"), None, None, None, None),
    ];
    for (name, line, description, constant, _, _) in &cases {
        let mut contents = format!("name = {name:?}\n");
        if let Some(line) = line {
            contents.push_str(&format!("verbose_name_template = {line:?}\n"));
        }
        if let Some(description) = description {
            contents.push_str(&format!("description_template = {description:?}\n"));
        }
        if let Some(constant) = constant {
            contents.push_str(&format!("[[bonus]]\ntarget = \"Damage Bonus\"\namount_from = 0\nconstant = {constant}\nbonus_type = \"Equipment\"\nscale = 1.0\nrounding = \"down\"\n"));
        }
        std::fs::write(tree.join(format!("effects/{}.toml", ddo_model::identity::slug(name))), contents).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let digits = report.outcome("effect_templates_with_digits_without_amounts").expect("digits WARN is registered");
    assert_eq!(digits.severity, Severity::Warn);
    let templates = report.outcome("effect_templates_without_their_placeholders").unwrap();
    for (name, _, _, _, digit_cause, template_cause) in cases {
        let findings = digits.offenders.iter().filter(|finding| finding.name == name).collect::<Vec<_>>();
        assert_eq!(findings.len(), usize::from(digit_cause.is_some()), "{name}: {findings:?}");
        if let Some(cause) = digit_cause {
            assert_eq!(findings[0].detail, cause, "{name}");
        }
        let literal_causes = templates
            .offenders
            .iter()
            .filter(|finding| finding.name == name)
            .flat_map(|finding| finding.detail.split("; "))
            .filter(|cause| cause.contains("T6:") || cause.contains("T7:"))
            .collect::<Vec<_>>();
        assert_eq!(literal_causes.len(), usize::from(template_cause.is_some()), "{name}: {literal_causes:?}");
        if let Some(cause) = template_cause {
            assert!(literal_causes[0].contains(cause), "{name}: {literal_causes:?}");
        }
    }
}

#[test]
fn digit_warnings_exclude_either_amount_slot_in_either_template() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let mut names = Vec::new();
    for slot in [1, 2] {
        for slot_in_line in [false, true] {
            let name = format!("Slot {slot} in {}", if slot_in_line { "line" } else { "description" });
            let amount = format!("+{{{slot}}} %b1 Damage Bonus");
            let line = if slot_in_line { format!("Rank 3 {amount}") } else { "Rank 3".to_string() };
            let description = if slot_in_line { "Damage bonus." } else { &amount };
            std::fs::write(
                tree.join(format!("effects/{}.toml", ddo_model::identity::slug(&name))),
                format!(
                    "name = {name:?}\nverbose_name_template = {line:?}\ndescription_template = {description:?}\n\
                     [[bonus]]\ntarget = \"Damage Bonus\"\namount_from = {slot}\nscale = 1.0\nrounding = \"down\"\n"
                ),
            )
            .unwrap();
            names.push(name);
        }
    }
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let digits = report.outcome("effect_templates_with_digits_without_amounts").unwrap();
    let unexpected = digits.offenders.iter().filter(|finding| names.contains(&finding.name)).collect::<Vec<_>>();
    assert!(unexpected.is_empty(), "{unexpected:?}");
}

#[test]
fn fixed_template_types_share_the_served_hidden_type_rule() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let production = fixtures_dir().join("../../../../data/effects");
    for slug in [
        "rams-might",
        "ghostly",
        "enhanced-ghostly",
        "hidden-effect-all-threat",
        "stealth-strike",
        "eternal-faith",
        "blood",
    ] {
        std::fs::copy(input_file(&production, format!("{slug}.toml")), tree.join(format!("effects/{slug}.toml")))
            .unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
    let checked_names = [
        "Ram's Might",
        "Ghostly",
        "Enhanced Ghostly",
        "Hidden Effect All Threat",
        "Stealth Strike",
        "Eternal Faith",
        "Blood",
    ];
    let missing_types = outcome
        .offenders
        .iter()
        .filter(|finding| checked_names.contains(&finding.name.as_str()) && finding.detail.contains("T4:"))
        .map(|finding| finding.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(missing_types, ["Blood"]);
}

#[test]
fn mixed_constant_and_slot_templates_assign_each_defect_once() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    std::fs::write(
        tree.join("effects/mixed-amounts.toml"),
        r#"name = "Mixed Amounts"
description_template = "+{1} %b1 bonus to Armor Class and +3% Artifact bonus to Doublestrike."
verbose_name_template = "Mixed Amounts +{1}"
set_bonus_line_template = "+{1} %b1 Bonus to Armor Class and +3% Artifact Bonus to Doublestrike"
[[bonus]]
target = "Armor Class"
amount_from = 1
scale = 1.0
rounding = "down"
[[bonus]]
target = "Doublestrike"
amount_from = 0
constant = 3
bonus_type = "Artifact"
scale = 1.0
rounding = "down"
"#,
    )
    .unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let mut failures = Vec::new();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
    if outcome.offenders.iter().any(|finding| finding.name == "Mixed Amounts" && finding.detail.contains("T5")) {
        failures.push("flat slot 1 acquired the constant row's percent unit".to_string());
    }
    for column in ["verbose_name_template", "set_bonus_line_template"] {
        db.execute(
            &format!("UPDATE effects SET {column}='Mixed Amounts +{{1}} and +4%' WHERE name='Mixed Amounts'"),
            [],
        )
        .unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
        let finding = outcome.offenders.iter().find(|finding| finding.name == "Mixed Amounts").unwrap();
        if !finding.detail.contains("T6") || finding.detail.contains("T2") {
            failures.push(format!("{column}: {}", finding.detail));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn served_type_check_requires_the_granted_type() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(scratch.path(),
        "UPDATE effects SET description_template = REPLACE(description_template, '%b1', 'Profane') WHERE name = 'Command'"
    )).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
    assert!(
        outcome.offenders.iter().any(|offender| offender.name == "Command" && offender.detail.contains("type missing")),
        "{outcome}"
    );
}

#[test]
fn description_skip_flags_only_suppress_their_target_stat() {
    let mut failures = Vec::new();
    for (flagged, target, description, missing_amount, stale_flag) in [
        (true, "Strength", "+3 Strength and +4 Dexterity.", false, false),
        (false, "Strength", "+3 Strength and +4 Dexterity.", true, false),
        (true, "Strength", "+2 Strength and +4 Dexterity.", false, true),
        (true, "Dexterity", "+3 Strength and +4 Dexterity.", true, true),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let tree = scratch.path().join("data");
        copy_fixture_tree(&tree);
        std::fs::write(
            tree.join("effects/reviewed-bonuses.toml"),
            format!(
                r#"name = "Reviewed Bonuses"
verbose_name_template = "Reviewed Bonuses"
description_template = {description:?}
[[bonus]]
target = "Strength"
amount_from = 0
constant = 2
bonus_type = "Enhancement"
scale = 1.0
rounding = "down"
[[bonus]]
target = "Dexterity"
amount_from = 0
constant = 4
bonus_type = "Enhancement"
scale = 1.0
rounding = "down"
"#
            ),
        )
        .unwrap();
        let owner = input_file(&tree, "packs/shared/gear/alabaster-of-the-twelve.toml");
        let original = std::fs::read_to_string(&owner).unwrap();
        let flag = if flagged { "skip_description_check = true\n" } else { "" };
        std::fs::write(
            &owner,
            format!(
                r#"{original}
[[effect]]
name = "Reviewed Bonuses"
[[game_bug_correction]]
kind = "item_bonus"
field = "value"
qualifier = "{target} / Enhancement"
intended = 3
reason = "The tooltip states the intended bonus."
in_game = true
read = "2026-10-23"
{flag}"#
            ),
        )
        .unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
        let missing = outcome.offenders.iter().any(|finding| {
            finding.name == "Reviewed Bonuses"
                && finding.detail.contains("description omits an amount or states a different one")
        });
        let stale = outcome.offenders.iter().any(|finding| {
            finding.detail.contains("skip flag with nothing to skip") && finding.detail.contains(target)
        });
        if (missing, stale) != (missing_amount, stale_flag) {
            failures.push(format!("{flagged} {target} {description}: expected ({missing_amount}, {stale_flag}), got ({missing}, {stale}): {outcome}"));
        }
        let template_finding = report
            .outcome("effect_templates_without_their_placeholders")
            .unwrap()
            .offenders
            .iter()
            .any(|finding| finding.name == "Reviewed Bonuses" && finding.detail.contains("T6"));
        assert_eq!(template_finding, description.contains("+3"), "8c is unaffected");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn description_skip_flags_resolve_nested_owner_kinds() {
    for (file, kind, qualifier, table) in [
        (
            "packs/shared/sets/legendary-hruits-influence.toml",
            "set_tier_bonus",
            "equipped_count 3, Wisdom / Artifact",
            "set_bonus_tier_effects",
        ),
        (
            "packs/shared/sockets/crafting-attuned-to-heroism-2/reviewed-wisdom.toml",
            "socket_option_bonus",
            "option \"Reviewed Wisdom\", Wisdom / Artifact",
            "socket_option_effects",
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let tree = scratch.path().join("data");
        copy_fixture_tree(&tree);
        let path = if kind == "socket_option_bonus" { tree.join(file) } else { input_file(&tree, file) };
        let original = if kind == "socket_option_bonus" {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            "label = 'crafting: attuned to heroism 2'\nname = 'Reviewed Wisdom'\n[[option]]\nname = 'Reviewed Wisdom'\n[[option.effect]]\neffect = 'Wisdom'\nbonus_type = 'Artifact'\nvalue = 3\n[[verification_request]]\nkind = 'socket_option_bonus'\nfield = 'value'\nqualifier = 'option \"Reviewed Wisdom\", Wisdom / Artifact'\nassumed = 3\nquestion = 'Does the recorded amount still apply?'\nraised = '2026-11-08'\n[[verification_request.source]]\nin_game = true\nread = '2026-11-08'\nsays = 'The recorded amount is three.'\n".to_string()
        } else {
            std::fs::read_to_string(&path).unwrap()
        };
        std::fs::write(path, format!("{original}\n[[game_bug_correction]]\nkind = {kind:?}\nfield = 'value'\nqualifier = {qualifier:?}\nintended = 4\nreason = 'The displayed intended amount differs from the granted amount.'\nin_game = true\nread = '2026-11-01'\nskip_description_check = true\n")).unwrap();
        let path = input_file(&tree, "effects/stats/wisdom.toml");
        let mut stat: toml::Value = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        stat["description_template"] = toml::Value::String("Grants +4 Artifact Wisdom.".into());
        std::fs::write(path, toml::to_string(&stat).unwrap()).unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
        let owner: i64 =
            db.query_row("SELECT owner_id FROM note_lines WHERE note_kind='game_bug'", [], |row| row.get(0)).unwrap();
        if kind == "socket_option_bonus" {
            assert_eq!(
                db.query_row(
                    "SELECT COUNT(*) FROM note_lines WHERE owner_kind='socket_option' AND owner_id=?1",
                    [owner],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                2
            );
            ddo_etl::tree::export_database(&db, &tree).unwrap();
            ddo_etl::tree::build_from_data(&tree, &mut Connection::open_in_memory().unwrap()).unwrap();
        }
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
        assert!(
            !outcome.offenders.iter().any(|finding| finding.detail.contains(&format!("{table} owner {owner},"))
                || finding.detail.contains("skip flag with nothing to skip")),
            "{outcome}"
        );
    }
}

#[test]
fn a_group_description_skip_covers_both_lines_and_becomes_stale_once() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let owner = input_file(&tree, "packs/shared/augments/named/storms-bulwark.toml");
    let original = std::fs::read_to_string(&owner).unwrap();
    std::fs::write(
        &owner,
        format!(
            r#"{original}
[[effect]]
name = "Doublestrike"
bonus_type = "Enhancement"
value = 3
[[effect]]
name = "Doubleshot"
bonus_type = "Enhancement"
value = 3
[[game_bug_correction]]
kind = "augment_bonus"
field = "lines"
qualifier = "Doublestrike, Doubleshot / Enhancement"
intended = [["Doublestrike", "Doubleshot"]]
reason = "The tooltip combines these bonuses."
in_game = true
read = "2026-10-23"
skip_description_check = true
"#
        ),
    )
    .unwrap();
    let stat = input_file(&tree, "effects/stats/doublestrike.toml");
    let original_stat = std::fs::read_to_string(&stat).unwrap();
    for (description, expected_stale) in [("Grants a combat bonus.", 0), ("Grants +{1}% Doublestrike.", 1)] {
        std::fs::write(&stat, format!("{original_stat}\ndescription_template = {description:?}\n")).unwrap();
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
        let line_count: i64 =
            db.query_row("SELECT COUNT(*) FROM note_lines WHERE note_kind = 'game_bug'", [], |row| row.get(0)).unwrap();
        assert_eq!(line_count, 2);
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
        let owner_id: i64 =
            db.query_row("SELECT id FROM augments WHERE name = 'Storm''s Bulwark'", [], |row| row.get(0)).unwrap();
        assert!(
            !outcome
                .offenders
                .iter()
                .any(|finding| finding.detail.contains(&format!("augment_effects owner {owner_id},"))),
            "{outcome}"
        );
        let stale = outcome
            .offenders
            .iter()
            .filter(|finding| {
                finding.name == "Storm's Bulwark" && finding.detail.contains("skip flag with nothing to skip")
            })
            .count();
        assert_eq!(stale, expected_stale, "{outcome}");
    }
}

#[test]
fn maximum_hit_point_lines_always_state_their_percent_unit() {
    let mut db = Connection::open_in_memory().unwrap();
    let production = fixtures_dir().join("../../../../data");
    ddo_etl::tree::build_from_data(&production, &mut db).unwrap();
    let mut checked = 0;
    for (table, owner_column) in
        [("augment_effects", "augment_id"), ("feat_effects", "feat_id"), ("set_bonus_tier_effects", "tier_id")]
    {
        for lines in ddo_api::served_effect_lines(&db, table, owner_column).unwrap().values() {
            for (_, line) in lines {
                let slug = &line["effect"]["slug"];
                if slug != "maximum-hit-points" && slug != "legendary-conditioning" {
                    continue;
                }
                let value = line["value"].as_i64().unwrap();
                let title = line["verbose_name"].as_str().unwrap();
                assert!(title.contains(&format!("+{value}%")), "{table}: {title}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 10);
}

#[test]
fn confirmed_percent_stats_render_units_on_their_real_set_lines() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let production = fixtures_dir().join("../../../../data");
    for path in [
        "effects/stats/cold-spell-critical-damage.toml",
        "effects/stats/missile-deflection.toml",
        "effects/stat-groups/doublestrike-and-doubleshot.toml",
        "effects/stat-groups/melee-and-ranged-attack-speed.toml",
        "effects/movement-speed-on-tumble.toml",
        "packs/shared/sets/frozen-wanderer.toml",
        "packs/shared/sets/dance-of-the-wind.toml",
        "packs/shared/sets/celerity.toml",
        "icons/sets/FrozenWanderer.png",
        "icons/sets/DanceOfTheWind.png",
        "icons/sets/Celerity.png",
    ] {
        let destination = tree.join(path);
        std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
        std::fs::copy(input_file(&production, path), destination).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let lines = ddo_api::served_effect_lines(&db, "set_bonus_tier_effects", "tier_id").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
    for (owner, stat, amount) in [
        ("Frozen Wanderer", "Cold Spell Critical Damage", 5),
        ("Dance of the Wind", "Missile Deflection", 5),
        ("Celerity", "Doublestrike and Doubleshot", 2),
    ] {
        let tier: i64 = db.query_row(
            "SELECT t.id FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id WHERE s.name=?1 AND t.equipped_count=2",
            [owner], |row| row.get(0)
        ).unwrap();
        assert_eq!(lines[&tier].len(), 1, "{owner}");
        assert_eq!(lines[&tier][0].1["verbose_name"], format!("+{amount}% Stacking Bonus to {stat}"), "{owner}");
        assert!(
            !outcome
                .offenders
                .iter()
                .any(|finding| finding.detail.contains(&format!("set_bonus_tier_effects owner {tier},"))),
            "{owner}: {outcome}"
        );
    }
}

#[test]
fn served_amount_check_distinguishes_restored_units_from_missing_units() {
    for (injected_sql, expected_cause) in [
        (
            "UPDATE effects SET description_template = REPLACE(description_template, '{1}%', '{1}')
          WHERE name = 'Doublestrike and Doubleshot'",
            None,
        ),
        (
            "UPDATE effects SET description_template = REPLACE(description_template, '{1}%', '{1}'),
          verbose_name_template = REPLACE(verbose_name_template, '{1}%', '{1}')
          WHERE name = 'Doublestrike and Doubleshot'",
            Some("unit missing"),
        ),
        (
            "UPDATE effects SET set_bonus_line_template = REPLACE(set_bonus_line_template, '{1}%', '{1}')
          WHERE name = 'Doublestrike and Doubleshot'",
            Some("unit missing"),
        ),
        (
            "UPDATE effects SET description_template = 'Grants a bonus to Doublestrike and Doubleshot.'
          WHERE name = 'Doublestrike and Doubleshot'",
            Some("description omits an amount or states a different one"),
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
        let findings = outcome
            .offenders
            .iter()
            .filter(|offender| offender.name == "Doublestrike and Doubleshot")
            .collect::<Vec<_>>();
        if let Some(cause) = expected_cause {
            assert!(findings.iter().any(|offender| offender.detail.contains(cause)), "{injected_sql}: {outcome}");
        } else {
            assert!(findings.is_empty(), "the renderer restores the unit: {findings:?}");
        }
    }
}

#[test]
fn a_named_line_may_leave_its_unit_to_its_description_and_a_stat_line_may_not() {
    const NAMED_LINE: &str = "INSERT INTO effects (name, slug, verbose_name_template, description_template)
         VALUES ('Unit Probe', 'unit-probe', 'Unit Probe +{1}', '+{1}% %b1 bonus.');
         INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
         SELECT probe.id, stat.id, 1, 0 FROM effects probe, effects stat
          WHERE probe.name = 'Unit Probe' AND stat.name = 'Doublestrike';
         INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, value2, sort_order)
         SELECT (SELECT MIN(id) FROM items), probe.id, (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 40, 41, 9999
           FROM effects probe WHERE probe.name = 'Unit Probe';";
    const STAT_LINE: &str = "INSERT INTO effect_aliases (effect_id, name, slug, verbose_name_template, sort_order)
         SELECT id, 'Unit Probe', 'unit-probe', 'Unit Probe +{1}', 99 FROM effects WHERE name = 'Doublestrike';
         INSERT INTO item_effects (item_id, alias, effect_id, bonus_type_id, value, sort_order)
         SELECT (SELECT MIN(id) FROM items), 'Unit Probe', stat.id, (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 40, 9999
           FROM effects stat WHERE stat.name = 'Doublestrike';";
    let without_a_unit = NAMED_LINE.replace("{1}%", "{1}");
    let with_another_amount = NAMED_LINE.replace("'Unit Probe +{1}'", "'Unit Probe +{2}'");
    for (injected_sql, is_listed) in
        [(NAMED_LINE, false), (&without_a_unit, true), (&with_another_amount, true), (STAT_LINE, true)]
    {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_descriptions_without_their_amounts").unwrap();
        let probe_is_listed = outcome.offenders.iter().any(|offender| offender.detail.contains("Unit Probe"));
        assert_eq!(probe_is_listed, is_listed, "{injected_sql}: {outcome}");
    }
}

#[test]
fn a_named_template_may_leave_its_constants_unit_to_its_description() {
    for (description, is_listed) in [("6% bonus.", false), ("6 bonus.", true), ("7% bonus.", true)] {
        let scratch = tempfile::tempdir().unwrap();
        let injected_sql = format!(
            "INSERT INTO effects (name, slug, verbose_name_template, description_template)
             VALUES ('Unit Probe II', 'unit-probe-ii', 'Unit Probe II +6', '{description}');
             INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, constant, bonus_type_id, sort_order)
             SELECT probe.id, stat.id, 0, 6, (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 0
               FROM effects probe, effects stat WHERE probe.name = 'Unit Probe II' AND stat.name = 'Doublestrike';"
        );
        let db = Connection::open(fixture_db_copy_with(scratch.path(), &injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_templates_without_their_placeholders").unwrap();
        let title_is_listed =
            outcome.offenders.iter().any(|offender| offender.name == "Unit Probe II" && offender.detail.contains("T6"));
        assert_eq!(title_is_listed, is_listed, "{description}: {outcome}");
    }
}

#[test]
fn shared_stat_set_report_lists_a_duplicate_but_not_a_constant_twin() {
    let scratch = tempfile::tempdir().unwrap();
    let exported = scratch.path().join("data");
    copy_fixture_tree(&exported);
    let frozen_thunderstorm = std::fs::read_to_string(input_file(
        &fixtures_dir().join("../../../../data"),
        "effects/power-of-the-frozen-thunderstorm.toml",
    ))
    .unwrap();
    std::fs::write(exported.join("effects/power-of-the-frozen-thunderstorm.toml"), &frozen_thunderstorm).unwrap();
    let constant = frozen_thunderstorm
        .replace("Power of the Frozen Thunderstorm", "Frozen Thunderstorm Constant")
        .replace("{1}", "30")
        .replace("amount_from = 1", "amount_from = 0\nconstant = 30");
    std::fs::write(exported.join("effects/frozen-thunderstorm-constant.toml"), constant).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&exported, &mut db).unwrap();
    db.execute_batch("INSERT INTO effects (name,slug,is_group,verbose_name_template,description_template)
        SELECT 'Frozen Thunderstorm Duplicate','frozen-thunderstorm-duplicate',1,verbose_name_template,description_template FROM effects WHERE name='Power of the Frozen Thunderstorm';
        INSERT INTO effect_bonuses (effect_id,target_effect_id,amount_from,scale,rounding,sort_order)
        SELECT (SELECT id FROM effects WHERE name='Frozen Thunderstorm Duplicate'),target_effect_id,amount_from,scale,rounding,sort_order FROM effect_bonuses WHERE effect_id=(SELECT id FROM effects WHERE name='Power of the Frozen Thunderstorm');").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effects_sharing_a_stat_set").expect("shared stat set report");
    let printed = format!("{outcome}");
    assert!(printed.contains("Power of the Frozen Thunderstorm"), "{printed}");
    assert!(printed.contains("Frozen Thunderstorm Duplicate"), "{printed}");
    for stat in ["Cold Spell Power", "Electric Spell Power", "Sonic Spell Power"] {
        assert!(printed.contains(stat), "{printed}");
    }
    assert!(!printed.contains("Frozen Thunderstorm Constant"), "{printed}");
    assert_eq!(outcome.status, CheckStatus::Failed);
}

#[test]
fn a_recorded_verdict_settles_an_effect_against_the_default_of_its_stat_set_only() {
    let link_probe = |name: &str, verdict: &str, stats: &[&str]| {
        let slug = name.to_lowercase().replace(' ', "-");
        let bonuses = stats.iter().zip(1..).map(|(stat, slot)| {
            format!(
                "INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
                 SELECT probe.id, stat.id, {slot}, {slot} FROM effects probe, effects stat
                  WHERE probe.slug = '{slug}' AND stat.name = '{stat}';"
            )
        });
        format!(
            "INSERT INTO effects (name, slug, verbose_name_template, description_template, stat_set_verdict, stat_set_reason)
             VALUES ('{name}', '{slug}', '%b1 {name} +{{1}}', '{{1}} and {{2}} %b1 bonus.', {verdict});
             {}
             INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, value2, sort_order)
             SELECT (SELECT MIN(id) FROM items), id, (SELECT id FROM bonus_types WHERE name = 'Exceptional'), 3, 5,
                    (SELECT COALESCE(MAX(sort_order), 0) + 1 FROM item_effects)
               FROM effects WHERE slug = '{slug}';",
            bonuses.collect::<String>()
        )
    };
    const BOTH_STATS: &[&str] = &["Sneak Attack Hit", "Sneak Attack Damage"];
    const DISTINCT: &str = "'distinct', 'the game prints another name'";
    let default_grouping = "INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, value2, sort_order)
         SELECT (SELECT MIN(id) FROM items), id, (SELECT id FROM bonus_types WHERE name = 'Exceptional'), 3, 5,
                (SELECT MAX(sort_order) + 1 FROM item_effects) FROM effects WHERE name = 'Deception';";
    let declared = link_probe("Declared Probe", DISTINCT, BOTH_STATS);
    let undeclared = link_probe("Undeclared Probe", "NULL, NULL", BOTH_STATS);
    let second_declared = link_probe("Second Declared Probe", DISTINCT, BOTH_STATS);
    let partly_sharing = link_probe("Partial Probe", "NULL, NULL", &["Sneak Attack Hit"]);
    for (injected_sql, expected_lines) in [
        (format!("{default_grouping}{declared}"), vec![]),
        (
            format!("{default_grouping}{undeclared}"),
            vec![
                ("Sneak Attack Damage / Exceptional", "Deception,Undeclared Probe"),
                ("Sneak Attack Hit / Exceptional", "Deception,Undeclared Probe"),
            ],
        ),
        (
            format!("{default_grouping}{declared}{partly_sharing}"),
            vec![("Sneak Attack Hit / Exceptional", "Deception,Declared Probe,Partial Probe")],
        ),
        (
            format!("{default_grouping}{declared}{second_declared}"),
            vec![
                ("Sneak Attack Damage / Exceptional", "Declared Probe,Second Declared Probe"),
                ("Sneak Attack Hit / Exceptional", "Declared Probe,Second Declared Probe"),
            ],
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), &injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_families_sharing_stat_and_type").unwrap();
        let listed_lines = outcome
            .offenders
            .iter()
            .filter(|offender| offender.name.ends_with(" / Exceptional"))
            .map(|offender| (offender.name.as_str(), offender.detail.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(listed_lines, expected_lines, "{injected_sql}");
    }
}

fn check_db_output(db_path: &Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.arg("check-db").arg(db_path);
    for table in TABLES_EMPTY_IN_FIXTURES {
        command.args(["--allow-empty-table", table]);
    }
    command.output().unwrap()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn database_checks_need_no_xml_or_data_files() {
    let db = Connection::open(fixture_db_built_once()).unwrap();
    let options = fixture_options();
    let report = integrity_report(&db, &options).unwrap();
    assert!(report.failed_hard_check_names().is_empty(), "{report}");
    assert_ne!(report.outcome("effect_types_not_classified").unwrap().status, CheckStatus::Skipped);
    for check in [
        "buff_types_not_classified",
        "effect_definitions_with_partially_mapped_targets",
        "no_stale_corrections",
        "drop_text_disagrees_with_quest_loot",
    ] {
        assert!(report.outcome(check).is_none(), "retired input check {check} must not run against a database");
    }
}

#[test]
fn wiki_wand_has_weapon_stats_and_round_trips() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let source = input_file(&fixtures_dir(), "wiki-items/fixture-wiki-wand.toml");
    let destination = tree.join("packs/free-to-play/quests/the-grotto/gear/fixture-wiki-wand.toml");
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
    std::fs::copy(source, destination).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let weapon = db.query_row("SELECT type.name,stats.handedness,stats.base_dice_count,stats.base_dice_sides FROM item_weapon_stats stats JOIN weapon_types type ON type.id=stats.weapon_type_id JOIN items item ON item.id=stats.item_id WHERE item.name='Fixture Wiki Wand'", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<i64>>(2)?, row.get::<_, Option<i64>>(3)?))).unwrap();
    assert_eq!(weapon, ("Wand".into(), "One-handed".into(), None, None));
    assert_eq!(
        integrity_report(&db, &fixture_options())
            .unwrap()
            .outcome("weapon_and_armor_stats_match_category")
            .unwrap()
            .status,
        CheckStatus::Passed
    );
    ddo_etl::tree::export_database(&db, &tree).unwrap();
    xtask::round_trip::verify_round_trip(&tree).unwrap();
    db.execute("DELETE FROM item_weapon_stats WHERE item_id=(SELECT id FROM items WHERE name='Fixture Wiki Wand')", [])
        .unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let check = report.outcome("weapon_and_armor_stats_match_category").unwrap();
    assert_eq!(check.status, CheckStatus::Failed);
    assert_eq!(check.offenders.len(), 1);
    assert_eq!(check.offenders[0].name, "Fixture Wiki Wand");
}

#[test]
fn clean_fixture_database_passes_every_hard_check() {
    let db = Connection::open(fixture_db_built_once()).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();

    assert_eq!(report.failed_hard_check_names(), Vec::<&str>::new(), "{report}");
    for check in INTEGRITY_CHECKS.iter().filter(|check| check.severity == Severity::Hard) {
        let outcome = report.outcome(check.name).unwrap_or_else(|| panic!("no outcome for {}", check.name));
        assert!(matches!(outcome.status, CheckStatus::Passed | CheckStatus::Skipped), "{report}");
    }
}

#[test]
fn clean_fixture_database_exits_zero_and_prints_every_check() {
    let output = check_db_output(fixture_db_built_once());
    let stdout = stdout_of(&output);

    assert!(output.status.success(), "{stdout}{}", String::from_utf8_lossy(&output.stderr));
    for check in INTEGRITY_CHECKS {
        assert!(stdout.lines().any(|line| line.starts_with(&format!("check {}: ", check.name))), "{stdout}");
    }
    assert!(stdout.lines().any(|line| line == "check raid_loot_only_on_raids: ok"), "{stdout}");
}

#[test]
fn duplicate_pack_names_after_normalization_fail() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(),
        "INSERT INTO adventure_packs(name,slug) SELECT 'The ' || name, 'the-' || slug FROM adventure_packs WHERE name NOT LIKE 'The %' LIMIT 1;");
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("adventure_pack_names_distinct").unwrap().status, CheckStatus::Failed);
}

#[test]
fn a_source_named_only_inside_a_prerequisite_clause_fails() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(),
        "UPDATE quest_drops SET drop_text_segment = 'Stealing from Sorcere (requires completion of Sleeping with the Fishes)',
         source_match = 'Sleeping with the Fishes' WHERE id = (SELECT MIN(id) FROM quest_drops);");
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("sources_not_from_prerequisite_clauses").unwrap().status, CheckStatus::Failed);
}

#[test]
fn a_crafting_station_in_quests_fails() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(),
        "INSERT INTO crafting_systems(name,page,slug) SELECT name, 'https://ddowiki.com/page/Ritual_Table', slug FROM quests LIMIT 1;");
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("quests_not_crafting_systems").unwrap().status, CheckStatus::Failed);
}

#[test]
fn pending_quest_version_difference_warns_without_failing_the_hard_rule() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT OR IGNORE INTO adventure_packs (name, slug) VALUES ('Integrity Heroic Pack', 'integrity-heroic-pack'), ('Integrity Epic Pack', 'integrity-epic-pack');
         INSERT INTO quests (name, pack_id, level, slug) VALUES
           ('Dr. Rushmore''s Mansion - Picture Portals',
            (SELECT id FROM adventure_packs WHERE name = 'Integrity Heroic Pack'), 15, 'dr-rushmores-mansion-picture-portals'),
           ('Dr. Rushmore''s Mansion - Picture Portals - EPIC',
            (SELECT id FROM adventure_packs WHERE name = 'Integrity Epic Pack'), 25, 'dr-rushmores-mansion-picture-portals-epic');
         INSERT INTO pack_exceptions (pack_name, rule, row_index, entity_kind, entity_name, reason, url, read) VALUES
           ('Integrity Epic Pack', 'quest', 0, 'quest', 'Dr. Rushmore''s Mansion - Picture Portals - EPIC',
            'Heroic Integrity Heroic Pack and epic Integrity Epic Pack require a wiki pack comparison.',
            'https://ddowiki.com/page/Vaults_of_the_Artificers', '2026-10-07');",
    );
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("quest_versions_match_heroic_pack_and_patron").unwrap().status, CheckStatus::Passed);
    assert_eq!(report.outcome("quest_versions_pending_wiki_read").unwrap().status, CheckStatus::Warned);
}

#[test]
fn legendary_quest_version_matches_a_heroic_name_with_an_article() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT OR IGNORE INTO adventure_packs (name, slug) VALUES ('Integrity Heroic Pack', 'integrity-heroic-pack'), ('Integrity Legendary Pack', 'integrity-legendary-pack');
         INSERT INTO quests (name, pack_id, level, slug) VALUES
           ('The Integrity Article Quest', (SELECT id FROM adventure_packs WHERE name = 'Integrity Heroic Pack'), 10, 'the-integrity-article-quest'),
           ('Legendary Integrity Article Quest',
            (SELECT id FROM adventure_packs WHERE name = 'Integrity Legendary Pack'), 32, 'legendary-integrity-article-quest');",
    );
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("quest_versions_match_heroic_pack_and_patron").unwrap().status, CheckStatus::Failed);
}

#[test]
fn cross_pack_drop_and_multi_patron_pack_are_warned() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO adventure_packs(name,slug) VALUES ('Unreviewed Second Pack','unreviewed-second-pack');
         INSERT INTO pack_drops(owner_kind,pack_id,owner_id,loot_type,is_rare)
           SELECT 'item', last_insert_rowid(), MIN(id), 'chest', 0 FROM items;
         INSERT INTO patrons(name,slug) VALUES ('Unreviewed Patron','unreviewed-patron');
         INSERT INTO quests(name,pack_id,patron_id,slug)
           SELECT 'Unreviewed Quest', pack_id, last_insert_rowid(), 'unreviewed-quest' FROM quests WHERE pack_id IS NOT NULL AND patron_id IS NOT NULL LIMIT 1;",
    );
    let report = integrity_report(&Connection::open(db_path).unwrap(), &fixture_options()).unwrap();
    assert_eq!(report.outcome("items_spanning_packs").unwrap().status, CheckStatus::Warned);
    assert_eq!(report.outcome("packs_with_several_patrons").unwrap().status, CheckStatus::Warned);
}

#[test]
fn effect_line_rendering_faults_fail_the_hard_check() {
    for (column, template, should_fail) in [
        ("description_template", "%b1 Enhancement bonus to Strength.", true),
        ("description_template", "Gain {3} bonus to Strength.", true),
        ("verbose_name_template", "%b1 Enhancement bonus to Strength.", false),
    ] {
        let work_dir = tempfile::tempdir().unwrap();
        let db_path = fixture_db_copy_in(work_dir.path());
        let db = Connection::open(&db_path).unwrap();
        db.execute("UPDATE effects SET home_bonus_type_id = NULL WHERE name = 'Strength'", []).unwrap();
        db.execute(&format!("UPDATE effects SET {column} = ?1 WHERE name = 'Strength'"), [template]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("effect_line_rendering_tokens").unwrap();
        assert_eq!(outcome.status == CheckStatus::Failed, should_fail, "{column}: {template}: {report}");
    }
}

#[test]
fn text_only_effect_named_after_a_stat_is_warned() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('hitpoints', 'hitpoints', 'hitpoints');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 999);",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effects_named_after_stats").unwrap();
    assert!(outcome.offenders.iter().any(|offender| offender.name == "hitpoints"));
}

#[test]
fn a_link_granting_only_zero_bonuses_is_warned() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "UPDATE item_effects SET value = 0 WHERE item_id =
           (SELECT id FROM items WHERE name = 'Ship Kickers')
           AND effect_id = (SELECT id FROM effects WHERE name = 'Riposte');",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effect_links_with_only_zero_bonuses").unwrap();
    assert!(outcome.offenders.iter().any(|offender| offender.name == "Riposte"));
    let bonus_count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM owner_bonuses WHERE owner_kind = 'item'
             AND owner_id = (SELECT id FROM items WHERE name = 'Ship Kickers')
             AND via_effect_id = (SELECT id FROM effects WHERE name = 'Riposte')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(bonus_count, 0);
}

#[test]
fn identifier_like_effect_names_are_warned() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('CamelCase', 'Camel Case', 'camelcase');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 999);
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Telekinetic117', 'Telekinetic 117', 'telekinetic117');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 998);
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Probe Guard +3', '%b1 Probe Guard +3', 'probe-guard-3');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Probe Spikes 4 D 6', 'Probe Spikes', 'probe-spikes-4-d-6');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Parrying Number', 'Parrying', 'parrying-number');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Riposte Riposte', 'Riposte', 'riposte-riposte');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Feat Elusive Target', 'Elusive Target', 'feat-elusive-target');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Penalty Good', 'Penalty', 'penalty-good');
         INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Energy Absorption Negative', 'Absorption', 'energy-absorption-negative');",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("effects_named_like_identifiers").unwrap();
    assert!(outcome.offenders.iter().any(|offender| offender.name == "CamelCase"));
    assert!(outcome.offenders.iter().any(|offender| offender.name == "Telekinetic117"));
    assert!(!outcome.offenders.iter().any(|offender| offender.name == "Probe Guard +3"), "{outcome}");
    for name in [
        "Probe Spikes 4 D 6",
        "Parrying Number",
        "Riposte Riposte",
        "Feat Elusive Target",
        "Penalty Good",
        "Energy Absorption Negative",
    ] {
        assert!(outcome.offenders.iter().any(|offender| offender.name == name), "{name}");
    }
}

#[test]
fn a_pack_wide_drop_with_the_same_or_unknown_quest_chest_is_hard() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), PACK_QUEST_OVERLAP_SQL);
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("pack_wide_drops_repeat_quest_drops").unwrap();
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), 1);
}

#[test]
fn raid_loot_from_a_quest_that_is_no_raid_fails_and_exits_non_zero() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), &probe_quest_source_insert(false, "raid", "NULL"));

    let output = check_db_output(&db_path);
    let stdout = stdout_of(&output);

    assert!(!output.status.success(), "{stdout}");
    assert!(stdout.lines().any(|line| line == "check raid_loot_only_on_raids: FAIL (1 offender)"), "{stdout}");
    assert!(stdout.contains("Integrity Probe Quest"), "{stdout}");
    assert!(stdout.lines().any(|line| line == "check trees_have_enhancements: ok"), "{stdout}");
}

#[test]
fn raid_chest_loot_without_chest_text_fails_and_exits_non_zero() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), &probe_quest_source_insert(true, "chest", "NULL"));

    let output = check_db_output(&db_path);
    let stdout = stdout_of(&output);

    assert!(!output.status.success(), "check-db accepted chest loot from a raid");
    assert!(
        stdout.lines().any(|line| line == "check raid_quest_drops_are_not_chest_loot: FAIL (1 offender)"),
        "{stdout}"
    );
}

#[test]
fn raid_chest_loot_reports_every_item_and_augment_drop_but_skips_rewards() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), &probe_quest_source_insert(true, "reward", "NULL"));
    let db = Connection::open(db_path).unwrap();
    for index in 1..=10 {
        insert_probe_quest_chest(&db, Some(&format!("Chest {index}")));
    }
    db.execute_batch(
        "INSERT INTO quest_drops (owner_kind, quest_id, owner_id, loot_type)
         SELECT 'augment', q.id, a.id, 'chest' FROM quests q, augments a
         WHERE q.slug = 'integrity-probe-quest' AND a.slug = 'blinding-fear';",
    )
    .unwrap();

    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("raid_quest_drops_are_not_chest_loot").expect("raid chest loot check");
    let printed = outcome.to_string();
    assert!(printed.contains("FAIL (11 offenders)"), "{printed}");
    assert_eq!(printed.matches("Celestial Emerald Ring").count(), 10, "{printed}");
    assert!(printed.contains("Blinding Fear"), "{printed}");
}

fn insert_probe_quest_chest(db: &Connection, chest: Option<&str>) {
    let inserted = db
        .execute(
            "INSERT INTO quest_drops (owner_kind, quest_id, owner_id, loot_type, chest)
         SELECT 'item', q.id, i.id, 'chest', ?1 FROM quests q, items i
         WHERE q.slug = 'integrity-probe-quest' AND i.slug = 'celestial-emerald-ring'",
            [chest],
        )
        .unwrap();
    assert_eq!(inserted, 1);
}

fn insert_feywild_chest(db: &Connection, chest: Option<&str>) {
    let inserted = db
        .execute(
            "INSERT INTO pack_drops (owner_kind, pack_id, owner_id, loot_type, chest)
         SELECT 'augment', p.id, a.id, 'chest', ?1 FROM adventure_packs p, augments a
         WHERE p.slug = 'fables-of-the-feywild' AND a.slug = 'blinding-fear'",
            [chest],
        )
        .unwrap();
    assert_eq!(inserted, 1);
}

#[test]
fn chest_spellings_are_compared_only_within_one_quest_or_pack() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(scratch.path(), &probe_quest_insert(false))).unwrap();
    for chest in ["wood woad chest", "wood woads chest", "althea's chest", "end-chest", "drow area: north"] {
        insert_probe_quest_chest(&db, Some(chest));
    }
    for chest in ["althea chest", "end chest", "drow area north", "rightside chest"] {
        insert_feywild_chest(&db, Some(chest));
    }
    let check = "drop_chests_have_one_spelling";
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(report.outcome(check).unwrap().status, CheckStatus::Passed, "{report}");
    for chest in ["ALTHEA'S CHEST", "end-chest", "drow area: north", "right side chest"] {
        insert_feywild_chest(&db, Some(chest));
    }
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome(check).unwrap();
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), 4, "{outcome}");
    assert!(outcome.offenders.iter().all(|row| row.name == "Fables of the Feywild"));
}

#[test]
fn drop_chests_report_every_non_place_for_quests_and_packs() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(scratch.path(), &probe_quest_insert(false))).unwrap();
    let too_long = "é".repeat(81);
    let invalid = [
        "any chest or trade with Steps Obliss",
        "Turn in 10 Adamantine Ore",
        &too_long,
        "the opening room of",
        "side room next to",
        "hallway leading from",
        "althea 's chest",
        "Althea 's: end chest",
        "Hero 's-chest",
        "Dragon ’s: left chest",
        "Bluto 's+end chest",
        "''burket chest''",
        "garos ' chest",
        "<sup>1</sup>end chest",
        "proud kobold chieftainâ\u{80}\u{8e}'s chest",
        "proud kobold chieftainâ\u{200e}'s chest",
        "chieftainâ's chest",
        "chieftain\u{200e}'s chest",
    ];
    let valid = [
        "end chest, the other chest",
        "chest after defeating Burket and Snarla",
        "green key room",
        "roof",
        "end chest, 'granny' optional chest",
        "'granny' optional chest",
        "'supply camp' end chest",
        "dinks' chest",
        "brine’s chest",
        &"é".repeat(80),
    ];
    for chest in valid.into_iter().map(Some).chain([None]).chain(invalid.map(Some)) {
        insert_probe_quest_chest(&db, chest);
        insert_feywild_chest(&db, chest);
    }

    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("drop_chests_name_only_places").expect("drop chest check");
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), invalid.len() * 2, "{outcome}");
    let printed = outcome.to_string();
    for (owner, source) in
        [("Celestial Emerald Ring", "Integrity Probe Quest"), ("Blinding Fear", "Fables of the Feywild")]
    {
        for chest in invalid {
            assert!(
                printed.lines().any(|line| line.contains(owner) && line.contains(source) && line.contains(chest)),
                "{printed}"
            );
        }
    }
}

#[test]
fn a_warning_never_fails_the_command() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('hitpoints', 'hitpoints', 'hitpoints');
         INSERT INTO items (name, slot_id, item_category, wiki_url, drop_location, minimum_level, slug)
         VALUES ('Integrity Probe Ring', (SELECT id FROM equipment_slots WHERE name = 'Ring'), 'Jewelry',
                 'https://ddowiki.com/page/Item:Integrity_Probe_Ring', 'Nowhere Keep, chest', 1, 'integrity-probe-ring');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'hitpoints'), 999);",
    );

    let output = check_db_output(&db_path);
    let stdout = stdout_of(&output);

    assert!(output.status.success(), "{stdout}");
    assert!(stdout.lines().any(|line| line.starts_with("check items_without_a_source: WARN (")), "{stdout}");
    assert!(stdout.lines().any(|line| line.starts_with("check effects_named_after_stats: WARN (")), "{stdout}");
}

#[test]
fn items_with_a_source_but_no_pack_counts_items_by_kind_and_excludes_unrelated_items() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "UPDATE vendors SET pack_id = NULL;
         UPDATE crafting_systems SET pack_id = NULL;
         INSERT INTO vendor_offers (vendor_id, owner_kind, owner_id)
         SELECT v.id, 'item', i.id FROM vendors v JOIN items i ON i.name = 'Thunder-Forged Orb';
         INSERT INTO vendor_offers (vendor_id, owner_kind, owner_id)
         SELECT v.id, 'item', i.id FROM vendors v JOIN items i ON i.name = 'Ratkiller (legacy) (level 4)';
         INSERT INTO vendor_offer_costs (offer_id, currency_id, quantity, sort_order)
         SELECT o.id, c.id, 1, 0 FROM vendor_offers o JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id
         JOIN vendor_currencies c ON c.name='Planar Shard'
         WHERE i.name IN ('Thunder-Forged Orb','Ratkiller (legacy) (level 4)');",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("items_with_a_source_but_no_pack").expect("the missing-pack warning is registered");
    assert_eq!(outcome.severity, Severity::Warn);
    assert_eq!(outcome.status, CheckStatus::Warned);
    assert_eq!(
        outcome.offenders.iter().map(|offender| offender.name.as_str()).collect::<Vec<_>>(),
        [
            "Ethereal Great Crossbow",
            "Second Test Crafted Ring",
            "Test Cannith Crafted Ring",
            "Thunder-Forged Orb",
            "Visor of Fraz-Urb'luu"
        ]
    );
    assert!(
        outcome.notes.iter().any(|note| note.contains("crafting_system: 4") && note.contains("vendor: 2")),
        "{report}"
    );
    let output = check_db_output(&db_path);
    assert!(output.status.success(), "{}", stdout_of(&output));
    assert!(stdout_of(&output).contains("check items_with_a_source_but_no_pack: WARN (5 offenders)"));
}

fn integrity_pair_effects_sql() -> &'static str {
    "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Pair', '%b1 Integrity Pair +{1}', 'integrity-pair');
     INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
     VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'Strength'), 1, 0);
     INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
     VALUES ((SELECT id FROM effects WHERE name = 'Integrity Pair'),
             (SELECT id FROM effects WHERE name = 'Dexterity'), 1, 1);
     INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Overlap', '%b1 Integrity Overlap +{1}', 'integrity-overlap');
     INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
     VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'Strength'), 1, 0);
     INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
     VALUES ((SELECT id FROM effects WHERE name = 'Integrity Overlap'),
             (SELECT id FROM effects WHERE name = 'Constitution'), 1, 1);"
}

fn link_item_sql(item_id_sql: &str, effect_name: &str, link_order: i64) -> String {
    format!(
        "INSERT INTO item_effects (item_id, effect_id, value, bonus_type_id, sort_order)
         VALUES (({item_id_sql}), (SELECT id FROM effects WHERE name = '{effect_name}'), 5,
                 (SELECT id FROM bonus_types WHERE name = 'Enhancement'), {link_order});"
    )
}

#[test]
fn a_link_whose_bonuses_another_link_already_grants_is_warned_but_a_partial_overlap_is_not() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        &format!(
            "{} {} {} {} {} {} {}",
            integrity_pair_effects_sql(),
            probe_ring_insert("Integrity Contained Ring"),
            probe_ring_insert("Integrity Overlapping Ring"),
            link_item_sql("SELECT id FROM items WHERE name = 'Integrity Contained Ring'", "Integrity Pair", 0),
            link_item_sql("SELECT id FROM items WHERE name = 'Integrity Contained Ring'", "Strength", 1),
            link_item_sql("SELECT id FROM items WHERE name = 'Integrity Overlapping Ring'", "Integrity Pair", 0),
            link_item_sql("SELECT id FROM items WHERE name = 'Integrity Overlapping Ring'", "Integrity Overlap", 1),
        ),
    );
    let db = Connection::open(&db_path).unwrap();
    let item_named =
        |name: &str| -> i64 { db.query_row("SELECT id FROM items WHERE name = ?1", [name], |row| row.get(0)).unwrap() };
    let first_item = item_named("Integrity Contained Ring");
    let last_item = item_named("Integrity Overlapping Ring");
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("owner_bonuses_repeated_across_links").unwrap();
    assert_eq!(outcome.status, CheckStatus::Warned, "{report}");
    assert!(
        outcome.offenders.iter().any(|offender| offender.id == Some(first_item)
            && offender.detail.contains("Strength")
            && offender.detail.contains("Integrity Pair")),
        "{report}"
    );
    assert!(!outcome.offenders.iter().any(|offender| offender.id == Some(last_item)), "{report}");
    assert!(!outcome.top_details.is_empty(), "{report}");
    let hard = report.outcome("owner_stat_links_repeat_effect_links").unwrap();
    assert_eq!(hard.status, CheckStatus::Failed, "{report}");
    assert!(hard.offenders.iter().any(|offender| offender.id == Some(first_item)), "{report}");
    assert!(!hard.offenders.iter().any(|offender| offender.id == Some(last_item)), "{report}");
}

struct InjectedViolation {
    uses_authored_data: bool,
    check_name: &'static str,
    injected_sql: String,
    offender_name: &'static str,
}

fn violation(check_name: &'static str, injected_sql: &str, offender_name: &'static str) -> InjectedViolation {
    InjectedViolation { check_name, injected_sql: injected_sql.to_string(), offender_name, uses_authored_data: false }
}

fn item_acceptance_violations() -> Vec<InjectedViolation> {
    let mut violations = vec![
        violation(
            "item_rules_match_enough_non_legacy_items",
            "DELETE FROM item_rule_alternatives;",
            "Fixture Attuned Weapons",
        ),
        violation(
            "item_rule_condition_values_match_an_item",
            "INSERT INTO item_rule_conditions(alternative_id,fact,value,sort_order)
             SELECT (SELECT MIN(id) FROM item_rule_alternatives),'equipment_slot',name,sort_order
             FROM (SELECT 'Goggles' name,0 sort_order UNION ALL SELECT 'Ring',1 UNION ALL SELECT 'Trinket',2
                   UNION ALL SELECT 'Head',3 UNION ALL SELECT 'Wrst',4);",
            "Fixture Attuned Weapons",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE item_rules SET requirement='The reader found this in the page table.';",
            "Fixture Attuned Weapons",
        ),
        violation(
            "item_lists_and_rules_are_not_duplicated",
            "INSERT INTO item_lists(slug,name) VALUES ('copied-items','Copied Items');
             INSERT INTO item_list_members(list_id,item_id,sort_order)
             SELECT (SELECT id FROM item_lists WHERE slug='copied-items'),item_id,1-sort_order
             FROM item_list_members WHERE list_id=(SELECT id FROM item_lists WHERE slug='fixture-trade-items');",
            "Fixture Trade Items",
        ),
        violation(
            "item_lists_and_rules_are_not_duplicated",
            "INSERT INTO item_rules(slug,name,requirement) SELECT 'copied-rule','Copied Rule',requirement FROM item_rules;
             INSERT INTO item_rule_alternatives(item_rule_id,sort_order)
             SELECT (SELECT id FROM item_rules WHERE slug='copied-rule'),1-sort_order FROM item_rule_alternatives;
             INSERT INTO item_rule_conditions(alternative_id,fact,value,sort_order)
             SELECT copied.id,condition.fact,condition.value,condition.sort_order
             FROM item_rule_conditions condition JOIN item_rule_alternatives original ON original.id=condition.alternative_id
             JOIN item_rule_alternatives copied ON copied.sort_order=1-original.sort_order
             WHERE copied.item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule');",
            "Fixture Attuned Weapons",
        ),
    ];
    for (kind, check_name, offender_name) in [
        (ddo_model::enums::CostLineKind::ItemList, "item_lists_hold_the_quantity_asked", "Fixture Trade Items"),
        (
            ddo_model::enums::CostLineKind::ItemRule,
            "item_rules_match_enough_non_legacy_items",
            "Fixture Attuned Weapons",
        ),
    ] {
        let column = kind.column();
        let records = kind.table_name();
        let mut deletions = String::new();
        for table in ["crafting_recipe_ingredients", "crafting_recipe_group_costs", "vendor_offer_costs"] {
            let cleared = ddo_model::enums::CostLineKind::ALL
                .iter()
                .filter(|other| {
                    **other != kind
                        && (table == "vendor_offer_costs" || **other != ddo_model::enums::CostLineKind::VendorCurrency)
                })
                .map(|other| format!("{}=NULL", other.column()))
                .collect::<Vec<_>>()
                .join(",");
            violations.push(violation(
                check_name,
                &format!(
                    "UPDATE {table} SET {cleared},{column}=(SELECT MIN(id) FROM {records}),
                 quantity=(SELECT COUNT(*)+1 FROM accepted_items accepted JOIN items item ON item.id=accepted.item_id
                           WHERE accepted.{column}=(SELECT MIN(id) FROM {records}) AND ({} OR NOT item.is_legacy))
                 WHERE rowid=(SELECT rowid FROM {table} ORDER BY {column} IS NULL,rowid LIMIT 1);",
                    kind == ddo_model::enums::CostLineKind::ItemList
                ),
                offender_name,
            ));
            deletions.push_str(&format!("DELETE FROM {table} WHERE {column} IS NOT NULL;"));
        }
        violations.push(violation("item_lists_and_rules_are_used", &deletions, offender_name));
    }
    violations
}

#[test]
fn recipe_output_checks_reject_each_injected_violation() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let baseline = integrity_report(&db, &fixture_options()).unwrap();
    let item = "(SELECT id FROM items WHERE name='Test Cannith Crafted Ring')";
    let other_system = "(SELECT id FROM crafting_systems WHERE name='Thunder-Forged')";
    let cases = [
        ("crafted_items_have_a_making_recipe_or_a_reason",format!("UPDATE crafting_outputs SET no_recipe_reason='Receives upgrades here.' WHERE owner_kind='item' AND owner_id={item}"),"Test Cannith Crafted Ring"),
        ("crafted_items_have_a_making_recipe_or_a_reason",format!("DELETE FROM crafting_recipe_items WHERE item_id={item}; UPDATE crafting_outputs SET no_recipe_reason=NULL WHERE owner_kind='item' AND owner_id={item}"),"Test Cannith Crafted Ring"),
        ("recipe_items_are_sourced_to_their_system",format!("INSERT INTO crafting_recipe_items (recipe_id,item_id,sort_order) SELECT MIN(id),{item},999 FROM crafting_recipes WHERE system_id={other_system}"),"Test Cannith Crafted Ring"),
        ("crafted_items_come_from_one_system",format!("INSERT INTO crafting_outputs (crafting_system_id,owner_kind,owner_id) VALUES ({other_system},'item',{item})"),"Test Cannith Crafted Ring"),
        ("crafting_text_has_no_reader_commentary",format!("UPDATE crafting_outputs SET no_recipe_reason='The reader saw no screenshot.' WHERE owner_kind='item' AND owner_id={item}"),"Test Cannith Crafted Ring"),
    ];
    let mut missed = Vec::new();
    for (name, sql, expected_name) in cases {
        assert_eq!(baseline.outcome(name).unwrap().status, CheckStatus::Passed, "{name}");
        db.execute_batch("SAVEPOINT recipe_probe").unwrap();
        db.execute_batch(&sql).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        match report.outcome(name) {
            Some(outcome) if outcome.status == CheckStatus::Failed => {
                assert!(outcome.offenders.iter().any(|offender| offender.name.contains(expected_name)), "{outcome}");
                println!("injected {name}: {outcome}");
            }
            outcome => missed.push(format!(
                "{name}: {}",
                outcome.map_or("missing check".into(), |outcome| format!("{:?}", outcome.status))
            )),
        }
        db.execute_batch("ROLLBACK TO recipe_probe; RELEASE recipe_probe").unwrap();
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn item_recipe_reasons_and_unambiguous_recipe_suggestions() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let item: i64 =
        db.query_row("SELECT id FROM items WHERE name='Test Cannith Crafted Ring'", [], |row| row.get(0)).unwrap();
    let system: i64 =
        db.query_row("SELECT id FROM crafting_systems WHERE name='Test Upgrade Altar'", [], |row| row.get(0)).unwrap();
    db.execute("DELETE FROM crafting_recipe_items WHERE item_id=?1", [item]).unwrap();
    db.execute("UPDATE crafting_outputs SET no_recipe_reason=NULL WHERE owner_kind='item' AND owner_id=?1", [item])
        .unwrap();
    let has_offender = || {
        integrity_report(&db, &fixture_options())
            .unwrap()
            .outcome("crafted_items_have_a_making_recipe_or_a_reason")
            .unwrap()
            .offenders
            .iter()
            .any(|offender| offender.id == Some(item))
    };
    assert!(has_offender());
    db.execute(
        "INSERT INTO quest_drops(quest_id,owner_kind,owner_id,loot_type) SELECT MIN(id),'item',?1,'chest' FROM quests",
        [item],
    )
    .unwrap();
    assert!(has_offender());
    db.execute("DELETE FROM quest_drops WHERE owner_kind='item' AND owner_id=?1", [item]).unwrap();
    db.execute("INSERT INTO crafting_recipes(system_id,tier,option,sort_order) VALUES (?1,'heroic','Test Cannith Crafted Ring',999)",[system]).unwrap();
    let details = || {
        integrity_report(&db, &fixture_options())
            .unwrap()
            .outcome("crafted_items_have_a_making_recipe_or_a_reason")
            .unwrap()
            .offenders
            .iter()
            .find(|offender| offender.id == Some(item))
            .unwrap()
            .detail
            .clone()
    };
    assert!(details().contains("candidate recipe"), "{}", details());
    db.execute("INSERT INTO crafting_recipes(system_id,tier,option,sort_order) VALUES (?1,'epic','Test Cannith Crafted Ring',1000)",[system]).unwrap();
    assert!(!details().contains("candidate recipe"), "{}", details());
    db.execute("UPDATE crafting_outputs SET no_recipe_reason='Receives upgrades here.' WHERE owner_kind='item' AND owner_id=?1",[item]).unwrap();
    assert!(!has_offender());
}

#[test]
fn making_recipe_or_reason_is_exclusive_for_non_legacy_items() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let item: i64 =
        db.query_row("SELECT id FROM items WHERE name='Test Cannith Crafted Ring'", [], |row| row.get(0)).unwrap();
    for legacy in [false, true] {
        for linked in [false, true] {
            for reason in [false, true] {
                db.execute_batch("SAVEPOINT recipe_state").unwrap();
                db.execute("UPDATE items SET is_legacy=?1 WHERE id=?2", rusqlite::params![legacy, item]).unwrap();
                if !linked {
                    db.execute("DELETE FROM crafting_recipe_items WHERE item_id=?1", [item]).unwrap();
                }
                db.execute(
                    "UPDATE crafting_outputs SET no_recipe_reason=?1 WHERE owner_kind='item' AND owner_id=?2",
                    rusqlite::params![reason.then_some("Receives upgrades here."), item],
                )
                .unwrap();
                let report = integrity_report(&db, &fixture_options()).unwrap();
                let rejected = report
                    .outcome("crafted_items_have_a_making_recipe_or_a_reason")
                    .unwrap()
                    .offenders
                    .iter()
                    .any(|offender| offender.id == Some(item));
                assert_eq!(rejected, !legacy && linked == reason, "legacy={legacy}, linked={linked}, reason={reason}");
                db.execute_batch("ROLLBACK TO recipe_state; RELEASE recipe_state").unwrap();
            }
        }
    }
}

#[test]
fn recipe_output_checks_are_hard() {
    let required = [
        ("crafted_items_have_a_making_recipe_or_a_reason", Severity::Hard),
        ("recipe_items_are_sourced_to_their_system", Severity::Hard),
        ("crafted_items_come_from_one_system", Severity::Hard),
    ];
    let report = integrity_report(
        &Connection::open(fixture_db_copy_in(tempfile::tempdir().unwrap().path())).unwrap(),
        &fixture_options(),
    )
    .unwrap();
    let missing = required
        .into_iter()
        .filter_map(|(name, severity)| match report.outcome(name) {
            Some(outcome) => {
                assert_eq!(outcome.severity, severity);
                None
            }
            None => Some(name),
        })
        .collect::<Vec<_>>();
    assert!(missing.is_empty(), "missing checks: {missing:?}");
}

#[test]
fn item_acceptance_checks_reject_injected_violations() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    let baseline = integrity_report(&db, &fixture_options()).unwrap();
    let mut missed = Vec::new();
    for violation in item_acceptance_violations() {
        db.execute_batch("SAVEPOINT acceptance_probe").unwrap();
        db.execute_batch(&violation.injected_sql).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        match report.outcome(violation.check_name) {
            Some(outcome) if outcome.status == CheckStatus::Failed => {
                assert_eq!(baseline.outcome(violation.check_name).unwrap().status, CheckStatus::Passed);
                assert!(outcome.offenders.iter().any(|row| row.name.contains(violation.offender_name)), "{outcome}");
                println!("injected {}: {outcome}", violation.check_name);
            }
            outcome => missed.push(format!(
                "{}: {}\n{}",
                violation.check_name,
                outcome.map_or("missing check".to_string(), |outcome| format!("{:?}", outcome.status)),
                violation.injected_sql
            )),
        }
        db.execute_batch("ROLLBACK TO acceptance_probe; RELEASE acceptance_probe").unwrap();
    }
    assert!(missed.is_empty(), "{}", missed.join("\n"));
}

#[test]
fn item_acceptance_quantities_count_non_legacy_rule_matches_and_all_list_members() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    for violation in item_acceptance_violations().into_iter().filter(|case| case.injected_sql.contains("COUNT(*)+1")) {
        db.execute_batch("SAVEPOINT quantity_probe").unwrap();
        let boundary = violation.injected_sql.replace("COUNT(*)+1", "COUNT(*)");
        db.execute_batch(&boundary).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome(violation.check_name).unwrap().status, CheckStatus::Passed, "{boundary}");
        db.execute_batch(&violation.injected_sql).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome(violation.check_name).unwrap().status, CheckStatus::Failed, "{boundary}");
        let cost_table = boundary.split_whitespace().nth(1).unwrap();
        let reference =
            if violation.check_name == "item_lists_hold_the_quantity_asked" { "item_list_id" } else { "item_rule_id" };
        for table in ["crafting_recipe_ingredients", "crafting_recipe_group_costs", "vendor_offer_costs"] {
            if table != cost_table {
                db.execute(&format!("DELETE FROM {table} WHERE {reference} IS NOT NULL"), []).unwrap();
            }
        }
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome("item_lists_and_rules_are_used").unwrap().status, CheckStatus::Passed, "{boundary}");
        db.execute(&format!("DELETE FROM {cost_table} WHERE {reference} IS NOT NULL"), []).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome("item_lists_and_rules_are_used").unwrap().status, CheckStatus::Failed, "{boundary}");
        db.execute_batch("ROLLBACK TO quantity_probe; RELEASE quantity_probe").unwrap();
    }
    for sql in [
        "UPDATE items SET is_legacy=1;",
        "DELETE FROM item_rule_conditions; UPDATE items SET is_legacy=1;",
        "DELETE FROM item_rule_alternatives;",
        "DELETE FROM crafting_recipe_ingredients WHERE item_rule_id IS NOT NULL;
         DELETE FROM crafting_recipe_group_costs WHERE item_rule_id IS NOT NULL;
         DELETE FROM vendor_offer_costs WHERE item_rule_id IS NOT NULL;
         DELETE FROM item_rule_alternatives;",
    ] {
        db.execute_batch("SAVEPOINT legacy_probe").unwrap();
        db.execute_batch(sql).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(
            report.outcome("item_rules_match_enough_non_legacy_items").unwrap().status,
            CheckStatus::Failed,
            "{sql}"
        );
        assert_eq!(report.outcome("item_lists_hold_the_quantity_asked").unwrap().status, CheckStatus::Passed, "{sql}");
        assert_eq!(
            report.outcome("item_rule_condition_values_match_an_item").unwrap().status,
            CheckStatus::Passed,
            "{sql}"
        );
        db.execute_batch("ROLLBACK TO legacy_probe; RELEASE legacy_probe").unwrap();
    }
    db.execute_batch("DELETE FROM item_rule_conditions;").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(report.outcome("item_rules_match_enough_non_legacy_items").unwrap().status, CheckStatus::Passed);
    db.execute_batch("DELETE FROM item_list_members;").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(report.outcome("item_lists_hold_the_quantity_asked").unwrap().status, CheckStatus::Failed);
}

#[test]
fn item_acceptance_conditions_check_each_value_of_every_fact() {
    use ddo_model::enums::ItemFact;
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    let check_name = "item_rule_condition_values_match_an_item";
    for fact in ItemFact::ALL {
        let (condition_value, invalidation) = match fact {
            ItemFact::Category => ("Weapon", "UPDATE items SET item_category='Clothing' WHERE item_category='Weapon'"),
            ItemFact::EquipmentSlot => {
                ("Main Hand", "UPDATE item_rule_conditions SET value='Main Hnad' WHERE fact='equipment_slot'")
            }
            ItemFact::ItemType => ("Orb", "UPDATE item_rule_conditions SET value='Orbb' WHERE fact='item_type'"),
        };
        db.execute_batch("SAVEPOINT condition_probe; DELETE FROM item_rule_conditions;").unwrap();
        db.execute("INSERT INTO item_rule_conditions(alternative_id,fact,value,sort_order) SELECT MIN(id),?1,?2,0 FROM item_rule_alternatives", [fact.as_str(), condition_value]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome(check_name).unwrap().status, CheckStatus::Passed, "{fact:?}");
        db.execute_batch(invalidation).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome(check_name).unwrap();
        assert_eq!(outcome.status, CheckStatus::Failed, "{fact:?}");
        assert_eq!(outcome.offenders.len(), 1);
        assert!(outcome.offenders[0].detail.contains(fact.as_str()));
        db.execute_batch("ROLLBACK TO condition_probe; RELEASE condition_probe").unwrap();
    }
    let typo = item_acceptance_violations().into_iter().find(|case| case.check_name == check_name).unwrap();
    db.execute_batch(&typo.injected_sql).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome(check_name).unwrap();
    assert_eq!(outcome.status, CheckStatus::Failed);
    assert_eq!(outcome.offenders.len(), 1);
    assert!(outcome.offenders[0].detail.contains("equipment_slot=Wrst"));
    assert_eq!(report.outcome("item_rules_match_enough_non_legacy_items").unwrap().status, CheckStatus::Passed);
    db.execute("UPDATE item_rule_conditions SET value='Wrists' WHERE value='Wrst'", []).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(report.outcome(check_name).unwrap().status, CheckStatus::Passed);
}

#[test]
fn item_acceptance_duplicates_compare_members_alternatives_and_requirements() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    let check_name = "item_lists_and_rules_are_not_duplicated";
    let copies = item_acceptance_violations()
        .into_iter()
        .filter(|case| case.check_name == check_name)
        .map(|case| case.injected_sql)
        .collect::<Vec<_>>()
        .join("\n");
    db.execute_batch(&copies).unwrap();
    let original = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(original.outcome(check_name).unwrap().offenders.len(), 2);
    for (mutation, expected_duplicates) in [
        ("UPDATE item_rule_conditions SET sort_order=9;", 2),
        ("UPDATE item_rules SET requirement=NULL WHERE slug='copied-rule';", 1),
        ("UPDATE item_rules SET requirement='Unbound' WHERE slug='copied-rule';", 1),
        ("UPDATE item_rules SET requirement=NULL;", 2),
        ("DELETE FROM item_rule_conditions;", 2),
        ("DELETE FROM item_rule_conditions; UPDATE item_rules SET requirement=NULL WHERE slug='copied-rule';", 1),
        ("DELETE FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule');", 1),
        ("DELETE FROM item_rule_conditions; DELETE FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule');", 1),
        ("DELETE FROM item_rule_alternatives;", 2),
        ("UPDATE item_rule_conditions SET value='Armor' WHERE fact='category' AND alternative_id IN (SELECT id FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule'));", 1),
        ("UPDATE item_rule_conditions SET fact='equipment_slot',value='Main Hand' WHERE fact='item_type' AND alternative_id IN (SELECT id FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule'));", 1),
        ("UPDATE item_rule_conditions SET alternative_id=(SELECT MIN(id) FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule')) WHERE alternative_id IN (SELECT id FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule')); DELETE FROM item_rule_alternatives WHERE item_rule_id=(SELECT id FROM item_rules WHERE slug='copied-rule') AND id NOT IN (SELECT alternative_id FROM item_rule_conditions);", 1),
        ("DELETE FROM item_list_members WHERE list_id=(SELECT id FROM item_lists WHERE slug='copied-items') AND sort_order=0;", 1),
        ("UPDATE item_list_members SET item_id=(SELECT id FROM items WHERE id NOT IN (SELECT item_id FROM item_list_members) ORDER BY id LIMIT 1) WHERE list_id=(SELECT id FROM item_lists WHERE slug='copied-items') AND sort_order=0;", 1),
        ("DELETE FROM item_list_members;", 2),
    ] {
        db.execute_batch("SAVEPOINT duplicate_probe").unwrap();
        db.execute_batch(mutation).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome(check_name).unwrap();
        assert_eq!(outcome.offenders.len(), expected_duplicates, "{mutation}: {outcome}");
        db.execute_batch("ROLLBACK TO duplicate_probe; RELEASE duplicate_probe").unwrap();
    }
    db.execute_batch("INSERT INTO item_rule_conditions(alternative_id,fact,value,sort_order)
        SELECT alternative.id,'category',extra.value,CASE WHEN rule.slug='copied-rule' THEN 3-extra.position ELSE extra.position END
        FROM item_rule_alternatives alternative JOIN item_rules rule ON rule.id=alternative.item_rule_id
        CROSS JOIN (SELECT 'Armor' value,1 position UNION ALL SELECT 'Shield',2) extra
        WHERE EXISTS (SELECT 1 FROM item_rule_conditions existing WHERE existing.alternative_id=alternative.id AND existing.fact='category');").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    assert_eq!(report.outcome(check_name).unwrap().offenders.len(), 2);
}

fn rule_cost_statement_violations() -> Vec<InjectedViolation> {
    [
        "INSERT INTO crafting_recipe_ingredients(recipe_id,sort_order,quantity,item_rule_id)
         SELECT recipe.id,COALESCE((SELECT MAX(sort_order) FROM crafting_recipe_ingredients WHERE recipe_id=recipe.id),-1)+1,1,(SELECT MIN(id) FROM item_rules)
         FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id
         WHERE system.slug='heroic-green-steel' ORDER BY recipe.id LIMIT 1;",
        "INSERT INTO crafting_recipe_group_costs(recipe_group_id,tier,sort_order,quantity,item_rule_id)
         SELECT recipe_group.id,'any',COALESCE((SELECT MAX(sort_order) FROM crafting_recipe_group_costs WHERE recipe_group_id=recipe_group.id AND tier='any'),-1)+1,1,(SELECT MIN(id) FROM item_rules)
         FROM crafting_recipe_groups recipe_group JOIN crafting_systems system ON system.id=recipe_group.system_id
         WHERE system.slug='heroic-green-steel' ORDER BY recipe_group.id LIMIT 1;",
    ]
    .into_iter()
    .map(|sql| violation("crafting_systems_derive_or_state_item_facts", sql, "Heroic Green Steel"))
    .collect()
}

#[test]
fn stated_item_facts_reject_rule_costs_but_allow_lists() {
    for violation in rule_cost_statement_violations() {
        for is_rule in [true, false] {
            let scratch = tempfile::tempdir().unwrap();
            let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
            db.pragma_update(None, "foreign_keys", true).unwrap();
            let before = integrity_report(&db, &fixture_options()).unwrap();
            assert_eq!(before.outcome(violation.check_name).unwrap().status, CheckStatus::Passed);
            let sql = if is_rule {
                violation.injected_sql.clone()
            } else {
                violation.injected_sql.replace("item_rule_id", "item_list_id").replace("item_rules", "item_lists")
            };
            db.execute_batch(&sql).unwrap();
            let report = integrity_report(&db, &fixture_options()).unwrap();
            let outcome = report.outcome(violation.check_name).unwrap();
            let expected = if is_rule { CheckStatus::Failed } else { CheckStatus::Passed };
            assert_eq!(outcome.status, expected, "{sql}: {outcome}");
            if is_rule {
                assert!(
                    outcome.offenders.iter().any(|row| row.name == violation.offender_name
                        && row.detail == "stated no rule-based item application contradicts a rule cost"),
                    "{outcome}"
                );
                db.execute("UPDATE crafting_systems SET can_apply_to_any_item=1 WHERE slug='heroic-green-steel'", [])
                    .unwrap();
                let repaired = integrity_report(&db, &fixture_options()).unwrap();
                assert_eq!(repaired.outcome(violation.check_name).unwrap().status, CheckStatus::Passed);
            }
        }
    }
}

#[test]
fn augment_yields_require_a_recipe_group_and_allow_groups_without_sockets() {
    let mut mismatches = Vec::new();
    for (mutation, expected) in [
        ("UPDATE crafting_recipes SET recipe_group_id=NULL WHERE option='Blinding Fear'", CheckStatus::Failed),
        ("UPDATE augment_slots SET slot_id=(SELECT id FROM augment_slot_types WHERE label='colorless') WHERE augment_id=(SELECT id FROM augments WHERE name='Blinding Fear')", CheckStatus::Failed),
        ("UPDATE crafting_recipe_groups SET slot_id=NULL WHERE id=(SELECT recipe_group_id FROM crafting_recipes WHERE option='Blinding Fear')", CheckStatus::Passed),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), mutation)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("crafting_recipe_augments_fit_their_socket").unwrap();
        if outcome.status != expected
            || (expected == CheckStatus::Failed
                && !outcome.offenders.iter().any(|offender| offender.name == "Blinding Fear"))
        {
            mismatches.push(format!("{mutation}: expected {expected:?}, found {outcome}"));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn crafting_mirrors_accept_amount_variants_shared_augments_and_empty_effects() {
    for mutation in [
        "",
        "UPDATE augment_effects SET value2=value+1 WHERE augment_id IN (SELECT id FROM augments WHERE name IN ('Claw: +35 Magical Resistance Rating','Claw: +38 Magical Resistance Rating'));",
        "DELETE FROM augment_effects WHERE augment_id IN (SELECT id FROM augments WHERE name IN ('Claw: +35 Magical Resistance Rating','Claw: +38 Magical Resistance Rating'));",
        "INSERT INTO augment_slots (augment_id,slot_id) SELECT a.id,t.id FROM augments a,augment_slot_types t WHERE a.name IN ('Voidscale','Silverscale') AND t.label IN ('isle of dread: claw (accessory)','isle of dread: artifact claw (accessory)');
         INSERT INTO crafting_recipes (system_id,tier,recipe_group_id,option,sort_order) SELECT system_id,tier,recipe_group_id,'Shared mirror recipe',999 FROM crafting_recipes WHERE option='Claw: Magical Resistance Rating';
         INSERT INTO crafting_recipe_augments (recipe_id,augment_id) SELECT r.id,a.id FROM crafting_recipes r,augments a WHERE r.option='Shared mirror recipe' AND a.name='Voidscale';",
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), mutation)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        for name in ["crafting_mirrors_have_matching_augments", "crafting_recipe_augments_fit_their_socket"] {
            let outcome = report.outcome(name).unwrap_or_else(|| panic!("missing check: {name}"));
            assert_eq!(outcome.status, CheckStatus::Passed, "{mutation}: {outcome}");
        }
    }
}

#[test]
fn crafting_mirror_offenders_name_the_recipe_or_augment_and_both_labels() {
    let plain = "isle of dread: claw (accessory)";
    let mirror = "isle of dread: artifact claw (accessory)";
    for (mutation, name, detail) in [
        ("DELETE FROM crafting_recipe_augments WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +35 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "yield counts"),
        ("INSERT INTO augment_slots (augment_id,slot_id) SELECT a.id,t.id FROM augments a,augment_slot_types t WHERE a.name='Voidscale' AND t.label='isle of dread: claw (accessory)'; INSERT INTO crafting_recipe_augments(recipe_id,augment_id) SELECT r.id,a.id FROM crafting_recipes r,augments a WHERE r.option='Claw: Magical Resistance Rating' AND a.name='Voidscale';", "Claw: Magical Resistance Rating", "yield counts"),
        ("INSERT INTO augment_slots (augment_id,slot_id) SELECT a.id,t.id FROM augments a,augment_slot_types t WHERE a.name='Voidscale' AND t.label='isle of dread: artifact claw (accessory)';", "Voidscale", "no recipe"),
        ("UPDATE augment_effects SET effect_id=(SELECT id FROM effects WHERE name='Strength') WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "effect lines differ"),
        ("UPDATE augment_effects SET bonus_type_id=(SELECT id FROM bonus_types WHERE name='Insight') WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "effect lines differ"),
        ("UPDATE augment_effects SET alias='Different alias' WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "effect lines differ"),
        ("UPDATE augment_effects SET sort_order=7 WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "effect lines differ"),
        ("DELETE FROM augment_effects WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating", "effect lines differ"),
        ("INSERT INTO crafting_recipes(system_id,tier,recipe_group_id,option,sort_order) SELECT system_id,'legendary',id,'Second mirror socket',999 FROM crafting_recipe_groups WHERE name='Scale (Armor)'; INSERT INTO crafting_recipe_augments(recipe_id,augment_id) SELECT r.id,a.id FROM crafting_recipes r,augments a WHERE r.option='Second mirror socket' AND a.name='Claw: +38 Magical Resistance Rating';", "Claw: Magical Resistance Rating", "mirrors multiple sockets"),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), mutation)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome("crafting_mirrors_have_matching_augments").expect("mirror HARD check");
        assert_eq!(outcome.status, CheckStatus::Failed, "{mutation}: {outcome}");
        assert!(outcome.offenders.iter().any(|row| row.name == name && row.id.is_some()
            && row.detail.contains(detail) && row.detail.contains(plain) && row.detail.contains(mirror)),
            "{mutation}: {outcome}");
    }
}

fn blinding_fear_group_cost_copy_sql() -> String {
    let reference_columns = ddo_model::enums::CostLineKind::crafting_kinds()
        .map(ddo_model::enums::CostLineKind::column)
        .collect::<Vec<_>>();
    let reference_projection =
        reference_columns.iter().map(|column| format!("cost.{column}")).collect::<Vec<_>>().join(", ");
    format!(
        "INSERT INTO crafting_recipe_ingredients (recipe_id,sort_order,{},quantity)
         SELECT recipe.id,100-cost.sort_order,{reference_projection},cost.quantity
         FROM crafting_recipes recipe JOIN crafting_recipe_group_costs cost ON cost.recipe_group_id=recipe.recipe_group_id AND cost.tier=recipe.tier
         WHERE recipe.option='Blinding Fear';",
        reference_columns.join(", ")
    )
}

#[test]
fn hand_in_checks_reject_each_injected_violation() {
    let check = "hand_ins_are_offers_with_a_price";
    for fault in [
        violation(check,"UPDATE items SET drop_location='Book Burning, Turn in 4 Shards' WHERE name='Acrobat''s Ring'; INSERT INTO quest_drops(owner_kind,owner_id,quest_id,loot_type) SELECT 'item',i.id,q.id,'chest' FROM items i,quests q WHERE i.name='Acrobat''s Ring' AND q.name='Book Burning';","Acrobat's Ring"),
        violation(check,"UPDATE augments SET description='Drops in: Treasure of Crystal Cove, Trader' WHERE name='Perfect Silence'; INSERT INTO event_rewards(owner_kind,owner_id,event_id) SELECT 'augment',a.id,e.id FROM augments a,events e WHERE a.name='Perfect Silence' AND e.name='Treasure of Crystal Cove';","Perfect Silence"),
        violation(check,"UPDATE items SET drop_location='Nowhere, Turn in 60' WHERE name='Macabre Great Crossbow';","Macabre Great Crossbow"),
        violation(check,"INSERT INTO vendor_offers(owner_kind,owner_id,vendor_id) SELECT 'item',i.id,v.id FROM items i,vendors v WHERE i.name='Bold Trinket';","Bold Trinket"),
        violation(
            check,
            "INSERT INTO vendors (slug,name,location,provenance,wiki_url)
             SELECT 'book-trader','Book Trader',location,provenance,wiki_url FROM vendors WHERE name='Morten Edgewright';
             INSERT INTO vendor_offers(owner_kind,owner_id,vendor_id)
             SELECT 'item',i.id,v.id FROM items i,vendors v WHERE i.name='Ethereal Great Crossbow' AND v.name='Book Trader';
             INSERT INTO vendor_offer_costs(offer_id,currency_id,quantity,sort_order)
             SELECT o.id,c.id,4,0 FROM vendor_offers o JOIN vendors v ON o.vendor_id=v.id CROSS JOIN vendor_currencies c
             WHERE v.name='Book Trader' AND c.name='Planar Shard';",
            "Ethereal Great Crossbow"
        ),
        violation(check,"INSERT INTO known_hand_ins(owner,name,count,issue) VALUES('item','Gone',1,84);","Gone"),
        violation(check,"UPDATE known_hand_ins SET count=count+1 WHERE name='Blue Water Inn';","Blue Water Inn"),
        violation(check,"UPDATE known_hand_ins SET count=count-1 WHERE name='Blue Water Inn';","Macabre Great Crossbow"),
        violation(
            "vendor_prices_are_confirmed",
            "UPDATE vendor_offers SET unconfirmed_price_from='Morten Edgewright, Turn in 1 Ethereal Ingot' WHERE owner_kind='item' AND owner_id=(SELECT id FROM items WHERE name='Ethereal Great Crossbow');",
            "Ethereal Great Crossbow"
        ),
        violation(
            "vendor_prices_match_their_text",
            "INSERT INTO vendors (slug,name,location,provenance,wiki_url)
             SELECT 'book-trader','Book Trader',location,provenance,wiki_url FROM vendors WHERE name='Morten Edgewright';
             UPDATE items SET drop_location='Morten Edgewright, Turn in 1 Ethereal Ingot to Book Trader' WHERE name='Ethereal Great Crossbow';
             UPDATE vendor_offers SET drop_text_segment=NULL,source_match=NULL WHERE owner_id=(SELECT id FROM items WHERE name='Ethereal Great Crossbow');",
            "Ethereal Great Crossbow"
        ),
        violation("vendor_prices_match_their_text","UPDATE items SET drop_location='The Marketplace, Turn in 11 Planar Shards' WHERE name='Alabaster of the Twelve'; UPDATE vendor_offers SET drop_text_segment=NULL,source_match=NULL WHERE owner_id=(SELECT id FROM items WHERE name='Alabaster of the Twelve');","Alabaster of the Twelve"),
    ]{
        assert_violation_fails_or_warns_its_check(&fault);
    }
}

#[test]
fn crafting_integrity_checks_reject_each_injected_violation() {
    let violations = [
        violation("crafting_mirrors_have_matching_augments", "DELETE FROM crafting_recipe_augments WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +35 Magical Resistance Rating');", "Claw: Magical Resistance Rating"),
        violation("crafting_mirrors_have_matching_augments", "INSERT INTO augment_slots(augment_id,slot_id) SELECT a.id,t.id FROM augments a,augment_slot_types t WHERE a.name='Voidscale' AND t.label='isle of dread: artifact claw (accessory)';", "Voidscale"),
        violation("crafting_mirrors_have_matching_augments", "UPDATE augment_effects SET alias='Different alias' WHERE augment_id=(SELECT id FROM augments WHERE name='Claw: +38 Magical Resistance Rating');", "Claw: Magical Resistance Rating"),
        violation("crafting_mirrors_have_matching_augments", "INSERT INTO crafting_recipes(system_id,tier,recipe_group_id,option,sort_order) SELECT system_id,'legendary',id,'Second mirror socket',999 FROM crafting_recipe_groups WHERE name='Scale (Armor)'; INSERT INTO crafting_recipe_augments(recipe_id,augment_id) SELECT r.id,a.id FROM crafting_recipes r,augments a WHERE r.option='Second mirror socket' AND a.name='Claw: +38 Magical Resistance Rating';", "Claw: Magical Resistance Rating"),
        violation("recipe_groups_consuming_outputs_belong_to_systems_with_outputs", "DELETE FROM crafting_outputs WHERE crafting_system_id=(SELECT id FROM crafting_systems WHERE name='Test Upgrade Altar');", "Item exchange"),
        violation("socket_option_sets_have_a_carrier", "INSERT INTO socket_option_sets (slug,name,slot_id) SELECT 'un carried','Uncarried Set',id FROM augment_slot_types LIMIT 1;", "Uncarried Set"),
        violation("crafting_options_repeat_recipe_group_base_properties", "INSERT INTO augment_effects (augment_id,effect_id,bonus_type_id,value,sort_order) SELECT a.id,e.id,b.id,10,999 FROM augments a,effects e,bonus_types b WHERE a.name='Blinding Fear' AND e.name='Orb Bonus' AND b.name='Orb';", "Blinding Fear"),
        violation("items_do_not_carry_recipe_group_base_properties", "UPDATE item_effects SET value=10 WHERE item_id=(SELECT id FROM items WHERE name='Thunder-Forged Orb') AND effect_id=(SELECT id FROM effects WHERE name='Orb Bonus');", "Thunder-Forged Orb"),
        violation("items_do_not_carry_craftable_bonuses", "INSERT INTO item_effects (item_id,effect_id,bonus_type_id,value,sort_order) SELECT i.id,e.id,b.id,19,999 FROM items i,effects e,bonus_types b WHERE i.name='Gravekeeper''s Docent' AND e.name='Healing Amplification' AND b.name='Competence';", "Gravekeeper's Docent"),
        violation("crafting_recipe_augments_fit_their_socket", "UPDATE augment_slots SET slot_id=(SELECT id FROM augment_slot_types WHERE label='colorless') WHERE augment_id=(SELECT id FROM augments WHERE name='Blinding Fear');", "Blinding Fear"),
        violation("recipe_costs_do_not_repeat_their_group_costs", &blinding_fear_group_cost_copy_sql(), "Blinding Fear"),
        violation("recipe_costs_do_not_repeat_their_group_costs", &format!("{} UPDATE crafting_recipe_group_costs SET tier='any' WHERE recipe_group_id=(SELECT recipe_group_id FROM crafting_recipes WHERE option='Blinding Fear');", blinding_fear_group_cost_copy_sql()), "Blinding Fear"),
        violation("recipe_group_base_lines_scope_consistently", "INSERT INTO crafting_recipe_group_effects (recipe_group_id,effect_id,bonus_type_id,value,sort_order) SELECT recipe_group_id,effect_id,bonus_type_id,value,999 FROM crafting_recipe_group_effects LIMIT 1;", "Thunder-Forged"),
        violation("crafting_systems_have_stations", "DELETE FROM crafting_system_stations WHERE system_id=(SELECT id FROM crafting_systems WHERE name='Catalyst Crafting');", "Catalyst Crafting"),
        violation("crafted_outputs_keep_no_challenge_source", "UPDATE crafting_systems SET pack_id=(SELECT pack_id FROM quests WHERE is_challenge=1 LIMIT 1) WHERE name='Catalyst Crafting'; INSERT INTO challenge_rewards (owner_kind,pack_id,owner_id) SELECT 'item',q.pack_id,i.id FROM quests q,items i WHERE q.is_challenge=1 AND i.name='Visor of Fraz-Urb''luu' LIMIT 1;", "Visor of Fraz-Urb'luu"),
        violation("crafted_outputs_keep_no_turn_in_pack_source", "INSERT INTO pack_drops (owner_kind,pack_id,owner_id,loot_type,chest) SELECT 'item',p.id,i.id,'chest','turn in various ingredients' FROM adventure_packs p,items i WHERE i.name='Visor of Fraz-Urb''luu' LIMIT 1;", "Visor of Fraz-Urb'luu"),
        violation("crafted_outputs_keep_no_turn_in_pack_source", "INSERT INTO pack_drops (owner_kind,pack_id,owner_id,loot_type,chest) SELECT 'item',p.id,i.id,'chest','Turn in various ingredients' FROM adventure_packs p,items i WHERE i.name='Visor of Fraz-Urb''luu' LIMIT 1;", "Visor of Fraz-Urb'luu"),
        violation("socket_labels_are_owned_or_declared_not_crafting", "DELETE FROM crafting_recipe_groups WHERE slot_id=(SELECT id FROM augment_slot_types WHERE label='lamordia: melancholic (armor)');", "melancholic"),
        violation("socket_labels_are_owned_or_declared_not_crafting", "UPDATE augment_slot_types SET not_crafting_reason='Not crafting' WHERE label='crafting: thunderforged tier 1';", "thunderforged tier 1"),
        violation("socket_labels_fill_one_way", "INSERT INTO augment_slots (augment_id,slot_id) SELECT a.id,t.id FROM augments a,augment_slot_types t WHERE a.name='Blinding Fear' AND t.label='crafting: nearly finished';", "nearly finished"),
        violation("socket_option_sets_differing_only_by_option_names", "UPDATE socket_option_sets SET slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 1'),name='Equivalent Choices' WHERE slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 2'); UPDATE socket_options SET name='Another name' WHERE set_id=(SELECT id FROM socket_option_sets WHERE name='Equivalent Choices');", "Equivalent Choices"),
        violation("socket_option_sets_sharing_names", "UPDATE socket_option_sets SET slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 1'),variant='2' WHERE slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 2');", "Test Cannith Crafted Ring"),
        violation("crafting_ingredients_sharing_a_name", "INSERT INTO crafting_ingredients (slug,name,variant,tier) VALUES ('other-thread','Thread of Fate','other','any');", "Thread of Fate"),
        violation("crafting_ingredients_are_not_items", "INSERT INTO crafting_ingredients (slug,name,tier) VALUES ('copied-docent','Gravekeeper''s Docent','heroic');", "Gravekeeper's Docent"),
    ];
    let mut failures = Vec::new();
    for violation in violations {
        let scratch = tempfile::tempdir().unwrap();
        let path = fixture_db_copy_with(scratch.path(), &violation.injected_sql);
        let db = Connection::open(path).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let Some(outcome) = report.outcome(violation.check_name) else {
            failures.push(format!("{}: no check detects the injected violation", violation.check_name));
            continue;
        };
        if !matches!(outcome.status, CheckStatus::Failed | CheckStatus::Warned)
            || !outcome.offenders.iter().any(|offender| offender.name.contains(violation.offender_name))
        {
            failures.push(format!("{}: expected {:?}: {report}", violation.check_name, violation.offender_name));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn crafted_items_keep_pack_chests_but_only_the_place_belongs_in_the_label() {
    for (chest, failed_checks) in [
        (None, vec![]),
        (Some("any chest"), vec![]),
        (
            Some("any chest, or turn in 20 Chunks of Ferrocrystal"),
            vec!["crafted_outputs_keep_no_turn_in_pack_source", "drop_chests_name_only_places"],
        ),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
        assert_eq!(
            db.execute(
                "INSERT INTO pack_drops (owner_kind,pack_id,owner_id,loot_type,chest)
                 SELECT 'item',p.id,i.id,'chest',?1 FROM adventure_packs p,items i
                 WHERE i.name='Visor of Fraz-Urb''luu' LIMIT 1",
                [chest],
            )
            .unwrap(),
            1
        );
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.failed_hard_check_names(), failed_checks, "{chest:?}: {report}");
    }
}

#[test]
fn crafting_checks_remain_active_when_empty_recipe_groups_are_allowed() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    let mut options = fixture_options();
    options.allowed_empty_tables.push("crafting_recipe_groups".into());
    let checks = [
        "crafting_systems_have_stations",
        "socket_labels_are_owned_or_declared_not_crafting",
        "crafting_ingredients_are_not_items",
    ];
    let populated = integrity_report(&db, &options).unwrap();
    for name in checks {
        assert_ne!(populated.outcome(name).unwrap().status, CheckStatus::Skipped);
    }
    db.execute_batch("DELETE FROM crafting_recipe_upgrade_options; DELETE FROM crafting_recipe_upgrades; UPDATE crafting_recipes SET recipe_group_id=NULL; DELETE FROM crafting_recipe_groups").unwrap();
    let allowed = integrity_report(&db, &options).unwrap();
    let required = integrity_report(&db, &fixture_options()).unwrap();
    for name in checks {
        assert_ne!(allowed.outcome(name).unwrap().status, CheckStatus::Skipped, "{name}");
        assert_ne!(required.outcome(name).unwrap().status, CheckStatus::Skipped, "{name}");
    }
}

#[test]
fn option_name_comparison_keeps_every_other_part_of_the_option_content() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.execute_batch("BEGIN; PRAGMA defer_foreign_keys=ON;
        UPDATE item_augment_slots SET slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 1') WHERE slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 2');
        UPDATE socket_option_sets SET slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 1'),name='Equivalent Choices' WHERE slot_id=(SELECT id FROM augment_slot_types WHERE label='crafting: add augment 2'); UPDATE socket_options SET name='Another name' WHERE set_id=(SELECT id FROM socket_option_sets WHERE name='Equivalent Choices'); COMMIT;").unwrap();
    let option_id: i64 = db.query_row("SELECT id FROM socket_options WHERE set_id=(SELECT id FROM socket_option_sets WHERE name='Equivalent Choices')", [], |row| row.get(0)).unwrap();
    let baseline = integrity_report(&db, &fixture_options()).unwrap();
    assert!(!baseline.outcome("socket_option_sets_differing_only_by_option_names").unwrap().offenders.is_empty());
    for change in [
        format!("UPDATE socket_options SET description='Different description' WHERE id={option_id}"),
        format!("UPDATE socket_options SET min_level=99 WHERE id={option_id}"),
        format!("UPDATE socket_options SET icon='different.png' WHERE id={option_id}"),
        format!("UPDATE socket_options SET option_order=99 WHERE id={option_id}"),
        format!("UPDATE socket_option_grants SET slot_id=(SELECT id FROM augment_slot_types WHERE label='blue') WHERE option_id={option_id}"),
        format!("INSERT INTO socket_option_effects (option_id,effect_id,bonus_type_id,value,sort_order) SELECT {option_id},effect_id,bonus_type_id,value,0 FROM item_effects LIMIT 1"),
        format!("INSERT INTO socket_option_set_bonuses (option_id,set_bonus_id) SELECT {option_id},id FROM set_bonuses LIMIT 1"),
        format!("INSERT INTO modifiers (source_kind,source_id,sort_order,effect_type,amounts) VALUES ('socket_option',{option_id},0,'Weapon_BaseDamage','[0.5]')"),
    ] {
        db.execute_batch("SAVEPOINT option_content").unwrap();
        db.execute_batch(&change).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert!(report.outcome("socket_option_sets_differing_only_by_option_names").unwrap().offenders.is_empty(), "{change}");
        db.execute_batch("ROLLBACK TO option_content; RELEASE option_content").unwrap();
    }
}

#[test]
fn crafting_bonus_checks_respect_amounts_equipment_scope_and_colour_sockets() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    for amount in [9, 10, 11] {
        db.execute("UPDATE item_effects SET value=?1 WHERE item_id=(SELECT id FROM items WHERE name='Thunder-Forged Orb') AND effect_id=(SELECT id FROM effects WHERE name='Orb Bonus')", [amount]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(
            report
                .outcome("items_do_not_carry_recipe_group_base_properties")
                .unwrap()
                .offenders
                .iter()
                .any(|offender| offender.name == "Thunder-Forged Orb"),
            amount == 10
        );
    }
    db.execute_batch("UPDATE crafting_recipe_group_effects SET equipment_slot_id=(SELECT id FROM equipment_slots WHERE name='Ring');
        INSERT INTO item_effects (item_id,effect_id,bonus_type_id,value,sort_order) SELECT i.id,e.id,b.id,19,999 FROM items i,effects e,bonus_types b WHERE i.name='Gravekeeper''s Docent' AND e.name='Healing Amplification' AND b.name='Competence';").unwrap();
    db.execute_batch("INSERT OR IGNORE INTO augment_slots (augment_id,slot_id) SELECT b.owner_id,t.id FROM owner_bonuses b,augment_slot_types t WHERE b.owner_kind='augment' AND b.stat_id=(SELECT id FROM effects WHERE name='Healing Amplification') AND b.amount=19 AND t.label='blue';").unwrap();
    for (label, amount, repeats) in
        [("blue", 19, false), ("lamordia: melancholic (armor)", 18, false), ("lamordia: melancholic (armor)", 19, true)]
    {
        db.execute("UPDATE item_augment_slots SET slot_id=(SELECT id FROM augment_slot_types WHERE label=?1) WHERE item_id=(SELECT id FROM items WHERE name='Gravekeeper''s Docent') AND option_set_id IS NULL", [label]).unwrap();
        db.execute("UPDATE item_effects SET value=?1 WHERE item_id=(SELECT id FROM items WHERE name='Gravekeeper''s Docent') AND sort_order=999", [amount]).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert!(report.outcome("items_do_not_carry_recipe_group_base_properties").unwrap().offenders.is_empty());
        assert_eq!(
            report
                .outcome("items_do_not_carry_craftable_bonuses")
                .unwrap()
                .offenders
                .iter()
                .any(|offender| offender.name == "Gravekeeper's Docent"),
            repeats,
            "{label}, {amount}"
        );
    }
}

#[test]
fn group_cost_overlap_uses_grade_and_identity_regardless_of_quantity_or_order() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_in(scratch.path())).unwrap();
    db.execute_batch(&blinding_fear_group_cost_copy_sql()).unwrap();
    for (change, repeats) in [
        ("SELECT 1;", true),
        ("UPDATE crafting_recipe_ingredients SET quantity=quantity+1 WHERE recipe_id=(SELECT id FROM crafting_recipes WHERE option='Blinding Fear');", true),
        ("UPDATE crafting_recipe_ingredients SET quantity=quantity-1 WHERE recipe_id=(SELECT id FROM crafting_recipes WHERE option='Blinding Fear');", true),
        ("UPDATE crafting_recipes SET tier='heroic' WHERE option='Blinding Fear';", false),
        ("UPDATE crafting_recipes SET tier='epic' WHERE option='Blinding Fear'; UPDATE crafting_recipe_ingredients SET ingredient_id=NULL,item_list_id=NULL,item_rule_id=NULL,item_id=(SELECT id FROM items WHERE name='Thunder-Forged Orb') WHERE recipe_id=(SELECT id FROM crafting_recipes WHERE option='Blinding Fear');", false),
        ("UPDATE crafting_recipe_group_costs SET ingredient_id=NULL,item_list_id=NULL,item_rule_id=NULL,item_id=(SELECT id FROM items WHERE name='Thunder-Forged Orb') WHERE recipe_group_id=(SELECT recipe_group_id FROM crafting_recipes WHERE option='Blinding Fear') AND tier='epic';", true),
        ("DELETE FROM crafting_recipe_ingredients WHERE recipe_id=(SELECT id FROM crafting_recipes WHERE option='Blinding Fear');", false),
    ] {
        db.execute_batch(change).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        assert_eq!(report.outcome("recipe_costs_do_not_repeat_their_group_costs").unwrap().offenders.iter().any(|offender| offender.name == "Blinding Fear"), repeats, "{change}");
    }
}

fn probe_ring_insert(name: &str) -> String {
    format!(
        "INSERT INTO items (slug, name, slot_id, item_category, wiki_url, minimum_level, description)
         VALUES ('{identity}', '{name}', (SELECT id FROM equipment_slots WHERE name = 'Ring'), 'Jewelry',
                 'https://ddowiki.com/page/Item:Integrity_Probe', 1, 'A probe.');",
        identity = ddo_model::identity::slug(name)
    )
}

fn probe_quest_insert(is_raid: bool) -> String {
    format!(
        "INSERT INTO quests (name, pack_id, is_raid, slug)
     VALUES ('Integrity Probe Quest', (SELECT MIN(id) FROM adventure_packs), {}, 'integrity-probe-quest');",
        i64::from(is_raid)
    )
}

fn probe_quest_source_insert(is_raid: bool, loot_type: &str, chest: &str) -> String {
    format!(
        "{}
         INSERT INTO quest_drops (owner_kind, quest_id, owner_id, loot_type, chest)
         VALUES ('item', last_insert_rowid(), (SELECT MIN(id) FROM items), '{loot_type}', {chest});",
        probe_quest_insert(is_raid)
    )
}

fn injected_violations() -> Vec<InjectedViolation> {
    let mut violations = vec![
        violation(
            "slot_types_have_one_kind",
            "INSERT INTO augment_slot_types(slug,label,family,variant,not_crafting_reason)
             VALUES('unused-unclassified-slot','Unused unclassified slot','crafting','unused','Rolled when the item drops');",
            "Unused unclassified slot",
        ),
        violation(
            "slot_types_have_one_kind",
            "UPDATE augment_slot_types SET is_rolled_on_drop=0 WHERE label='crafting: variant';",
            "crafting: variant",
        ),
        violation(
            "slot_types_have_one_kind",
            "UPDATE augment_slot_types SET is_rolled_on_drop=1 WHERE label='blue';",
            "blue",
        ),
        violation(
            "slot_types_have_one_kind",
            "INSERT INTO crafting_recipe_groups(id,system_id,sort_order,name,slot_id)
             SELECT (SELECT MAX(id)+1 FROM crafting_recipe_groups),
               (SELECT id FROM crafting_systems WHERE slug='catalyst-crafting'),99,'Conflicting group',id
             FROM augment_slot_types WHERE label='isle of dread: artifact claw (accessory)';
             INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
             SELECT i.id,COALESCE((SELECT MAX(sort_order)+1 FROM item_augment_slots WHERE item_id=i.id),0),t.id
             FROM items i,augment_slot_types t WHERE NOT i.is_legacy AND t.label='isle of dread: artifact claw (accessory)' LIMIT 1;",
            "isle of dread: artifact claw (accessory)",
        ),
        violation(
            "slot_types_have_one_kind",
            "INSERT INTO augment_socket_grants(augment_id,sort_order,slot_id)
             SELECT fits.augment_id,COALESCE((SELECT MAX(sort_order)+1 FROM augment_socket_grants WHERE augment_id=fits.augment_id),0),
               (SELECT id FROM augment_slot_types WHERE label='crafting: variant')
             FROM augment_slots fits JOIN item_augment_slots socket ON socket.slot_id=fits.slot_id
             JOIN items item ON item.id=socket.item_id WHERE NOT item.is_legacy LIMIT 1;",
            "crafting: variant",
        ),
        violation("crafting_systems_state_slot_order", "UPDATE crafting_systems SET slot_order='any'; UPDATE crafting_systems SET slot_order=NULL WHERE slug='dinosaur-bone-crafting';", "Dinosaur Bone crafting"),
        violation(
            "recipe_group_costs_reach_a_recipe",
            "UPDATE crafting_recipe_group_costs SET tier='heroic' WHERE recipe_group_id=(SELECT id FROM crafting_recipe_groups WHERE name='Tier 1' AND system_id=(SELECT id FROM crafting_systems WHERE name='Thunder-Forged'));",
            "Thunder-Forged",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE crafting_unlocks SET text='The Page says this requirement is typed.' WHERE id=(SELECT MIN(id) FROM crafting_unlocks WHERE system_id=(SELECT id FROM crafting_systems WHERE name='Viktranium Experiment Crafting'));",
            "Viktranium Experiment Crafting",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE crafting_system_stations SET note='Not stated; ask the reader.' WHERE system_id=(SELECT id FROM crafting_systems WHERE name='Mikrom Sum');",
            "Mikrom Sum",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE augment_slot_types SET not_crafting_reason='Verification request: confirm this slot.' WHERE label='isle of dread: artifact claw (accessory)';",
            "isle of dread: artifact claw (accessory)",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE crafting_stations SET place='Main page: this station is in Meridia.' WHERE name='Altar of Fecundity';",
            "Altar of Fecundity",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE crafting_recipe_groups SET name='Proposed Tier 1' WHERE name='Tier 1' AND system_id=(SELECT id FROM crafting_systems WHERE name='Thunder-Forged');",
            "Thunder-Forged",
        ),
        violation(
            "crafting_text_has_no_reader_commentary",
            "UPDATE crafting_ingredients SET source='Notes in survey.toml.' WHERE name='Abyssal Gem';",
            "Abyssal Gem",
        ),
        violation(
            "corrections_have_a_target",
            "UPDATE corrections SET from_value=json_quote('no such bonus') WHERE id=(SELECT id FROM corrections WHERE kind='item' AND name='Docent of Defiance' AND field='minimum_level');",
            "Docent of Defiance",
        ),
        violation(
            "effect_descriptions_have_no_space_before_closing_parentheses",
            "UPDATE effects SET description_template='Grants a bonus (Enhancement bonus ).' WHERE name='Strength';",
            "Strength",
        ),
        violation(
            "deferred_line_splits_are_live",
            "UPDATE augments SET slug='renamed-melancholic' WHERE slug='melancholic-converter-heroic';",
            "melancholic-converter-heroic",
        ),
        violation(
            "deferred_line_splits_are_live",
            "UPDATE augment_effects SET bonus_type_id=(SELECT id FROM bonus_types WHERE name='Competence') WHERE augment_id=(SELECT id FROM augments WHERE slug='melancholic-converter-legendary');",
            "melancholic-converter-legendary",
        ),
        violation(
            "open_verification_requests",
            "INSERT INTO verification_requests (owner_kind,owner_id,question,assumed_value,raised)
             SELECT 'items',id,'Is this version current?','\"As recorded\"','2026-10-23'
             FROM items WHERE name='Alabaster of the Twelve';
             INSERT INTO verification_request_sources (request_id,sort_order,says,in_game,read)
             VALUES (last_insert_rowid(),0,'The item appears unchanged.',1,'2026-10-23');",
            "Alabaster of the Twelve",
        ),
        violation(
            "effect_descriptions_without_their_amounts",
            "UPDATE effects SET description_template = REPLACE(description_template, '{1}%', '{1}'),
             verbose_name_template = REPLACE(verbose_name_template, '{1}%', '{1}')
             WHERE name = 'Doublestrike and Doubleshot';",
            "Doublestrike and Doubleshot",
        ),
        violation(
            "effect_descriptions_without_their_amounts",
            "UPDATE effects SET set_bonus_line_template = REPLACE(set_bonus_line_template, '{1}%', '{1}')
             WHERE name = 'Doublestrike and Doubleshot';",
            "Doublestrike and Doubleshot",
        ),
        violation(
            "effect_descriptions_without_their_amounts",
            "UPDATE effects SET description_template = 'Grants a bonus to Doublestrike and Doubleshot.'
             WHERE name = 'Doublestrike and Doubleshot';",
            "Doublestrike and Doubleshot",
        ),
        violation(
            "redirects_agree_with_current_slugs",
            "INSERT INTO redirects (kind, from_slug, to_slug, since) VALUES ('items', 'old-item', 'missing-item', '2026-10-01');",
            "old-item",
        ),
        violation(
            "slugs_are_not_all_digits",
            "UPDATE entity_identity SET slug = '123456' WHERE kind = 'items' AND entity_id = (SELECT MIN(id) FROM items);",
            "123456",
        ),
        violation(
            "redirects_agree_with_current_slugs",
            "INSERT INTO redirects (kind, from_slug, to_slug, since) SELECT 'items', '123456', slug, '2026-10-01' FROM items ORDER BY id LIMIT 1;",
            "123456",
        ),
        violation(
            "source_references_exist",
            "UPDATE quest_drops SET owner_id = -1 WHERE id = (SELECT MIN(id) FROM quest_drops);",
            "quest source",
        ),
        violation(
            "source_references_exist",
            "UPDATE vendor_offer_costs SET currency_id = -1 WHERE currency_id IS NOT NULL AND offer_id IN (
                SELECT o.id FROM vendor_offers o JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id
                WHERE i.slug='alabaster-of-the-twelve');",
            "Morten Edgewright: Alabaster of the Twelve",
        ),
        violation(
            "augment_recipes_not_duplicated",
            "INSERT INTO augments (name, family, min_level, description, variant, slug) VALUES
               ('Integrity Duplicate Recipe', 'Integrity Family', 11, 'Earth:Opposition:Ethereal', 'first', 'integrity-duplicate-recipe-first'),
               ('Integrity Duplicate Recipe', 'Integrity Family', 11, 'Earth:Opposition:Ethereal', 'second', 'integrity-duplicate-recipe-second');",
            "Integrity Duplicate Recipe",
        ),
        violation(
            "quest_versions_match_heroic_pack_and_patron",
            "INSERT OR IGNORE INTO adventure_packs (name, slug) VALUES ('Integrity Heroic Pack', 'integrity-heroic-pack'), ('Integrity Epic Pack', 'integrity-epic-pack');
             INSERT INTO quests (name, pack_id, level, slug) VALUES
               ('Integrity Version Quest', (SELECT id FROM adventure_packs WHERE name = 'Integrity Heroic Pack'), 10, 'integrity-version-quest'),
               ('Epic Integrity Version Quest', (SELECT id FROM adventure_packs WHERE name = 'Integrity Epic Pack'), 20, 'epic-integrity-version-quest');",
            "Epic Integrity Version Quest",
        ),
        violation(
            "effect_templates_disagree_with_names",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Title Probe', 'Wrong Title', 'integrity-title-probe');
             INSERT INTO item_effects (item_id, effect_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 996);",
            "Integrity Title Probe",
        ),
        violation(
            "effect_template_numbers_match_names",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Solar IX', 'Integrity Solar VI', 'integrity-solar-ix');
             INSERT INTO item_effects (item_id, effect_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 997);",
            "Integrity Solar IX",
        ),
        violation(
            "effect_descriptions_with_fewer_critical_dice_than_hit_dice",
            "INSERT INTO effects (name, verbose_name_template, description_template, slug)
             VALUES ('Integrity Burst 7', 'Integrity Burst 7',
                     'This weapon deals 7d6 Good damage on a successful hit, and 1d6 Good damage on a critical hit.', 'integrity-burst-7');
             INSERT INTO item_effects (item_id, effect_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 995);",
            "Integrity Burst 7",
        ),
        violation(
            "owner_names_disagree_with_linked_effects",
            "INSERT INTO augments (name, family, slug) VALUES ('Integrity Combat Mastery', 'probe', 'integrity-combat-mastery');
             INSERT INTO augment_effects (augment_id, effect_id, bonus_type_id, value, sort_order)
             VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'Strength'),
                     (SELECT id FROM bonus_types WHERE name = 'Insight'), 1, 0);",
            "Integrity Combat Mastery",
        ),
        violation(
            "universal_spell_power_has_no_elemental_types",
            "INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, sort_order)
             VALUES ((SELECT MIN(id) FROM items),
                     (SELECT id FROM effects WHERE name = 'Universal Spell Power'),
                     (SELECT id FROM bonus_types WHERE name = 'Equipment'), 10, 998);",
            "item:",
        ),
        violation(
            "skill_groups_share_home_bonus_type",
            "INSERT INTO effects (name, verbose_name_template, is_group, slug)
             VALUES ('Strength Skills', '%b1 Strength Skills +{1}', 1, 'strength-skills');
             INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
             VALUES ((SELECT id FROM effects WHERE name = 'Strength Skills'),
                     (SELECT id FROM effects WHERE name = 'Jump'), 1, 0);
             INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, sort_order)
             VALUES ((SELECT MIN(id) FROM items), (SELECT id FROM effects WHERE name = 'Strength Skills'),
                     (SELECT id FROM bonus_types WHERE name = 'Insight'), 1, 995);
             UPDATE effects SET home_bonus_type_id = (SELECT id FROM bonus_types WHERE name = 'Insight')
             WHERE name = 'Strength Skills';
             UPDATE effects SET home_bonus_type_id = NULL WHERE name = 'Charisma Skills';",
            "Strength Skills",
        ),
        violation(
            "effects_with_tied_home_bonus_types",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Tied Type', '%b1 Integrity Tied Type +{1}', 'integrity-tied-type');
             INSERT INTO item_effects (item_id, effect_id, bonus_type_id, value, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(),
                     (SELECT id FROM bonus_types WHERE name = 'Insight'), 1, 994);
             INSERT INTO effect_vocabulary_counts (kind, id, item_count, augment_count, set_count)
             VALUES ('effect', (SELECT id FROM effects WHERE name = 'Integrity Tied Type'), 2, 0, 0);
             INSERT INTO effect_vocabulary_bonus_types (kind, id, bonus_type_id, item_count)
             SELECT 'effect', (SELECT id FROM effects WHERE name = 'Integrity Tied Type'), id, 1
             FROM bonus_types WHERE name IN ('Insight', 'Equipment');",
            "Integrity Tied Type",
        ),
        violation(
            "owner_bonuses_have_one_stat_type_per_source_line",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Double Bonus', '%b1 Integrity Double Bonus +{1}', 'integrity-double-bonus');
             INSERT INTO effect_bonuses (effect_id, target_effect_id, bonus_type_id, amount_from, sort_order)
             VALUES ((SELECT id FROM effects WHERE name = 'Integrity Double Bonus'),
                     (SELECT id FROM effects WHERE name = 'Strength'), NULL, 1, 0);
             INSERT INTO effect_bonuses (effect_id, target_effect_id, bonus_type_id, amount_from, sort_order)
             VALUES ((SELECT id FROM effects WHERE name = 'Integrity Double Bonus'),
                     (SELECT id FROM effects WHERE name = 'Strength'),
                     (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 1, 1);
             INSERT INTO item_effects (item_id, effect_id, value, bonus_type_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), (SELECT id FROM effects WHERE name = 'Integrity Double Bonus'),
                     1, (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 997);",
            "item:",
        ),
        violation(
            "owner_stat_links_repeat_effect_links",
            &format!(
                "{} {} {} {}",
                integrity_pair_effects_sql(),
                probe_ring_insert("Integrity Repeat Ring"),
                link_item_sql("SELECT id FROM items WHERE name = 'Integrity Repeat Ring'", "Integrity Pair", 0),
                link_item_sql("SELECT id FROM items WHERE name = 'Integrity Repeat Ring'", "Strength", 1),
            ),
            "item:",
        ),
        violation(
            "owner_bonuses_repeated_across_links",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Link A', '%b1 Integrity Link A +{1}', 'integrity-link-a');
             INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
             VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'Strength'), 1, 0);
             INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Link B', '%b1 Integrity Link B +{1}', 'integrity-link-b');
             INSERT INTO effect_bonuses (effect_id, target_effect_id, amount_from, sort_order)
             VALUES (last_insert_rowid(), (SELECT id FROM effects WHERE name = 'Strength'), 1, 0);
             INSERT INTO item_effects (item_id, effect_id, value, bonus_type_id, sort_order)
             SELECT MIN(id), (SELECT id FROM effects WHERE name = 'Integrity Link A'), 1,
                    (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 995 FROM items;
             INSERT INTO item_effects (item_id, effect_id, value, bonus_type_id, sort_order)
             SELECT MIN(id), (SELECT id FROM effects WHERE name = 'Integrity Link B'), 1,
                    (SELECT id FROM bonus_types WHERE name = 'Enhancement'), 996 FROM items;",
            "item:",
        ),
        violation(
            "items_with_a_source_but_no_pack",
            "UPDATE vendors SET pack_id = NULL WHERE name = 'Morten Edgewright';",
            "Ethereal Great Crossbow",
        ),
        violation(
            "items_without_a_source",
            &format!(
                "{} UPDATE items SET drop_location = 'Nowhere Keep, chest' WHERE name = 'Integrity Probe Ring';",
                probe_ring_insert("Integrity Probe Ring")
            ),
            "Integrity Probe Ring",
        ),
        violation(
            "effects_named_after_stats",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('hitpoints', 'hitpoints', 'hitpoints'); \
             INSERT INTO item_effects (item_id, effect_id, sort_order) \
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 999);",
            "hitpoints",
        ),
        violation(
            "effect_templates_disagree_with_names",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('Integrity Probe Glow', 'Glow 7', 'integrity-probe-glow'); \
             INSERT INTO item_effects (item_id, effect_id, sort_order) \
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 998);",
            "Integrity Probe Glow",
        ),
        violation(
            "effects_with_amounts_named_with_digits",
            "INSERT INTO effects (name, verbose_name_template, slug)
             VALUES ('Integrity 12 Power', 'Power {1}', 'integrity-12-power');
             INSERT INTO item_effects (item_id, effect_id, value, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 12, 998);",
            "Integrity 12 Power",
        ),
        violation(
            "effects_with_values_in_names",
            "INSERT INTO effects (name, verbose_name_template, slug) VALUES ('+7 Integrity Probe', '+7 Integrity Probe', '7-integrity-probe'); \
             INSERT INTO item_effects (item_id, effect_id, sort_order) \
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 998);",
            "+7 Integrity Probe",
        ),
        violation(
            "effects_with_unused_default",
            "INSERT INTO effects (name, verbose_name_template, default_value, slug)
             VALUES ('Integrity Default', 'Default {1}', 7, 'integrity-default');
             INSERT INTO item_effects (item_id, effect_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 998);",
            "Integrity Default",
        ),
        violation(
            "effect_link_amount_counts",
            "INSERT INTO effects (name, verbose_name_template, slug)
             VALUES ('Integrity Excess Amount', 'No amount', 'integrity-excess-amount');
             INSERT INTO item_effects (item_id, effect_id, value, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 1, 998);",
            "Integrity Excess Amount",
        ),
        violation(
            "effect_stat_amount_sources",
            "UPDATE effect_bonuses SET amount_from = 2 WHERE effect_id =
             (SELECT id FROM effects WHERE name = 'Improved Deception');",
            "Improved Deception",
        ),
        violation(
            "effect_template_placeholders",
            "UPDATE effects SET verbose_name_template = 'Only {2}', description_template = NULL
             WHERE name = 'Improved Deception';",
            "Improved Deception",
        ),
        violation(
            "effect_bonus_type_sources",
            "UPDATE item_effects SET bonus_type_id = NULL WHERE effect_id =
             (SELECT id FROM effects WHERE name = 'Improved Deception');",
            "Improved Deception",
        ),
        violation(
            "effect_bonuses_have_one_rule_per_stat",
            "INSERT INTO effect_bonuses (effect_id, target_effect_id, bonus_type_id, amount_from, sort_order)
             SELECT eb.effect_id, eb.target_effect_id, (SELECT id FROM bonus_types WHERE name = 'Feat'),
                    eb.amount_from, 998 FROM effect_bonuses eb JOIN effects e ON e.id = eb.effect_id
              JOIN effects s ON s.id = eb.target_effect_id WHERE e.name = 'Improved Deception' AND s.name = 'Bluff' LIMIT 1;",
            "Improved Deception",
        ),
        violation(
            "stat_links_have_bonus_types",
            "UPDATE item_effects SET bonus_type_id = NULL WHERE effect_id =
             (SELECT id FROM effects WHERE name = 'Strength');",
            "Strength",
        ),
        violation(
            "stat_links_at_routed_types",
            "UPDATE item_effects SET effect_id=(SELECT id FROM effects WHERE name='Armor Class'), bonus_type_id=(SELECT id FROM bonus_types WHERE name='Deflection'), alias=NULL WHERE rowid=(SELECT MIN(rowid) FROM item_effects WHERE value IS NOT NULL AND value2 IS NULL);",
            "Armor Class",
        ),
        violation(
            "stat_links_missing_value",
            "UPDATE item_effects SET value = NULL WHERE effect_id =
             (SELECT id FROM effects WHERE name = 'Strength');",
            "Strength",
        ),
        violation(
            "effect_link_amount_counts",
            "UPDATE item_effects SET value2 = 42 WHERE effect_id =
             (SELECT id FROM effects WHERE name = 'Strength') AND value IS NOT NULL;",
            "Strength",
        ),
        violation(
            "effects_with_dice_but_no_damage_rows",
            "INSERT INTO modifiers (source_kind, source_id, sort_order, effect_type, effect_id, dice_number, dice_sides)
             VALUES ('item', (SELECT MIN(id) FROM items), 998, 'IntegrityDice',
             (SELECT id FROM effects WHERE name = 'Improved Deception'), '[1]', '[6]');",
            "item / IntegrityDice",
        ),
        violation(
            "effects_with_dice_but_no_damage_rows",
            "INSERT INTO modifiers (source_kind, source_id, sort_order, effect_type, dice_number, dice_sides)
             VALUES ('item', (SELECT MIN(id) FROM items), 998, 'UnresolvedDice', '[1]', '[6]');",
            "item / UnresolvedDice",
        ),
        violation(
            "effect_families_have_owners",
            "INSERT INTO effects (name, verbose_name_template, slug)
             VALUES ('Integrity Orphan Effect', 'Integrity Orphan Effect', 'integrity-orphan-effect');",
            "Integrity Orphan Effect",
        ),
        violation(
            "effect_groups_have_flat_members",
            "INSERT INTO effects (name, verbose_name_template, is_group, slug) VALUES ('Integrity Empty Group', 'Integrity Empty Group +{1}', 1, 'integrity-empty-group');",
            "Integrity Empty Group",
        ),
        violation(
            "effect_tier_groups_have_steps",
            "INSERT INTO effect_tier_groups (name) VALUES ('Integrity Tier Group');",
            "Integrity Tier Group",
        ),
        violation(
            "effect_names_have_no_em_dash",
            "INSERT INTO effects (name, verbose_name_template, slug)
             VALUES ('Integrity — Prose', 'Integrity prose', 'integrity-prose');
             INSERT INTO item_effects (item_id, effect_id, sort_order)
             VALUES ((SELECT MIN(id) FROM items), last_insert_rowid(), 997);",
            "Integrity — Prose",
        ),
        violation(
            "set_tier_lines_do_not_repeat_structured_facts",
            "INSERT INTO effects (slug, name, verbose_name_template)
             SELECT 'integrity-duplicate-tier-fact', 'Integrity Duplicate Tier Fact',
                    REPLACE(REPLACE(REPLACE(REPLACE(REPLACE(e.verbose_name_template,
                    '+{1}', '{1}'), '+{2}', '{2}'),
                    '{1}', printf('%+d', COALESCE(te.value, e.default_value))),
                    '{2}', COALESCE(printf('%+d', COALESCE(te.value2, e.default_value2)), '')),
                    '%b1', COALESCE(bt.name, ''))
             FROM set_bonus_tier_effects te JOIN effects e ON e.id = te.effect_id
             LEFT JOIN bonus_types bt ON bt.id = te.bonus_type_id
             WHERE te.tier_id IN (SELECT t.id FROM set_bonus_tiers t JOIN set_bonuses s ON s.id = t.set_id WHERE s.name = 'Kundarak Delving Equipment')
               AND EXISTS (SELECT 1 FROM effect_bonuses es WHERE es.effect_id = e.id)
             ORDER BY te.tier_id, te.sort_order LIMIT 1;
             INSERT INTO set_bonus_tier_effects (tier_id, effect_id, sort_order)
             SELECT te.tier_id, (SELECT id FROM effects WHERE name = 'Integrity Duplicate Tier Fact'), 999
             FROM set_bonus_tier_effects te JOIN effects e ON e.id = te.effect_id
             WHERE te.tier_id IN (SELECT t.id FROM set_bonus_tiers t JOIN set_bonuses s ON s.id = t.set_id WHERE s.name = 'Kundarak Delving Equipment')
               AND EXISTS (SELECT 1 FROM effect_bonuses es WHERE es.effect_id = e.id)
             ORDER BY te.tier_id, te.sort_order LIMIT 1;",
            "Kundarak Delving Equipment",
        ),
        violation(
            "weapon_abilities_are_ability_stats",
            "UPDATE item_weapon_stats SET attack_modifier = 'STR' WHERE item_id = (SELECT MIN(item_id) FROM item_weapon_stats);",
            "",
        ),
        violation(
            "weapon_abilities_are_ability_stats",
            "UPDATE item_weapon_stats SET damage_modifier = 'Strength,  Dexterity' WHERE item_id = (SELECT MIN(item_id) FROM item_weapon_stats);",
            "",
        ),
        violation("tables_not_empty", "DELETE FROM guild_buffs;", "guild_buffs"),
        violation(
            "weapon_and_armor_stats_match_category",
            "DELETE FROM item_weapon_stats WHERE item_id = (SELECT MIN(id) FROM items WHERE item_category = 'Weapon');",
            "",
        ),
        violation(
            "weapon_and_armor_stats_match_category",
            "INSERT INTO item_armor_stats (item_id, armor_type)
             VALUES ((SELECT MIN(id) FROM items WHERE item_category = 'Jewelry'), 'Light');",
            "",
        ),
        violation("raid_loot_only_on_raids", &probe_quest_source_insert(false, "raid", "NULL"), "Integrity Probe Quest"),
        violation("raid_quest_drops_are_not_chest_loot", &probe_quest_source_insert(true, "chest", "NULL"), "Integrity Probe Quest"),
        violation("drop_chests_name_only_places", &probe_quest_source_insert(false, "chest", "'end chest, or trade with Steps Obliss'"), ""),
        violation(
            "drop_chests_have_one_spelling",
            &format!(
                "{}
                 INSERT INTO quest_drops (owner_kind, quest_id, owner_id, loot_type, chest)
                 SELECT 'item', id, (SELECT MAX(id) FROM items), 'chest', 'althea chest'
                 FROM quests WHERE slug = 'integrity-probe-quest';",
                probe_quest_source_insert(false, "chest", "'althea''s chest'")
            ),
            "Integrity Probe Quest",
        ),
        violation("pack_wide_drops_repeat_quest_drops", PACK_QUEST_OVERLAP_SQL, ""),
        violation(
            "item_sockets_use_known_labels",
            "INSERT INTO augment_slot_types (label, family, variant, slug) VALUES ('mystery: probe', 'mystery', 'probe', 'mystery-probe');
             INSERT INTO item_augment_slots (item_id, sort_order, slot_id)
             VALUES ((SELECT MIN(id) FROM items), 900, last_insert_rowid());",
            "",
        ),
        violation("rune_arm_extra_slots_require_level_eleven", EXTRA_ON_ACID_RUNE_ARM, "Acid Rune Arm"),
        violation(
            "lamordia_sockets_fit_their_items",
            "INSERT INTO item_augment_slots(item_id,sort_order,slot_id)
             SELECT i.id,2,t.id FROM items i,augment_slot_types t
             WHERE i.slug='acid-rune-arm' AND t.label='lamordia: miserable (accessory)';",
            "Acid Rune Arm",
        ),
        violation(
            "lamordia_sockets_fit_their_items",
            "UPDATE augment_slot_types SET qualifier=NULL WHERE label='lamordia: melancholic (armor)';",
            "Gravekeeper's Docent",
        ),
        violation(
            "trees_have_enhancements",
            "DELETE FROM enhancements WHERE tree_id = (SELECT MIN(id) FROM enhancement_trees);",
            "",
        ),
        violation(
            "classes_have_full_progression",
            "UPDATE classes SET hit_points = 0 WHERE name = 'Paladin';",
            "Paladin",
        ),
        violation(
            "classes_have_full_progression",
            "UPDATE classes SET bab = '[0, 1, 2]' WHERE name = 'Dark Apostate';",
            "Dark Apostate",
        ),
        violation(
            "items_have_minimum_level",
            &probe_ring_insert("Integrity Probe Ring").replace(", 1, 'A probe.'", ", 0, 'A probe.'"),
            "Integrity Probe Ring",
        ),
        violation(
            "augments_have_slot_and_family",
            "INSERT INTO augments (name, family, slug) VALUES ('Integrity Probe Augment', 'Ruby', 'integrity-probe-augment');",
            "Integrity Probe Augment",
        ),
        violation(
            "chains_and_sagas_have_quests",
            "INSERT INTO quest_chains (name, provenance, wiki_url, slug)
             VALUES ('Integrity Probe Chain', 'wiki', 'https://ddowiki.com/page/Integrity_Probe_Chain', 'integrity-probe-chain');",
            "Integrity Probe Chain",
        ),
        violation("items_without_effects", &probe_ring_insert("Integrity Probe Ring"), "Integrity Probe Ring"),
        violation(
            "items_without_description",
            &probe_ring_insert("Integrity Probe Ring").replace("'A probe.'", "NULL"),
            "Integrity Probe Ring",
        ),
        violation(
            "near_duplicate_item_names",
            &format!("{} {}", probe_ring_insert("Integrity Probe Ring"), probe_ring_insert("IntegrityProbeRing")),
            "IntegrityProbeRing",
        ),
        violation(
            "raids_without_raid_loot",
            &probe_quest_insert(true),
            "Integrity Probe Quest",
        ),
        violation("quests_without_loot", &probe_quest_insert(false), "Integrity Probe Quest"),
        violation(
            "unreferenced_stats",
            "INSERT INTO effects (name, is_stat, category, slug) VALUES ('Integrity Probe Stat', 1, 'probe', 'integrity-probe-stat');",
            "Integrity Probe Stat",
        ),
        violation(
            "slot_types_no_augment_fits",
            "INSERT INTO augment_slot_types (label, family, variant, slug, not_crafting_reason, is_rolled_on_drop)
             VALUES ('crafting: integrity probe', 'crafting', 'integrity probe', 'crafting-integrity-probe', 'Rolled when the item drops', 1);",
            "crafting: integrity probe",
        ),
        violation(
            "sets_without_members",
            "INSERT INTO set_bonuses (name, slug) VALUES ('Integrity Probe Set', 'integrity-probe-set');",
            "Integrity Probe Set",
        ),
    ];
    violations.extend(
        template_violations()
            .into_iter()
            .map(|(_, effect, sql)| violation("effect_templates_without_their_placeholders", sql, effect)),
    );
    violations.push(violation(
        "effect_templates_with_digits_without_amounts",
        "INSERT INTO effects (name, slug, verbose_name_template) VALUES ('Unmodelled Charges', 'unmodelled-charges', 'Absorb Spells - 5 Charges');
         INSERT INTO item_effects (item_id, effect_id, sort_order)
         SELECT (SELECT MIN(id) FROM items), id, 9999 FROM effects WHERE name = 'Unmodelled Charges'",
        "Unmodelled Charges",
    ));
    violations.push(violation("effect_descriptions_without_their_amounts",
        "UPDATE effects SET description_template = REPLACE(description_template, '%b1', 'Profane') WHERE name = 'Command'", "Command"));
    violations.push(violation(
        "served_effect_lines_repeat_words",
        "UPDATE effects SET verbose_name_template = '%b1 Echo echo +{1}' WHERE name = 'Command'",
        "Command",
    ));
    let fixture = Connection::open(fixture_db_built_once()).unwrap();
    let facts_view: String = fixture
        .query_row("SELECT sql FROM sqlite_schema WHERE type='view' AND name='crafting_system_item_facts'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(facts_view.matches("ingredient.is_item_placeholder").count(), 2);
    let item_facts_without_placeholders =
        format!("DROP VIEW crafting_system_item_facts; {};", facts_view.replace("ingredient.is_item_placeholder", "0"));
    for (uses_authored_data, injected_sql, offender_name) in [
        (true, "UPDATE crafting_ingredients SET is_item_placeholder=1 WHERE slug='heroic-base-item';", "Epic Crafting"),
        (false, "DELETE FROM crafting_recipe_ingredients WHERE recipe_id IN (SELECT recipe.id FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id WHERE system.slug='catalyst-crafting');
            INSERT INTO crafting_recipe_group_costs (recipe_group_id,tier,sort_order,ingredient_id,quantity)
            SELECT recipe_group.id,'any',0,ingredient.id,1 FROM crafting_recipe_groups recipe_group JOIN crafting_systems system ON system.id=recipe_group.system_id CROSS JOIN crafting_ingredients ingredient
            WHERE system.slug='catalyst-crafting' AND ingredient.slug='abyssal-gem';
            UPDATE crafting_ingredients SET is_item_placeholder=1 WHERE slug='abyssal-gem';", "Catalyst Crafting"),
    ] {
        let mut injected = violation(
            "crafting_systems_consuming_item_placeholders_have_item_input",
            &format!("{item_facts_without_placeholders}\n{injected_sql}"),
            offender_name,
        );
        injected.uses_authored_data = uses_authored_data;
        violations.push(injected);
    }
    for (injected_sql, offender_name) in [
        ("UPDATE crafting_systems SET has_item_input=NULL,has_item_output=NULL,can_apply_to_any_item=NULL WHERE slug='trapmaking'", "Trapmaking"),
        ("UPDATE crafting_systems SET has_item_input=0 WHERE slug='soulforge'", "Soulforge"),
        ("UPDATE crafting_ingredients SET is_item_placeholder=1 WHERE slug='crude-vial'", "Trapmaking"),
    ] {
        let mut injected = violation("crafting_systems_derive_or_state_item_facts", injected_sql, offender_name);
        injected.uses_authored_data = true;
        violations.push(injected);
    }
    violations.extend(item_acceptance_violations());
    violations.extend(rule_cost_statement_violations());
    for field in ["has_item_input", "has_item_output", "can_apply_to_any_item"] {
        let mut incomplete = violation(
            "crafting_systems_derive_or_state_item_facts",
            &format!("UPDATE crafting_systems SET {field}=NULL WHERE slug='trapmaking'"),
            "Trapmaking",
        );
        incomplete.uses_authored_data = true;
        violations.push(incomplete);
        for value in [0, 1] {
            violations.push(violation(
                "crafting_systems_derive_or_state_item_facts",
                &format!("UPDATE crafting_systems SET {field}={value} WHERE slug='catalyst-crafting'"),
                "Catalyst Crafting",
            ));
        }
    }
    violations.push(violation("crafting_systems_derive_or_state_item_facts", "UPDATE items SET is_legacy=1 WHERE id IN (SELECT owner_id FROM crafting_outputs WHERE owner_kind='item' AND crafting_system_id=(SELECT id FROM crafting_systems WHERE slug='catalyst-crafting')); UPDATE crafting_systems SET has_item_input=1,has_item_output=0,can_apply_to_any_item=0 WHERE slug='catalyst-crafting'", "Catalyst Crafting"));
    violations
}

#[test]
fn recipe_group_costs_reach_only_recipes_that_inherit_their_tier() {
    let scratch = tempfile::tempdir().unwrap();
    let tree = scratch.path().join("data");
    copy_fixture_tree(&tree);
    let path = input_file(&tree, "packs/shared/crafting/catalyst-crafting/crafting.toml");
    let mut file = std::fs::read_to_string(&path).unwrap();
    for (name, costs, tiers) in [
        ("Unused", vec!["any"], vec![]),
        ("Wrong tier", vec!["heroic"], vec!["epic"]),
        ("Shadowed", vec!["any", "epic", "legendary"], vec!["epic", "legendary"]),
        ("Fallback", vec!["any", "epic"], vec!["heroic", "epic"]),
        ("Any recipe", vec!["any"], vec!["any"]),
        ("Empty", vec![], vec![]),
    ] {
        file.push_str(&format!("\n[[recipe_group]]\nname={name:?}\n"));
        for tier in costs {
            file.push_str(&format!("[[recipe_group.cost]]\ntier={tier:?}\ningredient='Thread of Fate'\nquantity=1\n"));
        }
        for tier in tiers {
            file.push_str(&format!(
                "[[recipe]]\noption={:?}\nrecipe_group={name:?}\ntier={tier:?}\n",
                format!("{name} {tier}")
            ));
        }
    }
    std::fs::write(path, file).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    ddo_etl::tree::build_from_data(&tree, &mut db).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome =
        report.outcome("recipe_group_costs_reach_a_recipe").expect("recipe_group_costs_reach_a_recipe is registered");
    assert_eq!(outcome.status, CheckStatus::Failed);
    let names = outcome.offenders.iter().map(|row| row.name.as_str()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        names,
        ["Catalyst Crafting: Shadowed", "Catalyst Crafting: Unused", "Catalyst Crafting: Wrong tier"].into()
    );
    assert_eq!(outcome.offenders.len(), 3, "{report}");
}

fn assert_violation_fails_or_warns_its_check(violation: &InjectedViolation) {
    let work_dir = tempfile::tempdir().unwrap();
    let (db_path, options) = if violation.uses_authored_data {
        let path = work_dir.path().join("authored-copy.db");
        std::fs::copy(authored_db_built_once(), &path).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(&violation.injected_sql).unwrap();
        (
            path,
            IntegrityOptions {
                allowed_empty_tables: ["vendors", "events", "crafting_recipe_group_effects"].map(str::to_string).into(),
            },
        )
    } else {
        (fixture_db_copy_with(work_dir.path(), &violation.injected_sql), fixture_options())
    };
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &options).unwrap();
    let check = INTEGRITY_CHECKS.iter().find(|check| check.name == violation.check_name).unwrap();
    let outcome = report.outcome(violation.check_name).unwrap();

    let expected_status = match check.severity {
        Severity::Hard => CheckStatus::Failed,
        Severity::Warn => CheckStatus::Warned,
    };
    assert_eq!(outcome.status, expected_status, "{}:\n{report}", violation.check_name);
    assert!(
        outcome.offenders.iter().any(|offender| offender.name.contains(violation.offender_name)),
        "{} lacks {:?}:\n{report}",
        violation.check_name,
        violation.offender_name
    );
    assert_eq!(
        report.failed_hard_check_names().is_empty(),
        check.severity == Severity::Warn,
        "{}:\n{report}",
        violation.check_name
    );
}

#[test]
fn each_injected_violation_fails_or_warns_its_own_check() {
    let violations = injected_violations();
    let next_violation = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().unwrap().get() {
            scope.spawn(|| {
                while let Some(violation) = violations.get(next_violation.fetch_add(1, Ordering::Relaxed)) {
                    assert_violation_fails_or_warns_its_check(violation);
                }
            });
        }
    });
}

#[test]
fn legacy_check_is_skipped_with_a_note_while_items_have_no_is_legacy_column() {
    let db = Connection::open(fixture_db_built_once()).unwrap();
    let has_is_legacy: bool = db
        .query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('items') WHERE name = 'is_legacy'", [], |row| row.get(0))
        .unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("legacy_items_hidden").unwrap();

    if has_is_legacy {
        assert_eq!(outcome.status, CheckStatus::Passed, "{report}");
    } else {
        assert_eq!(outcome.status, CheckStatus::Skipped, "{report}");
        assert!(outcome.notes.iter().any(|note| note.contains("items.is_legacy")), "{report}");
    }
}

fn legacy_outcome_status(flagging_sql: &str) -> CheckStatus {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_in(work_dir.path());
    let db = Connection::open(&db_path).unwrap();
    let has_is_legacy: bool = db
        .query_row("SELECT COUNT(*) > 0 FROM pragma_table_info('items') WHERE name = 'is_legacy'", [], |row| row.get(0))
        .unwrap();
    if !has_is_legacy {
        db.execute_batch("ALTER TABLE items ADD COLUMN is_legacy INTEGER NOT NULL DEFAULT 0;").unwrap();
    }
    db.execute_batch(flagging_sql).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    report.outcome("legacy_items_hidden").unwrap().status
}

#[test]
fn legacy_item_needs_a_legacy_name_a_correction_or_no_sources() {
    let item_with_sources = "(SELECT MIN(item_id) FROM sources)";
    assert_eq!(
        legacy_outcome_status(&format!("UPDATE items SET is_legacy = 1 WHERE id = {item_with_sources};")),
        CheckStatus::Failed
    );
    assert_eq!(
        legacy_outcome_status(&format!(
            "UPDATE items SET is_legacy = 1, name = name || ' (legacy)' WHERE id = {item_with_sources};"
        )),
        CheckStatus::Passed
    );
    assert_eq!(
        legacy_outcome_status(&format!(
            "UPDATE items SET is_legacy = 1 WHERE id = {item_with_sources};
             INSERT INTO corrections (kind, name, field, from_value, to_value, reason, source, read)
             SELECT 'item', name, 'is_legacy', 'false', 'true', 'Probe.', 'https://ddowiki.com/page/Probe', '2026-10-02'
             FROM items WHERE id = {item_with_sources};"
        )),
        CheckStatus::Passed
    );
    assert_eq!(
        legacy_outcome_status(
            "UPDATE items SET is_legacy = 1 WHERE id = (SELECT MIN(id) FROM items i
             WHERE NOT EXISTS (SELECT 1 FROM sources d WHERE d.item_id = i.id));"
        ),
        CheckStatus::Passed
    );
}

#[test]
fn items_without_a_source_ranks_the_heads_of_their_drop_locations() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO items (name, slot_id, item_category, wiki_url, drop_location, slug) VALUES
         ('Integrity Probe Ring', (SELECT id FROM equipment_slots WHERE name = 'Ring'), 'Jewelry',
          'https://ddowiki.com/page/Item:Integrity_Probe_Ring', 'Nowhere Keep, chest', 'integrity-probe-ring'),
         ('Integrity Probe Belt', (SELECT id FROM equipment_slots WHERE name = 'Waist'), 'Clothing',
          'https://ddowiki.com/page/Item:Integrity_Probe_Belt', 'Nowhere Keep', 'integrity-probe-belt');",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("items_without_a_source").unwrap();

    assert!(outcome.top_details.contains(&("Nowhere Keep".to_string(), 2)), "{report}");
    assert!(outcome.top_details.len() <= 15, "{report}");
}

#[test]
fn items_without_effects_counts_every_property_an_item_can_carry() {
    let property_inserts = [
        ("Integrity Probe Enhanced Ring", "UPDATE items SET enhancement_bonus = 3 WHERE id = last_insert_rowid();"),
        (
            "Integrity Probe Socketed Ring",
            "INSERT INTO item_augment_slots (item_id, sort_order, slot_id)
             VALUES (last_insert_rowid(), 0, (SELECT MIN(id) FROM augment_slot_types));",
        ),
        (
            "Integrity Probe Clicky Ring",
            "INSERT INTO item_clickies (item_id, sort_order, name) VALUES (last_insert_rowid(), 0, 'Probe Clicky');",
        ),
        (
            "Integrity Probe Modified Ring",
            "INSERT INTO modifiers (source_kind, source_id, sort_order, effect_type)
             VALUES ('item', last_insert_rowid(), 0, 'MaxDexBonus');",
        ),
        (
            "Integrity Probe Set Ring",
            "INSERT INTO set_bonus_items (set_id, item_id) VALUES ((SELECT MIN(id) FROM set_bonuses), last_insert_rowid());",
        ),
    ];
    let mut injected_sql = probe_ring_insert("Integrity Probe Bare Ring");
    for (probe_name, property_insert) in property_inserts {
        injected_sql.push_str(&probe_ring_insert(probe_name));
        injected_sql.push_str(property_insert);
    }
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), &injected_sql);
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let offender_names: Vec<&str> = report
        .outcome("items_without_effects")
        .unwrap()
        .offenders
        .iter()
        .map(|offender| offender.name.as_str())
        .collect();

    assert!(offender_names.contains(&"Integrity Probe Bare Ring"), "{report}");
    for (probe_name, _) in property_inserts {
        assert!(!offender_names.contains(&probe_name), "{probe_name} carries a property:\n{report}");
    }
}

#[test]
fn tables_not_empty_prints_the_tables_allowed_to_be_empty() {
    let db = Connection::open(fixture_db_built_once()).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("tables_not_empty").unwrap();

    assert_eq!(outcome.status, CheckStatus::Passed, "{report}");
    assert!(
        outcome.notes.iter().any(|note| note == &format!("allowed empty: {}", TABLES_EMPTY_IN_FIXTURES.join(", "))),
        "{report}"
    );

    let options_allowing_nothing = IntegrityOptions { allowed_empty_tables: Vec::new() };
    let strict_report = integrity_report(&db, &options_allowing_nothing).unwrap();
    let strict_outcome = strict_report.outcome("tables_not_empty").unwrap();
    assert_eq!(strict_outcome.status, CheckStatus::Failed, "{strict_report}");
    assert!(strict_outcome.notes.iter().any(|note| note == "allowed empty: none"), "{strict_report}");
}

#[test]
fn optional_annotation_tables_may_be_empty_without_hiding_required_tables() {
    let scratch = tempfile::tempdir().unwrap();
    let db = Connection::open(fixture_db_copy_with(scratch.path(), "")).unwrap();
    for table in ["game_bug_corrections", "verification_requests", "verification_request_sources", "note_lines"] {
        db.execute_batch(&format!("CREATE TABLE IF NOT EXISTS {table} (id INTEGER PRIMARY KEY); DELETE FROM {table};"))
            .unwrap();
    }
    db.execute_batch("CREATE TABLE required_probe (id INTEGER PRIMARY KEY)").unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let outcome = report.outcome("tables_not_empty").unwrap();
    assert_eq!(outcome.offenders.iter().map(|offender| offender.name.as_str()).collect::<Vec<_>>(), ["required_probe"]);
    for table in ["game_bug_corrections", "verification_requests", "verification_request_sources", "note_lines"] {
        assert!(
            outcome
                .notes
                .iter()
                .any(|note| note.contains(table) && note.contains("zero recorded bugs or open questions is valid")),
            "{outcome}"
        );
    }
}

#[test]
fn the_unknown_placeholder_class_needs_no_progression() {
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(
        work_dir.path(),
        "INSERT INTO classes (name, skill_points, hit_points, fortitude, reflex, will, bab, spell_points_per_level, slug)
         VALUES ('Unknown', 2, 0, 'none', 'none', 'none',
                 '[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]', '[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0]', 'unknown');",
    );
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();

    assert_eq!(report.outcome("classes_have_full_progression").unwrap().status, CheckStatus::Passed, "{report}");
}

#[test]
fn a_set_only_an_augment_slot_option_joins_has_members() {
    let injected_sql =
        "INSERT INTO set_bonuses (name, slug) VALUES ('Integrity Probe Option Set', 'integrity-probe-option-set');
         INSERT INTO socket_option_set_bonuses (option_id, set_bonus_id)
         VALUES ((SELECT MIN(id) FROM socket_options), last_insert_rowid());
         INSERT INTO set_bonuses (name, slug) VALUES ('Integrity Probe Bare Set', 'integrity-probe-bare-set');";
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), injected_sql);
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let offender_names: Vec<&str> = report
        .outcome("sets_without_members")
        .unwrap()
        .offenders
        .iter()
        .map(|offender| offender.name.as_str())
        .collect();

    assert!(offender_names.contains(&"Integrity Probe Bare Set"), "{report}");
    assert!(
        !offender_names.contains(&"Integrity Probe Option Set"),
        "an item counts toward its option's set once the player unlocks it:\n{report}"
    );
}

#[test]
fn a_socket_type_an_option_grants_or_holds_options_needs_no_augment() {
    let injected_sql = "INSERT INTO augment_slot_types (label, family, variant, slug)
         VALUES ('crafting: integrity probe granted', 'crafting', 'integrity probe granted', 'crafting-integrity-probe-granted');
         INSERT INTO socket_option_grants (option_id, sort_order, slot_id)
         VALUES ((SELECT MIN(id) FROM socket_options), 99, last_insert_rowid());
         INSERT INTO augment_slot_types (label, family, variant, slug)
         VALUES ('crafting: integrity probe upgrade', 'crafting', 'integrity probe upgrade', 'crafting-integrity-probe-upgrade');
         INSERT INTO item_augment_slots (item_id, sort_order, slot_id)
         VALUES ((SELECT MIN(id) FROM items), 99, last_insert_rowid());
         INSERT INTO socket_option_sets (slug,name,slot_id)
         VALUES ('integrity-probe-upgrade','Integrity Probe Upgrade',(SELECT slot_id FROM item_augment_slots WHERE sort_order=99));
         UPDATE item_augment_slots SET option_set_id=last_insert_rowid() WHERE sort_order=99;
         INSERT INTO socket_options (set_id, option_order, name)
         VALUES (last_insert_rowid(), 0, 'Integrity Probe Upgrade');
         INSERT INTO augment_slot_types (label, family, variant, slug)
         VALUES ('crafting: integrity probe bare', 'crafting', 'integrity probe bare', 'crafting-integrity-probe-bare');";
    let work_dir = tempfile::tempdir().unwrap();
    let db_path = fixture_db_copy_with(work_dir.path(), injected_sql);
    let db = Connection::open(&db_path).unwrap();
    let report = integrity_report(&db, &fixture_options()).unwrap();
    let offender_names: Vec<&str> = report
        .outcome("slot_types_no_augment_fits")
        .unwrap()
        .offenders
        .iter()
        .map(|offender| offender.name.as_str())
        .collect();

    assert!(offender_names.contains(&"crafting: integrity probe bare"), "{report}");
    assert!(
        !offender_names.contains(&"crafting: integrity probe granted"),
        "an option's granted socket is filled by the option:\n{report}"
    );
    assert!(
        !offender_names.contains(&"crafting: integrity probe upgrade"),
        "a socket holding upgrade options is filled by them:\n{report}"
    );
}

#[test]
fn a_quest_chain_or_saga_without_quests_fails_the_deploy() {
    let check = INTEGRITY_CHECKS.iter().find(|check| check.name == "chains_and_sagas_have_quests").unwrap();
    assert_eq!(check.severity, Severity::Hard, "every chain and saga in the wiki files lists its quests");
}

#[test]
fn litany_of_the_dead_carries_its_taint_and_offers_only_its_removal() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let taint_links: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM item_effects link
             JOIN items item ON item.id = link.item_id
             JOIN effects effect ON effect.id = link.effect_id
             WHERE item.name = 'Litany of the Dead' AND item.minimum_level = 13 AND effect.name = 'Taint of Evil'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let choices = db
        .prepare(
            "SELECT choice.name FROM socket_options choice
             JOIN socket_option_sets choices ON choices.id = choice.set_id
             JOIN augment_slot_types slot ON slot.id = choices.slot_id
             WHERE choices.name = 'Litany of the Dead' AND slot.label = 'crafting: upgradeable item (black abbot)'",
        )
        .unwrap()
        .query_map([], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!((taint_links, choices), (1, vec!["Removes Taint of Evil".to_owned()]));
}

#[test]
fn authored_upgrade_links_cover_every_system_whose_recipes_share_a_step() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let counts = db
        .prepare(
            "SELECT system.name, COUNT(*),
                    (SELECT COUNT(*) FROM crafting_recipe_upgrade_options choice
                     JOIN crafting_recipes chosen ON chosen.id = choice.recipe_id
                     WHERE chosen.system_id = system.id)
             FROM crafting_recipe_upgrades upgrade
             JOIN crafting_recipes recipe ON recipe.id = upgrade.recipe_id
             JOIN crafting_systems system ON system.id = recipe.system_id
             GROUP BY system.id ORDER BY system.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let expected = [
        ("Dusty Old Treasure of Crystal Cove", 120, 120),
        ("Fountain of Necrotic Might", 13, 13),
        ("Mikrom Sum", 63, 69),
        ("Nearly Finished", 183, 183),
        ("Stormreaver Monument", 36, 36),
        ("Suppressed Power", 10, 9),
        ("Vaults of the Artificers", 224, 224),
        ("Zhentarim Attuned", 6, 6),
    ]
    .map(|(system, upgrades, options)| (system.to_owned(), upgrades, options));
    assert_eq!(counts, expected);
}

#[test]
fn authored_vaults_and_crystal_cove_upgrade_links_name_the_item_their_recipe_is_for() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let links = db
        .prepare(
            "SELECT recipe.option, item.name || ' ' || recipe_group.name
             FROM crafting_recipe_upgrades upgrade
             JOIN crafting_recipes recipe ON recipe.id = upgrade.recipe_id
             JOIN crafting_recipe_groups recipe_group ON recipe_group.id = recipe.recipe_group_id
             JOIN crafting_systems system ON system.id = recipe.system_id
             JOIN items item ON item.id = upgrade.item_id
             WHERE system.name IN ('Dusty Old Treasure of Crystal Cove', 'Vaults of the Artificers')",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(links.len(), 344);
    for (recipe, item_and_tier) in links {
        assert_eq!(recipe, item_and_tier);
    }
}

#[test]
fn authored_reasons_cover_the_nine_items_whose_nearly_finished_recipes_are_unknown() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let reasons = db
        .prepare(
            "SELECT item.name, recipe_group.name, COUNT(*), reason.no_recipe_reason
             FROM item_option_no_recipe_reasons reason
             JOIN items item ON item.id = reason.item_id
             JOIN item_augment_slots socket ON socket.item_id = item.id AND socket.sort_order = reason.sort_order
             JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id = socket.slot_id
             GROUP BY item.id, recipe_group.id, reason.no_recipe_reason ORDER BY item.name",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, String>(3)?))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    let expected = [
        "Legendary Alchemist's Crown",
        "Legendary Alchemist's Pendant",
        "Legendary Fabricator's Bracers",
        "Legendary Fabricator's Gauntlets",
        "Legendary Magewright's Cloak",
        "Legendary Magewright's Spectacles",
        "Legendary Tinkerer's Gloves",
        "Legendary Tinkerer's Goggles",
        "Titan Control Matrix",
    ]
    .map(|item| (item.to_owned(), "Nearly Finished".to_owned(), 3, "No recipe for this upgrade is known.".to_owned()));
    assert_eq!(reasons, expected);
}

#[test]
fn recipe_link_checks_reject_each_injected_violation_naming_the_item_step_and_choice() {
    let ring_option = |name: &str| {
        format!("(SELECT choice.id FROM socket_options choice JOIN socket_option_sets owner ON owner.id=choice.set_id WHERE owner.name='Celestial Emerald Ring' AND choice.name='{name}')")
    };
    let recipe = |option: &str| format!("(SELECT id FROM crafting_recipes WHERE option='{option}')");
    let item = |name: &str| format!("(SELECT id FROM items WHERE name='{name}')");
    let slot = |label: &str| format!("(SELECT id FROM augment_slot_types WHERE label='{label}')");
    let (ring, constitution) = (item("Celestial Emerald Ring"), recipe("Choose Constitution"));
    let violations = [
        (
            "item_crafting_options_have_a_recipe_or_a_reason",
            format!("DELETE FROM item_option_no_recipe_reasons WHERE option_id={}", ring_option("+8 Strength")),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: +8 Strength; no recipe or reason",
        ),
        (
            "item_crafting_options_have_a_recipe_or_a_reason",
            format!("DELETE FROM crafting_recipe_upgrade_options WHERE item_id={ring}"),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: +8 Constitution; no recipe or reason",
        ),
        (
            "item_crafting_options_have_a_recipe_or_a_reason",
            format!("INSERT INTO crafting_recipe_upgrade_options SELECT {constitution},item_id,sort_order,option_set_id,option_id FROM item_option_no_recipe_reasons WHERE option_id={}", ring_option("+8 Wisdom")),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: +8 Wisdom; both a recipe and a reason",
        ),
        (
            "item_crafting_options_have_a_recipe_or_a_reason",
            "INSERT INTO socket_options(set_id,option_order,name) SELECT id,9,'New choice' FROM socket_option_sets WHERE name='Celestial Emerald Ring'".into(),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: New choice; no recipe or reason",
        ),
        (
            "recipe_upgrades_fit_their_items",
            format!("DELETE FROM item_augment_slots WHERE item_id={}", item("Fabricator''s Gauntlets")),
            "Fabricator's Gauntlets",
            "Nearly Finished: Nearly Finished: Fabricator's Ingenuity; the item has no such socket",
        ),
        (
            "recipe_upgrades_fit_their_items",
            format!("UPDATE crafting_recipes SET recipe_group_id=(SELECT id FROM crafting_recipe_groups WHERE name='Almost There') WHERE id={constitution}"),
            "Celestial Emerald Ring",
            "Nearly Finished: Almost There: Choose Constitution; its recipe group fills another socket",
        ),
        (
            "recipe_upgrades_fit_their_items",
            format!("DELETE FROM crafting_recipe_upgrade_options WHERE item_id={ring}"),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: Choose Constitution; the socket has choices and the link names none",
        ),
        (
            "recipe_upgrades_fit_their_items",
            format!("UPDATE crafting_recipe_upgrade_options SET option_id=(SELECT id FROM socket_options WHERE name='Purple Augment Slot') WHERE item_id={ring}"),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: Choose Constitution: Purple Augment Slot; not a choice of the item's own set",
        ),
        (
            "recipe_upgrades_fit_their_items",
            format!("UPDATE item_option_no_recipe_reasons SET option_id=(SELECT id FROM socket_options WHERE name='Purple Augment Slot') WHERE option_id={}", ring_option("+8 Wisdom")),
            "Celestial Emerald Ring",
            "crafting: nearly finished: no-recipe reason: Purple Augment Slot; not a choice of the item's own set",
        ),
        (
            "recipe_cost_items_match_their_upgrades",
            format!("INSERT INTO crafting_recipe_ingredients(recipe_id,sort_order,quantity,item_id) VALUES({constitution},9,1,{})", item("Fabricator''s Gauntlets")),
            "Fabricator's Gauntlets",
            "Nearly Finished: Nearly Finished: Choose Constitution; costs the item and does not upgrade it",
        ),
        (
            "recipe_cost_items_match_their_upgrades",
            format!("INSERT INTO crafting_recipe_ingredients(recipe_id,sort_order,quantity,item_id) VALUES({constitution},9,1,{})", item("Fabricator''s Gauntlets")),
            "Celestial Emerald Ring",
            "Nearly Finished: Nearly Finished: Choose Constitution; upgrades the item and costs another",
        ),
        (
            "lone_recipes_state_no_upgrades",
            "INSERT INTO crafting_recipe_upgrades SELECT recipe.id,recipe.recipe_group_id,socket.slot_id,socket.item_id,socket.sort_order FROM crafting_recipes recipe JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id JOIN item_augment_slots socket ON socket.slot_id=recipe_group.slot_id WHERE recipe.option='Add Colorless augment 1'".into(),
            "Test Upgrade Altar: Add augment 1: Add Colorless augment 1",
            "Test Cannith Crafted Ring",
        ),
        (
            "granting_recipes_name_their_items",
            format!("UPDATE crafting_recipes SET grants_slot_id={} WHERE id={constitution}; DELETE FROM crafting_recipe_upgrade_options WHERE recipe_id={constitution}; DELETE FROM crafting_recipe_upgrades WHERE recipe_id={constitution}", slot("purple")),
            "Nearly Finished: Nearly Finished: Choose Constitution",
            "adds purple",
        ),
        (
            "recipe_grants_match_their_options",
            format!("UPDATE crafting_recipes SET grants_slot_id={} WHERE option='Add Colorless augment 1'", slot("red")),
            "Test Upgrade Altar: Add augment 1: Add Colorless augment 1",
            "the recipe adds red, the choice adds colorless",
        ),
        (
            "recipe_grants_match_their_options",
            format!("INSERT INTO socket_option_grants(option_id,sort_order,slot_id) SELECT option_id,1,{} FROM crafting_recipe_item_upgrades WHERE recipe_id={}", slot("red"), recipe("Add Colorless augment 1")),
            "Test Upgrade Altar: Add augment 1: Add Colorless augment 1",
            "the recipe adds colorless, the choice adds colorless, red",
        ),
    ];
    let mut failures = Vec::new();
    for (check, injected_sql, name, detail) in violations {
        let scratch = tempfile::tempdir().unwrap();
        let db = Connection::open(fixture_db_copy_with(scratch.path(), &injected_sql)).unwrap();
        let report = integrity_report(&db, &fixture_options()).unwrap();
        let outcome = report.outcome(check).unwrap_or_else(|| panic!("missing check: {check}"));
        if outcome.status != CheckStatus::Failed
            || !outcome.offenders.iter().any(|row| row.name == name && row.detail.contains(detail))
        {
            failures.push(format!("{injected_sql}: expected {name}: {detail}, found {outcome}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn full_data_without_its_recipe_links_or_without_its_reasons_fails() {
    let scratch = tempfile::tempdir().unwrap();
    for (emptied_tables, unanswered_choices, failed_checks) in [
        (
            vec!["crafting_recipe_upgrade_options", "crafting_recipe_upgrades"],
            552,
            vec![
                "item_crafting_options_have_a_recipe_or_a_reason",
                "recipe_cost_items_match_their_upgrades",
                "granting_recipes_name_their_items",
                "tables_not_empty",
            ],
        ),
        (
            vec!["item_option_no_recipe_reasons"],
            27,
            vec!["item_crafting_options_have_a_recipe_or_a_reason", "tables_not_empty"],
        ),
    ] {
        let path = scratch.path().join(emptied_tables[0]);
        std::fs::copy(authored_db_built_once(), &path).unwrap();
        let db = Connection::open(path).unwrap();
        for table in &emptied_tables {
            db.execute(&format!("DELETE FROM {table}"), []).unwrap();
        }
        let options = IntegrityOptions {
            allowed_empty_tables: ["vendors", "events", "crafting_recipe_group_effects"].map(String::from).to_vec(),
        };
        let report = integrity_report(&db, &options).unwrap();
        let empty = report
            .outcome("tables_not_empty")
            .unwrap()
            .offenders
            .iter()
            .map(|offender| offender.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(empty, emptied_tables);
        let unanswered = report.outcome("item_crafting_options_have_a_recipe_or_a_reason").unwrap();
        assert_eq!(unanswered.offenders.len(), unanswered_choices, "{emptied_tables:?}");
        assert_eq!(report.failed_hard_check_names(), failed_checks);
    }
}

#[test]
fn authored_items_gain_only_the_slots_their_own_upgrades_add() {
    let db = Connection::open(authored_db_built_once()).unwrap();
    let gained = |item: &str| {
        db.prepare(
            "SELECT slot.label FROM item_reachable_slot_types reachable
             JOIN items item ON item.id = reachable.item_id
             JOIN augment_slot_types slot ON slot.id = reachable.slot_id
             WHERE item.slug = ?1 AND slot.family = 'standard' AND NOT EXISTS (
                 SELECT 1 FROM item_augment_slots own WHERE own.item_id = item.id AND own.slot_id = slot.id)
             ORDER BY slot.label",
        )
        .unwrap()
        .query_map([item], |row| row.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    };
    for (item, slots) in [
        ("lantern-ring", vec!["green"]),
        ("libram-of-silver-magic", vec!["orange"]),
        ("the-eclipse-itself", vec!["orange", "purple"]),
        ("constellation-cursed-blade", vec!["purple"]),
        ("agony-the-knife-in-the-dark", vec!["red"]),
        ("titan-control-matrix", vec![]),
        ("tinkers-gloves", vec![]),
    ] {
        assert_eq!(gained(item), slots, "{item}");
    }
}
