use fixture::input_file;

mod fixture;

use ddo_etl::build::build_database;
use ddo_etl::corrections::Corrections;
use ddo_etl::wiki::WikiOverrides;
use ddo_etl::xml::{classes, feats, races, stances};
use ddo_model::enums::RequirementGroupKind;
use ddo_model::DatasetVersion;
use rusqlite::{params, Connection};
use std::path::PathBuf;

fn data_files_fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles")
}

fn built_fixture_db() -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    let dataset_version = DatasetVersion { upstream_sha: "test".into(), built_at: "2026-09-21T00:00:00Z".into() };
    build_database(
        fixture::groupings(),
        &data_files_fixture_dir(),
        &WikiOverrides::from_database(&fixture::database(|_| {})).unwrap(),
        &Corrections::default(),
        &mut db,
        &dataset_version,
    )
    .expect("build succeeds on fixtures");
    db
}

fn count(db: &Connection, sql: &str) -> i64 {
    db.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn single_value<T: rusqlite::types::FromSql>(db: &Connection, sql: &str, sql_params: &[&dyn rusqlite::ToSql]) -> T {
    db.query_row(sql, sql_params, |r| r.get(0)).unwrap_or_else(|e| panic!("{sql}: {e}"))
}

fn eschew_elements() -> Vec<&'static str> {
    include_str!("fixtures/same-named-feats/Feats.xml")
        .split("<Feat>")
        .skip(1)
        .map(|element| element.split_once("</Feat>").unwrap().0)
        .collect()
}

fn eschew_description(element: &str) -> &str {
    element.split_once("<Description>").unwrap().1.split_once("</Description>").unwrap().0
}

fn eschew_build(elements: &[&str], first: bool, corrections: &Corrections) -> Result<Connection, String> {
    eschew_build_with(elements, first, corrections, |_| {})
}

fn eschew_build_with(
    elements: &[&str],
    first: bool,
    corrections: &Corrections,
    edit_source: impl FnOnce(&std::path::Path),
) -> Result<Connection, String> {
    let source = fixture::xml_source();
    let path = input_file(source.path(), "Feats.xml");
    let original = std::fs::read_to_string(&path).unwrap();
    let inserted: String = elements.iter().map(|element| format!("<Feat>{element}</Feat>\n")).collect();
    let edited = if first {
        original.replacen("<Feats>", &format!("<Feats>\n{inserted}"), 1)
    } else {
        original.replace("</Feats>", &format!("{inserted}</Feats>"))
    };
    std::fs::write(path, edited).unwrap();
    edit_source(source.path());
    let mut db = Connection::open_in_memory().unwrap();
    build_database(
        fixture::groupings(),
        source.path(),
        &WikiOverrides::default(),
        corrections,
        &mut db,
        &DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-11-27T00:00:00Z".into() },
    )
    .map_err(|error| format!("{error:#}"))?;
    Ok(db)
}

fn assert_eschew_identities(db: &Connection, description: &str) {
    let mut query = db
        .prepare(
            "SELECT f.slug, f.variant, f.description, s.slug,
        EXISTS(SELECT 1 FROM feat_groups g WHERE g.feat_id=f.id AND g.group_name='Standard')
        FROM feats f JOIN stances s ON s.owner_kind='feat' AND s.owner_id=f.id
        WHERE f.name='Eschew Materials' ORDER BY f.id",
        )
        .unwrap();
    let rows = query
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, bool>(4)?,
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(rows.len(), 2);
    for (slug, variant, actual_description, stance_slug, standard) in rows {
        let expected_variant = if standard { "standard" } else { "other" };
        assert_eq!(variant, expected_variant);
        assert_eq!(slug, format!("eschew-materials-{expected_variant}"));
        assert_eq!(actual_description, description);
        assert!(stance_slug.starts_with(&format!("{slug}-")), "{stance_slug}");
    }
}

#[test]
fn catalogued_augment_survives_removing_an_earlier_sibling() {
    let removal =
        fixture::new_qualified_correction("augment", "+5 Fortitude Save", "family = \"Alpha\"", "remove", "0", "1");
    let corrections = fixture::corrections_from(&[("remove-alpha.toml", &removal)]).unwrap();
    let db = eschew_build_with(&[], false, &corrections, |source| {
        let original = std::fs::read_to_string(input_file(source, "Augments/Greensteel_Heroic.Augments.xml")).unwrap();
        let earth = original
            .split("<Augment>")
            .skip(1)
            .map(|element| element.split_once("</Augment>").unwrap().0)
            .find(|element| element.contains("Earth:Opposition:Ethereal"))
            .unwrap();
        std::fs::write(
            source.join("Augments/Alpha.Augments.xml"),
            format!("<Augments><Augment>{earth}</Augment></Augments>"),
        )
        .unwrap();
    })
    .unwrap();
    let catalog: toml::Value = toml::from_str(include_str!("../data/xml_identity.toml")).unwrap();
    let expected: std::collections::BTreeSet<_> = catalog["entity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| {
            entry["table"].as_str() == Some("augments") && entry["name"].as_str() == Some("+5 Fortitude Save")
        })
        .map(|entry| {
            let variant = entry["variant"].as_str().unwrap();
            (
                format!("5-fortitude-save-{}", ddo_etl::tree::slug(variant)),
                variant.to_owned(),
                "Greensteel_Heroic".to_owned(),
            )
        })
        .collect();
    let actual: std::collections::BTreeSet<_> = db
        .prepare("SELECT slug, variant, family FROM augments WHERE name = '+5 Fortitude Save'")
        .unwrap()
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM augments WHERE family = 'Alpha'"), 0);
}

#[test]
fn eschew_identity_survives_insertions_before_and_after_the_pair() {
    let elements = eschew_elements();
    let description = eschew_description(elements[0]);
    for first in [false, true] {
        assert_eschew_identities(&eschew_build(&elements, first, &Corrections::default()).unwrap(), description);
    }
}

#[test]
fn eschew_unclaimed_pair_keeps_the_identity_collision_message() {
    let catalog: toml::Value = toml::from_str(include_str!("../data/xml_identity.toml")).unwrap();
    let entries: Vec<_> = catalog["entity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["table"].as_str() == Some("feats") && entry["name"].as_str() == Some("Eschew Materials"))
        .collect();
    let elements = eschew_elements();
    let original_description = eschew_description(elements[0]);
    let mut description = "Unclaimed Eschew collision text".to_string();
    while entries.iter().any(|entry| entry.get("description").and_then(toml::Value::as_str) == Some(&description)) {
        description.push('!');
    }
    let unclaimed: Vec<_> =
        elements.iter().map(|element| element.replacen(original_description, &description, 1)).collect();
    let unused_entries: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry.get("description").and_then(toml::Value::as_str).is_some_and(|text| text != original_description)
        })
        .collect();
    for first in [false, true] {
        let mut inserted = elements.clone();
        inserted.extend(unclaimed.iter().map(String::as_str));
        if first {
            inserted.rotate_left(elements.len());
        }
        let error = eschew_build(&inserted, false, &Corrections::default()).unwrap_err();
        if unused_entries.is_empty() {
            assert_eq!(
                error,
                "feats slug collision \"eschew-materials\": \"Eschew Materials\" and \"Eschew Materials\""
            );
        } else {
            for expected in ["entries without rows", "rows without entries", "Eschew Materials", description.as_str()] {
                assert!(error.contains(expected), "missing {expected:?}: {error}");
            }
            for entry in &unused_entries {
                let key = entry["upstream_id"].as_integer().unwrap();
                assert!(error.contains(&format!("upstream_id {key}")), "{error}");
            }
        }
        assert!(!error.contains("provisional XML slug"), "{error}");
    }
}

#[test]
fn eschew_surplus_rows_name_the_claiming_entries() {
    let elements = eschew_elements();
    let error = eschew_build(&[elements[0], elements[1], elements[1]], false, &Corrections::default()).unwrap_err();
    for expected in [
        "feats",
        "Eschew Materials",
        "3 rows",
        "2 entries",
        "upstream_id 31",
        "standard",
        "upstream_id 32",
        "other",
        "normal material components",
        "crates/ddo-etl/data/xml_identity.toml",
        "docs/update-from-maetrim.md",
    ] {
        assert!(error.contains(expected), "missing {expected:?}: {error}");
    }
    assert!(!error.contains("Add an entry"), "{error}");
    assert!(!error.contains("Unclaimed rows of this name"), "{error}");
    let description = eschew_description(elements[0]);
    let unclaimed = elements[0].replacen(description, "Earlier unclaimed Eschew text", 1);
    let error =
        eschew_build(&[&unclaimed, elements[0], elements[1], elements[1]], false, &Corrections::default()).unwrap_err();
    assert!(error.contains("Unclaimed rows of this name:"), "{error}");
    assert!(error.contains("Earlier unclaimed Eschew text"), "{error}");
}

#[test]
fn eschew_missing_row_names_the_claiming_entries() {
    let elements = eschew_elements();
    let error = eschew_build(&elements[..1], false, &Corrections::default()).unwrap_err();
    for expected in [
        "feats",
        "Eschew Materials",
        "1 row named",
        "2 entries",
        "upstream_id 31",
        "standard",
        "upstream_id 32",
        "other",
        "normal material components",
        "crates/ddo-etl/data/xml_identity.toml",
        "docs/update-from-maetrim.md",
    ] {
        assert!(error.contains(expected), "missing {expected:?}: {error}");
    }
    assert!(!error.contains("Add an entry"), "{error}");
}

#[test]
fn eschew_changed_descriptions_name_both_unclaimed_rows() {
    let elements = eschew_elements();
    let description = eschew_description(elements[0]);
    let changed: Vec<_> =
        elements.iter().map(|element| element.replacen(description, "His revised Eschew text", 1)).collect();
    let error = eschew_build(&changed.iter().map(String::as_str).collect::<Vec<_>>(), false, &Corrections::default())
        .unwrap_err();
    let preceding_count = feats::parse(&input_file(&data_files_fixture_dir(), "Feats.xml")).unwrap().len();
    for position in 1..=changed.len() {
        assert!(error.contains(&format!("row {} (", preceding_count + position)), "{error}");
    }
    for expected in [
        "feats",
        "Eschew Materials",
        "upstream_id 31",
        "standard",
        "upstream_id 32",
        "other",
        "His revised Eschew text",
        "Add an entry",
        "keep the old entry",
        "variant",
        "removed",
        "citation",
    ] {
        assert!(error.contains(expected), "missing {expected:?}: {error}");
    }
}

#[test]
fn identity_problems_include_missing_feats_and_reworded_augments() {
    let elements = eschew_elements();
    let error = eschew_build_with(&elements[..1], false, &Corrections::default(), reword_earth_fortitude).unwrap_err();
    assert_cross_table_identity_problems(&error, &elements[..1]);
}

#[test]
fn identity_problems_include_surplus_feats_and_reworded_augments() {
    let elements = eschew_elements();
    let description = eschew_description(elements[0]);
    let unclaimed = elements[0].replacen(description, "Unclaimed Eschew text", 1);
    for surplus_count in [1, 2] {
        for unclaimed_count in [0, 3] {
            let mut inserted = elements.clone();
            inserted.extend(vec![elements[1]; surplus_count]);
            inserted.extend(vec![unclaimed.as_str(); unclaimed_count]);
            let error =
                eschew_build_with(&inserted, false, &Corrections::default(), reword_earth_fortitude).unwrap_err();
            assert_cross_table_identity_problems(&error, &inserted);
        }
    }
}

fn reword_earth_fortitude(source: &std::path::Path) {
    let path = input_file(source, "Augments/Greensteel_Heroic.Augments.xml");
    let original = std::fs::read_to_string(&path).unwrap();
    let description = "Fortitude Save +5: +5 Resistance bonus to your Fortitude save.\nEarth:Opposition:Ethereal";
    assert_eq!(original.matches(description).count(), 1);
    std::fs::write(path, original.replace(description, "Reworded Earth Fortitude text")).unwrap();
}

fn assert_cross_table_identity_problems(error: &str, inserted_feats: &[&str]) {
    for expected in ["upstream_id 742", "upstream_id 31", "upstream_id 32", "Reworded Earth Fortitude text"] {
        assert!(error.contains(expected), "missing {expected:?}: {error}");
    }
    let catalog: toml::Value = toml::from_str(include_str!("../data/xml_identity.toml")).unwrap();
    let entries: Vec<_> = catalog["entity"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["table"].as_str() == Some("feats") && entry["name"].as_str() == Some("Eschew Materials"))
        .collect();
    let descriptions: Vec<_> = inserted_feats.iter().map(|element| eschew_description(element)).collect();
    let unclaimed_positions: Vec<_> = descriptions
        .iter()
        .enumerate()
        .filter(|(_, description)| {
            !entries.iter().any(|entry| entry.get("description").is_none_or(|text| text.as_str() == Some(description)))
        })
        .map(|(position, _)| position)
        .collect();
    let unused_entries: Vec<_> = entries
        .iter()
        .filter(|entry| {
            entry.get("description").and_then(toml::Value::as_str).is_some_and(|text| !descriptions.contains(&text))
        })
        .collect();
    let has_unmatched_problem = !unclaimed_positions.is_empty() && !unused_entries.is_empty();
    let problem_count = 2 + usize::from(has_unmatched_problem);
    let lines: Vec<_> = error.lines().collect();
    assert_eq!(lines.len(), problem_count + 1, "{error}");
    assert_eq!(lines[0], format!("{problem_count} XML identity problems:"));
    assert!(lines[1].starts_with("augments:") && lines[1].contains("Add an entry"), "{error}");
    assert!(lines[2].starts_with("feats:") && !lines[2].contains("Add an entry"), "{error}");
    assert!(lines[2].ends_with("See docs/update-from-maetrim.md for what to do."), "{error}");
    let preceding = feats::parse(&input_file(&data_files_fixture_dir(), "Feats.xml")).unwrap().len();
    for position in 1..=inserted_feats.len() {
        assert!(lines[2].contains(&format!("row {} (name \"Eschew Materials\"", preceding + position)), "{error}");
    }
    if has_unmatched_problem {
        assert!(
            lines[3].starts_with("feats:")
                && lines[3].contains("entries without rows")
                && lines[3].contains("rows without entries"),
            "{error}"
        );
        assert!(lines[3].contains("Add an entry") && lines[3].contains("keep the old entry"), "{error}");
        for entry in unused_entries {
            let key = entry["upstream_id"].as_integer().unwrap();
            assert!(lines[3].contains(&format!("upstream_id {key}")), "{error}");
        }
        for position in unclaimed_positions {
            assert!(
                lines[3].contains(&format!("row {} (name \"Eschew Materials\"", preceding + position + 1)),
                "{error}"
            );
            assert!(lines[3].contains(&format!("description {:?}", Some(descriptions[position]))), "{error}");
        }
    }
    assert!(!error.contains("row being inserted"), "{error}");
}

#[test]
fn eschew_description_corrections_keep_the_original_identity() {
    let elements = eschew_elements();
    let description = eschew_description(elements[0]);
    let correction = fixture::new_correction(
        "feat",
        "Eschew Materials",
        "description",
        &toml::Value::String(description.into()).to_string(),
        "'Our corrected Eschew text'",
    );
    let corrections = fixture::corrections_from(&[("feats.toml", &correction)]).unwrap();
    assert_eschew_identities(&eschew_build(&elements, false, &corrections).unwrap(), "Our corrected Eschew text");
}

#[test]
fn parses_feats_with_every_child_shape() {
    let parsed_feats = feats::parse(&input_file(&data_files_fixture_dir(), "Feats.xml")).unwrap();
    assert_eq!(parsed_feats.len(), 13);
    let power = parsed_feats.iter().find(|f| f.name == "Power Attack").unwrap();
    assert_eq!(power.acquire.as_deref(), Some("Train"));
    assert_eq!(power.groups, vec!["Standard", "Epic Feat"]);
    assert_eq!(power.stances.len(), 1);
    assert_eq!(power.stances[0].incompatible_stances.len(), 4);
    assert_eq!(power.effects.len(), 3, "{:?}", power.effects.iter().map(|e| &e.types).collect::<Vec<_>>());
    let requirements = power.requirements.as_ref().unwrap();
    assert_eq!(
        (requirements.groups[0].requirements[0].kind.as_str(), requirements.groups[0].requirements[0].value.as_deref()),
        ("Ability", Some("13"))
    );

    let toughness = parsed_feats.iter().find(|f| f.name == "Toughness").unwrap();
    assert_eq!(toughness.maximum_times_acquired, Some(99));
    assert_eq!(toughness.effects[0].amount_type.as_deref(), Some("TotalLevel"));
    assert_eq!(toughness.effects[0].amounts.last_numbers().len(), 40);

    let attack = parsed_feats.iter().find(|f| f.name == "Attack").unwrap();
    assert!(attack.attack.is_some());
    assert!(attack.automatic_acquisition.is_some());

    let adept = parsed_feats.iter().find(|f| f.name == "Adept of Forms").unwrap();
    assert_eq!(adept.sub_items.len(), 4);
    assert!(
        parsed_feats.iter().any(|f| !f.conditional_groups.is_empty()),
        "the fixture keeps one ConditionalGroup feat"
    );
}

#[test]
fn parses_races_and_classes() {
    let dwarf = races::parse(&input_file(&data_files_fixture_dir(), "Races/Dwarf.race.xml")).unwrap();
    assert_eq!(dwarf.name, "Dwarf");
    assert_eq!(dwarf.build_points, vec![28, 32, 34, 36]);
    assert_eq!(dwarf.ability_modifiers, vec![("Constitution".to_string(), 2), ("Charisma".to_string(), -2)]);
    assert_eq!(dwarf.granted_feat_names.len(), 5);
    assert_eq!(dwarf.feats.len(), 5);
    let bladeforged = races::parse(&input_file(&data_files_fixture_dir(), "Races/Bladeforged.race.xml")).unwrap();
    assert_eq!(bladeforged.iconic_class.as_deref(), Some("Paladin"));
    assert!(bladeforged.is_construct);

    let paladin = classes::parse(&input_file(&data_files_fixture_dir(), "Classes/Paladin.class.xml")).unwrap();
    assert_eq!(paladin.name, "Paladin");
    assert_eq!((paladin.hit_points, paladin.skill_points), (Some(10), Some(2)));
    assert_eq!(paladin.alignments, vec!["Lawful Good"]);
    assert_eq!(
        paladin.spell_slots_by_class_level.get(&5).map(|v| v[0]),
        Some(1),
        "one first-level slot at class level 5"
    );
    assert_eq!(paladin.spell_slots_by_class_level.get(&20).cloned(), Some(vec![4, 4, 4, 4]));
    assert_eq!(paladin.bab.len(), 21);
    assert!(paladin.class_spells.iter().any(|s| s.name == "Cure Light Wounds" && s.level == 1 && s.cost == Some(6)));
    assert!(paladin.automatic_feats.iter().any(|a| a.level == 2 && a.feat_names.contains(&"Lay on Hands".to_string())));
    let dark_apostate =
        classes::parse(&input_file(&data_files_fixture_dir(), "Classes/DarkApostate.class.xml")).unwrap();
    assert_eq!(dark_apostate.base_class.as_deref(), Some("Cleric"));
}

#[test]
fn writes_feats_from_all_three_sources() {
    let db = built_fixture_db();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM feats WHERE source_kind = 'standard'"), 13);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM feats WHERE source_kind = 'race'"), 7, "5 Dwarf + 2 Bladeforged");
    assert!(count(&db, "SELECT COUNT(*) FROM feats WHERE source_kind = 'class'") >= 13);

    let power: i64 =
        single_value(&db, "SELECT id FROM feats WHERE name = 'Power Attack' AND source_kind = 'standard'", &[]);
    let groups: i64 = single_value(&db, "SELECT COUNT(*) FROM feat_groups WHERE feat_id = ?1", &[&power]);
    assert_eq!(groups, 2);
    let (kind, items, value): (String, String, String) = db
        .query_row(
            "SELECT req_type, items, value FROM requirements WHERE owner_kind = 'feat' AND owner_id = ?1",
            params![power],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((kind.as_str(), items.as_str(), value.as_str()), ("Ability", r#"["Strength"]"#, "13"));
    let (stance_name, incompatible): (String, String) = db
        .query_row(
            "SELECT name, incompatible FROM stances WHERE owner_kind = 'feat' AND owner_id = ?1",
            params![power],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(stance_name, "Power Attack");
    assert!(incompatible.contains("Combat Expertise"));
    let modifier_count: i64 =
        single_value(&db, "SELECT COUNT(*) FROM modifiers WHERE source_kind = 'feat' AND source_id = ?1", &[&power]);
    assert_eq!(modifier_count, 3);
    let stance_reqs: i64 = single_value(
        &db,
        "SELECT COUNT(*) FROM requirements r JOIN modifiers m ON m.id = r.owner_id WHERE r.owner_kind = 'modifier' AND m.source_kind = 'feat' AND m.source_id = ?1 AND r.req_type = 'Stance'",
        &[&power],
    );
    assert_eq!(stance_reqs, 3);

    let toughness: i64 = single_value(&db, "SELECT id FROM feats WHERE name = 'Toughness'", &[]);
    let maximum_times_acquired: i64 =
        single_value(&db, "SELECT max_times_acquire FROM feats WHERE id = ?1", &[&toughness]);
    assert_eq!(maximum_times_acquired, 99);
    assert_eq!(
        count(&db, &format!("SELECT COUNT(*) FROM feat_effects WHERE feat_id = {toughness}")),
        0,
        "a TotalLevel vector is not a simple bonus"
    );

    let adept: i64 = single_value(&db, "SELECT id FROM feats WHERE name = 'Adept of Forms'", &[]);
    assert_eq!(count(&db, &format!("SELECT COUNT(*) FROM feat_sub_items WHERE feat_id = {adept}")), 4);
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM attacks WHERE owner_kind = 'feat'"),
        3,
        "Attack, Cleave and Improved Feint each carry an <Attack>"
    );
    assert!(count(&db, "SELECT COUNT(*) FROM feat_conditional_groups") >= 1);
    assert!(count(&db, "SELECT COUNT(*) FROM requirements WHERE owner_kind = 'feat_conditional_group'") >= 1);
    assert!(count(&db, "SELECT COUNT(*) FROM requirements WHERE owner_kind = 'feat_auto_acquire'") >= 1);

    let dwarven_stability: i64 =
        single_value(&db, "SELECT id FROM feats WHERE name = 'Dwarven Stability' AND source_kind = 'race'", &[]);
    let (bonus, bonus_type): (String, String) = db
        .query_row(
            "SELECT s.name || ' +' || ob.amount, bt.name FROM owner_bonuses ob
                    JOIN effects s ON s.id = ob.stat_id
                    JOIN bonus_types bt ON bt.id = ob.bonus_type_id
                    WHERE ob.owner_kind = 'feat' AND ob.owner_id = ?1",
            params![dwarven_stability],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((bonus.as_str(), bonus_type.as_str()), ("Balance +4", "Feat"));
}

#[test]
fn writes_races() {
    let db = built_fixture_db();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM races"), 2);
    let dwarf: i64 = single_value(&db, "SELECT id FROM races WHERE name = 'Dwarf'", &[]);
    let (points, world): (String, String) = db
        .query_row("SELECT build_points, starting_world FROM races WHERE id = ?1", params![dwarf], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((points.as_str(), world.as_str()), ("[28,32,34,36]", "Eberron"));
    let modifiers: Vec<(String, i64)> = db
        .prepare("SELECT s.name, m.modifier FROM race_ability_modifiers m JOIN effects s ON s.id = m.stat_id WHERE m.race_id = ?1 ORDER BY s.id")
        .unwrap()
        .query_map(params![dwarf], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(modifiers, vec![("Constitution".to_string(), 2), ("Charisma".to_string(), -2)]);
    let granted: Vec<(String, Option<i64>)> = db
        .prepare("SELECT feat_name, feat_id FROM race_granted_feats WHERE race_id = ?1 ORDER BY sort_order")
        .unwrap()
        .query_map(params![dwarf], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(granted.len(), 5);
    assert!(
        granted.iter().filter(|(_, id)| id.is_some()).count() >= 4,
        "race-defined granted feats resolve: {granted:?}"
    );
    let resolved_source: String = single_value(
        &db,
        "SELECT f.source_kind FROM race_granted_feats g JOIN feats f ON f.id = g.feat_id WHERE g.race_id = ?1 AND g.feat_name = 'Dwarven Stability'",
        &[&dwarf],
    );
    assert_eq!(resolved_source, "race");

    let (iconic, construct): (String, bool) = db
        .query_row("SELECT iconic_class, is_construct FROM races WHERE name = 'Bladeforged'", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(iconic, "Paladin");
    assert!(construct);
}

#[test]
fn writes_classes() {
    let db = built_fixture_db();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM classes"), 2);
    let paladin: i64 = single_value(&db, "SELECT id FROM classes WHERE name = 'Paladin'", &[]);
    let (hit_points, skill_points, fortitude, reflex, will, alignments, casting_stats): (i64, i64, String, String, String, String, String) = db
        .query_row(
            "SELECT hit_points, skill_points, fortitude, reflex, will, alignments, casting_stats FROM classes WHERE id = ?1",
            params![paladin],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .unwrap();
    assert_eq!((hit_points, skill_points), (10, 2));
    assert_eq!((fortitude.as_str(), reflex.as_str(), will.as_str()), ("good", "poor", "poor"));
    assert_eq!(alignments, r#"["Lawful Good"]"#);
    assert_eq!(casting_stats, r#"["Wisdom"]"#);
    assert_eq!(count(&db, &format!("SELECT COUNT(*) FROM class_skills WHERE class_id = {paladin}")), 4);
    let slots: i64 = single_value(
        &db,
        "SELECT slots FROM class_spell_slots WHERE class_id = ?1 AND class_level = 20 AND spell_level = 4",
        &[&paladin],
    );
    assert_eq!(slots, 4);
    assert_eq!(
        count(&db, &format!("SELECT COUNT(*) FROM class_spell_slots WHERE class_id = {paladin} AND slots > 0")),
        46
    );
    let (cost, maximum_caster_level): (i64, i64) = db
        .query_row(
            "SELECT cost, max_caster_level FROM class_spells WHERE class_id = ?1 AND spell_name = 'Cure Light Wounds'",
            params![paladin],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((cost, maximum_caster_level), (6, 5));
    let automatic_feats: Vec<(i64, String, Option<i64>)> = db
        .prepare("SELECT level, feat_name, feat_id FROM class_auto_feats WHERE class_id = ?1 AND level = 1 ORDER BY feat_name")
        .unwrap()
        .query_map(params![paladin], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        automatic_feats.iter().any(|(_, n, id)| n == "Heavy Armor Proficiency" && id.is_some()),
        "resolves to the standard feat: {automatic_feats:?}"
    );
    assert!(
        automatic_feats.iter().any(|(_, n, id)| n == "Aura of Good" && id.is_some()),
        "resolves to the class's own feat: {automatic_feats:?}"
    );
    let aura_source: String = single_value(
        &db,
        "SELECT f.source_kind FROM class_auto_feats a JOIN feats f ON f.id = a.feat_id WHERE a.class_id = ?1 AND a.feat_name = 'Aura of Good'",
        &[&paladin],
    );
    assert_eq!(aura_source, "class");
    assert!(count(&db, &format!("SELECT COUNT(*) FROM class_feat_slots WHERE class_id = {paladin}")) >= 1);

    let (base, base_id, not_heroic): (String, Option<i64>, bool) = db
        .query_row("SELECT base_class, base_class_id, not_heroic FROM classes WHERE name = 'Dark Apostate'", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap();
    assert_eq!(base, "Cleric");
    assert!(base_id.is_none(), "Cleric is not in the fixture, so the name is kept without an id");
    assert!(!not_heroic);
}

#[test]
fn parses_standalone_stances() {
    let parsed_stances = stances::parse(&input_file(&data_files_fixture_dir(), "Stances.xml")).unwrap();
    let names: Vec<&str> = parsed_stances.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Two Weapon Fighting", "Two Handed Fighting", "Aura of Good"]);
    let two_weapon_fighting = &parsed_stances[0];
    assert_eq!(two_weapon_fighting.group.as_deref(), Some("Auto"));
    assert!(two_weapon_fighting.auto_controlled.is_some());
    let groups: Vec<(RequirementGroupKind, usize)> = two_weapon_fighting
        .requirements
        .as_ref()
        .unwrap()
        .groups
        .iter()
        .map(|g| (g.kind, g.requirements.len()))
        .collect();
    assert_eq!(groups, [(RequirementGroupKind::All, 2), (RequirementGroupKind::NoneOf, 8)]);
    assert!(two_weapon_fighting.effects.is_empty());
}

#[test]
fn writes_standalone_stances_with_their_requirements() {
    let db = built_fixture_db();
    assert_eq!(count(&db, "SELECT COUNT(*) FROM stances WHERE owner_kind = 'standalone'"), 3);
    let (id, group, auto_controlled, sort_order): (i64, String, bool, i64) = db
        .query_row(
            "SELECT id, group_name, auto_controlled, sort_order FROM stances
              WHERE owner_kind = 'standalone' AND name = 'Aura of Good'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!((group.as_str(), auto_controlled, sort_order), ("Auto", true, 2));
    let (req_type, items, value): (String, String, String) = db
        .query_row(
            "SELECT req_type, items, value FROM requirements WHERE owner_kind = 'stance' AND owner_id = ?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!((req_type.as_str(), items.as_str(), value.as_str()), ("BaseClassMinLevel", r#"["Paladin"]"#, "1"));
    let two_weapon_fighting: i64 = single_value(
        &db,
        "SELECT id FROM stances WHERE owner_kind = 'standalone' AND name = 'Two Weapon Fighting'",
        &[],
    );
    let none_of: i64 = single_value(
        &db,
        "SELECT COUNT(*) FROM requirements WHERE owner_kind = 'stance' AND owner_id = ?1 AND group_kind = 'none_of'",
        &[&two_weapon_fighting],
    );
    assert_eq!(none_of, 8);
}

fn attack_bonuses(bonuses: Option<&feats::AttackBonuses>) -> Vec<(String, Vec<f64>)> {
    bonuses.map_or_else(Vec::new, |b| {
        b.effects.iter().map(|e| (e.types.join(","), e.amounts.last_numbers().to_vec())).collect()
    })
}

#[test]
fn parses_feat_attack_cooldown_this_attack_and_follow_on() {
    let parsed_feats = feats::parse(&input_file(&data_files_fixture_dir(), "Feats.xml")).unwrap();
    let feat_attack = |name: &str| parsed_feats.iter().find(|f| f.name == name).and_then(|f| f.attack.clone()).unwrap();

    let cleave = feat_attack("Cleave");
    assert_eq!(cleave.cooldown_seconds, Some(5));
    assert_eq!(
        attack_bonuses(cleave.this_attack.as_ref()),
        [
            ("BonusDamagePercent".to_string(), vec![20.0]),
            ("BonusThreatRange".to_string(), vec![1.0]),
            ("BonusCriticalMultiplier".to_string(), vec![1.0]),
        ]
    );
    assert!(cleave.follow_on.is_none());

    let feint = feat_attack("Improved Feint");
    assert_eq!(feint.cooldown_seconds, Some(6));
    assert_eq!(attack_bonuses(feint.this_attack.as_ref()), [("BonusDamagePercent".to_string(), vec![20.0])]);
    assert_eq!(feint.follow_on.as_ref().unwrap().duration_seconds, Some(4));
    assert_eq!(
        attack_bonuses(feint.follow_on.as_ref()),
        [("AllowSneakAttack".to_string(), vec![])],
        "an empty flag element is a bonus without amounts"
    );

    let basic = feat_attack("Attack");
    assert!(attack_bonuses(basic.this_attack.as_ref()).is_empty(), "a <ThisAttack> holding only a comment");
}

#[test]
fn writes_feat_attack_cooldown_this_attack_and_follow_on() {
    let db = built_fixture_db();
    let standard_feat_id = |name: &str| -> i64 {
        single_value(&db, "SELECT id FROM feats WHERE name = ?1 AND source_kind = 'standard'", &[&name.to_string()])
    };
    let modifier_rows = |source_kind: &str, source_id: i64| -> Vec<(String, Option<String>)> {
        db.prepare(
            "SELECT effect_type, amounts FROM modifiers WHERE source_kind = ?1 AND source_id = ?2 ORDER BY sort_order",
        )
        .unwrap()
        .query_map(params![source_kind, source_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
    };
    let attack_timings = |feat_id: i64| -> (Option<i64>, Option<i64>) {
        db.query_row(
            "SELECT cooldown_seconds, duration_seconds FROM attacks WHERE owner_kind = 'feat' AND owner_id = ?1",
            params![feat_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };

    let feint = standard_feat_id("Improved Feint");
    assert_eq!(attack_timings(feint), (Some(6), Some(4)));
    assert_eq!(modifier_rows("feat_follow_on", feint), [("AllowSneakAttack".to_string(), None)]);
    assert_eq!(
        modifier_rows("feat_this_attack", feint),
        [("BonusDamagePercent".to_string(), Some("[20]".to_string()))]
    );

    let cleave = standard_feat_id("Cleave");
    assert_eq!(attack_timings(cleave), (Some(5), None));
    assert_eq!(modifier_rows("feat_this_attack", cleave).len(), 3);
    assert_eq!(modifier_rows("feat_follow_on", cleave), []);
}
