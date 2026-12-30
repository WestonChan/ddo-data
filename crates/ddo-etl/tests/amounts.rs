mod fixture;
use ddo_etl::build::{build_database, XmlOwner};
use ddo_etl::corrections::Corrections;
use ddo_etl::import_ddobuilder::amounts;
use ddo_etl::import_ddobuilder::amounts::{settle, AmountField, AmountOwner, Outcome};
use ddo_etl::import_ddobuilder::OwnerKey;
use ddo_etl::import_ddobuilder::{OwnerOutcome, OwnerPairs};
use ddo_etl::map::buff::{AmountFrom, BuffResolver, ResolvedBuff};
use ddo_etl::map::effect::{normalize_option_targets, EffectResolver, LineTarget};
use ddo_etl::map::effect_map::{EffectTargetQualifiers, EFFECT_MAP};
use ddo_etl::xml::{classes, item_buffs, spells};
use ddo_etl::AmountRefusal;
use ddo_model::enums::{BonusType, EffectOwner};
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
                    let nonzero =
                        || element.text.split_whitespace().any(|number| number.parse::<f64>().unwrap() != 0.0);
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
        <Effect><Type>PRR</Type><Amount>0 0</Amount></Effect></Item></Items>",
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
    let mut db = Connection::open_in_memory().unwrap();
    let report = build_database(
        fixture::groupings(),
        root,
        &Default::default(),
        corrections,
        &mut db,
        &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
    )
    .unwrap();
    assert!(report.stale_corrections.is_empty(), "{:?}", report.stale_corrections);
    let pairs = OwnerPairs::from_build(&db, report.owner_ids, report.removals).unwrap();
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
        "<Buff><Type>OtherDex</Type><DisplayText>Other Dexterity %v1</DisplayText><Effect><Type>AbilityBonus</Type><Bonus>Quality</Bonus><Item>Dexterity</Item><AType>Simple</AType><Amount>0</Amount></Effect></Buff>");
    let path = root.join("Items/ShipKickers.item");
    insert_before(
        &path,
        "</Item>\n</Items>",
        "<Buff><Type>OtherDex</Type><Value1>19</Value1><BonusType>Quality</BonusType></Buff>",
    );
    let (_, pairs) = build(root, &Corrections::default());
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
    let rows = amounts::listed(root).unwrap();
    let row = rows.iter().find(|row| row.path.ends_with("ShipKickers.item") && row.amount == "9").unwrap();
    answers.push(settle(root, std::slice::from_ref(row), &pairs, &db).unwrap()[0]);
    assert_eq!(
        answers,
        [
            Outcome::Corrected,
            Outcome::Corrected,
            Outcome::Unmapped(AmountRefusal::NoLine),
            Outcome::Unmapped(AmountRefusal::OtherNumber)
        ]
    );
}

#[test]
fn only_a_replacement_that_changed_the_effect_settles_its_number() {
    let source = fixture::xml_source();
    let root = source.path();
    let rows = amounts::listed(root).unwrap();
    let (_, pairs) = build(root, &Corrections::default());
    let row = rows
        .iter()
        .find(|row| {
            row.path.ends_with("ShipKickers.item")
                && matches!(&row.field,AmountField::Value{kind,slot,..} if kind=="Riposte" && slot=="2")
        })
        .unwrap();
    for (destination, changed) in [("Riposte", false), ("Riposte IX", true)] {
        let db = fixture::database(|data_root| {
            let path = data_root.join("packs/unsourced/gear/ship-kickers.toml");
            if changed {
                let text = std::fs::read_to_string(&path)
                    .unwrap()
                    .replace("name = \"Riposte\"\nbonus_type = \"Insight\"\nvalue = 3", "name = \"Riposte IX\"");
                std::fs::write(&path, text).unwrap();
            }
            fixture::append_to_file(
                path,
                format!(
                    r#"
[[ddobuilder_correction]]
kind = "item_effect"
field = "effect"
qualifier = "{destination}"
upstream = "Riposte"
reason = "Check the effect on this item."
url = "https://ddowiki.com/page/Item:Ship_Kickers"
read = "2026-11-29"
"#
                ),
            );
        });
        if !changed {
            assert!(Corrections::from_database(&db).unwrap_err().to_string().contains("to equals from"));
        }
        let verdict = settle(root, std::slice::from_ref(row), &pairs, &db).unwrap()[0];
        if changed {
            assert_eq!(verdict, Outcome::Corrected);
        } else {
            assert!(matches!(verdict, Outcome::Unmapped(_)), "{verdict:?}");
        }
    }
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

struct GrantCheck<'a> {
    db: &'a Connection,
    buffs: BuffResolver,
    effects: EffectResolver,
    pairs: &'a OwnerPairs,
}

impl GrantCheck<'_> {
    fn grants(
        &self,
        row: &amounts::ListedAmount,
        position: &XmlOwner,
        usage: Option<&ddo_etl::xml::items::Buff>,
    ) -> bool {
        let Some(OwnerOutcome::Written(key)) = self.pairs.get(position) else { return false };
        let (kind, id) = database_owner(self.db, key);
        let numbers = row.amount.split_whitespace().map(|n| n.parse::<f64>().unwrap()).collect::<Vec<_>>();
        if !numbers
            .iter()
            .all(|n| *n == numbers[0] && n.fract() == 0. && *n >= i64::MIN as f64 && *n < -(i64::MIN as f64))
        {
            return false;
        }
        let value = numbers[0] as i64;
        let stat = |name: &str, bonus: Option<BonusType>, amount: i64| {
            self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM owner_bonuses b JOIN effects e ON b.stat_id=e.id LEFT JOIN bonus_types t ON t.id=b.bonus_type_id WHERE b.owner_kind=?1 AND b.owner_id=?2 AND e.name=?3 AND b.amount=?4 AND (?5 IS NULL OR t.name=?5))",
            rusqlite::params![kind.as_str(),id,name,amount,bonus.map(BonusType::name)],|r|r.get::<_,bool>(0)).unwrap()
        };
        let named = |name: &str, slot: usize, bonus: Option<BonusType>, amount: i64| {
            let (links, column) = kind.table();
            self.db.query_row(&format!("SELECT EXISTS(SELECT 1 FROM {links} l JOIN effects e ON e.id=l.effect_id LEFT JOIN bonus_types bt ON bt.id=l.bonus_type_id
            WHERE l.{column}=?1 AND e.name=?2 AND
            (?3 IS NULL OR bt.name=?3 OR (bt.name IS NULL AND (
              NOT EXISTS(SELECT 1 FROM effect_bonuses b WHERE b.effect_id=e.id AND b.bonus_type_id IS NOT NULL)
              OR EXISTS(SELECT 1 FROM effect_bonuses b JOIN bonus_types t ON t.id=b.bonus_type_id WHERE b.effect_id=e.id AND t.name=?3
                 AND (b.constant=?5 OR b.amount_from=?4)))))
            AND (CASE ?4 WHEN 1 THEN coalesce(l.value,e.default_value) WHEN 2 THEN coalesce(l.value2,e.default_value2) END=?5
            OR EXISTS(SELECT 1 FROM effect_bonuses eb WHERE eb.effect_id=e.id AND eb.amount_from=0 AND eb.constant=?5)))"),
            rusqlite::params![id,name,bonus.map(BonusType::name),slot as i64,amount],|r|r.get::<_,bool>(0)).unwrap()
        };
        match &row.field {
            AmountField::Value { buff, slot, .. } => {
                let Ok(bonus) = self.buffs.link_bonus_type(buff) else { return false };
                let index = slot.parse().unwrap();
                match self.buffs.resolved(buff).unwrap() {
                    ResolvedBuff::EnhancementBonus(_) => {
                        index == 1
                            && self
                                .db
                                .query_row(
                                    "SELECT EXISTS(SELECT 1 FROM items WHERE id=?1 AND enhancement_bonus=?2)",
                                    [id, value],
                                    |r| r.get::<_, bool>(0),
                                )
                                .unwrap()
                    }
                    ResolvedBuff::NamedEffect { name } => named(&name, index, bonus, value),
                    ResolvedBuff::Effect { .. } => named(&self.buffs.family_name(buff, None), index, bonus, value),
                    ResolvedBuff::Bonuses { stats, .. } => {
                        let targets = stats
                            .iter()
                            .filter(|s| {
                                matches!(
                                    (s.amount_from, index),
                                    (AmountFrom::ItemValue1, 1) | (AmountFrom::ItemValue2, 2)
                                )
                            })
                            .collect::<Vec<_>>();
                        if targets.is_empty() {
                            named(&self.buffs.family_name(buff, None), index, bonus, value)
                        } else {
                            targets.iter().all(|s| stat(s.stat.name, s.bonus_type, value))
                        }
                    }
                }
            }
            AmountField::Effect { kind, effect, value_slot, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let Ok(typed) = self.effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return false;
                };
                let bonus = usage.map_or(typed, |buff| self.buffs.link_bonus_type(buff).unwrap());
                let amount = usage.and_then(|buff| value_slot.and_then(|slot| buff.value(slot))).unwrap_or(value);
                let slot = value_slot.unwrap_or(1);
                match self.effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(targets)) => {
                        !targets.is_empty()
                            && targets.iter().all(|s| {
                                let resolved = usage.and_then(|buff| match self.buffs.resolved(buff).unwrap() {
                                    ResolvedBuff::Bonuses { stats, .. } => {
                                        stats.into_iter().find(|target| target.stat.name == s.name)
                                    }
                                    _ => None,
                                });
                                stat(s.name, resolved.map_or(typed, |member| member.bonus_type), amount)
                            })
                    }
                    Some(LineTarget::Potency) => named("Potency", slot, bonus, amount),
                    Some(LineTarget::Named { name, .. }) => named(&name, slot, bonus, amount),
                    None => {
                        effect.types.len() == 1
                            && usage.is_some_and(|buff| named(&self.buffs.family_name(buff, None), slot, bonus, amount))
                    }
                }
            }
        }
    }
}

#[test]
fn every_fixture_verdict_agrees_with_sql_in_both_directions() {
    for source in xml_worlds() {
        let root = source.path();
        add_typed_buffs(root);
        std::fs::create_dir_all(root.join("Augments")).unwrap();
        std::fs::write(root.join("Augments/Changed.Augments.xml"),
            "<Augments><Augment><Name>Changed</Name><Description>PRR</Description><MinLevel>1</MinLevel><Type>Blue</Type><Icon>Diamond</Icon>
            <Effect><Type>PRR</Type><Bonus>Equipment</Bonus><AType>Simple</AType><Amount>19</Amount></Effect></Augment></Augments>").unwrap();
        let change = fixture::new_qualified_correction(
            "augment_bonus",
            "Changed",
            "stat='Physical Resistance Rating'\nbonus_type='Equipment'",
            "value",
            "19",
            "7",
        );
        let corrections = fixture::corrections_from(&[("changed.toml", &change)]).unwrap();
        let rows = amounts::listed(root).unwrap();
        let (db, pairs) = build(root, &corrections);
        let classes = std::fs::read_dir(root.join("Classes"))
            .into_iter()
            .flatten()
            .map(|p| classes::parse(&p.unwrap().path()).unwrap().name);
        let spells =
            if root.join("Spells.xml").exists() { spells::parse(&root.join("Spells.xml")).unwrap() } else { vec![] };
        let qualifiers = EffectTargetQualifiers::from_vocabularies(classes, &spells);
        let check = GrantCheck {
            db: &db,
            pairs: &pairs,
            buffs: BuffResolver::from_definitions(&item_buffs::parse(&root.join("ItemBuffs.xml")).unwrap())
                .with_qualifiers(qualifiers.clone()),
            effects: EffectResolver::new().with_qualifiers(qualifiers),
        };
        let outcomes = settle(root, &rows, &pairs, &db).unwrap();
        assert_eq!(outcomes.len(), rows.len());
        assert_eq!(db.query_row("SELECT count(*) FROM corrections", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert!(outcomes.contains(&Outcome::Corrected));
        for (row, outcome) in rows.iter().zip(outcomes) {
            let shown = match &row.owner {
                AmountOwner::Entity { position, .. } => check.grants(row, position, None),
                AmountOwner::Definition { uses, .. } => {
                    let grants = uses
                        .iter()
                        .filter(|u|matches!(pairs.get(&u.position),Some(OwnerOutcome::Written(OwnerKey::Item(slug))) if db.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE slug=?1)",[slug],|r|r.get::<_,bool>(0)).unwrap()))
                        .map(|u| check.grants(row, &u.position, Some(&u.buff)))
                        .collect::<Vec<_>>();
                    !grants.is_empty() && grants.iter().all(|g| *g)
                }
            };
            let corrected = match (&row.owner, &row.field) {
                (AmountOwner::Entity { position: XmlOwner::Augment(..), name, .. }, AmountField::Effect { kind, effect, .. })
                    if kind == "PRR" && effect.bonus.as_deref() == Some("Equipment") => db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM corrections WHERE kind='augment_bonus' AND name=?1 AND qualifier='Physical Resistance Rating / Equipment' AND field='value' AND from_value=?2)",
                    [name, &row.amount], |r| r.get::<_,bool>(0)).unwrap(),
                _ => false,
            };
            match outcome {
                Outcome::Shown => assert!(shown, "no SQL grant for {row:?}"),
                Outcome::Unmapped(_) => assert!(!shown && !corrected, "SQL grants a named row {row:?}"),
                Outcome::Corrected => assert!(corrected, "no SQL correction for {row:?}"),
                Outcome::Listed(reason) => assert_eq!(EFFECT_MAP.effect.engine_only[reason.kind], reason.reason),
            }
        }
    }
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

fn check_authored_corrections() {
    let source = tempfile::tempdir().unwrap();
    let root = source.path();
    for file in ["Quests.xml", "Patrons.xml", "ItemClickies.xml"] {
        std::fs::copy(Path::new("tests/fixtures/DataFiles").join(file), root.join(file)).unwrap();
    }
    std::fs::create_dir(root.join("Items")).unwrap();
    std::fs::write(root.join("SetBonuses.xml"), "<SetBonuses></SetBonuses>").unwrap();
    std::fs::write(root.join("ItemBuffs.xml"), "<Buffs></Buffs>").unwrap();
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
    let (_, pairs) = build(root, &Corrections::default());
    let db = fixture::authored_database::read_only_authored_database();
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
             AND v.from_value=?5 AND v.from_value!=v.to_value)",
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
