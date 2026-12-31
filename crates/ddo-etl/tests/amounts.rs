mod fixture;
use ddo_etl::build::{build_database, XmlOwner};
use ddo_etl::corrections::Corrections;
use ddo_etl::import_ddobuilder::amounts;
use ddo_etl::import_ddobuilder::amounts::{settle, AmountField, AmountOwner, Outcome};
use ddo_etl::import_ddobuilder::OwnerKey;
use ddo_etl::import_ddobuilder::{OwnerOutcome, OwnerPairs};
use ddo_etl::AmountRefusal;
use ddo_model::enums::EffectOwner;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn xml_worlds() -> [tempfile::TempDir; 3] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder");
    let previous = tempfile::tempdir().unwrap();
    let new = tempfile::tempdir().unwrap();
    fixture::copy_directory(&root.join("ba7e18e/DataFiles"), previous.path());
    fixture::copy_directory(previous.path(), new.path());
    fixture::copy_directory(&root.join("d1350a0c/DataFiles"), new.path());
    [fixture::xml_source(), previous, new]
}

#[derive(Default)]
struct Element {
    tag: String,
    text: String,
    types: Vec<String>,
    amounts: usize,
}

fn exact_integer(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let magnitude = mantissa.trim_start_matches(['-', '+']);
    let (whole, fraction) = magnitude.split_once('.').unwrap_or((magnitude, ""));
    let mut digits = format!("{whole}{fraction}");
    if digits.bytes().all(|b| b == b'0') {
        return Some(0);
    }
    let point = i64::try_from(whole.len()).ok()?.checked_add(exponent.parse::<i64>().ok()?)?;
    let point = usize::try_from(point).ok()?;
    if point < digits.len() {
        if digits[point..].bytes().any(|b| b != b'0') {
            return None;
        }
        digits.truncate(point);
    } else {
        let zeros = point - digits.len();
        if zeros > 15 {
            return None;
        }
        digits.push_str(&"0".repeat(zeros));
    }
    let value = digits.parse::<i64>().ok()?;
    (value <= 1 << 53).then_some(if text.starts_with('-') { -value } else { value })
}

fn xml_counts(root: &Path) -> BTreeMap<PathBuf, usize> {
    use quick_xml::events::Event;
    let mut counts = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut definitions = Vec::new();
    for file in walkdir::WalkDir::new(root) {
        let file = file.unwrap();
        let path = file.path();
        if !matches!(path.extension().and_then(|ext| ext.to_str()), Some("xml" | "item")) {
            continue;
        }
        let xml = std::fs::read_to_string(path).unwrap();
        let mut reader = quick_xml::Reader::from_str(&xml);
        reader.config_mut().expand_empty_elements = true;
        let mut stack = vec![Element::default()];
        loop {
            match reader.read_event().unwrap() {
                Event::Start(start) => {
                    stack.push(Element { tag: start.name().as_ref().to_owned(), ..Default::default() })
                }
                Event::Text(text) => stack.last_mut().unwrap().text.push_str(&text),
                Event::CData(text) => stack.last_mut().unwrap().text.push_str(&text),
                Event::End(_) => {
                    let element = stack.pop().unwrap();
                    let parent = stack.last_mut().unwrap();
                    let nonzero = || element.text.split_whitespace().any(|number| exact_integer(number) != Some(0));
                    match element.tag.as_str() {
                        "Type" => parent.types.push(element.text),
                        "Amount" if parent.tag == "Effect" && nonzero() => parent.amounts += 1,
                        tag if parent.tag == "Buff"
                            && tag.strip_prefix("Value").is_some_and(|suffix| {
                                !suffix.is_empty() && suffix.bytes().all(|digit| digit.is_ascii_digit())
                            })
                            && nonzero() =>
                        {
                            parent.amounts += 1
                        }
                        "Effect" if matches!(parent.tag.as_str(), "Item" | "Feat" | "Augment" | "Buff") => {
                            parent.amounts += element.amounts * element.types.len()
                        }
                        "Buff" if parent.tag == "Buffs" => {
                            definitions.push((path.to_owned(), element.types[0].clone(), element.amounts))
                        }
                        "Buff" if parent.tag == "Item" => {
                            used.insert(element.types[0].clone());
                            parent.amounts += element.amounts;
                        }
                        "Item" | "Augment" | "Feat" | "Buff" if element.amounts > 0 => {
                            *counts.entry(path.to_owned()).or_default() += element.amounts
                        }
                        _ => {}
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
    }
    for (path, kind, count) in definitions {
        if used.contains(&kind) && count > 0 {
            *counts.entry(path).or_default() += count;
        }
    }
    counts
}

fn plant_amounts(root: &Path) {
    let extend = |file: &str, close: &str, body: &str| {
        let file = fixture::input_file(root, file);
        let xml = std::fs::read_to_string(&file).unwrap();
        assert!(xml.contains(close));
        std::fs::write(file, xml.replace(close, &format!("{body}{close}"))).unwrap();
    };
    extend(
        "ItemBuffs.xml",
        "</Buffs>",
        "<Buff><Type>Silent Moves</Type><Effect><Type>PRR</Type><Amount>5</Amount></Effect></Buff>
    <Buff><Type>Silent Moves</Type><Effect><Type>PRR</Type><Amount>0</Amount></Effect></Buff>",
    );
    extend(
        "SetBonuses.xml",
        "</SetBonuses>",
        "<SetBonus><Type>Inevitable Balance</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>PRR</Type><Amount>31</Amount></Effect></Buff></SetBonus>",
    );
    std::fs::write(
        root.join("Items/Specs.item"),
        "<Items><Item><Name>Specs</Name><EquipmentSlot><CosmeticHelm/></EquipmentSlot>
        <Buff><Type>Silent Moves</Type><Value1>2.5</Value1><Value3>6</Value3>
        <Effect><Type>AC</Type><Type>PRR</Type><Amount>3</Amount><Amount>4</Amount></Effect></Buff>
        <Effect><Type>SpellPower</Type><Amount>9223372036854775808</Amount></Effect>
        <Effect><Type>PRR</Type><Amount>1e-400</Amount><Amount>0 0</Amount></Effect></Item></Items>",
    )
    .unwrap();
}

#[test]
fn every_xml_file_has_a_row_per_nonzero_amount_and_type() {
    let planted = fixture::xml_source();
    plant_amounts(planted.path());
    for world in xml_worlds().into_iter().chain([planted]) {
        let root = world.path();
        let rows = amounts::listed(root).unwrap();
        let mut actual = BTreeMap::<_, usize>::new();
        for row in &rows {
            *actual.entry(row.path.clone()).or_default() += 1;
        }
        let expected = xml_counts(root);
        for path in actual.keys().chain(expected.keys()).collect::<BTreeSet<_>>() {
            assert_eq!(
                actual.get(path).copied().unwrap_or_default(),
                expected.get(path).copied().unwrap_or_default(),
                "{}",
                path.strip_prefix(root).unwrap().display()
            );
        }
    }
}

fn build(root: &Path, corrections: &Corrections) -> (Connection, OwnerPairs) {
    build_with(root, corrections, fixture::groupings(), Connection::open_in_memory().unwrap())
}

fn build_with(
    root: &Path,
    corrections: &Corrections,
    groups: &ddo_etl::groupings::Groupings,
    mut db: Connection,
) -> (Connection, OwnerPairs) {
    let report = build_database(
        groups,
        root,
        &Default::default(),
        corrections,
        &mut db,
        &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
    )
    .unwrap();
    assert!(report.stale_corrections.is_empty(), "{:?}", report.stale_corrections);
    let pairs = OwnerPairs::from_build(&db, report.owner_ids, report.removals, report.correction_notes).unwrap();
    (db, pairs)
}

#[test]
fn removals_take_precedence_over_reused_tier_ids_and_shared_options() {
    use fixture::{new_correction, new_qualified_correction};
    let source = fixture::xml_source();
    let root = source.path();
    fixture::write_spyglass_options(root);
    let item = "Epic Treasure Hunter's Spyglass (legacy) (level 20)";
    let path = root.join("Items/SpyglassOptions.item");
    let original = std::fs::read_to_string(&path).unwrap();
    for name in ["Discarded", "Surviving"] {
        std::fs::write(root.join(format!("Items/{name}.item")), original.replace(item, name)).unwrap();
    }
    let set = "The Inevitable Grave";
    let changes = new_correction("item", "Discarded", "remove", "0", "1")
        + &new_qualified_correction("item_socket", item, "socket='upgrade: tier 2'", "remove", "0", "1")
        + &new_qualified_correction("set_tier", set, "equipped_count=4", "remove", "0", "1")
        + &new_qualified_correction(
            "set_tier",
            set,
            "equipped_count=5",
            "add",
            "'null'",
            "{ equipped_count=5, description='Another tier.' }",
        );
    let corrections = fixture::corrections_from(&[("removals.toml", &changes)]).unwrap();
    let (before, _) = build(root, &Corrections::default());
    let (after, pairs) = build(root, &corrections);
    let tier_id = |db: &Connection, count: i64| {
        db.query_row("SELECT t.id FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id WHERE s.name=?1 AND t.equipped_count=?2", rusqlite::params![set,count], |r| r.get::<_,i64>(0)).unwrap()
    };
    assert_eq!(tier_id(&before, 4), tier_id(&after, 5));
    let sets = fixture::input_file(root, "FiligreeSets/TheInevitableGrave.Filigree.xml");
    let discarded = root.join("Items/Discarded.item");
    let rows = amounts::listed(root).unwrap();
    let without = settle(root, &rows, &pairs, &before).unwrap();
    let item_witness = fixture::database(|data| {
        fixture::append_to_file(
            data.join("packs/general/gear/acid-rune-arm.toml"),
            r#"
[[removed]]
kind = "item"
name = "Discarded"
reason = "Retired item"
url = "https://ddowiki.com/page/Item:Acid_Rune_Arm"
read = "2026-11-29"
"#,
        );
    });
    let items = settle(root, &rows, &pairs, &item_witness).unwrap();
    let mut retained = corrections.clone();
    retained.entries.remove(0);
    let (socket_witness, _) = build(root, &retained);
    let sockets = settle(root, &rows, &pairs, &socket_witness).unwrap();
    for (position, kind) in [
        (XmlOwner::Item(discarded.clone(), 0), "item"),
        (XmlOwner::Option(discarded, 0, 0, 0), "item"),
        (XmlOwner::Option(path.clone(), 0, 0, 0), "item_socket"),
        (XmlOwner::Tier(sets, 0, 2), "set_tier"),
    ] {
        let Some(OwnerOutcome::Removed(key)) = pairs.get(&position) else { panic!("missing removal for {position:?}") };
        assert_eq!(key.kind, kind);
        assert_eq!(key.field, "remove");
        let i = rows
            .iter()
            .position(|r| matches!(&r.owner,AmountOwner::Entity{position:address,..} if address==&position))
            .unwrap();
        assert_eq!(without[i], Outcome::Unmapped(AmountRefusal::MissingOwner));
        assert_eq!(if kind == "item" { items[i] } else { sockets[i] }, Outcome::Corrected);
    }
    for position in [XmlOwner::Option(path, 0, 1, 0), XmlOwner::Option(root.join("Items/Surviving.item"), 0, 0, 0)] {
        assert!(matches!(pairs.get(&position), Some(OwnerOutcome::Written(_))));
    }
}

#[test]
fn witness_queries_are_independent_of_the_number_of_owners_and_corrections() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SELECTS: AtomicUsize = AtomicUsize::new(0);
    fn trace(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(s, _) = event {
            if s.sql().trim_start().to_uppercase().starts_with("SELECT") {
                SELECTS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    let source = fixture::xml_source();
    let rows = amounts::listed(source.path()).unwrap();
    let (_, pairs) = build(source.path(), &Corrections::default());
    let counts = [fixture::database(|_| {}), fixture::authored_database::read_only_authored_database()].map(|db| {
        db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
        SELECTS.store(0, Ordering::SeqCst);
        let outcomes = settle(source.path(), &rows, &pairs, &db).unwrap();
        db.trace_v2(TraceEventCodes::empty(), None);
        assert_eq!(outcomes.len(), rows.len());
        let count = SELECTS.load(Ordering::SeqCst);
        assert!(count > 0);
        count
    });
    assert_eq!(counts[0], counts[1]);
}

fn record(path: &Path, kind: &str, field: &str, qualifier: &str, upstream: &str) {
    let address = if qualifier.is_empty() { String::new() } else { format!("qualifier = '{qualifier}'") };
    fixture::append_to_file(
        path,
        format!(
            r#"
[[ddobuilder_correction]]
kind = "{kind}"
field = "{field}"
{address}
upstream = {upstream}
reason = "Check the effect on this item."
url = "https://ddowiki.com/page/Item:Ship_Kickers"
read = "2026-11-29"
"#
        ),
    );
}

#[test]
fn corrections_follow_the_specific_item_line_and_number_source() {
    let source = fixture::xml_source();
    let root = source.path();
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>",
        "<Buff><Type>MatchingDex</Type><DisplayText>Matching Dexterity %v1</DisplayText><Effect><Type>AbilityBonus</Type><Bonus>Insight</Bonus><Item>Dexterity</Item><AType>Simple</AType><Amount>0</Amount></Effect></Buff>
        <Buff><Type>OtherDex</Type><DisplayText>Other Dexterity %v1</DisplayText><Effect><Type>AbilityBonus</Type><Bonus>Quality</Bonus><Item>Dexterity</Item><AType>Simple</AType><Amount>0</Amount></Effect></Buff>");
    let path = root.join("Items/ShipKickers.item");
    insert_before(
        &path,
        "</Item>\n</Items>",
        "<Buff><Type>MatchingDex</Type><Value1>2</Value1><BonusType>Insightful</BonusType></Buff>
         <Buff><Type>OtherDex</Type><Value1>19</Value1><BonusType>Quality</BonusType></Buff>",
    );
    let db = fixture::database(|data| {
        let item = data.join("packs/unsourced/gear/ship-kickers.toml");
        let text = std::fs::read_to_string(&item)
            .unwrap()
            .replace("[[effect]]\nname = \"Dexterity\"\nbonus_type = \"Insight\"\nvalue = 2\n", "")
            .replace("bonus_type = \"Insight\"\nvalue = 3", "bonus_type = \"Quality\"\nvalue = 7");
        std::fs::write(&item, text).unwrap();
        record(&item, "item_effect", "bonus_type", r#"effect "Riposte""#, r#""Insight""#);
        record(&item, "item_effect", "value", r#"effect "Riposte""#, "3");
        record(&item, "item_effect", "remove", r#"effect "Dexterity""#, "0");
    });
    let mut corrections = Corrections::from_database(&db).unwrap();
    corrections.entries.retain(|c| c.name == "Ship Kickers" && c.kind.as_str() == "item_effect");
    assert_eq!(corrections.entries.len(), 3);
    let (_, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    let mut answers = rows
        .iter()
        .zip(settle(root, &rows, &pairs, &db).unwrap())
        .filter_map(|(row, outcome)| {
            (row.path.ends_with("ShipKickers.item")
                && matches!(&row.field,AmountField::Value{slot,kind,..} if slot=="1" && kind!="SkillBonus"))
            .then_some(outcome)
        })
        .collect::<Vec<_>>();
    let text = std::fs::read_to_string(&path).unwrap().replace("<Value1>3</Value1>", "<Value1>9</Value1>");
    std::fs::write(&path, text).unwrap();
    let db = fixture::database(|data| record(&data.join("effects/riposte.toml"), "effect", "default_value", "", "9"));
    let definitions = root.join("ItemBuffs.xml");
    let contents = std::fs::read_to_string(&definitions).unwrap();
    let (prefix, riposte) = contents.split_once("<Type>Riposte</Type>").unwrap();
    std::fs::write(
        definitions,
        format!("{prefix}<Type>Riposte</Type>{}", riposte.replacen(">2</Amount>", ">9</Amount>", 2)),
    )
    .unwrap();
    let mut corrections = Corrections::from_database(&db).unwrap();
    corrections.entries.retain(|c| c.name == "Riposte" && c.field == "default_value");
    assert_eq!(corrections.entries.len(), 1);
    let (_, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    let row = rows.iter().find(|row| row.path.ends_with("ShipKickers.item") && row.amount == "9").unwrap();
    answers.push(settle(root, std::slice::from_ref(row), &pairs, &db).unwrap()[0]);
    assert_eq!(
        answers,
        [
            Outcome::Corrected,
            Outcome::Corrected,
            Outcome::Unmapped(AmountRefusal::NoLine),
            Outcome::Unmapped(AmountRefusal::NoLine),
            Outcome::Unmapped(AmountRefusal::OtherNumber)
        ]
    );
}

fn whole_line_recorded(db: &Connection, pairs: &OwnerPairs, position: &XmlOwner, effect: &str) -> bool {
    let Some(OwnerOutcome::Written(owner)) = pairs.get(position) else { return false };
    let (kind, id) = database_owner(db, owner);
    assert_eq!(kind, EffectOwner::Item);
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM corrections c JOIN items i ON i.name=c.name
         WHERE i.id=?1 AND c.kind='item_effect' AND (
           (c.field='remove' AND c.qualifier='effect '||json_quote(?2) AND c.from_value='0' AND c.to_value='1')
           OR (c.field='effect' AND c.from_value=json_quote(?2) AND c.from_value!=c.to_value
             AND EXISTS(SELECT 1 FROM item_effects l JOIN effects e ON e.id=l.effect_id
               WHERE l.item_id=i.id AND e.name=c.qualifier AND json_quote(e.name)=c.to_value))))",
        rusqlite::params![id, effect],
        |r| r.get(0),
    )
    .unwrap()
}

fn check_whole_line(
    root: &Path,
    groups: &ddo_etl::groupings::Groupings,
    item: &str,
    effect: &str,
    replacement: &str,
    rows: &[amounts::ListedAmount],
) {
    use fixture::new_qualified_correction as at;
    let mut results = Vec::new();
    for change in [
        at("item_effect", item, &format!("effect='{effect}'"), "remove", "0", "1"),
        at(
            "item_effect",
            item,
            &format!("effect='{replacement}'"),
            "effect",
            &format!("'{effect}'"),
            &format!("'{replacement}'"),
        ),
    ] {
        let corrections = fixture::corrections_from(&[("item.toml", &change)]).unwrap();
        let (db, pairs) = build_with(root, &corrections, groups, Connection::open_in_memory().unwrap());
        let correction = &corrections.entries[0];
        let AmountOwner::Entity { position, .. } = &rows[0].owner else { panic!("expected an item") };
        assert!(whole_line_recorded(&db, &pairs, position, effect), "{item} {}", correction.field);
        results.push(settle(root, rows, &pairs, &db).unwrap());
        let named = || {
            assert!(!whole_line_recorded(&db, &pairs, position, effect));
            assert!(settle(root, rows, &pairs, &db).unwrap().iter().all(|o| matches!(o, Outcome::Unmapped(_))));
        };
        without_record(&db, correction, named);
        if correction.field == "effect" {
            db.execute_batch("SAVEPOINT adopted; UPDATE corrections SET from_value=to_value").unwrap();
            named();
            db.execute_batch("ROLLBACK TO adopted; RELEASE adopted").unwrap();
            assert_eq!(
                db.execute(
                    "DELETE FROM item_effects WHERE item_id=(SELECT id FROM items WHERE name=?1)
                AND effect_id=(SELECT id FROM effects WHERE name=?2)",
                    [item, replacement]
                )
                .unwrap(),
                1
            );
            named();
        }
    }
    assert_eq!(results, vec![vec![Outcome::Corrected; rows.len()]; 2], "{effect} removal and replacement");
}

#[test]
fn whole_line_corrections_cover_undead_guard_without_a_number_on_the_link() {
    let source = correction_world();
    let root = source.path();
    insert_before(
        root.join("ItemBuffs.xml"),
        "</Buffs>",
        "<Buff><Type>UndeadGuard</Type><DisplayText>Undead Guard: Chance to deal damage.</DisplayText></Buff>",
    );
    std::fs::write(root.join("Items/Armor.item"),"<Items><Item><Name>Mournlode Breastplate</Name><Description>Guard</Description><EquipmentSlot><Armor/></EquipmentSlot><MinLevel>12</MinLevel><Buff><Type>UndeadGuard</Type><Value1>3</Value1><Value3>8</Value3></Buff></Item></Items>").unwrap();
    let db = fixture::database(|data| {
        std::fs::copy("../../data/effects/undead-guard-3.toml", data.join("effects/undead-guard-3.toml")).unwrap();
    });
    let groups = ddo_etl::groupings::Groupings::from_database(&db).unwrap();
    let rows = amounts::listed(root).unwrap();
    assert_eq!(rows.len(), 2);
    check_whole_line(root, &groups, "Mournlode Breastplate", "Undead Guard", "Undead Guard +3", &rows);
}

#[test]
fn whole_line_corrections_cover_both_riposte_values() {
    let source = fixture::xml_source();
    let root = source.path();
    let rows = amounts::listed(root)
        .unwrap()
        .into_iter()
        .filter(|r| {
            r.path.ends_with("ShipKickers.item") && matches!(&r.field,AmountField::Value{kind,..} if kind=="Riposte")
        })
        .collect::<Vec<_>>();
    assert_eq!(rows.iter().map(|r| r.amount.as_str()).collect::<Vec<_>>(), ["3", "2"]);
    check_whole_line(root, fixture::groupings(), "Ship Kickers", "Riposte", "Riposte IX", &rows);
    let unchanged = fixture::database(|data| {
        record(&data.join("packs/unsourced/gear/ship-kickers.toml"), "item_effect", "effect", "Riposte", r#""Riposte""#)
    });
    assert!(Corrections::from_database(&unchanged).unwrap_err().to_string().contains("to equals from"));
    let (_, pairs) = build(root, &Corrections::default());
    assert!(matches!(settle(root, &rows, &pairs, &unchanged).unwrap()[1], Outcome::Unmapped(_)));
}

#[test]
fn remaining_stats_take_the_group_correction_after_a_removal() {
    use fixture::new_qualified_correction as at;
    let source = correction_world();
    let root = source.path();
    insert_before(root.join("SetBonuses.xml"),"</SetBonuses>","<SetBonus><Type>Survivors</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>Doublestrike</Type><Type>Doubleshot</Type><Type>PRR</Type><Bonus>Profane</Bonus><AType>Simple</AType><Amount>17</Amount></Effect>
        </Buff></SetBonus>");
    let changes = at(
        "set_tier_bonus",
        "Survivors",
        "equipped_count=2\nstat='Physical Resistance Rating'\nbonus_type='Profane'",
        "remove",
        "17",
        "'null'",
    ) + &at(
        "set_tier_bonus",
        "Survivors",
        "equipped_count=2\nstat='Doublestrike and Doubleshot'\nbonus_type='Profane'",
        "value",
        "17",
        "27",
    );
    let corrections = fixture::corrections_from(&[("tiers.toml", &changes)]).unwrap();
    let rows = amounts::listed(root).unwrap();
    let (db, pairs) = build(root, &corrections);
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected; 3]);
    for correction in &corrections.entries {
        without_record(&db, correction, || {
            let answers = settle(root, &rows, &pairs, &db).unwrap();
            for (row, answer) in rows.iter().zip(answers) {
                let removed = matches!(&row.field,AmountField::Effect{kind,..} if kind=="PRR");
                assert_eq!(matches!(answer, Outcome::Unmapped(_)), removed == (correction.field == "remove"));
            }
        });
    }
}

#[test]
fn damage_follows_the_second_slot_after_a_merge() {
    use fixture::new_qualified_correction as at;
    let source = correction_world();
    let root = source.path();
    let mut buffs = String::new();
    for (kind, name, number) in
        [("SneakAttackAttack", "Sneak Attack Hit", 3), ("SneakAttackDamage", "Sneak Attack Damage", 7)]
    {
        insert_before(root.join("ItemBuffs.xml"),"</Buffs>",&format!("<Buff><Type>{kind}</Type><DisplayText>{name} %v1</DisplayText><Effect><Type>{kind}</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>0</Amount></Effect></Buff>"));
        buffs.push_str(&format!(
            "<Buff><Type>{kind}</Type><BonusType>Insight</BonusType><Value1>{number}</Value1></Buff>"
        ));
    }
    std::fs::write(root.join("Items/Thief.item"),format!("<Items><Item><Name>Thief</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Hit</Description>{buffs}</Item></Items>")).unwrap();
    let changes = at(
        "item_bonus",
        "Thief",
        "stat='Sneak Attack Damage, Sneak Attack Hit'\nbonus_type='Insight'",
        "lines",
        "[['Sneak Attack Damage'],['Sneak Attack Hit']]",
        "'Deception'",
    ) + &at("item_effect", "Thief", "effect='Deception'", "value2", "7", "27");
    let corrections = fixture::corrections_from(&[("thief.toml", &changes)]).unwrap();
    let rows = amounts::listed(root).unwrap();
    let (db, pairs) = build(root, &corrections);
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Shown, Outcome::Corrected]);
    for correction in &corrections.entries {
        without_record(&db, correction, || {
            assert_eq!(
                settle(root, &rows, &pairs, &db).unwrap(),
                [Outcome::Shown, Outcome::Unmapped(AmountRefusal::OtherNumber)],
                "without {}",
                correction.label()
            )
        });
    }
}

fn guard_users(size: usize) -> tempfile::TempDir {
    let source = correction_world();
    let root = source.path();
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>","<Buff><Type>OtherGuard</Type><DisplayText>Other Guard %v1</DisplayText><Effect><Type>OtherGuard</Type><Bonus>Not Set</Bonus><AType>Simple</AType><Amount>9</Amount></Effect></Buff>");
    let items=(0..size).map(|i|format!("<Item><Name>Guard {i}</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description><Buff><Type>OtherGuard</Type></Buff></Item>")).collect::<String>();
    std::fs::write(root.join("Items/Guard.item"), format!("<Items>{items}</Items>")).unwrap();
    source
}

#[test]
fn whole_line_corrections_cover_only_one_use_of_a_definition() {
    let source = guard_users(2);
    let root = source.path();
    let path = root.join("ItemBuffs.xml");
    let definition = std::fs::read_to_string(&path).unwrap().replace("Other Guard %v1", "Other Guard");
    std::fs::write(path, definition).unwrap();
    let rows = amounts::listed(root).unwrap();
    assert_eq!(rows.len(), 1);
    let mut changes = fixture::CorrectionSet::default();
    let mut results = Vec::new();
    for item in ["Guard 0", "Guard 1"] {
        changes = changes
            + &fixture::new_qualified_correction("item_effect", item, "effect='Other Guard'", "remove", "0", "1");
        let corrections = fixture::corrections_from(&[("guard.toml", &changes)]).unwrap();
        let (db, pairs) = build(root, &corrections);
        let AmountOwner::Definition { uses, .. } = &rows[0].owner else { panic!("expected a definition") };
        assert_eq!(uses.len(), 2);
        let covered = uses.iter().all(|usage| whole_line_recorded(&db, &pairs, &usage.position, "Other Guard"));
        let outcome = settle(root, &rows, &pairs, &db).unwrap()[0];
        results.push((covered, outcome));
    }
    assert!(matches!(results.as_slice(), [(false, Outcome::Unmapped(_)), (true, Outcome::Corrected)]), "{results:?}");
}

#[test]
fn changing_a_shared_default_reads_all_owners_in_one_batch() {
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};
    static READS: AtomicUsize = AtomicUsize::new(0);
    fn trace(event: TraceEvent<'_>) {
        if let TraceEvent::Stmt(statement, _) = event {
            let sql = statement.sql().trim_start().to_uppercase();
            if sql.starts_with("SELECT") || sql.starts_with("WITH") {
                READS.fetch_add(1, Ordering::SeqCst);
            }
        }
    }
    let change = fixture::new_correction("effect", "Other Guard", "default_value", "9", "2");
    let corrections = fixture::corrections_from(&[("guard.toml", &change)]).unwrap();
    let deltas = [1, 16].map(|size| {
        let source = guard_users(size);
        let root = source.path();
        let run = |changes: &Corrections| {
            let db = Connection::open_in_memory().unwrap();
            db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
            READS.store(0, Ordering::SeqCst);
            let (db, pairs) = build_with(root, changes, fixture::groupings(), db);
            db.trace_v2(TraceEventCodes::empty(), None);
            let count = READS.load(Ordering::SeqCst);
            let rows = amounts::listed(root).unwrap();
            let expected = if changes.entries.is_empty() { Outcome::Shown } else { Outcome::Corrected };
            assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [expected]);
            count
        };
        run(&corrections) - run(&Corrections::default())
    });
    assert!(deltas[0] >= 2);
    assert_eq!(deltas[0], deltas[1]);
}

#[test]
fn text_only_effects_follow_the_written_default() {
    let source = guard_users(1);
    let root = source.path();
    let changes = fixture::new_correction("effect", "Other Guard", "default_value", "9", "2");
    let corrections = fixture::corrections_from(&[("guard.toml", &changes)]).unwrap();
    let rows = amounts::listed(root).unwrap();
    let (db, pairs) = build(root, &corrections);
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected]);
    without_record(&db, &corrections.entries[0], || {
        assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Unmapped(AmountRefusal::OtherNumber)]);
    });
    db.execute("UPDATE effects SET default_value=99 WHERE name='Other Guard'", []).unwrap();
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Unmapped(AmountRefusal::OtherNumber)]);
}

#[test]
fn shared_augment_corrections_follow_the_rename_and_respect_family() {
    use fixture::{new_correction, new_qualified_correction};
    let source = fixture::xml_source();
    let root = source.path();
    for family in ["Left", "Right"] {
        std::fs::write(
            root.join(format!("Augments/{family}.Augments.xml")),
            "<Augments><Augment><Name>Shared</Name><Description>PRR bonus</Description><MinLevel>1</MinLevel><Type>Blue</Type><Icon>Diamond</Icon>
        <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>19</Amount></Effect>
        </Augment></Augments>",
        )
        .unwrap();
    }
    let rows = amounts::listed(root).unwrap();
    for limited in [true, false] {
        let qualifier = if limited { "family='Left'\n" } else { "" };
        let changes = new_correction("augment", "Shared", "name", "'Shared'", "'Renamed'")
            + &new_qualified_correction(
                "augment_bonus",
                "Shared",
                &format!("{qualifier}stat='Physical Resistance Rating'\nbonus_type='Equipment'"),
                "value",
                "19",
                "7",
            );
        let corrections = fixture::corrections_from(&[("augment.toml", &changes)]).unwrap();
        let (db, pairs) = build(root, &corrections);
        let outcomes = settle(root, &rows, &pairs, &db).unwrap();
        for family in ["Left", "Right"] {
            let i = rows.iter().position(|r| r.path.ends_with(format!("{family}.Augments.xml"))).unwrap();
            assert_eq!(outcomes[i], if limited && family == "Right" { Outcome::Shown } else { Outcome::Corrected });
        }
    }
}

#[test]
fn a_missing_item_needs_its_own_removal_and_riposte_uses_constants() {
    let source = fixture::xml_source();
    let root = source.path();
    let rows = amounts::listed(root).unwrap();
    let (_, pairs) = build(root, &Corrections::default());
    let witness = fixture::database(|_| {});
    let outcomes = settle(root, &rows, &pairs, &witness).unwrap();
    let riposte = rows
        .iter()
        .zip(&outcomes)
        .filter_map(|(row, answer)| {
            if row.path.ends_with("Epic Ethereal Bracers.item")
                && matches!(&row.field,AmountField::Value{kind,..} if kind=="Riposte")
            {
                Some((row.amount.as_str(), *answer))
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(riposte, [("5", Outcome::Shown), ("4", Outcome::Shown)]);
    let [_, other, _] = xml_worlds();
    let (absent, _) = build(other.path(), &Corrections::default());
    let outcomes = settle(root, &rows, &pairs, &absent).unwrap();
    let index = rows.iter().position(|row| row.path.ends_with("Epic Ethereal Bracers.item")).unwrap();
    assert_eq!(outcomes[index], Outcome::Unmapped(AmountRefusal::MissingOwner));
}

fn database_owner(db: &Connection, key: &OwnerKey) -> (EffectOwner, i64) {
    use EffectOwner::*;
    let (kind,id)=match key{
        OwnerKey::Item(slug)=>(Item,db.query_row("SELECT id FROM items WHERE slug=?1",[slug],|r|r.get(0))),
        OwnerKey::Feat(slug)=>(Feat,db.query_row("SELECT id FROM feats WHERE slug=?1",[slug],|r|r.get(0))),
        OwnerKey::Augment(slug)=>(Augment,db.query_row("SELECT id FROM augments WHERE slug=?1",[slug],|r|r.get(0))),
        OwnerKey::Tier(slug,n)=>(SetBonusTier,db.query_row("SELECT t.id FROM set_bonuses s JOIN set_bonus_tiers t ON t.set_id=s.id WHERE s.slug=?1 AND t.equipped_count=?2",rusqlite::params![slug,n],|r|r.get(0))),
        OwnerKey::Option(slug,name,n)=>(SocketOption,db.query_row("SELECT o.id FROM socket_option_sets s JOIN socket_options o ON o.set_id=s.id WHERE s.slug=?1 AND o.name=?2 ORDER BY o.option_order LIMIT 1 OFFSET ?3",rusqlite::params![slug,name,n-1],|r|r.get(0))),
    };
    (kind, id.unwrap())
}

#[derive(Default)]
struct Node {
    tag: String,
    text: String,
    children: Vec<Node>,
}
impl Node {
    fn read(path: &Path) -> Self {
        use quick_xml::events::Event;
        let xml = std::fs::read_to_string(path).unwrap();
        let mut reader = quick_xml::Reader::from_str(&xml);
        reader.config_mut().expand_empty_elements = true;
        let mut stack = vec![Self::default()];
        loop {
            match reader.read_event().unwrap() {
                Event::Start(s) => stack.push(Self { tag: s.name().as_ref().to_owned(), ..Self::default() }),
                Event::Text(t) => stack.last_mut().unwrap().text.push_str(&t),
                Event::CData(t) => stack.last_mut().unwrap().text.push_str(&t),
                Event::End(_) => {
                    let node = stack.pop().unwrap();
                    stack.last_mut().unwrap().children.push(node);
                }
                Event::Eof => return stack.pop().unwrap().children.pop().unwrap(),
                _ => {}
            }
        }
    }
    fn all(&self, tag: &'static str) -> impl Iterator<Item = &Self> {
        self.children.iter().filter(move |node| node.tag == tag)
    }
    fn get(&self, tag: &str) -> &str {
        self.children.iter().find(|n| n.tag == tag).map_or("", |n| n.text.trim())
    }
    fn values(&self) -> impl Iterator<Item = &Self> {
        self.children.iter().filter(|n| n.tag.strip_prefix("Value").is_some_and(|s| s.parse::<usize>().is_ok()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Address {
    Owner(XmlOwner),
    Definition(PathBuf, String, usize),
}
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Value(usize, usize, String),
    Effect(Option<usize>, usize, usize, usize),
}
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Identity(Address, Field, String, String);

impl Identity {
    fn from_list(row: &amounts::ListedAmount) -> Self {
        let address = match &row.owner {
            AmountOwner::Entity { position, .. } => Address::Owner(position.clone()),
            AmountOwner::Definition { kind, occurrence, .. } => {
                Address::Definition(row.path.clone(), kind.clone(), *occurrence)
            }
        };
        let (field, kind) = match &row.field {
            AmountField::Value { slot, buff_index, value_index, kind, .. } => {
                (Field::Value(*buff_index, *value_index, slot.clone()), kind)
            }
            AmountField::Effect { kind, buff_index, effect_index, type_index, amount_index, .. } => {
                (Field::Effect(*buff_index, *effect_index, *type_index, *amount_index), kind)
            }
        };
        Self(address, field, kind.clone(), row.amount.clone())
    }
}

#[derive(Default)]
struct Inventory<'a> {
    rows: BTreeMap<Identity, &'a Node>,
    uses: BTreeMap<&'a str, Vec<(XmlOwner, &'a Node)>>,
    definitions: BTreeMap<&'a str, &'a Node>,
}
impl<'a> Inventory<'a> {
    fn scan(files: &'a BTreeMap<PathBuf, Node>) -> Self {
        let mut result = Self::default();
        for (path, file) in files {
            for (i, item) in file.all("Item").enumerate() {
                let owner = XmlOwner::Item(path.clone(), i);
                for (j, buff) in item.all("Buff").enumerate() {
                    let kind = buff.get("Type");
                    result.uses.entry(kind).or_default().push((owner.clone(), buff));
                    for (v, value) in buff.values().enumerate() {
                        result.insert(
                            Address::Owner(owner.clone()),
                            Field::Value(j, v, value.tag[5..].to_string()),
                            kind,
                            value,
                            buff,
                        );
                    }
                    result.effects(Address::Owner(owner.clone()), buff, Some(j));
                }
                result.effects(Address::Owner(owner), item, None);
                for (slot, socket) in item.all("ItemAugment").enumerate() {
                    for (choice, option) in socket.all("Augment").enumerate() {
                        result.effects(Address::Owner(XmlOwner::Option(path.clone(), i, slot, choice)), option, None);
                    }
                }
            }
            for (i, set) in file.all("SetBonus").enumerate() {
                for (j, tier) in set.all("Buff").enumerate() {
                    result.effects(Address::Owner(XmlOwner::Tier(path.clone(), i, j)), tier, None);
                }
            }
            for (i, aug) in file.all("Augment").enumerate() {
                result.effects(Address::Owner(XmlOwner::Augment(path.clone(), i)), aug, None);
            }
            for (i, feat) in std::iter::once(file)
                .chain(file.all("Class"))
                .chain(file.all("Race"))
                .flat_map(|n| n.all("Feat"))
                .enumerate()
            {
                result.effects(Address::Owner(XmlOwner::Feat(path.clone(), i)), feat, None);
            }
        }
        let (path, defs) = files.iter().find(|(p, _)| p.ends_with("ItemBuffs.xml")).unwrap();
        let mut seen = BTreeMap::new();
        for def in defs.all("Buff") {
            let kind = def.get("Type");
            let index = seen.entry(kind).or_insert(0);
            *index += 1;
            result.definitions.insert(kind, def);
            if result.uses.contains_key(kind) {
                result.effects(Address::Definition(path.clone(), kind.into(), *index), def, None);
            }
        }
        result
    }
    fn effects(&mut self, address: Address, node: &'a Node, buff: Option<usize>) {
        for (i, effect) in node.all("Effect").enumerate() {
            for (t, kind) in effect.all("Type").enumerate() {
                for (n, amount) in effect.all("Amount").enumerate() {
                    self.insert(address.clone(), Field::Effect(buff, i, t, n), kind.text.trim(), amount, node);
                }
            }
        }
    }
    fn insert(&mut self, address: Address, field: Field, kind: &str, number: &Node, node: &'a Node) {
        if number.text.split_whitespace().any(|n| exact_integer(n) != Some(0)) {
            let key = Identity(address, field, kind.to_owned(), number.text.trim().to_string());
            assert!(self.rows.insert(key, node).is_none());
        }
    }
}

struct Rules(toml::Value);
fn strings(v: &toml::Value) -> Vec<&str> {
    v.as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect()
}

impl Rules {
    fn alias<'a>(&'a self, table: &str, word: &'a str) -> &'a str {
        self.0[table].get(word).map_or(word, |v| v.as_str().unwrap())
    }

    fn by_item(&self, template: &str, item: &str) -> String {
        self.alias("stat_name_aliases", &template.replace("{item}", self.alias("item_aliases", item))).into()
    }

    fn stats(&self, kind: &str, node: &Node) -> Option<Vec<String>> {
        let effects = &self.0["effect"];
        let mut items = node.all("Item").map(|n| n.text.trim()).collect::<Vec<_>>();
        if strings(&self.0["damage_as_target"]).contains(&kind) && !node.get("Damage").is_empty() {
            items.push(node.get("Damage"));
        }
        if kind == "SkillBonus" && items == ["All"] {
            let skills = self.0["skill_ability_groups"]["skills"]
                .as_table()
                .unwrap()
                .values()
                .flat_map(strings)
                .map(String::from)
                .collect::<BTreeSet<_>>();
            assert_eq!(skills.len(), 21);
            return Some(skills.into_iter().collect());
        }
        if items.is_empty() {
            items.push("All");
        }
        if kind == "SkillBonusAbility" {
            return Some(
                strings(&self.0["skill_ability_groups"]["skills"][items[0]]).into_iter().map(String::from).collect(),
            );
        }
        if kind == "AbilityBonus" && items == ["All"] {
            return Some(
                ["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"]
                    .map(String::from)
                    .into(),
            );
        }
        if let Some(rule) = effects["targeted"].get(kind) {
            let mut stats = Vec::new();
            for item in items {
                stats.extend(strings(rule["targets"].get(item)?).into_iter().map(String::from));
            }
            return Some(stats);
        }
        if let Some(stat) = effects["fixed"].get(kind) {
            if kind == "CasterLevel" && items != ["All"] {
                return None;
            }
            return Some(vec![stat.as_str()?.into()]);
        }
        let mut stats = Vec::new();
        for item in items {
            if item == "All" {
                if kind == "SpellPower" && node.get("Bonus") == "Equipment" {
                    return None;
                }
                stats.push(effects["by_item_default"].get(kind)?.as_str()?.into());
            } else {
                let name = self.by_item(effects["by_item"].get(kind)?.as_str()?, item);
                if ddo_model::stats::Stat::by_name(&name).is_some() {
                    stats.push(name);
                } else if !strings(&effects["companion_targets"]["words"]).contains(&item) {
                    return None;
                }
            }
        }
        (!stats.is_empty()).then_some(stats)
    }

    fn family(&self, buff: &Node) -> Option<Vec<String>> {
        let kind = buff.get("Type");
        let family = &self.0["family"];
        if kind == "SkillBonusAbility" {
            return self.stats(kind, buff);
        }
        if let Some(name) = family["groups"].get(kind) {
            return Some(strings(&self.0["groups"][name.as_str()?]).into_iter().map(String::from).collect());
        }
        if let Some(template) = family["by_item"].get(kind) {
            let stat = self.by_item(template.as_str()?, buff.get("Item"));
            if ddo_model::stats::Stat::by_name(&stat).is_some() {
                return Some(vec![stat]);
            }
        }
        family["fixed"].get(kind).map(|v| vec![v.as_str().unwrap().into()])
    }

    fn bonus<'a>(&'a self, buff: &'a Node, definition: &'a Node, effect: Option<&'a Node>) -> &'a str {
        let item = self.alias("bonus_type_aliases", buff.get("BonusType"));
        if !item.is_empty()
            && (definition.get("DisplayText").contains("%b1")
                || strings(&self.0["family"]["owner_type_precedence"]).contains(&buff.get("Type")))
        {
            return item;
        }
        for node in effect.into_iter().chain(definition.all("Effect").take(1)) {
            let fixed = self.alias("bonus_type_aliases", node.get("Bonus"));
            if !fixed.is_empty() {
                return fixed;
            }
        }
        if !definition.tag.is_empty()
            && definition.all("Effect").next().is_none()
            && self.0["family"]["fixed"].get(buff.get("Type")).is_some()
        {
            "Equipment"
        } else {
            item
        }
    }
}

fn slot(definition: &Node, index: usize) -> Option<usize> {
    let text = definition.get("DisplayText");
    match (text.contains("%v1"), text.contains("%v2"), index) {
        (true, _, 0) | (true, false, _) => Some(1),
        (_, true, _) => Some(2),
        _ => None,
    }
}

const NAMED_LINES: &[(&str, &str, bool)] = &[
    ("augment potency-probe SpellPower/All 1 111 Equipment", "Potency", true),
    ("feat adamantine-body CasterLevel/Positive 1 1 Equipment", "Caster Level (Positive)", true),
    ("feat alertness CasterLevel/Positive 1 1 Equipment", "Caster Level (Positive)", true),
    ("feat follower-of-aureon Weapon_Attack/Quarterstaff 1 1 Feat", "", false),
    ("feat follower-of-the-sovereign-host Weapon_Attack/Longsword 1 1 Feat", "", false),
    ("feat power-attack WeaponAttackBonusCriticalClass/Melee 1 -5 Feat", "", false),
    ("feat power-attack WeaponDamageBonusCriticalClass/One Handed 1 5 Feat", "", false),
    ("feat power-attack WeaponDamageBonusCriticalClass/Two Handed 1 10 Feat", "", false),
    ("item a-memento-of-mori PowerOfTheSacredGround/ 1 148 Equipment", "Power Of The Sacred Ground", false),
    ("item alarics-grim-gauntlets PowerOfTheDarkRestoration/ 1 155 Equipment", "Power Of The Dark Restoration", false),
    ("item buckler-of-the-golden-age Shield Bashing/ 1 11 Enhancement", "Shield Bashing", false),
    ("item epic-ethereal-bracers Riposte/IX 1 5 Insight", "Riposte IX", true),
    ("item epic-ethereal-bracers Riposte/IX 2 4 Insight", "Riposte IX", true),
    ("item fabricators-gauntlets MeleeAlacrity/ 1 10 Enhancement", "Melee Alacrity", true),
    ("item ship-kickers Riposte/ 2 2 Insight", "Riposte", false),
    ("item vibrant-purple-ioun-stone ThirdDegreeBurns/ 1 3 -", "3rd Degree Burns", false),
];

struct Sql<'a> {
    db: &'a Connection,
    pairs: &'a OwnerPairs,
    rules: &'a Rules,
    manual: BTreeSet<String>,
}

impl Sql<'_> {
    fn grants(
        &mut self,
        key: &Identity,
        node: &Node,
        position: &XmlOwner,
        buff: Option<&Node>,
        definition: Option<&Node>,
    ) -> bool {
        let Some(OwnerOutcome::Written(owner)) = self.pairs.get(position) else {
            return false;
        };
        let (kind, id) = database_owner(self.db, owner);
        let Identity(_, field, source, text) = key;
        let mut numbers = text.split_whitespace().map(exact_integer);
        let Some(Some(number)) = numbers.next() else { return false };
        if numbers.any(|n| n != Some(number)) {
            return false;
        }
        let stats = |names: Vec<String>, value: i64, bonus: &str| {
            assert!(!names.is_empty());
            names.iter().all(|name|self.db.query_row("SELECT EXISTS(SELECT 1 FROM owner_bonuses b JOIN effects s ON s.id=b.stat_id LEFT JOIN bonus_types t ON t.id=b.bonus_type_id WHERE b.owner_kind=?1 AND b.owner_id=?2 AND s.name=?3 AND b.amount=?4 AND (?5='' OR t.name=?5))",
                rusqlite::params![kind.as_str(),id,name,value,bonus],|r|r.get::<_,bool>(0)).unwrap())
        };
        let mut amount = number;
        let mut index = 1;
        let mut bonus;
        let empty = Node::default();
        let targets;
        match field {
            Field::Effect(_, i, _, _) => {
                let effect = node.all("Effect").nth(*i).unwrap();
                targets = effect.all("Item").map(|i| i.text.as_str()).collect::<Vec<_>>().join(",");
                bonus = self.rules.alias("bonus_type_aliases", effect.get("Bonus"));
                if let Some(item) = buff {
                    bonus = self.rules.bonus(item, node, Some(effect));
                    if let Some(n) = slot(node, *i) {
                        index = n;
                        amount = exact_integer(item.get(&format!("Value{n}"))).unwrap_or(number);
                    }
                }
                if let Some(names) = self.rules.stats(source, effect) {
                    return stats(names, amount, bonus);
                }
            }
            Field::Value(_, _, v) => {
                index = v.parse().unwrap();
                targets = node.get("Item").to_owned();
                if strings(&self.rules.0["family"]["enhancement"]).contains(&source.as_str()) {
                    return index == 1
                        && self
                            .db
                            .query_row("SELECT enhancement_bonus IS ?2 FROM items WHERE id=?1", [id, number], |r| {
                                r.get(0)
                            })
                            .unwrap();
                }
                let def = definition.unwrap_or(&empty);
                bonus = self.rules.bonus(node, def, None);
                let named = self.rules.0["family"]["item_named_effects"].get(source).is_some() && !targets.is_empty();
                if !named {
                    if let Some(names) = self.rules.family(node) {
                        if index == 1 {
                            return stats(names, number, bonus);
                        }
                    } else {
                        let mut required = Vec::new();
                        for (i, effect) in def.all("Effect").enumerate() {
                            let selected = slot(def, i).or_else(|| (effect.get("Amount") == "0").then_some(1));
                            if selected != Some(index) {
                                continue;
                            }
                            for t in effect.all("Type") {
                                if let Some(names) = self.rules.stats(t.text.trim(), effect) {
                                    required.push(stats(names, number, self.rules.bonus(node, def, Some(effect))));
                                }
                            }
                        }
                        if !required.is_empty() {
                            return required.into_iter().all(|r| r);
                        }
                    }
                }
            }
        }
        let slug = match owner {
            OwnerKey::Feat(s) | OwnerKey::Item(s) | OwnerKey::Augment(s) => s,
            _ => panic!("undecided {key:?}"),
        };
        let label = format!(
            "{} {slug} {source}/{targets} {index} {amount} {}",
            kind.as_str(),
            if bonus.is_empty() { "-" } else { bonus }
        );
        let &(_, name, expected) =
            NAMED_LINES.iter().find(|(row, _, _)| *row == label).unwrap_or_else(|| panic!("undecided {label}"));
        let (links, col) = kind.table();
        let shown = if name.is_empty() {
            self.db
                .query_row(&format!("SELECT EXISTS(SELECT 1 FROM {links} WHERE {col}=?1)"), [id], |r| {
                    r.get::<_, bool>(0)
                })
                .unwrap()
        } else {
            self.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {links} l JOIN effects e ON e.id=l.effect_id LEFT JOIN bonus_types bt ON bt.id=l.bonus_type_id
            WHERE l.{col}=?1 AND e.name=?2 AND
            (?3='' OR bt.name=?3 OR (bt.name IS NULL AND (
              NOT EXISTS(SELECT 1 FROM effect_bonuses b WHERE b.effect_id=e.id AND b.bonus_type_id IS NOT NULL)
              OR EXISTS(SELECT 1 FROM effect_bonuses b JOIN bonus_types t ON t.id=b.bonus_type_id WHERE b.effect_id=e.id AND t.name=?3
                 AND (b.constant=?5 OR b.amount_from=?4)))))
            AND (CASE ?4 WHEN 1 THEN coalesce(l.value,e.default_value) WHEN 2 THEN coalesce(l.value2,e.default_value2) END=?5
            OR EXISTS(SELECT 1 FROM effect_bonuses eb WHERE eb.effect_id=e.id AND eb.amount_from=0 AND eb.constant=?5)))"),
            rusqlite::params![id,name,bonus,index as i64,amount],|r|r.get::<_,bool>(0)).unwrap()
        };
        assert_eq!(shown, expected, "{label}");
        assert!(self.manual.insert(label));
        shown
    }
}

fn corrected_augment(db: &Connection, id: i64, name: &str, amount: &str) -> bool {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM corrections c
         JOIN owner_bonuses b ON b.owner_kind='augment' AND b.owner_id=?1 AND b.amount=json_extract(c.to_value,'$')
         JOIN effects s ON s.id=b.stat_id JOIN bonus_types t ON t.id=b.bonus_type_id
         WHERE c.kind='augment_bonus' AND c.name=?2 AND c.qualifier=s.name||' / '||t.name
         AND s.name='Physical Resistance Rating' AND t.name='Equipment' AND c.field='value' AND c.from_value=?3 AND c.to_value='7')",
         rusqlite::params![id,name,amount],|r|r.get(0)).unwrap()
}

#[test]
fn every_fixture_verdict_agrees_with_sql_in_both_directions() {
    let rules = Rules(toml::from_str(include_str!("../data/effect_map.toml")).unwrap());
    let mut manual = BTreeSet::new();
    let mut errors = Vec::new();
    for source in xml_worlds() {
        let root = source.path();
        add_definition_probes(root);
        add_typed_buffs(root);
        std::fs::create_dir_all(root.join("Augments")).unwrap();
        std::fs::write(root.join("Augments/Changed.Augments.xml"),
            "<Augments><Augment><Name>Changed</Name><Description>PRR</Description><MinLevel>1</MinLevel><Type>Blue</Type><Icon>Diamond</Icon>
            <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Augment></Augments>").unwrap();
        let skillful = root.join("Augments/Skillful.Augments.xml");
        std::fs::write(&skillful, "<Augments><Augment><Name>Skillful</Name><Description>Skills</Description><Type>Blue</Type><Icon>Topaz</Icon>
            <Effect><Type>SkillBonus</Type><Bonus>Luck</Bonus><AType>Simple</AType><Amount>3</Amount><Item>All</Item></Effect></Augment></Augments>").unwrap();
        let change = fixture::new_qualified_correction(
            "augment_bonus",
            "Changed",
            "stat='Physical Resistance Rating'\nbonus_type='Equipment'",
            "value",
            "19",
            "7",
        ) + &fixture::new_qualified_correction(
            "item_effect",
            "Vibrant Purple Ioun Stone",
            "effect='3rd Degree Burns'",
            "remove",
            "0",
            "1",
        );
        let corrections = fixture::corrections_from(&[("changed.toml", &change)]).unwrap();
        let rows = amounts::listed(root).unwrap();
        let (db, pairs) = build(root, &corrections);

        let files = walkdir::WalkDir::new(root)
            .into_iter()
            .map(Result::unwrap)
            .filter_map(|f| {
                let path = f.into_path();
                matches!(path.extension()?.to_str()?, "xml" | "item").then(|| {
                    let file = Node::read(&path);
                    (path, file)
                })
            })
            .collect::<BTreeMap<_, _>>();
        let mut raw = Inventory::scan(&files);
        let mut sql = Sql { db: &db, pairs: &pairs, rules: &rules, manual: BTreeSet::new() };
        let outcomes = settle(root, &rows, &pairs, &db).unwrap();
        assert_eq!(outcomes.len(), rows.len());
        assert_eq!(db.query_row("SELECT count(*) FROM corrections", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        for (row, outcome) in rows.iter().zip(outcomes) {
            let key = Identity::from_list(row);
            let node = raw.rows.remove(&key).unwrap_or_else(|| panic!("not in XML {key:?}"));
            if matches!(key.1, Field::Effect(..)) {
                if let Some(reason) = rules.0["effect"]["engine_only"].get(&key.2) {
                    let Outcome::Listed(listed) = outcome else { panic!("not listed {key:?}") };
                    assert_eq!(listed.kind, key.2);
                    assert_eq!(reason.as_str(), Some(listed.reason));
                    continue;
                }
            }
            let shown = match &key.0 {
                Address::Owner(position) => {
                    sql.grants(&key, node, position, None, raw.definitions.get(key.2.as_str()).copied())
                }
                Address::Definition(_, kind, _) => {
                    let checks = raw.uses[kind.as_str()]
                        .iter()
                        .filter(|(position, _)| matches!(pairs.get(position), Some(OwnerOutcome::Written(_))))
                        .map(|(position, buff)| sql.grants(&key, node, position, Some(buff), Some(node)))
                        .collect::<Vec<_>>();
                    !checks.is_empty() && checks.into_iter().all(|r| r)
                }
            };
            let corrected = if let Address::Owner(position @ XmlOwner::Augment(..)) = &key.0 {
                let Some(OwnerOutcome::Written(owner)) = pairs.get(position) else { panic!("missing augment") };
                let (_, id) = database_owner(&db, owner);
                key.2 == "PRR" && corrected_augment(&db, id, node.get("Name"), &key.3)
            } else if let Address::Owner(position @ XmlOwner::Item(..)) = &key.0 {
                key.2 == "ThirdDegreeBurns" && whole_line_recorded(&db, &pairs, position, "3rd Degree Burns")
            } else {
                false
            };
            if !matches!(
                (shown, corrected, outcome),
                (true, false, Outcome::Shown)
                    | (false, true, Outcome::Corrected)
                    | (false, false, Outcome::Unmapped(_))
            ) {
                errors.push(format!("SQL shown={shown} corrected={corrected} vs {outcome:?} {key:?}"));
            }
        }
        let skill_row = rows.iter().find(|row| row.path == skillful).unwrap();
        let key = Identity::from_list(skill_row);
        let Address::Owner(position) = &key.0 else { panic!() };
        let node = files[&skillful].all("Augment").next().unwrap();
        assert!(sql.grants(&key, node, position, None, None));
        assert_eq!(
            db.execute(
                "DELETE FROM effect_bonuses WHERE effect_id=(SELECT id FROM effects WHERE name='All Skills')
            AND target_effect_id=(SELECT id FROM effects WHERE name='Hide')",
                []
            )
            .unwrap(),
            1
        );
        assert!(!sql.grants(&key, node, position, None, None));
        assert_eq!(
            settle(root, std::slice::from_ref(skill_row), &pairs, &db).unwrap(),
            [Outcome::Unmapped(AmountRefusal::NoLine)]
        );
        let changed = db.query_row("SELECT id FROM augments WHERE name='Changed'", [], |r| r.get::<_, i64>(0)).unwrap();
        assert!(corrected_augment(&db, changed, "Changed", "19"));
        db.execute("UPDATE augment_effects SET value=99 WHERE augment_id=?1", [changed]).unwrap();
        assert!(!corrected_augment(&db, changed, "Changed", "19"));
        manual.extend(sql.manual);
        assert!(raw.rows.is_empty(), "{:?}", raw.rows.keys().next());
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    assert_eq!(manual, NAMED_LINES.iter().map(|(key, _, _)| key.to_string()).collect());
    check_authored_corrections();
}
fn insert_before(path: impl AsRef<Path>, marker: &str, xml: &str) {
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains(marker));
    std::fs::write(&path, contents.replacen(marker, &format!("{xml}{marker}"), 1)).unwrap();
}

fn add_definition_probes(root: &Path) {
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>",
        "<Buff><Type>ProbeGuard</Type><DisplayText>First Guard %v1</DisplayText><Effect><Type>PRR</Type><Bonus>Quality</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Buff>
         <Buff><Type>ProbeGuard</Type><DisplayText>Second Guard %v1</DisplayText><Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Buff>
         <Buff><Type>TwoSlots</Type><DisplayText>Dual Guard %v1: Shield %v2</DisplayText>
         <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>6</Amount></Effect>
         <Effect><Type>MRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>8</Amount></Effect></Buff>");
    std::fs::create_dir_all(root.join("Items")).unwrap();
    std::fs::write(root.join("Items/Guard.item"),"<Items>
        <Item><Name>Guard Tester</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>
        <Buff><Type>ProbeGuard</Type></Buff>
        <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>1e-400</Amount></Effect>
        <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>19.0000000000000001</Amount></Effect>
        <Effect><Type>PRR</Type><Bonus>Quality</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Item>
        <Item><Name>Two Slots</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>
        <Buff><Type>TwoSlots</Type><Value1>11</Value1><Value2>13</Value2></Buff></Item></Items>").unwrap();
}

#[test]
fn each_definition_keeps_its_own_type_and_slot() {
    for source in xml_worlds() {
        let root = source.path();
        add_definition_probes(root);
        let rows = amounts::listed(root).unwrap();
        let (db, pairs) = build(root, &Corrections::default());
        let outcomes = settle(root, &rows, &pairs, &db).unwrap();
        let checks = rows
            .iter()
            .zip(outcomes)
            .filter_map(|(row, answer)| match &row.owner {
                AmountOwner::Definition { kind, .. } if kind == "ProbeGuard" || kind == "TwoSlots" => Some(answer),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            checks,
            [Outcome::Unmapped(AmountRefusal::OtherType), Outcome::Shown, Outcome::Shown, Outcome::Shown]
        );
    }
}

fn add_typed_buffs(root: &Path) {
    insert_before(root.join("Feats.xml"),"</Feat>",
        "<Effect><Type>CasterLevel</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>1</Amount><Item>Positive</Item></Effect>");
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>",
        "<Buff><Type>Power</Type><DisplayText>Power %v1: Gain spell points.</DisplayText>
         <Effect><Type>SpellPoints</Type><Bonus>Enhancement</Bonus><AType>Simple</AType><Amount>0</Amount></Effect></Buff>
         <Buff><Type>SuperiorFalseLife</Type><DisplayText>%b1 Superior False Life %v1: Health.</DisplayText>
         <Effect><Type>FalseLife</Type><Bonus>Enhancement</Bonus><AType>Simple</AType><Amount>40</Amount></Effect></Buff>
         <Buff><Type>ThirdDegreeBurns</Type><DisplayText>3rd Degree Burns: Deal fire damage.</DisplayText></Buff>");
    std::fs::create_dir_all(root.join("Items")).unwrap();
    std::fs::write(root.join("Items/Stone.item"),
        "<Items><Item><Name>Vibrant Purple Ioun Stone</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Stone</Description>
         <Buff><Type>Power</Type><BonusType>Equipment</BonusType><Value1>30</Value1></Buff>
         <Buff><Type>SuperiorFalseLife</Type><BonusType>Quality</BonusType><Value1>40</Value1></Buff>
         <Buff><Type>ThirdDegreeBurns</Type><Value1>3</Value1></Buff></Item></Items>").unwrap();
}

#[test]
fn text_and_stat_lines_use_the_types_the_writer_gives_them() {
    let source = fixture::xml_source();
    let root = source.path();
    add_typed_buffs(root);
    let rows = amounts::listed(root).unwrap();
    let (db, pairs) = build(root, &Corrections::default());
    let outcomes = settle(root, &rows, &pairs, &db).unwrap();
    let verdicts = rows
        .iter()
        .zip(&outcomes)
        .filter_map(|(row, answer)| {
            let key = match (&row.owner, &row.field) {
                (AmountOwner::Entity { name, .. }, AmountField::Effect { kind, .. })
                    if name == "Adamantine Body" && kind == "CasterLevel" =>
                {
                    kind
                }
                (AmountOwner::Entity { name, .. }, AmountField::Value { kind, .. })
                    if name == "Vibrant Purple Ioun Stone" =>
                {
                    kind
                }
                (AmountOwner::Definition { kind, .. }, _) if kind == "SuperiorFalseLife" => kind,
                _ => return None,
            };
            Some((key.as_str(), *answer))
        })
        .collect::<Vec<_>>();
    assert_eq!(
        verdicts,
        [
            ("CasterLevel", Outcome::Shown),
            ("Power", Outcome::Shown),
            ("SuperiorFalseLife", Outcome::Shown),
            ("ThirdDegreeBurns", Outcome::Unmapped(AmountRefusal::NoNumber)),
            ("SuperiorFalseLife", Outcome::Shown)
        ]
    );
}

#[test]
fn a_definition_is_judged_on_its_remaining_items() {
    let source = fixture::xml_source();
    let root = source.path();
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>",
        "<Buff><Type>SuperiorFalseLife</Type><DisplayText>Superior False Life %v1: Health.</DisplayText>
         <Effect><Type>FalseLife</Type><Bonus>Enhancement</Bonus><AType>Simple</AType><Amount>40</Amount></Effect></Buff>");
    let path = root.join("Items/Gone.item");
    let present = root.join("Items/Present.item");
    for (file, name) in [(&path, "Gone"), (&present, "Present")] {
        std::fs::write(file,format!("<Items><Item><Name>{name}</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Health</Description>
        <Buff><Type>SuperiorFalseLife</Type><Value1>40</Value1></Buff></Item></Items>")).unwrap();
    }
    let rows = amounts::listed(root).unwrap();
    let (_, pairs) = build(root, &Corrections::default());
    let i = rows
        .iter()
        .position(|row| matches!(&row.owner,AmountOwner::Definition{kind,..} if kind=="SuperiorFalseLife"))
        .unwrap();
    for (file, expected) in [(path, Outcome::Shown), (present, Outcome::Unmapped(AmountRefusal::MissingOwner))] {
        std::fs::remove_file(file).unwrap();
        let (db, _) = build(root, &Corrections::default());
        assert_eq!(settle(root, &rows, &pairs, &db).unwrap()[i], expected);
    }
}

fn correction_world() -> tempfile::TempDir {
    let source = tempfile::tempdir().unwrap();
    let root = source.path();
    for file in ["Quests.xml", "Patrons.xml", "ItemClickies.xml"] {
        std::fs::copy(Path::new("tests/fixtures/DataFiles").join(file), root.join(file)).unwrap();
    }
    std::fs::create_dir(root.join("Items")).unwrap();
    std::fs::write(root.join("ItemBuffs.xml"), "<Buffs></Buffs>").unwrap();
    std::fs::write(root.join("SetBonuses.xml"), "<SetBonuses></SetBonuses>").unwrap();
    source
}

#[test]
fn an_untyped_bonus_is_typed_before_its_number_changes() {
    use fixture::new_qualified_correction as at;
    let source = correction_world();
    let root = source.path();
    std::fs::create_dir(root.join("Augments")).unwrap();
    std::fs::write(root.join("Augments/Guard.Augments.xml"),
     "<Augments><Augment><Name>Guard</Name><Description>PRR</Description><MinLevel>1</MinLevel><Type>Blue</Type>
     <Effect><Type>PRR</Type><Bonus>Not Set</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Augment></Augments>").unwrap();
    let changes = at(
        "augment_bonus",
        "Guard",
        "stat='Physical Resistance Rating'\nbonus_type='null'",
        "bonus_type",
        "'null'",
        "'Quality'",
    ) + &at(
        "augment_bonus",
        "Guard",
        "stat='Physical Resistance Rating'\nbonus_type='Quality'",
        "value",
        "19",
        "7",
    );
    let corrections = fixture::corrections_from(&[("guard.toml", &changes)]).unwrap();
    let (db, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected]);
    for correction in &corrections.entries {
        without_record(&db, correction, || {
            assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Unmapped(AmountRefusal::OtherNumber)])
        });
    }
}

fn without_record(db: &Connection, correction: &ddo_etl::corrections::Correction, check: impl FnOnce()) {
    db.execute_batch("SAVEPOINT missing").unwrap();
    assert_eq!(
        db.execute(
            "DELETE FROM corrections WHERE kind=?1 AND name=?2 AND field=?3 AND qualifier=?4",
            rusqlite::params![correction.kind.as_str(), correction.name, correction.field, correction.qualifier()]
        )
        .unwrap(),
        1
    );
    check();
    db.execute_batch("ROLLBACK TO missing; RELEASE missing").unwrap();
}

#[test]
fn a_removal_cannot_explain_a_competing_value_at_the_same_stat_and_type() {
    let source = correction_world();
    let root = source.path();
    insert_before(root.join("SetBonuses.xml"),"</SetBonuses>","<SetBonus><Type>Competing</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>PRR</Type><Bonus>Profane</Bonus><AType>Simple</AType><Amount>17</Amount></Effect>
        <Effect><Type>PRR</Type><Bonus>Profane</Bonus><AType>Simple</AType><Amount>18</Amount></Effect></Buff></SetBonus>");
    let change = fixture::new_qualified_correction(
        "set_tier_bonus",
        "Competing",
        "equipped_count=2\nstat='Physical Resistance Rating'\nbonus_type='Profane'\nbonus_value=17",
        "remove",
        "17",
        "'null'",
    );
    let corrections = fixture::corrections_from(&[("tier.toml", &change)]).unwrap();
    let rows = amounts::listed(root).unwrap();
    let (db, pairs) = build(root, &corrections);
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected, Outcome::Shown]);
    assert_eq!(db.execute("UPDATE set_bonus_tier_effects SET value=99 WHERE value=18", []).unwrap(), 1);
    assert_eq!(
        settle(root, &rows, &pairs, &db).unwrap(),
        [Outcome::Corrected, Outcome::Unmapped(AmountRefusal::OtherNumber)]
    );
}

fn assert_correction_coverage(cases: &Corrections) {
    use ddo_model::enums::CorrectionKind::*;
    for kind in [Item, ItemEffect, Effect, ItemBonus, SetTierBonus, FeatBonus, AugmentBonus, SocketOptionBonus] {
        let inert=match kind {
            Item=>"name accepts_sentience description drop_location icon is_legacy is_minor_artifact item_category item_type material minimum_level race_required slot set_bonus remove",
            ItemEffect=>"add",
            Effect=>"description_template verbose_name_template scale rounding",
            ItemBonus|SetTierBonus=>"scale rounding alias add",
            AugmentBonus=>"alias add dedupe",
            FeatBonus=>"alias add",
            SocketOptionBonus=>"alias",
            _=>unreachable!(),
        };
        let mut covered = inert.split_whitespace().collect::<BTreeSet<_>>();
        for c in &cases.entries {
            if kind == c.kind || (kind.corrects_a_bonus() && c.kind.corrects_a_bonus()) {
                covered.insert(&c.field);
            }
        }
        let declared = ddo_etl::corrections::correctable_fields(kind).iter().map(|f| f.name).collect::<BTreeSet<_>>();
        assert_eq!(covered, declared, "{kind} fields");
    }
}

fn guard_amounts(
    definitions: &[(&str, &str, &str, i64)],
    buffs: &str,
    changes: fixture::CorrectionSet,
) -> (tempfile::TempDir, Connection, OwnerPairs) {
    let source = correction_world();
    let root = source.path();
    for (name, title, kind, number) in definitions {
        insert_before(root.join("ItemBuffs.xml"),"</Buffs>",&format!("<Buff><Type>{name}</Type><DisplayText>{title}</DisplayText><Effect><Type>{kind}</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>{number}</Amount></Effect></Buff>"));
    }
    std::fs::write(root.join("Items/Probe.item"),format!("<Items><Item><Name>Probe</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>{buffs}</Item></Items>")).unwrap();
    let corrections = fixture::corrections_from(&[("guards.toml", &changes)]).unwrap();
    let (db, pairs) = build(root, &corrections);
    (source, db, pairs)
}

#[test]
fn lifeblood_stats_share_the_first_slot_default() {
    let source = correction_world();
    let root = source.path();
    fixture::write_diadem_item(root);
    let change = fixture::new_qualified_correction(
        "item_effect",
        "The Diadem of Rot",
        "effect='Lifeblood of the Undead Prince'",
        "value",
        "'null'",
        "65",
    );
    let corrections = fixture::corrections_from(&[("lifeblood.toml", &change)]).unwrap();
    let (db, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    let outcomes = settle(root, &rows, &pairs, &db).unwrap();
    let lifeblood = rows
        .iter()
        .zip(outcomes)
        .filter_map(|(row, outcome)| {
            matches!(&row.owner, AmountOwner::Definition {kind, ..} if kind == "Lifeblood of the Undead Prince")
                .then_some(outcome)
        })
        .collect::<Vec<_>>();
    assert_eq!(lifeblood, [Outcome::Corrected; 3]);
}

#[test]
fn mapped_bonuses_share_the_first_slot_default() {
    for (kind, effects, upstream) in [
        (
            "Nullification",
            ["<Type>SpellPower</Type><Item>Negative</Item>", "<Type>SpellPower</Type><Item>Poison</Item>"],
            "58",
        ),
        ("FalseLife", ["<Type>FalseLife</Type>", "<Type>Hitpoints</Type>"], "'null'"),
    ] {
        let source = correction_world();
        let root = source.path();
        let members = effects
            .map(|target| {
                format!("<Effect>{target}<Bonus>Equipment</Bonus><AType>Simple</AType><Amount>58</Amount></Effect>")
            })
            .join("");
        std::fs::write(
            root.join("ItemBuffs.xml"),
            format!(
                "<Buffs><Buff><Type>{kind}</Type><DisplayText>{kind} %v1: %b1</DisplayText>{members}</Buff></Buffs>"
            ),
        )
        .unwrap();
        std::fs::write(root.join("Items/Probe.item"), format!("<Items><Item><Name>Probe</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>
            <Buff><Type>{kind}</Type><BonusType>Equipment</BonusType></Buff></Item></Items>")).unwrap();
        let change = fixture::new_qualified_correction(
            "item_effect",
            "Probe",
            &format!("effect='{kind}'"),
            "value",
            upstream,
            "65",
        );
        let corrections = fixture::corrections_from(&[("mapped.toml", &change)]).unwrap();
        let (db, pairs) = build(root, &corrections);
        let rows = amounts::listed(root).unwrap();
        assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected; 2], "{kind}");
    }
}

#[test]
fn only_matching_amounts_share_the_second_slot_default() {
    let source = correction_world();
    let root = source.path();
    std::fs::write(root.join("Items/Probe.item"), "<Items><Item><Name>Probe</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>
        <Buff><Type>Triple</Type><Value1>5</Value1></Buff><Buff><Type>Other</Type><Value1>9</Value1></Buff></Item></Items>").unwrap();
    let shared = Outcome::Unmapped(AmountRefusal::SharedCorrection);
    for third in [9, 7] {
        let mut change =
            fixture::new_qualified_correction("item_effect", "Probe", "effect='Other'", "value", "9", "12");
        if third == 7 {
            change = change
                + &fixture::new_qualified_correction(
                    "item_effect",
                    "Probe",
                    "effect='Triple'",
                    "value2",
                    "'null'",
                    "11",
                );
        }
        let corrections = fixture::corrections_from(&[("slots.toml", &change)]).unwrap();
        std::fs::write(root.join("ItemBuffs.xml"), format!("<Buffs>
            <Buff><Type>Triple</Type><DisplayText>Triple %v1: %v2</DisplayText>
              <Effect><Type>PRR</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>5</Amount></Effect>
              <Effect><Type>MRR</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>7</Amount></Effect>
              <Effect><Type>Doublestrike</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>{third}</Amount></Effect>
            </Buff>
            <Buff><Type>Other</Type><DisplayText>Other %v1</DisplayText>
              <Effect><Type>Doublestrike</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>0</Amount></Effect>
            </Buff></Buffs>")).unwrap();
        let (db, pairs) = build(root, &corrections);
        let rows = amounts::listed(root).unwrap();
        let outcomes = settle(root, &rows, &pairs, &db).unwrap();
        use Outcome::{Corrected, Shown};
        let expected = if third == 9 {
            [Shown, shared, Shown, Shown, shared]
        } else {
            [Shown, Corrected, Shown, Corrected, Corrected]
        };
        assert_eq!(outcomes, expected, "third amount {third}");
        if third == 9 {
            assert_eq!(
                settle(root, std::slice::from_ref(&rows[4]), &pairs, &db).unwrap(),
                [Outcome::Unmapped(AmountRefusal::OtherNumber)]
            );
        }
    }
}

#[test]
fn guard_defaults_follow_and_contest_changes_for_every_nonplain_field() {
    for field in [
        "<Value>v</Value>",
        "<Dice><Number>1</Number><Sides>6</Sides></Dice>",
        "<Damage>Fire</Damage>",
        "<Percent/>",
        "<Rank>1</Rank>",
        "<Cap>3</Cap>",
        "<StackSource>Stance</StackSource>",
        "<DisplayName>Test</DisplayName>",
        "<ApplyAsItemEffect/>",
        "<IsItemSpecific/>",
        "<Rare/>",
        "<UpdateAutomaticEffects/>",
        "<Requirements><RequiresOneOf><Requirement><Type>Stance</Type><Item>Cloth Armor</Item></Requirement></RequiresOneOf></Requirements>",
        "<Requirement><Type>Stance</Type><Item>Cloth Armor</Item></Requirement>"
    ] {
        let source = correction_world();
        let root = source.path();
        let changes = fixture::new_correction("effect", "Doublestrike", "default_value", "9", "2");
        let corrections = fixture::corrections_from(&[("guards.toml", &changes)]).unwrap();
        std::fs::write(root.join("Items/Probe.item"), "<Items><Item><Name>Probe</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Guard</Description>
            <Buff><Type>Alpha</Type><BonusType>Insight</BonusType></Buff><Buff><Type>Beta</Type></Buff></Item></Items>").unwrap();
        let effect = |extra: &str| format!("<Effect><Type>Doublestrike</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>9</Amount>{extra}</Effect>");
        let shared = Outcome::Unmapped(AmountRefusal::SharedCorrection);
        for (other, expected) in [
            (field, [Outcome::Corrected, Outcome::Unmapped(AmountRefusal::OtherNumber)]),
            ("", [shared; 2]),
        ] {
            std::fs::write(root.join("ItemBuffs.xml"), format!("<Buffs>
                <Buff><Type>Alpha</Type><DisplayText>Doublestrike %v1: %b1</DisplayText>{}</Buff>
                <Buff><Type>Beta</Type><DisplayText>Beta</DisplayText><Stance>Guarded</Stance>{}</Buff></Buffs>",effect(field),effect(other))).unwrap();
            let (db, pairs) = build(root, &corrections);
            let rows = amounts::listed(root).unwrap();
            assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), expected, "{field} with {other}");
        }
    }
}

#[test]
fn guard_unused_plain_bonus_cannot_claim_a_number_from_the_map() {
    let (source, db, pairs) = guard_amounts(
        &[("WindFrenzy50", "Wild Frenzy %v1", "PRR", 0), ("ArmorEnchantment", "Armor", "PRR", 50)],
        "<Buff><Type>WindFrenzy50</Type><BonusType>Insight</BonusType></Buff><Buff><Type>ArmorEnchantment</Type><Value1>1</Value1></Buff>",
        fixture::new_qualified_correction("item_effect","Probe","effect='Wild Frenzy'","value","50","2"),
    );
    let rows = amounts::listed(source.path()).unwrap();
    assert_eq!(
        settle(source.path(), &rows, &pairs, &db).unwrap(),
        [Outcome::Shown, Outcome::Unmapped(AmountRefusal::OtherNumber)]
    );
}

#[test]
fn guard_value_slots_use_the_writers_spelling() {
    let (source, db, pairs) = guard_amounts(
        &[("Alpha", "Alpha %v1", "PRR", 0)],
        "<Buff><Type>Alpha</Type><Value01>9</Value01><Value1>9</Value1></Buff>",
        fixture::new_qualified_correction("item_effect", "Probe", "effect='Alpha'", "value", "9", "2"),
    );
    let rows = amounts::listed(source.path()).unwrap();
    assert_eq!(
        settle(source.path(), &rows, &pairs, &db).unwrap(),
        [Outcome::Unmapped(AmountRefusal::BuffValue), Outcome::Corrected]
    );
}

#[test]
fn guard_only_the_last_enhancement_uses_the_correction() {
    let (source, db, pairs) = guard_amounts(
        &[],
        "<Buff><Type>ArmorEnchantment</Type><Value1>9</Value1></Buff><Buff><Type>ArmorEnchantment</Type><Value1>9</Value1></Buff>",
        fixture::new_correction("item","Probe","enhancement_bonus","9","2"),
    );
    let rows = amounts::listed(source.path()).unwrap();
    assert_eq!(
        settle(source.path(), &rows, &pairs, &db).unwrap(),
        [Outcome::Unmapped(AmountRefusal::OtherNumber), Outcome::Corrected]
    );
}

#[test]
fn shown_amounts_and_whole_line_rulings_survive_competition() {
    use fixture::{new_correction as change, new_qualified_correction as at};
    for removed in [false, true] {
        let mut changes = change("effect", "Alpha", "default_value", "9", "2");
        if removed {
            changes = changes + &at("item_effect", "Probe", "effect='Beta'", "remove", "0", "1");
        }
        let third = if removed { "" } else { "<Buff><Type>Gamma</Type></Buff>" };
        let (source, db, pairs) = guard_amounts(
            &[("Alpha", "Alpha %v1", "PRR", 9), ("Beta", "Beta %v1", "PRR", 9), ("Gamma", "Gamma %v1", "PRR", 9)],
            &format!("<Buff><Type>Alpha</Type></Buff><Buff><Type>Beta</Type></Buff>{third}"),
            changes,
        );
        let rows = amounts::listed(source.path()).unwrap();
        if !removed {
            db.execute("UPDATE effects SET default_value=7 WHERE name='Beta'", []).unwrap();
        }
        let results = settle(source.path(), &rows, &pairs, &db).unwrap();
        if removed {
            assert_eq!(results, [Outcome::Unmapped(AmountRefusal::SharedCorrection), Outcome::Corrected]);
        } else {
            assert_eq!(results, [Outcome::Shown; 3]);
        }
    }
}

#[test]
fn two_changed_defaults_need_both_records() {
    use fixture::new_correction as change;
    let (source, db, pairs) = guard_amounts(
        &[("Alpha", "Alpha %v1", "PRR", 9), ("Beta", "Beta %v1", "PRR", 9)],
        "<Buff><Type>Alpha</Type></Buff><Buff><Type>Beta</Type></Buff>",
        change("effect", "Alpha", "default_value", "9", "2") + &change("effect", "Beta", "default_value", "9", "7"),
    );
    let rows = amounts::listed(source.path()).unwrap();
    let outcomes = || settle(source.path(), &rows, &pairs, &db).unwrap();
    assert_eq!(outcomes(), [Outcome::Corrected; 2]);
    db.execute("UPDATE corrections SET from_value='8' WHERE name='Beta'", []).unwrap();
    assert_eq!(outcomes(), [Outcome::Unmapped(AmountRefusal::OtherRecord); 2]);
}

#[test]
fn the_same_buff_can_supply_its_value_and_its_definition_or_appear_twice() {
    for (buffs, field) in [
        ("<Buff><Type>Alpha</Type><Value1>9</Value1></Buff>", "value"),
        ("<Buff><Type>Alpha</Type></Buff><Buff><Type>Alpha</Type></Buff>", "default_value"),
    ] {
        let change = if field == "value" {
            fixture::new_qualified_correction("item_effect", "Probe", "effect='Alpha'", field, "9", "2")
        } else {
            fixture::new_correction("effect", "Alpha", field, "9", "2")
        };
        let (source, db, pairs) = guard_amounts(&[("Alpha", "Alpha %v1", "PRR", 9)], buffs, change);
        let rows = amounts::listed(source.path()).unwrap();
        assert_eq!(rows.len(), if field == "value" { 2 } else { 1 });
        assert_eq!(settle(source.path(), &rows, &pairs, &db).unwrap(), vec![Outcome::Corrected; rows.len()]);
    }
}

#[test]
fn a_lost_amount_contests_the_second_change_in_a_chain() {
    use fixture::new_qualified_correction as at;
    let (source,db,pairs)=guard_amounts(&[("Alpha","Alpha %v1","PRR",0),("ArmorEnchantment","Armor","PRR",2)],
        "<Buff><Type>Alpha</Type><BonusType>Insight</BonusType><Value1>9</Value1></Buff><Buff><Type>ArmorEnchantment</Type><Value1>1</Value1></Buff>",
        at("item_bonus","Probe","stat='Physical Resistance Rating'\nbonus_type='Insight'","value","9","2") + &at("item_effect","Probe","effect='Alpha'","value","2","5"));
    let rows = amounts::listed(source.path()).unwrap();
    let named = Outcome::Unmapped(AmountRefusal::SharedCorrection);
    assert_eq!(settle(source.path(), &rows, &pairs, &db).unwrap(), [named, Outcome::Shown, named]);
}

#[test]
fn text_and_stat_sources_contest_the_same_grant() {
    let (source,db,pairs)=guard_amounts(&[("Alpha","Doublestrike %v1: %b1","OtherGuard",0),("ArmorEnchantment","Armor","Doublestrike",9)],
        "<Buff><Type>Alpha</Type><BonusType>Insight</BonusType><Value1>9</Value1></Buff><Buff><Type>ArmorEnchantment</Type><Value1>1</Value1></Buff>",
        fixture::new_qualified_correction("item_effect","Probe","effect='Doublestrike'","value","9","2"));
    let rows = amounts::listed(source.path()).unwrap();
    let named = Outcome::Unmapped(AmountRefusal::SharedCorrection);
    assert_eq!(settle(source.path(), &rows, &pairs, &db).unwrap(), [named, Outcome::Shown, named]);
}

#[test]
fn a_shared_choice_counts_its_effect_once() {
    let source = fixture::xml_source();
    let root = source.path();
    fixture::write_spyglass_options(root);
    let item = std::fs::read_to_string(root.join("Items/SpyglassOptions.item")).unwrap();
    std::fs::write(
        root.join("Items/Z.item"),
        item.replace("Epic Treasure Hunter's Spyglass (legacy) (level 20)", "Z Extra Spyglass"),
    )
    .unwrap();
    let changes =
        fixture::spyglass_option_correction("value", 20.into(), ddo_etl::corrections::CorrectionValue::Integer(27));
    let corrections = fixture::corrections_from(&[("choice.toml", &changes)]).unwrap();
    let (db, pairs) = build_with(root, &corrections, fixture::grouping_cases(), Connection::open_in_memory().unwrap());
    let rows = amounts::listed(root).unwrap();
    let results=rows.iter().zip(settle(root,&rows,&pairs,&db).unwrap()).filter_map(|(r,o)|matches!(&r.owner,AmountOwner::Entity{position:XmlOwner::Option(..),name,..} if name=="Spot +20, Search +20, Insightful Intelligence +2" && r.amount=="20").then_some(o)).collect::<Vec<_>>();
    assert_eq!(results, [Outcome::Corrected; 2]);
}

#[test]
fn a_tier_correction_changes_both_matching_elements() {
    let source = correction_world();
    let root = source.path();
    let tier="<Buff><EquippedCount>2</EquippedCount><Effect><Type>PRR</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>9</Amount></Effect></Buff>";
    insert_before(
        root.join("SetBonuses.xml"),
        "</SetBonuses>",
        &format!("<SetBonus><Type>Pair</Type>{tier}{tier}</SetBonus>"),
    );
    let changes = fixture::new_qualified_correction(
        "set_tier_bonus",
        "Pair",
        "equipped_count=2\nstat='Physical Resistance Rating'\nbonus_type='Insight'",
        "value",
        "9",
        "2",
    );
    let corrections = fixture::corrections_from(&[("tiers.toml", &changes)]).unwrap();
    let (db, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    assert_eq!(settle(root, &rows, &pairs, &db).unwrap(), [Outcome::Corrected; 2]);
}

#[test]
fn a_lost_tier_element_contests_the_corrected_member_of_another() {
    let source = correction_world();
    let root = source.path();
    let tier = |other: &str| {
        format!("<Buff><EquippedCount>2</EquippedCount><Effect><Type>Doublestrike</Type>{other}<Bonus>Profane</Bonus><AType>Simple</AType><Amount>17</Amount></Effect></Buff>")
    };
    insert_before(
        root.join("SetBonuses.xml"),
        "</SetBonuses>",
        &format!("<SetBonus><Type>Pair</Type>{}{}</SetBonus>", tier("<Type>Doubleshot</Type>"), tier("")),
    );
    let changes = fixture::new_qualified_correction(
        "set_tier_bonus",
        "Pair",
        "equipped_count=2\nstat='Doublestrike and Doubleshot'\nbonus_type='Profane'",
        "value",
        "17",
        "27",
    );
    let corrections = fixture::corrections_from(&[("tiers.toml", &changes)]).unwrap();
    let (db, pairs) = build(root, &corrections);
    let rows = amounts::listed(root).unwrap();
    let verdicts = || settle(root, &rows, &pairs, &db).unwrap();
    assert_eq!(verdicts(), [Outcome::Shown, Outcome::Corrected, Outcome::Shown]);
    assert_eq!(db.execute("DELETE FROM set_bonus_tier_effects WHERE effect_id=(SELECT id FROM effects WHERE name='Doublestrike') AND value=17", []).unwrap(), 1);
    let disputed = Outcome::Unmapped(AmountRefusal::SharedCorrection);
    assert_eq!(verdicts(), [disputed, Outcome::Corrected, disputed]);
}

#[test]
fn notes_require_each_correction_and_its_finished_line() {
    use fixture::{new_correction as change, new_qualified_correction as at};
    let source = correction_world();
    let root = source.path();
    let mut definitions = String::new();
    let mut items = String::from("<Items>");
    for (name, title, first, second, values) in [
        ("Twin", "Twin %v1: %v2 %b1", 0, 0, "<Value1>3</Value1><Value2>4</Value2>"),
        ("Lost", "Lost %v1", 0, 0, "<Value1>5</Value1>"),
        ("Replaced", "Replaced %v1", 0, 0, "<Value1>6</Value1>"),
        ("Fallback", "Fallback %v1", 9, 0, ""),
        ("Steady", "Steady", 10, 11, ""),
        ("Fixed", "Fixed", 12, 13, ""),
        ("WeaponEnchantment", "Enchantment", 0, 0, "<Value1>14</Value1>"),
    ] {
        definitions.push_str(&format!(
            "<Buff><Type>{name}</Type><DisplayText>{title}</DisplayText>
          <Effect><Type>PRR</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>{first}</Amount></Effect>"
        ));
        if second != 0 || name == "Twin" {
            definitions.push_str(&format!(
                "<Effect><Type>MRR</Type><Bonus>Insight</Bonus><AType>Simple</AType><Amount>{second}</Amount></Effect>"
            ));
        }
        definitions.push_str("</Buff>");
        items.push_str(&format!("<Item><Name>{name} Probe</Name><Description>Guard</Description><EquipmentSlot><Trinket/></EquipmentSlot><MinLevel>1</MinLevel><Buff><Type>{name}</Type><BonusType>Insight</BonusType>{values}</Buff></Item>"));
    }
    items.push_str("<Item><Name>Together</Name><Description>Chance</Description><EquipmentSlot><Trinket/></EquipmentSlot><MinLevel>1</MinLevel>");
    for name in ["Doublestrike", "Doubleshot"] {
        definitions.push_str(&format!("<Buff><Type>{name}</Type><DisplayText>{name} %v1</DisplayText><Effect><Type>{name}</Type><Bonus>Profane</Bonus><AType>Simple</AType><Amount>0</Amount></Effect></Buff>"));
        items.push_str(&format!("<Buff><Type>{name}</Type><BonusType>Profane</BonusType><Value1>18</Value1></Buff>"));
    }
    items.push_str("</Item></Items>");
    std::fs::write(root.join("Items/Probe.item"), items).unwrap();
    insert_before(root.join("ItemBuffs.xml"), "</Buffs>", &definitions);
    insert_before(root.join("SetBonuses.xml"),"</SetBonuses>","<SetBonus><Type>Changing</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>SpellLore</Type><Bonus>Exceptional</Bonus><AType>Simple</AType><Amount>15</Amount><Item>Acid</Item></Effect>
        <Effect><Type>AbilityBonus</Type><Bonus>Quality</Bonus><Item>Dexterity</Item><AType>Simple</AType><Amount>16</Amount></Effect>
        <Effect><Type>Doublestrike</Type><Type>Doubleshot</Type><Bonus>Profane</Bonus><AType>Simple</AType><Amount>17</Amount></Effect>
        </Buff></SetBonus>");
    let tier = |stat: &str, bonus: &str, field: &str, from: &str, to: &str| {
        at(
            "set_tier_bonus",
            "Changing",
            &format!("equipped_count=2\nstat='{stat}'\nbonus_type='{bonus}'"),
            field,
            from,
            to,
        )
    };
    let prr = "stat='Physical Resistance Rating'";
    let mrr = "stat='Magical Resistance Rating'";
    let changes = at("item_effect", "Twin Probe", "effect='Twin'", "bonus_type", "'Insight'", "'Quality'")
        + &at("item_effect", "Twin Probe", "effect='Twin'", "value", "3", "7")
        + &at("item_effect", "Twin Probe", "effect='Twin'", "value2", "4", "8")
        + &at("item_effect", "Lost Probe", "effect='Lost'", "remove", "0", "1")
        + &at("item_effect", "Replaced Probe", "effect='Dexterity'", "effect", "'Replaced'", "'Dexterity'")
        + &change("effect", "Fallback", "default_value", "9", "2")
        + &change("effect", "Fallback", "name", "'Fallback'", "'Retitled'")
        + &at(
            "item_bonus",
            "Together",
            "stat='Doublestrike, Doubleshot'\nbonus_type='Profane'",
            "lines",
            "[['Doublestrike'], ['Doubleshot']]",
            "'Doublestrike and Doubleshot'",
        )
        + &at("item_effect", "Together", "effect='Doublestrike and Doubleshot'", "value", "18", "29")
        + &at("effect", "Steady", prr, "constant", "10", "20")
        + &at("effect", "Steady", mrr, "remove", "11", "'null'")
        + &at("effect", "Fixed", prr, "bonus_type", "'Insight'", "'Quality'")
        + &at("effect", "Fixed", mrr, "constant", "13", "22")
        + &change("item", "WeaponEnchantment Probe", "enhancement_bonus", "14", "24")
        + &tier("Acid Spell Lore", "Exceptional", "bonus_type", "'Exceptional'", "'Artifact'")
        + &tier("Acid Spell Lore", "Artifact", "value", "15", "6")
        + &tier("Dexterity", "Quality", "remove", "16", "'null'")
        + &tier(
            "Doublestrike, Doubleshot",
            "Profane",
            "lines",
            "[['Doublestrike','Doubleshot']]",
            "['Doublestrike','Doubleshot']",
        )
        + &tier("Doublestrike", "Profane", "value", "17", "27")
        + &tier("Doubleshot", "Profane", "value", "17", "28");
    let corrections = fixture::corrections_from(&[("probe.toml", &changes)]).unwrap();
    assert_correction_coverage(&corrections);
    let rows = amounts::listed(root).unwrap();
    let (before, _) = build(root, &Corrections::default());
    let (db, pairs) = build(root, &corrections);
    let verdicts = |db: &Connection| settle(root, &rows, &pairs, db).unwrap();
    let shown = verdicts(&before);
    let corrected = verdicts(&db);
    for correction in &corrections.entries {
        let field = correction.field.as_str();
        let affected: &[&str] = match (correction.name.as_str(), field, correction.stat.as_deref()) {
            ("Twin Probe", "bonus_type", _) => &["3", "4"],
            ("Twin Probe", "value", _) => &["3"],
            ("Twin Probe", "value2", _) => &["4"],
            ("Lost Probe", ..) => &["5"],
            ("Replaced Probe", ..) => &["6"],
            ("Fallback", "default_value", _) => &["9"],
            ("Fallback", "name", _) => &[],
            ("Together", ..) => &["18"],
            ("Steady", "constant", _) => &["10"],
            ("Steady", "remove", _) => &["11"],
            ("Fixed", "bonus_type", _) => &["12"],
            ("Fixed", "constant", _) => &["13"],
            ("WeaponEnchantment Probe", ..) => &["14"],
            ("Changing", _, Some("Acid Spell Lore")) => &["15"],
            ("Changing", _, Some("Dexterity")) => &["16"],
            ("Changing", "lines", _) => &["17"],
            ("Changing", "value", Some("Doublestrike")) => &["Doublestrike"],
            ("Changing", "value", Some("Doubleshot")) => &["Doubleshot"],
            _ => panic!("{correction:?}"),
        };
        for change in ["from_value='917'", "to_value='918'", "to_value=from_value"] {
            db.execute_batch("SAVEPOINT edited").unwrap();
            assert_eq!(
                db.execute(
                    &format!("UPDATE corrections SET {change} WHERE kind=?1 AND name=?2 AND field=?3 AND qualifier=?4"),
                    rusqlite::params![correction.kind.as_str(), correction.name, field, correction.qualifier()]
                )
                .unwrap(),
                1
            );
            for (row, outcome) in rows.iter().zip(verdicts(&db)) {
                let target = match &row.field {
                    AmountField::Effect { kind, .. } => kind.as_str(),
                    _ => "",
                };
                let expected = if affected.contains(&row.amount.as_str()) || affected.contains(&target) {
                    Outcome::Unmapped(AmountRefusal::OtherRecord)
                } else {
                    Outcome::Corrected
                };
                assert_eq!(outcome, expected, "{change} {} {} {target}", correction.label(), row.amount);
            }
            db.execute_batch("ROLLBACK TO edited; RELEASE edited").unwrap();
        }
        without_record(&db, correction, || {
            for (row, outcome) in rows.iter().zip(verdicts(&db)) {
                let target = match &row.field {
                    AmountField::Effect { kind, .. } => kind.as_str(),
                    _ => "",
                };
                if affected.contains(&row.amount.as_str()) || affected.contains(&target) {
                    assert!(
                        matches!(outcome, Outcome::Unmapped(_)),
                        "without {}: {} {target} was {outcome:?}",
                        correction.label(),
                        row.amount
                    );
                } else {
                    assert_eq!(
                        outcome,
                        Outcome::Corrected,
                        "unrelated correction {} affected {row:?}",
                        correction.label()
                    );
                }
            }
        });
    }
    db.execute_batch(r#"UPDATE corrections SET from_value='[["Doubleshot"],["Doublestrike"]]' WHERE name='Together' AND field='lines';
    UPDATE corrections SET from_value='[["Doubleshot","Doublestrike"]]', to_value='["Doublestrike","Doubleshot"]' WHERE name='Changing' AND field='lines';"#).unwrap();
    assert_eq!(verdicts(&db), corrected);
    db.execute_batch(
        "UPDATE item_effects SET value=91 WHERE value IS NOT NULL;
      UPDATE item_effects SET value2=92 WHERE value2 IS NOT NULL;
      DELETE FROM item_effects WHERE effect_id=(SELECT id FROM effects WHERE name='Dexterity');
      UPDATE effects SET default_value=93 WHERE name='Retitled';
      UPDATE effect_bonuses SET constant=94 WHERE constant IS NOT NULL;
      UPDATE items SET enhancement_bonus=95 WHERE enhancement_bonus IS NOT NULL;
      UPDATE set_bonus_tier_effects SET value=96 WHERE value IS NOT NULL;",
    )
    .unwrap();
    let third = verdicts(&db);
    assert_eq!(rows.len(), 16);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(shown[i], Outcome::Shown, "before {row:?}");
        assert_eq!(corrected[i], Outcome::Corrected, "after {row:?}");
        match row.amount.as_str() {
            "5" | "11" | "16" => assert_eq!(third[i], Outcome::Corrected, "removed {row:?}"),
            _ => assert!(matches!(third[i], Outcome::Unmapped(_)), "third {row:?}"),
        }
    }
}

fn check_authored_corrections() {
    let source = correction_world();
    let root = source.path();
    insert_before(root.join("SetBonuses.xml"),"</SetBonuses>",
        "<SetBonus><Type>Mountainskin</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>SpellLore</Type><Bonus>Exceptional</Bonus><AType>Simple</AType><Amount>15</Amount><Item>Acid</Item></Effect>
        <Effect><Type>SpellLore</Type><Bonus>Quality</Bonus><AType>Simple</AType><Amount>15</Amount><Item>Acid</Item></Effect>
        </Buff></SetBonus>
        <SetBonus><Type>Shaman's Fury</Type><Buff><EquippedCount>2</EquippedCount>
        <Effect><Type>SpellPower</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>55</Amount><Item>Acid</Item><Item>Cold</Item><Item>Electric</Item><Item>Fire</Item></Effect>
        </Buff></SetBonus>");
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>",
        "<Buff><Type>Purifying Flame Lore</Type><DisplayText>%b1 Purifying Flame Lore %v1: Critical hits</DisplayText>
        <Effect><Type>SpellLore</Type><Bonus>Not Set</Bonus><AType>Simple</AType><Amount>0</Amount>
        <Item>Fire</Item><Item>Light/Alignment</Item><Item>Chaos</Item><Item>Evil</Item><Item>Good</Item><Item>Lawful</Item></Effect></Buff>");
    let mut xml = String::from("<Items>");
    for (name, value) in
        [("Legendary Luminous Truth", 21), ("Staff of the Summer Solstice", 22), ("Page Regalia: Divinity's Hand", 23)]
    {
        xml.push_str(&format!("<Item><Name>{name}</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Lore</Description>
        <Buff><Type>Purifying Flame Lore</Type><BonusType>Equipment</BonusType><Value1>{value}</Value1></Buff></Item>"));
    }
    xml.push_str("</Items>");
    std::fs::write(root.join("Items/Lore.item"), xml).unwrap();
    let rows = amounts::listed(root).unwrap();
    let db = fixture::authored_database::read_only_authored_database();
    let mut corrections = Corrections::from_database(&db).unwrap();
    corrections.entries.retain(|c| {
        matches!(c.name.as_str(), "Mountainskin" | "Shaman's Fury")
            && c.kind.as_str() == "set_tier_bonus"
            && c.equipped_count == Some(2)
            && matches!(c.stat.as_deref(), Some("Acid Spell Lore" | "Elemental Resonance"))
            || c.name == "Purifying Flame Lore" && c.field == "remove"
    });
    let groups = ddo_etl::groupings::Groupings::from_database(&db).unwrap();
    let (_, pairs) = build_with(root, &corrections, &groups, Connection::open_in_memory().unwrap());
    let outcomes = settle(root, &rows, &pairs, &db).unwrap();
    assert_eq!(rows.len(), outcomes.len());
    let mut expected = Vec::new();
    for row in &rows {
        let AmountOwner::Entity { position, .. } = &row.owner else { panic!("unexpected owner {row:?}") };
        match (pairs.get(position), &row.field) {
            (Some(OwnerOutcome::Written(OwnerKey::Tier(slug, count))), AmountField::Effect { effect, .. }) => {
                let target = match slug.as_str() {
                    "mountainskin" => "Acid Spell Lore",
                    "shamans-fury" => "Elemental Resonance",
                    _ => panic!("unexpected set {slug}"),
                };
                let translated = db
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM set_bonuses s JOIN corrections t ON t.name=s.name
             JOIN corrections v ON v.name=s.name AND v.kind=t.kind
             WHERE s.slug=?1 AND t.kind='set_tier_bonus' AND t.field='bonus_type' AND v.field='value'
             AND t.qualifier='equipped_count '||?2||', '||?3||' / '||?4
             AND json_extract(t.from_value,'$')=?4 AND t.to_value!=t.from_value
             AND v.qualifier='equipped_count '||?2||', '||?3||' / '||json_extract(t.to_value,'$')
             AND v.from_value=?5 AND v.from_value!=v.to_value
             AND (SELECT COUNT(DISTINCT stat.name) FROM set_bonus_tiers tier JOIN owner_bonuses b
               ON b.owner_kind='set_bonus_tier' AND b.owner_id=tier.id
               JOIN effects stat ON stat.id=b.stat_id JOIN bonus_types bt ON bt.id=b.bonus_type_id
               WHERE tier.set_id=s.id AND tier.equipped_count=?2 AND b.amount=json_extract(v.to_value,'$')
               AND bt.name=json_extract(t.to_value,'$') AND ((?3='Acid Spell Lore' AND stat.name=?3)
               OR (?3='Elemental Resonance' AND stat.name IN ('Acid Spell Power','Cold Spell Power','Electric Spell Power','Fire Spell Power'))))
               =CASE WHEN ?3='Acid Spell Lore' THEN 1 ELSE 4 END)",
                        rusqlite::params![slug, count, target, effect.bonus, row.amount],
                        |r| r.get::<_, bool>(0),
                    )
                    .unwrap();
                assert_eq!(translated, effect.bonus.as_deref() != Some("Quality"));
                expected.push(if translated {
                    Outcome::Corrected
                } else {
                    Outcome::Unmapped(AmountRefusal::OtherNumber)
                });
            }
            (Some(OwnerOutcome::Written(OwnerKey::Item(slug))), AmountField::Value { kind, .. }) => {
                let mut query = db.prepare(
            "WITH line AS (SELECT i.id,e.name,e.id AS effect_id,l.value,t.id AS bonus FROM item_effects l
             JOIN items i ON i.id=l.item_id JOIN effects e ON e.id=l.effect_id JOIN bonus_types t ON t.id=l.bonus_type_id
             WHERE i.slug=?1 AND e.name=?2 AND l.value=?3 AND t.name='Equipment')
             SELECT s.name,0 FROM line JOIN owner_bonuses b ON b.owner_kind='item' AND b.owner_id=line.id
             JOIN effects s ON s.id=b.stat_id WHERE b.amount=line.value AND b.bonus_type_id=line.bonus AND b.via_effect_id=line.effect_id
             UNION ALL SELECT json_extract(c.from_value,'$.target'),1 FROM line JOIN corrections c ON c.name=line.name
             WHERE c.kind='effect' AND c.field='remove' AND json_extract(c.from_value,'$.amount_from')=1 ORDER BY 1").unwrap();
                let stats = query
                    .query_map(rusqlite::params![slug, kind, row.amount.parse::<i64>().unwrap()], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
                    })
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap();
                assert_eq!(
                    stats,
                    [("Chaos", true), ("Evil", true), ("Fire", false), ("Good", true), ("Law", true), ("Light", false)]
                        .map(|(name, removed)| (format!("{name} Spell Lore"), removed))
                );
                expected.push(Outcome::Corrected);
            }
            _ => panic!("unexpected amount {row:?}"),
        }
    }
    assert_eq!(
        expected,
        [
            Outcome::Corrected,
            Outcome::Unmapped(AmountRefusal::OtherNumber),
            Outcome::Corrected,
            Outcome::Corrected,
            Outcome::Corrected,
            Outcome::Corrected
        ]
    );
    assert_eq!(outcomes, expected);
    let source = correction_world();
    let root = source.path();
    let buffs = include_str!("fixtures/DataFiles/ItemBuffs.xml");
    for kind in ["Sneak Attack", "Command"] {
        let definition =
            buffs.split("<Buff>").find(|s| s.trim_start().starts_with(&format!("<Type>{kind}</Type>"))).unwrap();
        insert_before(
            root.join("ItemBuffs.xml"),
            "</Buffs>",
            &format!("<Buff>{}", definition.split_once("</Buff>").unwrap().0.to_owned() + "</Buff>"),
        );
    }
    insert_before(
        root.join("ItemBuffs.xml"),
        "</Buffs>",
        "<Buff><Type>SpellLoreNumeral</Type><DisplayText>Spell Lore %i1: %v1% Spell Lore</DisplayText></Buff>",
    );
    let mut items = String::new();
    for (name, buff) in [
        (
            "Epic Brawling Gloves (level 20)",
            "<Type>Sneak Attack</Type><BonusType>Enhancement</BonusType><Value1>4</Value1><Value2>6</Value2>",
        ),
        (
            "Epic Ornamented Dagger (level 24)",
            "<Type>SpellLoreNumeral</Type><Item>VII</Item><BonusType>Equipment</BonusType><Value1>7</Value1>",
        ),
        ("Ring of Power", "<Type>Command</Type><BonusType>Insightful</BonusType><Value1>2</Value1><Value2>-6</Value2>"),
    ] {
        items.push_str(&format!("<Item><Name>{name}</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Power</Description><Buff>{buff}</Buff></Item>"));
    }
    std::fs::write(root.join("Items/Power.item"), format!("<Items>{items}</Items>")).unwrap();
    std::fs::create_dir(root.join("Augments")).unwrap();
    std::fs::write(root.join("Augments/Ruby.Augments.xml"),"<Augments><Augment><Name>Ruby of Light/Alignment Spell Power</Name><Type>Red</Type><Description>Radiance</Description><Effect><Type>SpellPower</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>138</Amount><Item>Light/Alignment</Item><Item>Chaos</Item><Item>Evil</Item><Item>Good</Item><Item>Lawful</Item></Effect></Augment></Augments>").unwrap();
    std::fs::write(root.join("Feats.xml"),"<Feats><Feat><Name>Wild Shape: Blighted Wolf</Name><Description>Speed</Description><Acquire>Train</Acquire><Group>Wild Shape</Group><Icon>WildShapeBlightedWolf</Icon><Effect><Type>Weapon_Alacrity</Type><Bonus>Combat Style</Bonus><AType>Simple</AType><Amount>20</Amount><Item>All</Item></Effect></Feat></Feats>").unwrap();
    let mut corrections = Corrections::from_database(&db).unwrap();
    corrections.entries.retain(|c| match c.name.as_str() {
        "Epic Brawling Gloves (level 20)" | "Epic Ornamented Dagger (level 24)" => {
            c.kind.as_str() == "item_effect" && matches!(c.effect.as_deref(), Some("Deception" | "Spell Lore"))
        }
        "Ring of Power" => c.effect.as_deref() == Some("Command"),
        "Ruby of Light/Alignment Spell Power" | "Wild Shape: Blighted Wolf" => c.field == "value",
        _ => false,
    });
    let (_, pairs) = build_with(root, &corrections, &groups, Connection::open_in_memory().unwrap());
    let rows = amounts::listed(root).unwrap();
    assert_eq!(rows.len(), 7);
    for (row, result) in rows.iter().zip(settle(root, &rows, &pairs, &db).unwrap()) {
        assert_eq!(result, if row.amount == "-6" { Outcome::Shown } else { Outcome::Corrected }, "{row:?}");
    }
}

#[test]
fn verdicts_require_the_number_type_and_each_definition_target() {
    let source = fixture::xml_source();
    let root = source.path();
    insert_before(
        root.join("Feats.xml"),
        "</Feat>",
        "<Effect><Type>PRR</Type><AType>Simple</AType><Bonus>Feat</Bonus><Amount>19</Amount></Effect>",
    );
    insert_before(root.join("Augments/Named.Augments.xml"),"</Augments>","<Augment><Name>Crystallized Drop of Tea</Name><Description>Empower</Description><Type>Blue</Type><MinLevel>28</MinLevel>
        <Effect><Type>MetamagicCostEmpower</Type><AType>Stacks</AType><Bonus>Enhancement</Bonus><Amount>-4</Amount></Effect></Augment>");
    insert_before(
        root.join("ItemBuffs.xml"),
        "<Type>ArmorEnchantment</Type>",
        "<Effect><Type>PRR</Type><Type>MRR</Type><AType>Simple</AType><Bonus>Feat</Bonus><Amount>21</Amount></Effect>",
    );
    insert_before(root.join("ItemBuffs.xml"),"</Buffs>","<Buff><Type>Two Resists</Type><DisplayText>Two Resists %v1</DisplayText>
        <Effect><Type>PRR</Type><Type>MRR</Type><AType>Simple</AType><Bonus>Equipment</Bonus><Amount>25</Amount></Effect></Buff>");
    insert_before(
        root.join("Items/Acid Rune Arm.item"),
        "</Item>\n</Items>",
        "<Buff><Type>Two Resists</Type><Value1>15</Value1></Buff>",
    );
    let rows = amounts::listed(root).unwrap();
    let (_, pairs) = build(root, &Corrections::default());
    let authored = fixture::database(|root| {
        std::fs::write(
            root.join("effects/seven.toml"),
            r#"name = "Seven"
verbose_name_template = "Seven"
[[bonus]]
amount_from = 0
bonus_type = "Feat"
constant = 7
rounding = "down"
scale = 1.0
target = "Physical Resistance Rating"
"#,
        )
        .unwrap();
        insert_before(
            root.join("characters/feats/standard.toml"),
            "[[row.effect]]",
            "[[row.effect]]\neffect='Seven'\n",
        );
        fixture::append_to_file(
            root.join("packs/general/gear/acid-rune-arm.toml"),
            "[[effect]]\nname='Physical Resistance Rating'\nbonus_type='Equipment'\nvalue=15",
        );
    });
    let outcomes = settle(root, &rows, &pairs, &authored).unwrap();
    let definition = |name: &str| {
        rows.iter()
            .zip(&outcomes)
            .filter_map(|(row, answer)| match &row.owner {
                AmountOwner::Definition { kind, .. } if kind == name => Some(*answer),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(definition("Two Resists"), [Outcome::Shown, Outcome::Unmapped(AmountRefusal::NoLine)]);
    assert_eq!(definition("ArmorEnchantment"), [Outcome::Unmapped(AmountRefusal::NoLine); 2]);
    let prr = rows
        .iter()
        .position(|r| r.amount == "19" && matches!(&r.owner,AmountOwner::Entity{name,..} if name=="Adamantine Body"))
        .unwrap();
    assert_eq!(outcomes[prr], Outcome::Unmapped(AmountRefusal::OtherNumber));
    let tea = rows
        .iter()
        .position(|r| matches!(&r.owner,AmountOwner::Entity{name,..} if name=="Crystallized Drop of Tea"))
        .unwrap();
    let db = fixture::authored_database::read_only_authored_database();
    assert_eq!(settle(root, &rows[tea..=tea], &pairs, &db).unwrap(), [Outcome::Unmapped(AmountRefusal::OtherType)]);
}
