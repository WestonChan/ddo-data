mod fixture;
use ddo_etl::build::{build_database, XmlOwner};
use ddo_etl::corrections::Corrections;
use ddo_etl::import_ddobuilder::amounts;
use ddo_etl::import_ddobuilder::{OwnerOutcome, OwnerPairs};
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
    for (position, kind) in [
        (XmlOwner::Item(discarded.clone(), 0), "item"),
        (XmlOwner::Option(discarded, 0, 0, 0), "item"),
        (XmlOwner::Option(path.clone(), 0, 0, 0), "item_socket"),
        (XmlOwner::Tier(sets, 0, 2), "set_tier"),
    ] {
        let Some(OwnerOutcome::Removed(key)) = pairs.get(&position) else { panic!("missing removal for {position:?}") };
        assert_eq!(key.kind, kind);
        assert_eq!(key.field, "remove");
    }
    for position in [XmlOwner::Option(path, 0, 1, 0), XmlOwner::Option(root.join("Items/Surviving.item"), 0, 0, 0)] {
        assert!(matches!(pairs.get(&position), Some(OwnerOutcome::Written(_))));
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
            let (db, _) = build_with(root, changes, fixture::groupings(), db);
            db.trace_v2(TraceEventCodes::empty(), None);
            READS.load(Ordering::SeqCst)
        };
        run(&corrections) - run(&Corrections::default())
    });
    assert!(deltas[0] >= 2);
    assert_eq!(deltas[0], deltas[1]);
}

fn insert_before(path: impl AsRef<Path>, marker: &str, xml: &str) {
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains(marker));
    std::fs::write(&path, contents.replacen(marker, &format!("{xml}{marker}"), 1)).unwrap();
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
