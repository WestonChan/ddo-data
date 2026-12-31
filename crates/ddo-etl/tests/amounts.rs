mod fixture;
use ddo_etl::import_ddobuilder::amounts;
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
