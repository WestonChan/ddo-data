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

use ddo_etl::import_ddobuilder::{
    import_ddobuilder, DdobuilderImportOptions, DdobuilderImportReport, ImportReportEntry,
};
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
fn the_import_and_the_database_read_update_numbered_augment_text() {
    let (_scratch, options) = fixture_import();
    let path = input_file(&options.data_dir, "packs/shared/augments/named/perfect-silence.toml");
    let text = "Treasure of Crystal Cove, Turn in 3 Shards";
    let contents = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        path,
        contents.replace("(Old Baba's Hut)", &format!("(Old Baba's Hut)\nDrops in U49 Quest: {text}")),
    )
    .unwrap();
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|entry| entry.category == "UNREAD HAND-IN" && entry.detail.contains(text)),
        "{report}"
    );
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    assert!(ddo_etl::build::hand_ins::outstanding(&db)
        .unwrap()
        .iter()
        .any(|entry| entry.name == "Perfect Silence" && entry.text == text));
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

fn set_vendor_quest(options: &DdobuilderImportOptions, missing_from: &Path) {
    replace_text(
        &options.data_dir,
        "packs/free-to-play/vendors/morten-edgewright/vendor.toml",
        "location = \"House Jorasco\"\npack = \"Free to Play\"",
        "quest = \"Book Burning\"",
    );
    replace_text(missing_from, "Quests.xml", "<Name>Book Burning</Name>", "<Name>New Library</Name>");
}

#[test]
fn an_offer_survives_a_vendor_absent_from_the_previous_files() {
    let (_scratch, options) = fixture_import();
    set_vendor_quest(&options, &options.previous_dir);
    let before = imported_database(&options);
    import_ddobuilder(&options).unwrap();
    let db = imported_database(&options);
    assert_sources_unchanged(&before, &db);
    let offers = ddo_etl::build::hand_ins::offer_prices(&db).unwrap();
    let offer = offers.iter().find(|o| o.owner == "Ethereal Great Crossbow").unwrap();
    assert_eq!(offer.vendor, "Morten Edgewright");
    assert_eq!(offer.stored[0].quantity, 1);
}

#[test]
fn a_vendor_missing_its_quest_in_the_new_files_names_the_owners() {
    let (_scratch, options) = fixture_import();
    set_vendor_quest(&options, &options.source_dir);
    let error = format!("{:#}", import_ddobuilder(&options).unwrap_err());
    for name in ["Morten Edgewright", "Ethereal Great Crossbow", "Alabaster of the Twelve"] {
        assert!(error.contains(name), "{error}");
    }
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
    let unsupported = ddo_etl::build::hand_ins::outstanding(&db)
        .unwrap()
        .into_iter()
        .filter(|e| e.reason.contains("several traders are not supported"))
        .map(|e| e.name)
        .collect::<Vec<_>>();
    assert!(unsupported.is_empty(), "{unsupported:?}");
    assert_eq!(
        db.query_row("SELECT count(*) FROM vendor_offers WHERE unconfirmed_price_from IS NOT NULL", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    let mut counts = [0; 6];
    for offer in ddo_etl::build::hand_ins::offer_prices(&db).unwrap() {
        if offer.stored.is_empty() {
            continue;
        }
        let group = match offer.read {
            Ok(lines) => {
                assert_eq!(lines, offer.stored, "{}", offer.text);
                if matches!(offer.vendor.as_str(), "Galrias the Smith" | "Timeline Fragment Exchange") {
                    5
                } else {
                    0
                }
            }
            Err(_) if offer.text.contains("Tattered Tapestries") => 1,
            Err(reason) if reason.starts_with("no quantity") => 2,
            Err(_) if offer.owner == "The Dragon Keeper" => 3,
            Err(_) if offer.vendor == "Steps Obliss" => 4,
            Err(_) => continue,
        };
        counts[group] += 1;
    }
    assert_eq!(counts, [427, 6, 11, 1, 100, 121]);
}

#[test]
fn import_lists_every_unread_hand_in_and_repeats_cleanly() {
    let (_scratch, options) = fixture_import();
    for (file, text) in
        [("macabre-great-crossbow", "Turn in 60"), ("nightmothers-great-crossbow", "Turn in various ingredients")]
    {
        let path = input_file(&options.data_dir, format!("packs/unsourced/gear/{file}.toml"));
        let contents = std::fs::read_to_string(&path).unwrap();
        let line = contents.lines().find(|s| s.starts_with("drop_location =")).unwrap();
        std::fs::write(path, contents.replace(line, &format!("drop_location = \"Unknown, {text}\""))).unwrap();
    }
    for _ in 0..2 {
        let report = import_ddobuilder(&options).unwrap();
        let unread = report.entries.iter().filter(|entry| entry.category == "UNREAD HAND-IN").collect::<Vec<_>>();
        assert_eq!(unread.len(), 2, "{report}");
        for reason in ["no thing after quantity", "various ingredients"] {
            assert!(unread.iter().any(|entry| entry.detail.contains(reason)), "{report}");
        }
        assert!(report.needs_settlement());
        assert!(report
            .entries
            .iter()
            .any(|entry| entry.category == "KNOWN HAND-IN SETTLED" && entry.detail.contains("Blue Water Inn")));
        assert_eq!((report.files.written, report.files.removed), (0, 0));
    }
}

const CROSSBOW_FILE: &str = "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml";
const CROSSBOW_XML: &str = "Items/Ethereal Great Crossbow.item";
const CROSSBOW_TEXT: &str = "Morten Edgewright, Turn in 1 Ethereal Ingot";

fn replace_text(root: &Path, file: &str, old: &str, new: &str) {
    let path = input_file(root, file);
    let contents = std::fs::read_to_string(&path).unwrap();
    assert!(contents.contains(old), "{file}: {old}");
    std::fs::write(path, contents.replace(old, new)).unwrap();
}

const UNREADABLE: &str = "Morten Edgewright, Turn in various ingredients";

fn single_price_notice(report: &DdobuilderImportReport) -> &ImportReportEntry {
    let notices = report.entries.iter().filter(|e| e.category == "UNCONFIRMED PRICE").collect::<Vec<_>>();
    assert_eq!(notices.len(), 1, "{report}");
    assert!(report.needs_settlement(), "{report}");
    notices[0]
}

fn crossbow_offer(db: &Connection) -> ddo_etl::build::hand_ins::OfferPrice {
    ddo_etl::build::hand_ins::offer_prices(db)
        .unwrap()
        .into_iter()
        .find(|offer| offer.owner == "Ethereal Great Crossbow" && offer.vendor == "Morten Edgewright")
        .unwrap()
}

fn price_mark(db: &Connection, offer_id: i64) -> Option<String> {
    db.query_row("SELECT unconfirmed_price_from FROM vendor_offers WHERE id=?1", [offer_id], |row| row.get(0)).unwrap()
}

fn imported_database(options: &DdobuilderImportOptions) -> Connection {
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    db
}

fn import_crossbow_change(options: &DdobuilderImportOptions, before: &str, after: &str) -> DdobuilderImportReport {
    replace_text(&options.source_dir, CROSSBOW_XML, before, after);
    let report = import_ddobuilder(options).unwrap();
    replace_text(&options.previous_dir, CROSSBOW_XML, before, after);
    report
}

fn assert_price_needs_confirmation(before: &str, after: &str, reason: &str) {
    use ddo_etl::build::hand_ins::{findings, move_hand_ins};
    let (_scratch, options) = fixture_import();
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, before);
    for root in [&options.previous_dir, &options.source_dir] {
        replace_text(root, CROSSBOW_XML, CROSSBOW_TEXT, before);
    }
    let original = crossbow_offer(&imported_database(&options)).stored;
    let first = import_crossbow_change(&options, before, after);
    let notice = single_price_notice(&first);
    assert!(notice.path.ends_with("ethereal-great-crossbow.toml"));
    for expected in [before, after, reason, "Morten Edgewright", "Ethereal Great Crossbow", "unconfirmed_price_from"] {
        assert!(notice.detail.contains(expected), "{expected}: {notice:?}");
    }
    let path = options.data_dir.join(&notice.path);
    let marked = std::fs::read_to_string(&path).unwrap();
    let mark = format!("unconfirmed_price_from = {before:?}\n");
    assert!(marked.contains(&mark), "{marked}");
    let repeated = import_ddobuilder(&options).unwrap();
    assert_eq!((repeated.files.written, repeated.files.removed), (0, 0), "{repeated}");
    assert_eq!(single_price_notice(&repeated).detail, notice.detail);
    let mut db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(original, offer.stored);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(before));
    assert!(offer.read.unwrap_err().contains(reason));
    assert!(findings(&db).unwrap().iter().all(|f| f.category == "KNOWN HAND-IN"));
    let pending = ddo_etl::build::hand_ins::unconfirmed_prices(&db).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(notice.detail, format!("{}: {}", pending[0].name, pending[0].detail));
    assert!(move_hand_ins(&mut db).unwrap().is_empty());
    let settled = marked.replace(&mark, "");
    std::fs::write(&path, &settled).unwrap();
    for _ in 0..2 {
        let report = import_ddobuilder(&options).unwrap();
        assert!(!report.needs_settlement(), "{report}");
        assert_eq!((report.files.written, report.files.removed), (0, 0), "{report}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), settled);
    }
}

#[test]
fn a_price_needs_confirmation_for_an_unknown_trader() {
    assert_price_needs_confirmation(CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT} to Unknown"), "unknown named vendor");
}

#[test]
fn a_price_needs_confirmation_for_various_ingredients() {
    assert_price_needs_confirmation(
        CROSSBOW_TEXT,
        "Morten Edgewright, Turn in various ingredients",
        "various ingredients",
    );
}

#[test]
fn a_price_needs_confirmation_for_a_continuation() {
    assert_price_needs_confirmation(CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT}; and 4 Planar Shards"), "continues");
}

#[test]
fn a_price_needs_confirmation_for_an_unknown_place() {
    assert_price_needs_confirmation(CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT} from The Vault"), "unknown place");
}

#[test]
fn a_price_needs_confirmation_when_the_hand_in_disappears() {
    assert_price_needs_confirmation(CROSSBOW_TEXT, "Book Burning, end chest", "no hand-in text");
}

#[test]
fn a_price_needs_confirmation_when_an_unreadable_quantity_changes() {
    assert_price_needs_confirmation(
        "Morten Edgewright, Turn in 20 Tattered Tapestries",
        "Morten Edgewright, Turn in 25 Tattered Tapestries",
        "unknown thing",
    );
}

#[test]
fn an_open_price_keeps_its_first_text_even_when_that_wording_returns() {
    let (_scratch, options) = fixture_import();
    let first = "Morten Edgewright, Turn in 20 Tattered Tapestries";
    let third = "Morten Edgewright, Turn in 25 Tattered Tapestries";
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, first);
    for root in [&options.previous_dir, &options.source_dir] {
        replace_text(root, CROSSBOW_XML, CROSSBOW_TEXT, first);
    }
    for (before, after) in [(first, UNREADABLE), (UNREADABLE, third), (third, first)] {
        let report = import_crossbow_change(&options, before, after);
        let notice = single_price_notice(&report);
        assert!(notice.detail.contains(first) && notice.detail.contains(after), "{notice:?}");
        let db = imported_database(&options);
        let offer = crossbow_offer(&db);
        assert_eq!(price_mark(&db, offer.id).as_deref(), Some(first));
        assert_eq!(offer.stored[0].quantity, 1);
    }
}

#[test]
fn editing_a_marked_price_makes_it_a_written_price() {
    let (_scratch, options) = fixture_import();
    import_crossbow_change(&options, CROSSBOW_TEXT, UNREADABLE);
    replace_text(&options.data_dir, CROSSBOW_FILE, "quantity = 1", "quantity = 3");
    let report =
        import_crossbow_change(&options, UNREADABLE, "Morten Edgewright, Turn in 2 Ethereal Ingots for a small chance");
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 3);
    assert_eq!(price_mark(&db, offer.id), None);
    assert!(
        report.entries.iter().any(|e| e.category == "PRICE DIFFERS FROM TEXT"
            && e.detail.contains("Ethereal Great Crossbow")
            && e.detail.contains("rarity")
            && e.detail.contains("price")),
        "{report}"
    );
}

#[test]
fn an_unreadable_price_still_reports_a_rarity_difference() {
    let (_scratch, options) = fixture_import();
    let text = format!("{UNREADABLE} for a small chance");
    let report = import_crossbow_change(&options, CROSSBOW_TEXT, &text);
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 1);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(CROSSBOW_TEXT));
    assert!(
        report.entries.iter().any(|e| e.category == "PRICE DIFFERS FROM TEXT"
            && e.detail.contains("Ethereal Great Crossbow")
            && e.detail.contains("rarity")),
        "{report}"
    );
    assert!(ddo_etl::build::hand_ins::price_differences(&db)
        .unwrap()
        .iter()
        .any(|e| e.name == "Ethereal Great Crossbow" && e.detail.contains("rarity")));
}

#[test]
fn a_readable_price_replaces_an_open_price_in_the_merge() {
    let (_scratch, options) = fixture_import();
    single_price_notice(&import_crossbow_change(&options, CROSSBOW_TEXT, UNREADABLE));
    let report = import_crossbow_change(&options, UNREADABLE, "Morten Edgewright, Turn in 2 Ethereal Ingots");
    assert!(!report.has_conflicts() && !report.needs_settlement(), "{report}");
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 2);
    assert_eq!(offer.read.unwrap(), offer.stored);
    assert_eq!(price_mark(&db, offer.id), None);
}

#[test]
fn an_open_price_survives_an_added_quest_source() {
    let (_scratch, options) = fixture_import();
    import_crossbow_change(&options, CROSSBOW_TEXT, UNREADABLE);
    let report = import_crossbow_change(&options, UNREADABLE, &format!("{UNREADABLE}; Book Burning, end chest"));
    assert!(!report.has_conflicts(), "{report}");
    let notice = single_price_notice(&report);
    assert!(!notice.detail.contains("Book Burning"));
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(CROSSBOW_TEXT));
    assert_eq!(offer.stored[0].quantity, 1);
    assert_eq!(db.query_row("SELECT COUNT(*) FROM quest_drops d JOIN items i ON d.owner_kind='item' AND i.id=d.owner_id JOIN quests q ON q.id=d.quest_id WHERE i.name='Ethereal Great Crossbow' AND q.name='Book Burning'",[],|row|row.get::<_,i64>(0)).unwrap(),1);
}

#[test]
fn an_offer_without_previous_drop_text_says_so() {
    let (_scratch, options) = fixture_import();
    replace_text(&options.data_dir, CROSSBOW_FILE, &format!("drop_location = {CROSSBOW_TEXT:?}\n"), "");
    replace_text(&options.previous_dir, CROSSBOW_XML, &format!("<DropLocation>{CROSSBOW_TEXT}</DropLocation>"), "");
    replace_text(&options.source_dir, CROSSBOW_XML, CROSSBOW_TEXT, UNREADABLE);
    let report = import_ddobuilder(&options).unwrap();
    assert!(single_price_notice(&report).detail.contains("no drop text"));
    let db = imported_database(&options);
    assert_eq!(price_mark(&db, crossbow_offer(&db).id).as_deref(), Some("no drop text"));
}

#[test]
fn changing_only_the_price_does_not_confirm_it() {
    let (_scratch, options) = fixture_import();
    import_crossbow_change(&options, CROSSBOW_TEXT, UNREADABLE);
    replace_text(&options.data_dir, CROSSBOW_FILE, "quantity = 1", "quantity = 3");
    let report = import_ddobuilder(&options).unwrap();
    single_price_notice(&report);
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 3);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(CROSSBOW_TEXT));
    replace_text(&options.data_dir, CROSSBOW_FILE, UNREADABLE, "Morten Edgewright, Turn in 3 Ethereal Ingots");
    let report = import_ddobuilder(&options).unwrap();
    assert!(!report.needs_settlement(), "{report}");
    let db = imported_database(&options);
    assert!(price_mark(&db, crossbow_offer(&db).id).is_none());
}

#[test]
fn an_unreadable_price_at_another_vendor_needs_both_checks() {
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    let report = import_crossbow_change(&options, CROSSBOW_TEXT, &format!("{UNREADABLE} to Book Trader"));
    single_price_notice(&report);
    assert!(
        report.entries.iter().any(
            |entry| entry.category == "PRICE DIFFERS FROM TEXT" && entry.detail.contains("Ethereal Great Crossbow")
        ),
        "{report}"
    );
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 1);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(CROSSBOW_TEXT));
}

#[test]
fn a_conflict_in_other_sources_cannot_hide_a_price_that_needs_confirmation() {
    let (_scratch, options) = fixture_import();
    let before = format!("{CROSSBOW_TEXT}; The Grotto, end chest");
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, &before);
    for root in [&options.previous_dir, &options.source_dir] {
        replace_text(root, CROSSBOW_XML, CROSSBOW_TEXT, &before);
    }
    let report = import_crossbow_change(&options, &before, &format!("{UNREADABLE}; Book Burning, end chest"));
    assert!(report.has_conflicts(), "{report}");
    single_price_notice(&report);
    let db = imported_database(&options);
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].quantity, 1);
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(CROSSBOW_TEXT));
}

#[test]
fn an_unrelated_drop_does_not_invalidate_a_written_price() {
    let (_scratch, options) = fixture_import();
    let text = "The Marketplace, Turn in various ingredients";
    replace_text(
        &options.source_dir,
        "Items/Alabaster of the Twelve.item",
        text,
        &format!("{text}; Book Burning, end chest"),
    );
    let report = import_ddobuilder(&options).unwrap();
    assert!(!report.needs_settlement(), "{report}");
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    let offer = ddo_etl::build::hand_ins::offer_prices(&db)
        .unwrap()
        .into_iter()
        .find(|o| o.owner == "Alabaster of the Twelve")
        .unwrap();
    assert_eq!(offer.stored.len(), 5);
}

fn add_book_trader(root: &Path) {
    add_vendor(root, "book-trader", "Book Trader");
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

#[test]
fn a_retirement_invalidates_the_same_text() {
    let (_scratch, options) = fixture_import();
    let text = "Morten Edgewright, Turn in Acrobat's Ring";
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, text);
    replace_text(&options.data_dir, CROSSBOW_FILE, "ingredient = \"Ethereal Ingot\"", "item = \"Acrobat's Ring\"");
    for root in [&options.previous_dir, &options.source_dir] {
        replace_text(root, CROSSBOW_XML, CROSSBOW_TEXT, text);
    }
    replace_text(
        &options.source_dir,
        "Items/Acrobat's Ring.item",
        "The Lost Seekers, End reward",
        "Temple of Elemental Evil Part One",
    );
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|e| e.category == "UNCONFIRMED PRICE" && e.detail.contains("retired item")),
        "{report}"
    );
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    assert!(db
        .query_row("SELECT is_legacy FROM items WHERE name='Acrobat''s Ring'", [], |r| r.get::<_, bool>(0))
        .unwrap());
    assert!(ddo_etl::build::hand_ins::price_differences(&db).unwrap().is_empty());
    let offer = crossbow_offer(&db);
    assert_eq!(offer.stored[0].item.as_deref(), Some("Acrobat's Ring"));
    assert_eq!(price_mark(&db, offer.id).as_deref(), Some(text));
    assert!(!ddo_etl::build::hand_ins::outstanding(&db).unwrap().iter().any(|entry| entry.name == offer.owner));
}

const SECOND: &str = "Book Trader, Turn in 4 Planar Shards";
const MARKET: &str = "The Marketplace, Turn in 1 Ethereal Ingot";

mod sequences {
    use super::*;
    use std::collections::BTreeMap;
    use std::fmt::Write;
    use toml::Value;

    const TWO: &str =
        "Morten Edgewright, Turn in 1 Ethereal Ingot; Book Burning, Turn in 4 Planar Shards to Book Trader";
    const CHANCE: &str = "Morten Edgewright, Turn in 1 Ethereal Ingot for a small chance";
    const CHEST: &str = "Book Burning, end chest";
    const TEXTS: [&str; 9] = [
        CROSSBOW_TEXT,
        "Morten Edgewright, Turn in 2 Ethereal Ingots",
        CHANCE,
        SECOND,
        CHEST,
        "Morten Edgewright, Turn in 1 Ethereal Ingot; Book Burning, end chest",
        UNREADABLE,
        "",
        TWO,
    ];

    struct Case {
        name: String,
        texts: [&'static str; 3],
        written: bool,
    }

    fn write_texts(root: &Path, cases: &[Case], augments: bool, step: usize) {
        let mut xml = String::new();
        for case in cases {
            let name = &case.name;
            let text = case.texts[step];
            if augments {
                write!(xml, "<Augment><Name>{name}</Name><Description>Trade test.\nDrops in: {text}</Description><MinLevel>1</MinLevel><Type>Blue</Type></Augment>").unwrap();
            } else {
                write!(xml, "<Item><Name>{name}</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><Description>Trade test.</Description><DropLocation>{text}</DropLocation></Item>").unwrap();
            }
        }
        if augments {
            std::fs::write(root.join("Augments/Trade.Augments.xml"), format!("<Augments>{xml}</Augments>")).unwrap();
        } else {
            std::fs::write(root.join("Items/Trade.item"), format!("<Items>{xml}</Items>")).unwrap();
        }
    }

    fn sources(
        options: &DdobuilderImportOptions,
        cases: &[Case],
        augments: bool,
        write_prices: bool,
    ) -> BTreeMap<String, Vec<Value>> {
        let db = imported_database(options);
        let paths = ddo_etl::tree::DataFilePaths::from_database(&db).unwrap();
        let table = if augments { "augments" } else { "items" };
        let mut ids = db.prepare(&format!("SELECT id FROM {table} WHERE name=?1")).unwrap();
        let mut result = BTreeMap::new();
        for case in cases {
            let id = ids.query_row([&case.name], |r| r.get(0)).unwrap();
            let path = input_file(&options.data_dir, paths.path(table, id).unwrap());
            let mut file: toml::Table = toml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            let mut rows = file.remove("source").map(|v| v.as_array().unwrap().clone()).unwrap_or_default();
            if write_prices && case.written {
                let vendor = rows
                    .iter()
                    .find(|r| r["kind"].as_str() == Some("vendor"))
                    .map_or("Morten Edgewright", |r| r["name"].as_str().unwrap())
                    .to_owned();
                rows.retain(|r| r["kind"].as_str() != Some("vendor"));
                let mut offer = toml::toml! { kind = "vendor"
                    price = [{ingredient = "Ethereal Ingot", quantity = 3}]
                };
                offer.insert("name".into(), vendor.into());
                if case.texts[0] != CHANCE {
                    offer.insert("is_rare".into(), true.into());
                }
                rows.push(Value::Table(offer));
                file.insert("source".into(), Value::Array(rows.clone()));
                std::fs::write(path, toml::to_string(&file).unwrap()).unwrap();
            }
            result.insert(case.name.clone(), rows);
        }
        result
    }

    fn check_sequences(augments: bool) {
        let mut cases = Vec::new();
        for first in TEXTS {
            for middle in TEXTS {
                for last in TEXTS {
                    for written in [false, true] {
                        cases.push(Case {
                            name: format!("Trade {:04}", cases.len()),
                            texts: [first, middle, last],
                            written,
                        });
                    }
                }
            }
        }
        let (scratch, mut options) = fixture_import();
        add_book_trader(&options.data_dir);
        write_texts(&options.source_dir, &cases, augments, 0);
        let first = import_ddobuilder(&options).unwrap();
        let initial = sources(&options, &cases, augments, true);
        let direct_dir = scratch.path().join("direct");
        copy_directory(&options.data_dir, &direct_dir);
        let run = |before, after| {
            write_texts(&options.previous_dir, &cases, augments, before);
            write_texts(&options.source_dir, &cases, augments, after);
            let report = import_ddobuilder(&options).unwrap();
            (sources(&options, &cases, augments, false), report)
        };
        let (middle, second) = run(0, 1);
        let (end, third) = run(1, 2);
        options.data_dir = direct_dir;
        write_texts(&options.previous_dir, &cases, augments, 0);
        let direct_report = import_ddobuilder(&options).unwrap();
        let direct = sources(&options, &cases, augments, false);
        assert_eq!(cases.len(), 1458);
        let mut failures = BTreeMap::new();
        for case in &cases {
            let name = &case.name;
            let [a, b, c] = case.texts;
            let mut require = |holds: bool, rule| {
                if !holds {
                    let (count, sample) = failures.entry(rule).or_insert((0, String::new()));
                    *count += 1;
                    if sample.is_empty() {
                        *sample = format!("{name} {:?} written={}", case.texts, case.written);
                    }
                }
            };
            let reported =
                |r: &DdobuilderImportReport| r.entries.iter().any(|e| e.needs_settlement() && e.detail.contains(name));
            if a == TWO {
                require(reported(&first), "several on addition");
                if !case.written {
                    require(initial[name].is_empty(), "no initial sources");
                }
            }
            for (old, new, from, to, report) in [
                (a, b, &initial, &middle, &second),
                (b, c, &middle, &end, &third),
                (a, c, &initial, &direct, &direct_report),
            ] {
                if new == TWO {
                    require(to[name] == from[name] && reported(report), "several trades preserve everything");
                } else if old == TWO {
                    let places = |rows: &[Value]| {
                        let mut sources = rows.to_vec();
                        for row in &mut sources {
                            if row["kind"].as_str() == Some("vendor") {
                                for field in ["price", "is_rare", "unconfirmed_price_from"] {
                                    row.as_table_mut().unwrap().remove(field);
                                }
                            }
                        }
                        sources
                    };
                    require(places(&from[name]) == places(&to[name]), "leaving several keeps sources");
                    require(reported(report), "leaving several reports");
                }
                if case.written {
                    let offer = to[name].iter().find(|r| r["kind"].as_str() == Some("vendor"));
                    require(
                        offer.is_some_and(|r| {
                            r["price"].as_array().unwrap().len() == 1
                                && r["price"][0]["quantity"].as_integer() == Some(3)
                                && r["price"][0]["ingredient"].as_str() == Some("Ethereal Ingot")
                        }),
                        "written price",
                    );
                    require(
                        offer.is_some_and(|r| {
                            r.get("is_rare").and_then(Value::as_bool).unwrap_or(false) == (a != CHANCE)
                        }),
                        "written rarity",
                    );
                }
            }
            let same = end[name] == direct[name];
            let one_trader =
                case.texts.iter().all(|s| s.starts_with("Morten Edgewright") && *s != TWO) || case.texts == [SECOND; 3];
            if !case.written && one_trader && c != UNREADABLE {
                require(same, "one trader");
            }
            let staged_needs_settlement = reported(&third);
            let direct_needs_settlement = reported(&direct_report);
            let kept_blanked_text = c.is_empty() && {
                let (table, field) = if augments { ("augments", "description") } else { ("items", "drop_location") };
                let text_field = format!("{table} {}.{field}", ddo_etl::tree::slug(name));
                third.entries.iter().any(|e| e.category == "BLANKED UPSTREAM, OURS KEPT" && e.detail == text_field)
            };
            require(
                same || staged_needs_settlement || direct_needs_settlement || kept_blanked_text,
                "silent divergence",
            );
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn item_trade_sequences() {
        check_sequences(false);
    }

    #[test]
    fn augment_trade_sequences() {
        check_sequences(true);
    }
}

enum Step<'a> {
    Import(&'a str, Expected),
    Confirm,
    RemoveBookTrader,
}

#[derive(Clone, Copy)]
enum Expected {
    Several(usize, usize),
    Marked,
    OtherVendor,
    DifferentPrice,
    Price(i64),
    Rare,
}

use Expected::*;
use Step::*;

fn assert_sources_unchanged(before: &Connection, after: &Connection) {
    let delta = ddo_etl::delta::database_delta(before, after).unwrap();
    for (key, change) in delta.arrays {
        assert_ne!(key.array, "source", "{}: {change:?}", key.owner);
    }
}

fn check_trades(initial: &str, two_offers: bool, steps: &[Step<'_>]) {
    use ddo_etl::build::hand_ins::{findings, move_hand_ins, offer_prices, price_differences, unconfirmed_prices};
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    add_vendor(&options.data_dir, "captain-xendros", "Captain Xendros");
    let description = format!("(Old Baba's Hut)\nDrops in U49 Quest: {initial}");
    replace_text(&options.data_dir, AUGMENT_FILE, "(Old Baba's Hut)", &description);
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, initial);
    fixture::append_to_file(input_file(&options.data_dir, AUGMENT_FILE), "\n[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n\n[[source.price]]\ningredient = \"Ethereal Ingot\"\nquantity = 1");
    if two_offers {
        for file in [CROSSBOW_FILE, AUGMENT_FILE] {
            let second = "[[source]]\nkind = \"vendor\"\nname = \"Book Trader\"\n\n[[source.price]]\ningredient = \"Planar Shard\"\nquantity = 4";
            replace_text(&options.data_dir, file, "[[source]]", &format!("{second}\n\n[[source]]"));
        }
    }
    let augment_xml = "Augments/Named.Augments.xml";
    for root in [&options.previous_dir, &options.source_dir] {
        replace_text(root, CROSSBOW_XML, CROSSBOW_TEXT, initial);
        replace_text(root, augment_xml, "(Old Baba's Hut)", &description);
    }
    let mut previous = initial;
    for step in steps {
        let &Import(current, expected) = step else {
            let db = imported_database(&options);
            let sql = match step {
                Confirm => {
                    "UPDATE vendor_offers SET unconfirmed_price_from=NULL WHERE unconfirmed_price_from IS NOT NULL"
                }
                RemoveBookTrader => {
                    "DELETE FROM vendor_offers WHERE vendor_id=(SELECT id FROM vendors WHERE name='Book Trader')"
                }
                Import(..) => unreachable!(),
            };
            assert_eq!(db.execute(sql, []).unwrap(), 2);
            export_database(&db, &options.data_dir).unwrap();
            continue;
        };
        let several = matches!(expected, Several(..));
        let before = several.then(|| imported_database(&options));
        for file in [CROSSBOW_XML, augment_xml] {
            replace_text(&options.source_dir, file, previous, current);
        }
        let report = import_ddobuilder(&options).unwrap();
        for file in [CROSSBOW_XML, augment_xml] {
            replace_text(&options.previous_dir, file, previous, current);
        }
        let multiple = |text: &str| text.split(';').filter(|s| names_hand_in(s)).count() > 1;
        let returning = multiple(previous) && !multiple(current);
        previous = current;
        let mut db = imported_database(&options);
        if let Some(before) = &before {
            assert_sources_unchanged(before, &db);
        }
        let offers = offer_prices(&db).unwrap();
        let owners = ["Ethereal Great Crossbow", "Perfect Silence"];
        let marked = matches!(expected, Marked | OtherVendor);
        for name in owners {
            if !several {
                let mut query = db
                    .prepare(
                        "SELECT s.kind,q.name,s.loot_type,s.chest FROM sources s
                    LEFT JOIN items i ON i.id=s.item_id LEFT JOIN augments a ON a.id=s.augment_id
                    LEFT JOIN quests q ON q.id=s.quest_id WHERE COALESCE(i.name,a.name)=?1 AND s.kind!='vendor'",
                    )
                    .unwrap();
                let others = query
                    .query_map([name], |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, String>(1)?,
                            r.get::<_, String>(2)?,
                            r.get::<_, String>(3)?,
                        ))
                    })
                    .unwrap()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .unwrap();
                let quest = current
                    .strip_suffix(", end chest")
                    .map(|q| ("quest".to_owned(), q.to_owned(), "chest".to_owned(), "end chest".to_owned()));
                assert_eq!(others, quest.into_iter().collect::<Vec<_>>(), "{name}: {report}");
            }
            let prices = offers.iter().filter(|o| o.owner == name).collect::<Vec<_>>();
            assert_eq!(prices.len(), if matches!(expected, Several(_, 2)) { 2 } else { 1 }, "{name}: {report}");
            for offer in prices {
                let (ingredient, quantity) = match offer.vendor.as_str() {
                    "Book Trader" => ("Planar Shard", 4),
                    "Morten Edgewright" => ("Ethereal Ingot", if let Price(n) = expected { n } else { 1 }),
                    other => panic!("{other}: {report}"),
                };
                assert_eq!(offer.stored.len(), 1, "{name}: {report}");
                assert_eq!(offer.stored[0].ingredient.as_deref(), Some(ingredient), "{name}: {report}");
                assert_eq!(offer.stored[0].quantity, quantity, "{name}: {report}");
                if !several {
                    assert_eq!(price_mark(&db, offer.id).as_deref(), marked.then_some(initial), "{name}: {report}");
                }
                let rare: bool =
                    db.query_row("SELECT is_rare FROM vendor_offers WHERE id=?1", [offer.id], |r| r.get(0)).unwrap();
                assert_eq!(rare, matches!(expected, Rare), "{name}: {report}");
            }
        }
        let red = findings(&db)
            .unwrap()
            .into_iter()
            .filter(|f| f.category != "KNOWN HAND-IN")
            .chain(price_differences(&db).unwrap())
            .chain(unconfirmed_prices(&db).unwrap())
            .collect::<Vec<_>>();
        let differences = matches!(expected, OtherVendor | DifferentPrice);
        assert_eq!(red.len(), 2 * usize::from(several || differences) + usize::from(marked), "{report}");
        for owner in owners {
            if let Several(count, offers) = expected {
                let reason =
                    format!("several traders are not supported (hand-ins: {count}, offers: {offers}): {current}");
                assert!(
                    red.iter().any(|f| f.category == "UNREAD HAND-IN" && f.name == owner && f.detail.contains(&reason)),
                    "{report}"
                );
            }
            if differences {
                assert!(red.iter().any(|f| f.category == "PRICE DIFFERS FROM TEXT" && f.name == owner), "{report}");
            }
            if marked {
                assert!(
                    red.iter().any(|f| f.category == "UNCONFIRMED PRICE"
                        && f.name.contains(owner)
                        && f.detail.contains(current)),
                    "{report}"
                );
            }
        }
        assert!(move_hand_ins(&mut db).unwrap().is_empty());
        let repeated = import_ddobuilder(&options).unwrap();
        assert_eq!((repeated.files.written, repeated.files.removed), (0, 0), "{repeated}");
        for (result, research) in [(&report, returning), (&repeated, false)] {
            assert!(!result.has_conflicts(), "{result}");
            assert_eq!(result.needs_settlement(), research || !red.is_empty(), "{result}");
            let notices = result.entries.iter().filter(|e| e.category == "NEEDS RESEARCH").collect::<Vec<_>>();
            assert_eq!(notices.len(), if research { 2 } else { 0 }, "{result}");
            if research {
                for (name, file) in owners.into_iter().zip(["ethereal-great-crossbow.toml", "perfect-silence.toml"]) {
                    assert!(notices.iter().any(|e| e.detail.contains(name) && e.path.ends_with(file)), "{result}");
                }
            }
            let notices = result
                .entries
                .iter()
                .filter(|e| {
                    matches!(
                        e.category,
                        "UNREAD HAND-IN" | "UNCONFIRMED PRICE" | "PRICE DIFFERS FROM TEXT" | "KNOWN HAND-IN SETTLED"
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(notices.len(), red.len(), "{result}");
            for f in &red {
                assert!(
                    notices.iter().any(|e| e.category == f.category && e.detail == format!("{}: {}", f.name, f.detail)),
                    "{result}"
                );
            }
        }
    }
}

#[test]
fn both_owners_keep_two_prices_when_only_the_marketplace_remains() {
    check_trades(
        &format!("{MARKET}; {SECOND}"),
        true,
        &[Import(MARKET, Several(1, 2)), RemoveBookTrader, Import(MARKET, Price(1))],
    );
}

#[test]
fn both_owners_keep_two_prices_when_only_morten_remains() {
    check_trades(
        &format!("{CROSSBOW_TEXT}; {SECOND}"),
        true,
        &[Import(CROSSBOW_TEXT, Several(1, 2)), RemoveBookTrader, Import(CROSSBOW_TEXT, Price(1))],
    );
}

#[test]
fn both_owners_leave_two_offers_alone_when_a_place_changes() {
    let before = format!("{CROSSBOW_TEXT}; Book Burning, Turn in 4 Planar Shards to Book Trader");
    check_trades(&before, true, &[Import(&before.replace("Book Burning", "New Library"), Several(2, 2))]);
}

#[test]
fn both_owners_keep_confirmation_when_only_a_chest_changes() {
    check_trades(
        CROSSBOW_TEXT,
        false,
        &[Import("Book Burning, end chest", Marked), Confirm, Import("The Grotto, end chest", Price(1))],
    );
}

#[test]
fn both_owners_follow_the_price_when_it_becomes_readable_again() {
    check_trades(
        CROSSBOW_TEXT,
        false,
        &[
            Import(UNREADABLE, Marked),
            Import("Morten Edgewright, Turn in 12 Strange Dust", Marked),
            Import("Morten Edgewright, Turn in 22 Strange Dust", Marked),
            Import("Morten Edgewright, Turn in 7 Ethereal Ingots", Price(7)),
        ],
    );
}

#[test]
fn both_owners_keep_their_price_when_the_trader_changes() {
    check_trades(CROSSBOW_TEXT, false, &[Import("Captain Xendros, Turn in 7 Ethereal Ingots", OtherVendor)]);
}

#[test]
fn both_owners_resume_with_the_written_price_after_several_hand_ins() {
    let pair = format!("{CROSSBOW_TEXT}; {SECOND}");
    check_trades(
        CROSSBOW_TEXT,
        false,
        &[
            Import(&pair, Several(2, 1)),
            Import(CROSSBOW_TEXT, Price(1)),
            Import(&pair, Several(2, 1)),
            Import("Morten Edgewright, Turn in 2 Ethereal Ingots", DifferentPrice),
        ],
    );
}

#[test]
fn both_owners_count_identical_and_headless_hand_ins() {
    check_trades(
        CROSSBOW_TEXT,
        false,
        &[
            Import(&format!("{CROSSBOW_TEXT}; {CROSSBOW_TEXT}"), Several(2, 1)),
            Import(&format!("{CROSSBOW_TEXT}; and turn in 4 Planar Shards"), Several(2, 1)),
        ],
    );
}

#[test]
fn both_owners_reject_two_offers_even_without_a_text_change() {
    check_trades(CROSSBOW_TEXT, true, &[Import(CROSSBOW_TEXT, Several(1, 2))]);
}

#[test]
fn both_owners_follow_a_small_chance() {
    check_trades(
        CROSSBOW_TEXT,
        false,
        &[Import(&format!("{CROSSBOW_TEXT} for a small chance"), Rare), Import(CROSSBOW_TEXT, Price(1))],
    );
}

#[test]
fn a_lost_augment_trade_blocks_the_visible_one_but_prose_does_not() {
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    let xml = "Augments/Named.Augments.xml";
    let mut before = format!("(Old Baba's Hut)\nDrops in U49 Quest: {CROSSBOW_TEXT}");
    for (root, file) in [(&options.data_dir, AUGMENT_FILE), (&options.previous_dir, xml), (&options.source_dir, xml)] {
        replace_text(root, file, "(Old Baba's Hut)", &before);
    }
    fixture::append_to_file(input_file(&options.data_dir, AUGMENT_FILE), "\n[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n\n[[source.price]]\ningredient = \"Ethereal Ingot\"\nquantity = 1");
    let original = imported_database(&options);
    let price = "Morten Edgewright, Turn in 7 Ethereal Ingots";
    for text in [price, "Book Burning, end chest"] {
        let after = format!("(Old Baba's Hut)\nDrop Location: {SECOND}\nDrops in U49 Quest: {text}");
        replace_text(&options.source_dir, xml, &before, &after);
        let report = import_ddobuilder(&options).unwrap();
        assert!(
            report.entries.iter().any(|e| e.category == "UNREAD HAND-IN"
                && e.detail.contains("Perfect Silence")
                && e.detail.contains(SECOND)
                && e.detail.contains(text)),
            "{report}"
        );
        let mut db = imported_database(&options);
        assert_sources_unchanged(&original, &db);
        assert!(ddo_etl::build::hand_ins::move_hand_ins(&mut db).unwrap().is_empty());
        replace_text(&options.previous_dir, xml, &before, &after);
        before = after;
    }
    replace_text(&options.source_dir, xml, &before, &format!("A trader exchanged it.\nDrops in: {price}"));
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|e| e.category == "NEEDS RESEARCH" && e.detail.contains("Perfect Silence")),
        "{report}"
    );
    assert!(
        !report.entries.iter().any(|e| e.category == "UNREAD HAND-IN" && e.detail.contains("Perfect Silence")),
        "{report}"
    );
}

#[test]
fn several_trades_leave_an_authored_event_reward_alone() {
    let (_scratch, options) = fixture_import();
    let before = imported_database(&options);
    let old: String =
        before.query_row("SELECT drop_location FROM items WHERE name='Bold Trinket'", [], |r| r.get(0)).unwrap();
    replace_text(
        &options.source_dir,
        "Items/Bold Trinket.item",
        &old,
        &format!("{CROSSBOW_TEXT}; Book Burning, Turn in 4 Planar Shards to Book Trader"),
    );
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN" && e.detail.contains("Bold Trinket")),
        "{report}"
    );
    assert_sources_unchanged(&before, &imported_database(&options));
}

#[test]
fn returning_to_one_trade_skips_absent_items_and_augments() {
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    let pair = format!("{CROSSBOW_TEXT}; {SECOND}");
    for (root, text) in [(&options.previous_dir, pair.as_str()), (&options.source_dir, CROSSBOW_TEXT)] {
        std::fs::write(root.join("Items/Missing.item"), format!("<Items><Item><Name>Missing Item</Name><MinLevel>1</MinLevel><EquipmentSlot><Trinket/></EquipmentSlot><DropLocation>{text}</DropLocation></Item></Items>")).unwrap();
        std::fs::write(root.join("Augments/Missing.Augments.xml"), format!("<Augments><Augment><Name>Missing Augment</Name><Description>Drops in: {text}</Description><MinLevel>1</MinLevel><Type>Blue</Type></Augment></Augments>")).unwrap();
    }
    let report = import_ddobuilder(&options).unwrap();
    for name in ["missing-item.toml", "missing-augment.toml"] {
        assert!(
            report.entries.iter().any(|e| e.category == "CHANGED UPSTREAM, ABSENT IN OURS" && e.path.ends_with(name)),
            "{report}"
        );
        assert!(!report.entries.iter().any(|e| e.category == "NEEDS RESEARCH" && e.path.ends_with(name)), "{report}");
    }
}

#[test]
fn several_trades_only_in_our_files_keep_the_original_sources() {
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    replace_text(&options.data_dir, CROSSBOW_FILE, CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT}; {SECOND}"));
    let before = imported_database(&options);
    replace_text(
        &options.source_dir,
        CROSSBOW_XML,
        CROSSBOW_TEXT,
        &format!("{CROSSBOW_TEXT}; Book Burning, end chest"),
    );
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN" && e.detail.contains("Ethereal Great Crossbow")),
        "{report}"
    );
    assert_sources_unchanged(&before, &imported_database(&options));
}

#[test]
fn removing_an_owner_with_several_trades_still_removes_its_sources() {
    let (_scratch, options) = fixture_import();
    let old: String = imported_database(&options)
        .query_row("SELECT drop_location FROM items WHERE name=?1", ["Alarphon's Staff"], |r| r.get(0))
        .unwrap();
    let pair = format!("{old}; {CROSSBOW_TEXT}");
    replace_text(&options.data_dir, "packs/eveningstar-challenge-pack/gear/alarphons-staff.toml", &old, &pair);
    let file = "Items/Alarphon's Staff.item";
    replace_text(&options.previous_dir, file, &old, &pair);
    std::fs::remove_file(input_file(&options.source_dir, file)).unwrap();
    let report = import_ddobuilder(&options).unwrap();
    let db = imported_database(&options);
    assert_eq!(
        db.query_row("SELECT count(*) FROM items WHERE name=?1", ["Alarphon's Staff"], |r| r.get::<_, i64>(0)).unwrap(),
        0,
        "{report}"
    );
    assert!(
        !report.entries.iter().any(|e| e.category == "NEEDS RESEARCH" && e.detail.contains("Alarphon's Staff")),
        "{report}"
    );
}

#[test]
fn several_hand_ins_keep_both_owners_sources_with_and_without_a_mark() {
    for place in ["Book Burning", "Treasure of Crystal Cove", "Eveningstar"] {
        let pair = format!("{CROSSBOW_TEXT}; {place}, Turn in 4 Planar Shards to Book Trader");
        check_trades(
            CROSSBOW_TEXT,
            false,
            &[
                Import(&pair, Several(2, 1)),
                Import(CROSSBOW_TEXT, Price(1)),
                Import("Book Burning, end chest", Marked),
                Import(&pair, Several(2, 1)),
            ],
        );
    }
}

#[test]
fn several_hand_ins_keep_a_known_challenge_source() {
    let (_scratch, options) = fixture_import();
    let before = imported_database(&options);
    let old: String =
        before.query_row("SELECT drop_location FROM items WHERE name=?1", ["Alarphon's Staff"], |r| r.get(0)).unwrap();
    replace_text(&options.source_dir, "Items/Alarphon's Staff.item", &old, &format!("{CROSSBOW_TEXT}; {SECOND}"));
    let report = import_ddobuilder(&options).unwrap();
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN" && e.detail.contains("Alarphon's Staff")),
        "{report}"
    );
    assert_sources_unchanged(&before, &imported_database(&options));
}

#[test]
fn a_new_item_with_several_hand_ins_gets_no_sources() {
    let (_scratch, options) = fixture_import();
    add_book_trader(&options.data_dir);
    let before = imported_database(&options);
    let item = std::fs::read_to_string(input_file(&options.source_dir, CROSSBOW_XML)).unwrap();
    std::fs::write(
        options.source_dir.join("Items/New Crossbow.item"),
        item.replace("Ethereal Great Crossbow", "New Crossbow")
            .replace(CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT}; Book Burning, Turn in 4 Planar Shards to Book Trader")),
    )
    .unwrap();
    let report = import_ddobuilder(&options).unwrap();
    assert_sources_unchanged(&before, &imported_database(&options));
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN"
            && e.detail.contains("New Crossbow")
            && e.detail.contains("hand-ins: 2, offers: 0")),
        "{report}"
    );
}

#[test]
fn an_augment_price_must_name_an_item_in_the_new_files() {
    let (_scratch, options) = fixture_import();
    fixture::append_to_file(input_file(&options.data_dir,AUGMENT_FILE),"\n[[source]]\nkind = \"vendor\"\nname = \"Morten Edgewright\"\n\n[[source.price]]\nitem = \"A Memento of Mori\"\nquantity = 1");
    std::fs::remove_file(input_file(&options.source_dir, "Items/A Memento of Mori.item")).unwrap();
    let error = import_ddobuilder(&options).unwrap_err();
    let detail = format!("{error:#}");
    assert!(detail.contains("A Memento of Mori") && detail.contains("Perfect Silence"), "{detail}");
}

#[test]
fn new_unpriced_and_newly_readable_offers_follow_the_same_rule() {
    let (_scratch, options) = fixture_import();
    let written = ddo_etl::build::hand_ins::offer_prices(&imported_database(&options))
        .unwrap()
        .into_iter()
        .find(|o| o.owner == "Alabaster of the Twelve")
        .unwrap()
        .stored;
    assert_eq!(written.len(), 5);
    replace_text(
        &options.source_dir,
        "Items/Alabaster of the Twelve.item",
        "The Marketplace, Turn in various ingredients",
        CROSSBOW_TEXT,
    );
    let source = std::fs::read_to_string(input_file(&options.source_dir, CROSSBOW_XML)).unwrap();
    std::fs::write(
        options.source_dir.join("Items/New Crossbow.item"),
        source.replace("Ethereal Great Crossbow", "New Crossbow").replace("1 Ethereal Ingot", "various ingredients"),
    )
    .unwrap();
    let report = import_ddobuilder(&options).unwrap();
    assert!(!report.entries.iter().any(|e| e.category == "UNCONFIRMED PRICE"), "{report}");
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN" && e.detail.contains("New Crossbow")),
        "{report}"
    );
    let mut db = Connection::open_in_memory().unwrap();
    build_from_data(&options.data_dir, &mut db).unwrap();
    let offers = ddo_etl::build::hand_ins::offer_prices(&db).unwrap();
    let alabaster = offers.iter().find(|o| o.owner == "Alabaster of the Twelve").unwrap();
    assert_eq!(alabaster.stored, written);
    assert_eq!(price_mark(&db, alabaster.id), None);
    assert!(
        report
            .entries
            .iter()
            .any(|e| e.category == "PRICE DIFFERS FROM TEXT" && e.detail.contains("Alabaster of the Twelve")),
        "{report}"
    );
}

#[test]
fn a_missing_price_is_reported_but_never_removed() {
    let (_scratch, options) = fixture_import();
    replace_text(
        &options.data_dir,
        CROSSBOW_FILE,
        "[[source.price]]\ningredient = \"Ethereal Ingot\"\nquantity = 1\n\n",
        "",
    );
    replace_text(&options.source_dir, CROSSBOW_XML, CROSSBOW_TEXT, "Morten Edgewright, Turn in various ingredients");
    let report = import_ddobuilder(&options).unwrap();
    assert!(!report.entries.iter().any(|e| e.category == "UNCONFIRMED PRICE"), "{report}");
    assert!(
        report.entries.iter().any(|e| e.category == "UNREAD HAND-IN"
            && e.detail.contains("Ethereal Great Crossbow")
            && e.detail.contains("various ingredients")),
        "{report}"
    );
}

#[test]
fn an_offer_at_the_wrong_vendor_is_a_difference_even_at_the_same_price() {
    let db = fixture::database(|root| {
        add_book_trader(root);
        replace_text(root, CROSSBOW_FILE, CROSSBOW_TEXT, &format!("{CROSSBOW_TEXT} to Book Trader"));
    });
    let differences = ddo_etl::build::hand_ins::price_differences(&db).unwrap();
    assert_eq!(differences.len(), 1);
    assert_eq!(differences[0].name, "Ethereal Great Crossbow");
    for name in ["Morten Edgewright", "Book Trader"] {
        assert!(differences[0].detail.contains(name), "{}", differences[0].detail);
    }
}

#[test]
fn a_changed_price_follows_the_text_unless_a_person_changed_it() {
    for (ours, new, expected) in [(1, 2, 2), (3, 2, 3), (3, 1, 3)] {
        let (_scratch, options) = fixture_import();
        let file = input_file(
            &options.data_dir,
            "packs/free-to-play/vendors/morten-edgewright/gear/ethereal-great-crossbow.toml",
        );
        let contents = std::fs::read_to_string(&file).unwrap();
        std::fs::write(&file, contents.replace("quantity = 1", &format!("quantity = {ours}"))).unwrap();
        let xml = input_file(&options.source_dir, "Items/Ethereal Great Crossbow.item");
        let text = std::fs::read_to_string(&xml).unwrap();
        std::fs::write(xml, text.replace("1 Ethereal Ingot", &format!("{new} Ethereal Ingot"))).unwrap();
        let report = import_ddobuilder(&options).unwrap();
        assert!(!report.has_conflicts(), "{report}");
        assert_eq!(report.entries.iter().any(|e| e.category == "PRICE DIFFERS FROM TEXT"), expected != new, "{report}");
        let mut db = Connection::open_in_memory().unwrap();
        build_from_data(&options.data_dir, &mut db).unwrap();
        assert_eq!(db.query_row("SELECT c.quantity FROM vendor_offer_costs c JOIN vendor_offers o ON o.id=c.offer_id JOIN items i ON o.owner_kind='item' AND o.owner_id=i.id WHERE i.name='Ethereal Great Crossbow'",[],|row|row.get::<_,i64>(0)).unwrap(),expected);
    }
}

fn moving_crossbow(text: &str, chest: Option<&str>) -> Connection {
    fixture::database(|root| {
        let file = "packs/unsourced/gear/macabre-great-crossbow.toml";
        replace_text(root, file, "Blue Water Inn, Turn in 40 Vistani Talismans", text);
        if let Some(quest) = chest {
            let known = "upstream/known-hand-ins.toml";
            replace_text(root, known, "name = \"Blue Water Inn\"\ncount = 2", "name = \"Blue Water Inn\"\ncount = 1");
            fixture::append_to_file(
                input_file(root, known),
                format!("\n[[row]]\nowner='item'\nkind='quest'\nname='{quest}'\ncount=1\nissue=84"),
            );
            fixture::append_to_file(
                input_file(root, file),
                format!("\n[[source]]\nkind='quest'\nname='{quest}'\nloot_type='chest'"),
            );
        }
    })
}

fn crossbow_chests(db: &Connection) -> Vec<(String, bool)> {
    db.prepare(
        "SELECT q.name,d.drop_text_segment IS NOT NULL FROM quest_drops d
        JOIN quests q ON d.quest_id=q.id JOIN items i ON i.id=d.owner_id
        WHERE d.owner_kind='item' AND i.name='Macabre Great Crossbow'",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

#[test]
fn a_lone_unrecorded_chest_needs_its_own_name_in_the_head() {
    use ddo_etl::build::hand_ins::{move_hand_ins, outstanding};
    let mut db = moving_crossbow("Book Burning, Turn in 2 Ethereal Ingots to Morten Edgewright", Some("The Grotto"));
    assert!(ddo_etl::build::hand_ins::findings(&db).unwrap().iter().all(|f| f.category == "KNOWN HAND-IN"));
    assert_eq!(crossbow_chests(&db), [("The Grotto".into(), false)]);
    assert!(move_hand_ins(&mut db).unwrap().is_empty());
    assert_eq!(crossbow_chests(&db), [("The Grotto".into(), false)]);
    assert!(outstanding(&db)
        .unwrap()
        .iter()
        .any(|entry| entry.name == "Macabre Great Crossbow" && entry.reason.contains("uncertain")));
}

#[test]
fn two_prices_for_one_vendor_do_not_stop_other_moves() {
    use ddo_etl::build::hand_ins::{move_hand_ins, outstanding};
    let mut db = fixture::database(|root| {
        replace_text(
            root,
            "packs/unsourced/gear/macabre-great-crossbow.toml",
            "Blue Water Inn, Turn in 40 Vistani Talismans",
            &format!("{CROSSBOW_TEXT}; Morten Edgewright, Turn in 4 Planar Shards"),
        );
        replace_text(
            root,
            "packs/unsourced/gear/nightmothers-great-crossbow.toml",
            "Blue Water Inn, Turn in 80 Vistani Totems",
            CROSSBOW_TEXT,
        );
    });
    let moved = move_hand_ins(&mut db).unwrap();
    assert_eq!(moved.len(), 1);
    assert!(moved[0].contains("Nightmother's Great Crossbow"));
    assert!(move_hand_ins(&mut db).unwrap().is_empty());
    assert_eq!(
        outstanding(&db)
            .unwrap()
            .iter()
            .filter(|e| e.name == "Macabre Great Crossbow" && e.reason.contains("several traders are not supported"))
            .count(),
        1
    );
}

#[test]
fn a_move_reports_a_chest_of_uncertain_origin_without_changing_either_quest() {
    let mut db = fixture::database(|root| {
        let path = input_file(root, "packs/unsourced/gear/macabre-great-crossbow.toml");
        let contents = std::fs::read_to_string(&path).unwrap().replace(
            "Blue Water Inn, Turn in 40 Vistani Talismans",
            "Book Burning, Turn in 2 Ethereal Ingots to Morten Edgewright",
        );
        std::fs::write(path,format!("{contents}\n[[source]]\nkind='quest'\nname='Book Burning'\nloot_type='chest'\n\n[[source]]\nkind='quest'\nname='The Grotto'\nloot_type='chest'\n")).unwrap();
    });
    let chests = |db: &Connection| {
        db.prepare("SELECT q.name,d.drop_text_segment IS NOT NULL FROM quest_drops d JOIN items i ON d.owner_kind='item' AND d.owner_id=i.id JOIN quests q ON q.id=d.quest_id WHERE i.name='Macabre Great Crossbow' ORDER BY q.name")
          .unwrap().query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
    };
    let before = chests(&db);
    assert_eq!(before, [("Book Burning".into(), true), ("The Grotto".into(), false)]);
    let moves = ddo_etl::build::hand_ins::move_hand_ins(&mut db).unwrap();
    assert_eq!(chests(&db), before);
    assert!(moves.is_empty());
    assert!(ddo_etl::build::hand_ins::outstanding(&db)
        .unwrap()
        .iter()
        .any(|entry| entry.name == "Macabre Great Crossbow" && entry.reason.contains("uncertain")));
}

#[test]
fn a_move_replaces_only_the_hand_in_and_keeps_a_separate_quest_drop() {
    let mut db = fixture::database(|root| {
        let path = input_file(root, "packs/unsourced/gear/macabre-great-crossbow.toml");
        let contents = std::fs::read_to_string(&path).unwrap().replace(
            "Blue Water Inn, Turn in 40 Vistani Talismans",
            "Book Burning; Treasure of Crystal Cove, Turn in 3 Ethereal Ingots to Morten Edgewright for a small chance",
        );
        std::fs::write(path,format!("{contents}\n[[source]]\nkind='quest'\nname='Book Burning'\nloot_type='chest'\n\n[[source]]\nkind='event'\nname='Treasure of Crystal Cove'\n")).unwrap();
    });
    assert_eq!(ddo_etl::build::hand_ins::move_hand_ins(&mut db).unwrap().len(), 1);
    assert!(ddo_etl::build::hand_ins::move_hand_ins(&mut db).unwrap().is_empty());
    let links=db.prepare("SELECT s.kind,s.is_rare FROM items i JOIN sources s ON s.item_id=i.id WHERE i.name='Macabre Great Crossbow' ORDER BY s.kind").unwrap().query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,bool>(1)?))).unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap();
    assert_eq!(links, [("quest".into(), false), ("vendor".into(), true)]);
    let offer = ddo_etl::build::hand_ins::offer_prices(&db)
        .unwrap()
        .into_iter()
        .find(|o| o.owner == "Macabre Great Crossbow")
        .unwrap();
    assert_eq!(offer.stored, offer.read.unwrap());
    assert_eq!(offer.stored[0].quantity, 3);
}

#[test]
fn nightforge_and_timeline_are_priced_offers_with_their_original_places() {
    let db = fixture::authored_database::read_only_authored_database();
    let count = |sql: &str| db.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
    assert_eq!(count("SELECT COUNT(*) FROM vendor_offers o JOIN vendors v ON v.id=o.vendor_id JOIN quests q ON q.id=v.quest_id JOIN items i ON o.owner_kind='item' AND i.id=o.owner_id JOIN vendor_offer_costs c ON c.offer_id=o.id JOIN crafting_ingredients g ON g.id=c.ingredient_id WHERE q.name='A Relic of a Sovereign Past' AND v.name='Galrias the Smith' AND i.name LIKE 'Nightforge%' AND g.name='Adamantine Ore' AND c.quantity BETWEEN 8 AND 15 AND NOT EXISTS(SELECT 1 FROM quest_drops d WHERE d.owner_kind='item' AND d.owner_id=i.id)"),13);
    assert_eq!(count("SELECT COUNT(*) FROM vendor_offers o JOIN vendors v ON v.id=o.vendor_id JOIN events e ON e.id=v.event_id JOIN vendor_offer_costs c ON c.offer_id=o.id JOIN vendor_currencies g ON g.id=c.currency_id WHERE o.owner_kind='item' AND e.name='Anniversary Party' AND v.name='Timeline Fragment Exchange' AND g.name='Timeline Fragment' AND c.quantity=50"),108);
    assert_eq!(count("SELECT COUNT(DISTINCT p.item_id) FROM source_places p JOIN events e ON e.id=p.event_id WHERE e.name='Anniversary Party'"),223);
    assert_eq!(count("SELECT COUNT(*) FROM events WHERE name='Timeline Fragment Exchange'"), 0);
    assert_eq!(count("SELECT COUNT(*) FROM quest_drops d JOIN items i ON d.owner_kind='item' AND d.owner_id=i.id JOIN quests q ON q.id=d.quest_id WHERE i.name='Tesyus' AND q.name='A Relic of a Sovereign Past' AND d.loot_type='chest'"),1);
    assert_eq!(ddo_etl::build::hand_ins::outstanding(&db).unwrap().len(), 545);
    assert_eq!(count("SELECT SUM(count) FROM known_hand_ins WHERE issue=84"), 83);
    assert_eq!(count("SELECT SUM(count) FROM known_hand_ins WHERE issue=212"), 462);
    let copy = tempfile::NamedTempFile::new().unwrap();
    db.execute("VACUUM INTO ?1", [copy.path().to_str().unwrap()]).unwrap();
    let mut moved = Connection::open(copy.path()).unwrap();
    assert!(ddo_etl::build::hand_ins::findings(&moved)
        .unwrap()
        .iter()
        .all(|finding| finding.category == "KNOWN HAND-IN"));
    assert!(ddo_etl::build::hand_ins::move_hand_ins(&mut moved).unwrap().is_empty());
}
