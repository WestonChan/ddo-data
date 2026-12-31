mod fixture;

use ddo_etl::corrections::Corrections;
use ddo_etl::import_ddobuilder::{import_ddobuilder, DdobuilderImportOptions, DdobuilderImportReport};
use ddo_etl::map::buff::BuffResolver;
use ddo_etl::wiki::WikiOverrides;
use ddo_etl::xml::item_buffs;
use ddo_etl::xml::items::{parse_item_file, Buff};
use ddo_etl::{build, tree};
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::path::Path;

const STRONG_STANCE: &str = "<Buff><Type>Kos-zik, The Air-Change</Type><DisplayText>Kos-zik, The Air-Change: +20 Insight Bonus to Jump and Tumble</DisplayText></Buff>";
const WEAK_STANCE: &str = "<Buff><Type>Kos-zik, The Air-Change </Type><DisplayText>Kos-zik, The Air-Change: +10 Insight Bonus to Jump.</DisplayText></Buff>";

fn resolver_of(scratch: &Path, definitions: &[&str]) -> BuffResolver {
    let path = scratch.join("ItemBuffs.xml");
    std::fs::write(&path, format!("<Buffs>{}</Buffs>", definitions.concat())).unwrap();
    BuffResolver::from_definitions(&item_buffs::parse(&path).unwrap())
}

fn item_buff_spelling(scratch: &Path, buff_type: &str) -> Buff {
    let path = scratch.join("Bracers.item");
    let item = format!("<Items><Item><Name>Bracers</Name><Buff><Type>{buff_type}</Type></Buff></Item></Items>");
    std::fs::write(&path, item).unwrap();
    parse_item_file(&path).unwrap().items.remove(0).buffs.remove(0)
}

#[test]
fn an_item_reads_the_definition_whose_type_it_spells() {
    let scratch = tempfile::tempdir().unwrap();
    for definitions in [[STRONG_STANCE, WEAK_STANCE], [WEAK_STANCE, STRONG_STANCE]] {
        let resolver = resolver_of(scratch.path(), &definitions);
        for (buff_type, expected_text) in [
            ("Kos-zik, The Air-Change", "+20 Insight Bonus to Jump and Tumble"),
            ("Kos-zik, The Air-Change ", "+10 Insight Bonus to Jump."),
        ] {
            let template = resolver.family_template(&item_buff_spelling(scratch.path(), buff_type));
            assert_eq!(template, format!("Kos-zik, The Air-Change: {expected_text}"), "{buff_type:?}");
        }
    }
}

#[test]
fn a_type_with_one_definition_is_found_however_either_side_pads_it() {
    let scratch = tempfile::tempdir().unwrap();
    for definition in [STRONG_STANCE, WEAK_STANCE] {
        let resolver = resolver_of(scratch.path(), &[definition]);
        for buff_type in ["Kos-zik, The Air-Change", "Kos-zik, The Air-Change ", "\n  Kos-zik, The Air-Change \n"] {
            let template = resolver.family_template(&item_buff_spelling(scratch.path(), buff_type));
            assert!(template.starts_with("Kos-zik, The Air-Change: +"), "{buff_type:?} in {definition}: {template:?}");
        }
    }
}

#[test]
fn an_item_takes_the_amount_of_the_definition_it_spells() {
    let scratch = tempfile::tempdir().unwrap();
    let definition = |buff_type: &str, amount: i64| {
        format!("<Buff><Type>{buff_type}</Type><DisplayText>Probe %v1: Text.</DisplayText><Effect><Type>PRR</Type><Bonus>Enhancement</Bonus><AType>Simple</AType><Amount size=\"1\">{amount}</Amount></Effect></Buff>")
    };
    let resolver = resolver_of(scratch.path(), &[&definition("Probe", 20), &definition("Probe ", 10)]);
    for (buff_type, amount) in [("Probe", 20), ("Probe ", 10)] {
        let item_buff = item_buff_spelling(scratch.path(), buff_type);
        assert_eq!(resolver.definition_defaults(resolver.defined_type(&item_buff), 1), (Some(amount), None));
    }
}

const IMPORTED_SHA: &str = "ba7e18eecafb1bb5fd6b6cf52cc0b6395bbeb20c";
const NEW_SHA: &str = "d1350a0c6ec396a65dc02680fa9801a14a79ebf3";
const ENHANCEMENT_SILVER_FLAME: &str = "<Buff><Type>Silver Flame</Type><DisplayText>Silver Flame: Turns undead.</DisplayText><Effect><Type>TurnDiceBonus</Type><Bonus>Enhancement</Bonus><AType>Simple</AType><Amount size=\"1\">6</Amount></Effect></Buff>";
const EQUIPMENT_SILVER_FLAME: &str = "<Buff><Type>Silver Flame</Type><DisplayText>Silver Flame: Turns undead.</DisplayText><Effect><Type>TurnDiceBonus</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount size=\"1\">6</Amount></Effect></Buff>";
const FIRST_SILENT_MOVES: &str =
    "<Buff><Type>Silent Moves</Type><DisplayText>Silent Moves: Quiet.</DisplayText></Buff>";
const LAST_SILENT_MOVES: &str =
    "<Buff><Type>Silent Moves</Type><DisplayText>Silent Moves: Quieter.</DisplayText></Buff>";

fn import_after_adding(previous_definitions: &[&str], new_definitions: &[&str]) -> DdobuilderImportReport {
    let scratch = tempfile::tempdir().unwrap();
    let captured = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
    let directories = ["previous", "new"].map(|name| scratch.path().join(name));
    for (directory, definitions) in directories.iter().zip([previous_definitions, new_definitions]) {
        fixture::copy_directory(&captured, directory);
        let path = fixture::input_file(directory, "ItemBuffs.xml");
        let buffs = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, buffs.replace("</Buffs>", &format!("{}</Buffs>", definitions.concat()))).unwrap();
    }
    let [previous_dir, source_dir] = directories;
    let data_dir = scratch.path().join("data");
    let mut db = Connection::open_in_memory().unwrap();
    build::build_database(
        fixture::groupings(),
        &previous_dir,
        &WikiOverrides::default(),
        &Corrections::default(),
        &mut db,
        &DatasetVersion { upstream_sha: IMPORTED_SHA.into(), built_at: "2026-10-17T00:00:00Z".into() },
    )
    .unwrap();
    tree::export_ddobuilder_tree(&db, &previous_dir, &data_dir).unwrap();
    import_ddobuilder(&DdobuilderImportOptions {
        known_amounts: "tests/fixtures/known_amounts/import.toml".into(),
        source_dir,
        previous_dir,
        data_dir,
        previous_sha: Some(IMPORTED_SHA.into()),
        sha: Some(NEW_SHA.into()),
    })
    .unwrap()
}

fn repeated_types(report: &DdobuilderImportReport) -> Vec<&str> {
    report
        .entries
        .iter()
        .filter(|entry| entry.category == "BUFF TYPE DEFINED TWICE")
        .map(|entry| entry.detail.as_str())
        .collect()
}

#[test]
fn an_import_reports_every_buff_type_he_defines_twice_and_needs_a_person() {
    let report = import_after_adding(
        &[],
        &[ENHANCEMENT_SILVER_FLAME, FIRST_SILENT_MOVES, EQUIPMENT_SILVER_FLAME, LAST_SILENT_MOVES],
    );
    let [silent_moves, silver_flame] = repeated_types(&report)[..] else { panic!("{report}") };
    assert!(
        silent_moves.contains("\"Silent Moves\"")
            && silent_moves.contains("Quiet.")
            && silent_moves.contains("Quieter.")
    );
    assert!(silver_flame.contains("Enhancement 6") && silver_flame.contains("Equipment 6"), "{silver_flame}");
    assert!(report.needs_settlement());
}

#[test]
fn an_import_reports_a_known_repeat_only_when_he_changes_it() {
    let known = [ENHANCEMENT_SILVER_FLAME, EQUIPMENT_SILVER_FLAME, FIRST_SILENT_MOVES, LAST_SILENT_MOVES];
    let unchanged = import_after_adding(&known, &known);
    assert_eq!(repeated_types(&unchanged), Vec::<&str>::new());
    assert!(!unchanged.needs_settlement(), "{unchanged}");
    let changed = import_after_adding(
        &known,
        &[EQUIPMENT_SILVER_FLAME, ENHANCEMENT_SILVER_FLAME, FIRST_SILENT_MOVES, LAST_SILENT_MOVES],
    );
    assert_eq!(repeated_types(&changed).len(), 1, "{changed}");
}

#[test]
fn an_import_accepts_a_repeat_that_says_the_same_and_types_apart_by_a_space() {
    let report = import_after_adding(&[], &[FIRST_SILENT_MOVES, FIRST_SILENT_MOVES, STRONG_STANCE, WEAK_STANCE]);
    assert_eq!(repeated_types(&report), Vec::<&str>::new());
}

fn stance_lines(definitions: &[String], carriers: &[(&str, &str)]) -> anyhow::Result<Vec<[String; 4]>> {
    let source = fixture::xml_source();
    let buffs_path = fixture::input_file(source.path(), "ItemBuffs.xml");
    let buffs = std::fs::read_to_string(&buffs_path)?;
    std::fs::write(&buffs_path, buffs.replace("</Buffs>", &format!("{}</Buffs>", definitions.concat())))?;
    for (item_name, buff_type) in carriers {
        let item = format!("<Items><Item><Name>{item_name}</Name><EquipmentSlot><Bracers/></EquipmentSlot><Buff><Type>{buff_type}</Type></Buff></Item></Items>");
        std::fs::write(source.path().join(format!("Items/{item_name}.item")), item)?;
    }
    let mut db = Connection::open_in_memory()?;
    build::build_database(
        fixture::groupings(),
        source.path(),
        &WikiOverrides::default(),
        &fixture::fixture_icon_corrections(),
        &mut db,
        &DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
    )?;
    let lines = db
        .prepare(
            "SELECT i.name, e.name, e.verbose_name_template, e.description_template FROM item_effects l
             JOIN items i ON i.id = l.item_id JOIN effects e ON e.id = l.effect_id
             WHERE i.name LIKE 'Stance %' ORDER BY i.name",
        )?
        .query_map([], |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?]))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(lines)
}

#[test]
fn each_level_30_stance_has_its_own_name_and_prints_the_tooltip_line() {
    for title in [
        "Kos-zik, The Air-Change",
        "Riik-zik, The Fire-Change",
        "Thok-zik, The Earth-Change",
        "Sed-zik, The Water-Change",
    ] {
        let definition = |buff_type: &str, text: &str| {
            format!("<Buff><Type>{buff_type}</Type><DisplayText>{title}: {text}</DisplayText></Buff>")
        };
        let padded_title = format!("{title} ");
        let lines = stance_lines(
            &[definition(title, "Strong."), definition(&padded_title, "Weak.")],
            &[("Stance Epic", &padded_title), ("Stance Legendary", title)],
        )
        .unwrap();
        let expected = [
            ["Stance Epic", title, title, "Weak."],
            ["Stance Legendary", &format!("{title} (Legendary)"), title, "Strong."],
        ];
        assert_eq!(lines, expected.map(|line| line.map(str::to_string)));
    }
}

#[test]
fn two_types_with_one_title_stop_the_build_naming_every_item() {
    let definitions = ["Unnamed Stance", "Unnamed Stance "].map(|buff_type| {
        format!(
            "<Buff><Type>{buff_type}</Type><DisplayText>Unnamed Stance: Text {}.</DisplayText></Buff>",
            buff_type.len()
        )
    });
    let carriers = [("Stance A", "Unnamed Stance"), ("Stance B", "Unnamed Stance "), ("Stance C", "Unnamed Stance ")];
    let error = format!("{:#}", stance_lines(&definitions, &carriers).unwrap_err());
    let conflicts = error.lines().filter(|line| line.contains("\"Unnamed Stance\" has conflicting templates"));
    assert_eq!(conflicts.count(), 2, "{error}");
}

#[test]
fn a_reported_repeat_says_when_the_shown_fields_agree() {
    let conditional = FIRST_SILENT_MOVES.replace("</Buff>", "<Requirements/></Buff>");
    let report = import_after_adding(&[], &[FIRST_SILENT_MOVES, &conditional]);
    let [silent_moves] = repeated_types(&report)[..] else { panic!("{report}") };
    assert!(silent_moves.contains("the difference is in a condition"), "{silent_moves}");
}
