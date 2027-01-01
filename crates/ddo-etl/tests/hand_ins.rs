use ddo_etl::map::drop_location::chest_label;
use ddo_etl::map::hand_in::{hand_in_start, names_hand_in, HandIn};

#[test]
fn xml_and_authored_vendor_currencies_agree() {
    assert_eq!(
        include_str!("../data/vendor_currencies.toml"),
        include_str!("../../../data/packs/shared/vendors/currencies.toml")
    );
}

#[test]
fn hand_in_phrases_are_whole_words() {
    for phrase in [
        "turn in",
        "turned in",
        "turn-in",
        "trade with",
        "sells for",
        "sell for",
        "sold by",
        "exchanged",
        "upgrade of",
        "upgraded from",
        "upgraded form of",
        "trader",
    ] {
        assert_eq!(hand_in_start(&format!("Hall, {}!", phrase.to_uppercase())), Some(6));
        assert_eq!(chest_label(&format!(", {phrase} something")), None, "{phrase}");
        let segment = format!("Morten Edgewright, {phrase} 1 Ethereal Ingot");
        assert_eq!(HandIn::read(&segment).unwrap().things.is_ok(), phrase == "turn in", "{phrase}");
        assert!(!names_hand_in(&format!("x{phrase}")));
        assert!(!names_hand_in(&format!("{phrase}x")));
    }
    assert!(names_hand_in("Joe Candymaker: The Night Revels Trader"));
    assert!(!names_hand_in("turn inside the gate"));
    assert!(!names_hand_in(""));
}

#[test]
fn hand_ins_keep_the_whole_price_and_the_named_trader() {
    let trade = HandIn::read(
        "The Night Revels, Turn in Cloak of Night (level 16) and 150 Piece of Darkest Chocolate, 40 Pinch of Sinister Cinnamon, 80 Shadowy Caramel at Joe Candymaker"
    ).unwrap();
    assert_eq!(trade.giver, Some("Joe Candymaker"));
    assert!(!trade.is_small_chance);
    assert_eq!(
        trade.things.unwrap(),
        [
            (None, "Cloak of Night (level 16)"),
            (Some(150), "Piece of Darkest Chocolate"),
            (Some(40), "Pinch of Sinister Cinnamon"),
            (Some(80), "Shadowy Caramel")
        ]
    );
    let coins = HandIn::read("Dock Trader, Turn in 500 Silver Doubloon 200 Golden Doubloon").unwrap();
    assert_eq!(coins.things.unwrap(), [(Some(500), "Silver Doubloon"), (Some(200), "Golden Doubloon")]);
    let rare = HandIn::read(
        "The Spawn of Whisperdoom, Turn in Silver Goblet to the Ungurz Lieutenant for a small chance to get it",
    )
    .unwrap();
    assert!(rare.is_small_chance);
    assert_eq!(rare.giver, Some("the Ungurz Lieutenant"));
    assert_eq!(rare.things.unwrap(), [(None, "Silver Goblet")]);
    let common = HandIn::read("Hall, Turn in 1 Ore for a small chancellor").unwrap();
    assert!(!common.is_small_chance);
    let shards = HandIn::read("The Marketplace, TURN IN 10 Planar Shards from The Subterrane").unwrap();
    assert_eq!(shards.giver, None);
    assert_eq!(shards.things.unwrap(), [(Some(10), "Planar Shards")]);
}

#[test]
fn every_price_line_keeps_its_own_place() {
    for quantity in [10, 25, 50] {
        let text = format!("The Marketplace, Turn in {quantity} Planar Shards from The Subterrane");
        assert_eq!(HandIn::read(&text).unwrap().things.unwrap(), [(Some(quantity), "Planar Shards")]);
    }
    for separator in [" and ", ", ", " "] {
        let text = format!("Morten Edgewright (centre), Turn in 1 Ethereal Ingot from The Subterrane{separator}3 Planar Shards to Chirugeon Laj'amal .");
        let trade = HandIn::read(&text).unwrap();
        assert_eq!(trade.things.unwrap(), [(Some(1), "Ethereal Ingot"), (Some(3), "Planar Shards")]);
        assert_eq!(trade.giver, Some("Chirugeon Laj'amal"));
    }
    assert!(HandIn::read("Book Burning, any chest or Turn in 3 Planar Shards").unwrap().has_chest);
}

#[test]
fn a_price_cannot_discard_words() {
    let partial = [
        "Morten Edgewright, Turn in 1 Ethereal Ingot from The Vault",
        "Morten Edgewright, Turn in 1 Ethereal Ingot from The Subterrane plus Dust",
        "Morten Edgewright, Turn in 1 Ethereal Ingot for a small chance and 3 Planar Shards",
        "Morten Edgewright, Turn in 1 Ethereal Ingot for a small chance to get it later",
        "Hall, trade with Joe and Turn in 1 Ethereal Ingot to Morten Edgewright",
    ];
    let accepted = partial.into_iter().filter(|text| HandIn::read(text).unwrap().things.is_ok()).collect::<Vec<_>>();
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[test]
fn incomplete_hand_ins_never_give_partial_prices() {
    for clause in [
        "",
        "60",
        "and Hat",
        "Hat and",
        "10 Ore and 1",
        "0 Ore",
        "-1 Ore",
        "1 Ore,",
        "2 Ore (level 4",
        "2 Ore [level 4)",
        "1 Ore and and 2 Dust",
        "999999999999999999999 Ore",
        "various ingredients",
        "2 Ore to",
        "2 Ore; and 3 Dust",
        "2 Ore\n and 3 Dust",
    ] {
        assert!(HandIn::read(&format!("Hall, Turn in {clause}")).unwrap().things.is_err(), "{clause}");
    }
}

mod fixture;

use ddo_etl::import_ddobuilder::{import_ddobuilder, DdobuilderImportOptions};
use ddo_etl::tree::{build_from_data, export_database};
use fixture::{copy_directory, input_file};
use rusqlite::Connection;
use std::path::Path;

fn fixture_import() -> (tempfile::TempDir, DdobuilderImportOptions) {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("data");
    let previous = scratch.path().join("previous");
    let source = scratch.path().join("source");
    copy_directory(&fixtures.join("data"), &root);
    copy_directory(&fixtures.join("DataFiles"), &previous);
    let icons = scratch.path().join("icons");
    ddo_etl::icons::copy_data_icons(&root, &icons).unwrap();
    for (kind, folder) in ddo_etl::icons::ICON_KIND_SOURCE_FOLDERS {
        if icons.join(kind).is_dir() {
            copy_directory(&icons.join(kind), &previous.join(folder));
        }
    }
    copy_directory(&previous, &source);
    (
        scratch,
        DdobuilderImportOptions {
            source_dir: source,
            previous_dir: previous,
            data_dir: root,
            sha: Some("fixture".into()),
            previous_sha: Some("fixture".into()),
            known_amounts: "tests/fixtures/known_amounts/data.toml".into(),
        },
    )
}

#[test]
fn a_retired_item_requires_a_written_price() {
    let (_scratch, options) = fixture_import();
    let path =
        input_file(&options.data_dir, "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml");
    let contents = std::fs::read_to_string(&path)
        .unwrap()
        .replace("1 Ethereal Ingot", "Allegiance (historic)")
        .replace("ingredient = \"Ethereal Ingot\"", "item = \"Allegiance (historic)\"");
    std::fs::write(&path, &contents).unwrap();
    for directory in [&options.previous_dir, &options.source_dir] {
        let xml = input_file(directory, "Items/Ethereal Great Crossbow.item");
        let source = std::fs::read_to_string(&xml).unwrap();
        std::fs::write(xml, source.replace("1 Ethereal Ingot", "Allegiance (historic)")).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    let offer = ddo_etl::build::hand_ins::offer_prices(&db)
        .unwrap()
        .into_iter()
        .find(|offer| offer.owner == "Ethereal Great Crossbow")
        .unwrap();
    assert!(offer.read.unwrap_err().contains("retired item"));
    for _ in 0..2 {
        let report = import_ddobuilder(&options).unwrap();
        assert!(!report.needs_settlement(), "{report}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), contents);
    }
}

const AUGMENT_FILE: &str = "packs/shared/augments/named/perfect-silence.toml";

#[test]
fn unconfirmed_prices_round_trip_on_both_kinds_of_offer() {
    let (_scratch, options) = fixture_import();
    let root = &options.data_dir;
    let vendor = "name = \"Morten Edgewright\"";
    replace_text(root, CROSSBOW_FILE, vendor, &format!("{vendor}\nunconfirmed_price_from = \"{CROSSBOW_TEXT}\""));
    fixture::append_to_file(
        input_file(root, AUGMENT_FILE),
        r#"
[[source]]
kind = "vendor"
name = "Morten Edgewright"
unconfirmed_price_from = """
Morten Edgewright, Turn in 1 Ethereal Ingot
and 4 Planar Shards"""

[[source.price]]
ingredient = "Planar Shard"
quantity = 4"#,
    );
    let files = [CROSSBOW_FILE, AUGMENT_FILE].map(|path| input_file(root, path));
    let expected = files.each_ref().map(|path| std::fs::read(path).unwrap());
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(root, &mut db).unwrap();
    export_database(&db, root).unwrap();
    assert_eq!(files.map(|path| std::fs::read(path).unwrap()), expected);
}

#[test]
fn only_a_priced_vendor_offer_can_carry_unconfirmed_price_from() {
    for source in [
        "kind = \"quest\"\nname = \"Book Burning\"\nloot_type = \"chest\"",
        "kind = \"vendor\"\nname = \"Morten Edgewright\"",
    ] {
        let (_scratch, options) = fixture_import();
        fixture::append_to_file(
            input_file(&options.data_dir, AUGMENT_FILE),
            format!("\n[[source]]\n{source}\nunconfirmed_price_from = \"{CROSSBOW_TEXT}\""),
        );
        let mut db = Connection::open_in_memory().unwrap();
        let error = build_from_data(&options.data_dir, &mut db).unwrap_err();
        assert!(
            format!("{error:#}").contains("only a vendor source with a price can carry unconfirmed_price_from"),
            "{error:#}"
        );
    }
}

#[test]
fn augment_prices_survive_export_and_import() {
    let (_scratch, options) = fixture_import();
    let path = input_file(&options.data_dir, "packs/shared/augments/named/perfect-silence.toml");
    fixture::append_to_file(
        &path,
        r#"
[[source]]
kind = "vendor"
name = "Morten Edgewright"

[[source.price]]
item = "Ethereal Great Crossbow"
quantity = 1

[[source.price]]
ingredient = "Test Upgrade Token"
quantity = 3"#,
    );
    let expected = std::fs::read(&path).unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    export_database(&db, &options.data_dir).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), expected);
    import_ddobuilder(&options).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), expected);
}

#[test]
fn vendor_files_need_a_place_and_keep_it_in_the_xml_overlay() {
    let vendor = "packs/free-to-play/vendors/morten-edgewright/vendor.toml";
    for place in ["", "location = '  '"] {
        let mut db = Connection::open_in_memory().unwrap();
        let (_scratch, options) = fixture_import();
        let path = input_file(&options.data_dir, vendor);
        let contents = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, contents.replace("location = \"House Jorasco\"", place)).unwrap();
        assert!(format!("{:#}", build_from_data(&options.data_dir, &mut db).unwrap_err()).contains("needs a location"));
    }
    for (kind, name) in [("quest", "Book Burning"), ("event", "Treasure of Crystal Cove")] {
        let db = fixture::database(|root| {
            let path = input_file(root, vendor);
            let contents = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                contents
                    .replace("location = \"House Jorasco\"\npack = \"Free to Play\"", &format!("{kind} = {name:?}")),
            )
            .unwrap();
        });
        let wiki = ddo_etl::wiki::WikiOverrides::from_database(&db).unwrap();
        let xml = fixture::xml_source();
        let mut rebuilt = Connection::open_in_memory().unwrap();
        let version =
            ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-12-31T00:00:00Z".into() };
        ddo_etl::build::build_database(
            fixture::groupings(),
            xml.path(),
            &wiki,
            &Default::default(),
            &mut rebuilt,
            &version,
        )
        .unwrap();
        for db in [&db, &rebuilt] {
            let linked:String=db.query_row(&format!("SELECT place.name FROM vendors v JOIN {kind}s place ON place.id=v.{kind}_id WHERE v.name='Morten Edgewright' AND v.pack_id IS NULL AND v.location IS NULL"),[],|row|row.get(0)).unwrap();
            assert_eq!(linked, name);
        }
    }
}

#[test]
fn the_import_reads_complete_prices_and_only_the_named_vendor() {
    let (_scratch, options) = fixture_import();
    add_vendor(&options.data_dir, "joe-candymaker", "Joe Candymaker");
    add_vendor(&options.data_dir, "raam-lukresh", "Raam Lukresh");
    let items = options.source_dir.join("Items");
    let template = std::fs::read_to_string(items.join("Macabre Great Crossbow.item")).unwrap();
    for (name, text) in [
        ("Alias", "Blue Water Inn, Turn in 40 Vistani Talismans"),
        ("Cloak of Night (level 4)", "Book Burning"),
        (
            "Cloak of Night (level 8)",
            "Book Burning, Turn in Cloak of Night (level 4) and 80 Planar Shards at Joe Candymaker",
        ),
        ("Spaced giver", "Book Burning, Turn  in 1 Ethereal Ingot at the Joe Candymaker for a small  chance ."),
        ("Named giver", "Morten Edgewright, Turn in 1 Ethereal Ingot to Joe Candymaker for a small chance"),
        ("Missing giver", "Morten Edgewright, Turn in 1 Ethereal Ingot to Unknown"),
        ("Two candidates", "Joe Candymaker or Morten Edgewright, Turn in 2 Planar Shards"),
        ("Continuation", "Joe Candymaker, Turn in 2 Planar Shards; and 3 Ethereal Ingots"),
        ("Line break", "Joe Candymaker, Turn in 2 Planar Shards\n and 3 Ethereal Ingots"),
        ("Later", "Joe Candymaker, Turn in 2 Planar Shards; Book Burning; and 3 Ethereal Ingots"),
        ("Plus", "Joe Candymaker, Turn in 2 Planar Shards; plus 4 Shards from Book Burning"),
        ("Number", "Joe Candymaker, Turn in 2 Planar Shards; 4 Shards from Book Burning"),
        ("Sign", "Joe Candymaker, Turn in 2 Planar Shards; + 4 Shards from Book Burning"),
        ("Chance", "Joe Candymaker, Turn in 2 Planar Shards for a small chance and 3 Ethereal Ingots"),
        ("Separate", "Joe Candymaker, Turn in 2 Planar Shards; Book Burning"),
        ("Chest too", "Book Burning, any chest or trade with Joe Candymaker"),
    ] {
        std::fs::write(
            items.join(format!("{name}.item")),
            template
                .replace("Macabre Great Crossbow", name)
                .replace("Blue Water Inn, Turn in 40 Vistani Talismans", text),
        )
        .unwrap();
    }
    import_ddobuilder(&options).unwrap();
    let db = imported_database(&options);
    let sources = |name: &str| {
        db.prepare("SELECT COALESCE(v.name,q.name),s.is_rare,COALESCE(i2.name,c.name),cost.quantity FROM sources s JOIN items i ON i.id=s.item_id LEFT JOIN quests q ON q.id=s.quest_id LEFT JOIN vendors v ON v.id=s.vendor_id LEFT JOIN vendor_offers o ON o.vendor_id=v.id AND o.owner_kind='item' AND o.owner_id=i.id LEFT JOIN vendor_offer_costs cost ON cost.offer_id=o.id LEFT JOIN items i2 ON i2.id=cost.item_id LEFT JOIN vendor_currencies c ON c.id=cost.currency_id WHERE i.name=?1 ORDER BY 1,cost.sort_order").unwrap().query_map([name],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<i64>>(3)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    let joe = |thing: &str, n| ("Joe Candymaker".to_owned(), false, Some(thing.to_owned()), Some(n));
    let quest = ("Book Burning".to_owned(), false, None, None);
    let unpriced = ("Joe Candymaker".to_owned(), false, None, None);
    assert_eq!(sources("Cloak of Night (level 8)"), [joe("Cloak of Night (level 4)", 1), joe("Planar Shard", 80)]);
    assert_eq!(sources("Spaced giver"), sources("Named giver"));
    assert_eq!(sources("Named giver"), [("Joe Candymaker".into(), true, Some("Ethereal Ingot".into()), Some(1))]);
    assert_eq!(sources("Alias"), [("Raam Lukresh".into(), false, Some("Vistani Talisman".into()), Some(40))]);
    for name in ["Missing giver", "Two candidates"] {
        assert!(sources(name).is_empty(), "{name}");
    }
    for name in ["Continuation", "Line break"] {
        assert_eq!(sources(name), std::slice::from_ref(&unpriced));
    }
    for name in ["Later", "Plus", "Number", "Sign"] {
        assert!(sources(name).contains(&unpriced), "{name}: {:?}", sources(name));
    }
    assert_eq!(sources("Chance"), [("Joe Candymaker".into(), true, None, None)]);
    assert_eq!(sources("Separate"), [quest.clone(), joe("Planar Shard", 2)]);
    assert_eq!(sources("Chest too"), [quest, unpriced]);
}

#[test]
fn every_word_of_the_head_and_every_cost_must_be_accounted_for() {
    let db = fixture::database(|_| {});
    let reader = ddo_etl::build::hand_ins::Reader::new(&db).unwrap();
    let accepted = [
        "Morten Edgewright, 3 Planar Shards, Turn in 1 Ethereal Ingot",
        "Morten Edgewright and 3 Planar Shards, Turn in 1 Ethereal Ingot",
        "Morten Edgewright (also 3 Planar Shards), Turn in 1 Ethereal Ingot",
        "Morten Edgewright, 3 Planar Shards or any chest or Turn in 1 Ethereal Ingot",
        "Morten Edgewright, Turn in 1 Ethereal Ingot and 2 Ethereal Ingots",
        "Morten Edgewright, Turn in 1 Ethereal Ingot and 2 Ethereal Ingot",
    ]
    .into_iter()
    .filter(|text| reader.reading(text, None, 0).unwrap().iter().any(|trade| trade.price.is_ok()))
    .collect::<Vec<_>>();
    assert!(accepted.is_empty(), "{accepted:?}");
}

#[test]
fn a_hand_ins_own_problem_comes_before_unexplained_text() {
    let db = fixture::database(|_| {});
    let reader = ddo_etl::build::hand_ins::Reader::new(&db).unwrap();
    let text = "The Marketplace, trade with Morten Edgewright; unknown chest";
    let trades = reader.reading(text, None, 0).unwrap();
    assert_eq!(trades.unwrap().price.as_ref().unwrap_err(), "no turn-in price");
}

#[test]
fn every_inserted_word_is_read_or_prevents_a_price() {
    use ddo_etl::build::hand_ins::{offer_prices, Reader};
    let db = fixture::authored_database::read_only_authored_database();
    let reader = Reader::new(&db).unwrap();
    let mut wordings = offer_prices(&db)
        .unwrap()
        .into_iter()
        .filter(|o| o.read.is_ok())
        .map(|o| o.text)
        .collect::<std::collections::BTreeSet<_>>();
    let authored = wordings.len();
    for text in [
        "The Marketplace, Turn in 1 Ethereal Ingot to Morten Edgewright",
        "Morten Edgewright, Turn in 1 Ethereal Ingot for a small chance to get it",
        "Morten Edgewright, any chest or Turn in 1 Ethereal Ingot",
        "Morten Edgewright, Turn in Cloak of Night (level 4)",
        "Morten Edgewright, Turn in 1 Ethereal Ingot and 10 Planar Shards",
    ] {
        wordings.insert(text.into());
    }
    let ignored_positions: &[usize] = &[];
    let mut insertions = 0;
    let mut lost = Vec::new();
    for text in &wordings {
        let original = reader.reading(text, None, 0).unwrap();
        let Some(offer) = original else { panic!("{text}") };
        assert!(offer.price.is_ok(), "{text}: {:?}", offer.price);
        let independent_sources =
            [("Book Burning", "a quest"), ("Book Burning, end chest (rare)", "a quest with a chest")];
        for (other, reason) in independent_sources {
            for combined in [format!("{text}; {other}"), format!("{other}\n{text}")] {
                let trades = reader.reading(&combined, None, 0).unwrap();
                let unchanged =
                    trades.filter(|trade| trade.text == *text).unwrap_or_else(|| panic!("{reason}: {combined}"));
                assert_eq!(unchanged.price, offer.price, "{reason}: {combined}");
            }
        }
        for addition in ["3 Planar Shards", "(3 Planar Shards)", "three Planar Shards", "unrecognized"] {
            let boundaries = text
                .char_indices()
                .filter_map(|(i, c)| {
                    let left = text[..i].chars().next_back();
                    (left.is_none_or(|prev| prev.is_alphanumeric() != c.is_alphanumeric())
                        || c.is_ascii_punctuation()
                        || left.is_some_and(|c| c.is_ascii_punctuation()))
                    .then_some(i)
                })
                .chain([text.len()]);
            let changes = boundaries
                .filter(|i| !ignored_positions.contains(i))
                .map(|i| format!("{} {addition} {}", &text[..i], &text[i..]))
                .chain([format!("{addition}; {text}"), format!("{text}; {addition}")]);
            for changed in changes {
                insertions += 1;
                if reader.reading(&changed, None, 0).unwrap().iter().any(|trade| {
                    trade.price.as_ref().is_ok_and(|lines| {
                        !lines
                            .iter()
                            .any(|line| line.ingredient.as_deref() == Some("Planar Shard") && line.quantity == 3)
                    })
                }) {
                    lost.push(changed);
                }
            }
        }
    }
    eprintln!("{authored} authored, {} wordings, {insertions} insertions, {} lost", wordings.len(), lost.len());
    assert!(lost.is_empty(), "{lost:?}");
}

#[test]
fn only_whole_places_leave_a_price_alone() {
    use ddo_etl::build::hand_ins::Reader;
    let db = fixture::authored_database::read_only_authored_database();
    let reader = Reader::new(&db).unwrap();
    let first = CROSSBOW_TEXT;
    for text in [
        format!("unknown; {first}"),
        format!("{first}; Book Burning; and 4 Planar Shards"),
        format!("{first}; Book Burning, some chest"),
    ] {
        let trades = reader.reading(&text, None, 0).unwrap();
        assert!(trades.unwrap().price.is_err(), "{text}");
    }
    for head in ["Doom of the Witch-doctor: Zulkash, Herald of Woe", "Black and Blue", "Ruined Keep: The Sunset Ritual"]
    {
        for chest in ["any chest", "any end chest", "end chest", "optional chest"] {
            let text = format!("{head}, {chest}, or Turn in 1 Ethereal Ingot at the Morten Edgewright .");
            let trades = reader.reading(&text, None, 0).unwrap();
            let Some(trade) = trades else { panic!("{text}") };
            assert_eq!(trade.price.as_ref().unwrap()[0].quantity, 1);
        }
    }
    let trades = reader.reading("MORTEN  Edgewright, Turn   in 1 Ethereal Ingot.", None, 0).unwrap();
    assert_eq!(trades.unwrap().price, reader.reading(first, None, 0).unwrap().unwrap().price);
}

#[test]
fn authored_prices_agree_with_every_readable_line() {
    let db = fixture::authored_database::read_only_authored_database();
    assert_eq!(
        db.query_row("SELECT count(*) FROM vendor_offers WHERE unconfirmed_price_from IS NOT NULL", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let mut counts = [0; 5];
    for offer in ddo_etl::build::hand_ins::offer_prices(&db).unwrap() {
        if offer.stored.is_empty() {
            continue;
        }
        let group = match offer.read {
            Ok(lines) => {
                assert_eq!(lines, offer.stored, "{}", offer.text);
                0
            }
            Err(_) if offer.text.contains("Tattered Tapestries") => 1,
            Err(reason) if reason.starts_with("no quantity") => 2,
            Err(_) if offer.owner == "The Dragon Keeper" => 3,
            Err(_) if offer.vendor == "Steps Obliss" => 4,
            Err(_) => continue,
        };
        counts[group] += 1;
    }
    assert_eq!(counts, [427, 6, 11, 1, 100]);
}

const CROSSBOW_FILE: &str = "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml";
const CROSSBOW_TEXT: &str = "Morten Edgewright, Turn in 1 Ethereal Ingot";

fn replace_text(root: &Path, file: &str, old: &str, new: &str) {
    let path = input_file(root, file);
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains(old), "{file}: {old}");
    std::fs::write(path, contents.replace(old, new)).unwrap();
}

fn imported_database(options: &DdobuilderImportOptions) -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    db
}

fn add_vendor(root: &Path, slug: &str, name: &str) {
    let vendor = input_file(root, "packs/free-to-play/vendors/morten-edgewright/vendor.toml");
    let other = root.join("packs/free-to-play/vendors").join(slug);
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(
        other.join("vendor.toml"),
        std::fs::read_to_string(vendor).unwrap().replace("Morten Edgewright", name),
    )
    .unwrap();
}
