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
        trade.things,
        [
            (None, "Cloak of Night (level 16)"),
            (Some(150), "Piece of Darkest Chocolate"),
            (Some(40), "Pinch of Sinister Cinnamon"),
            (Some(80), "Shadowy Caramel")
        ]
    );
    let coins = HandIn::read("Dock Trader, Turn in 500 Silver Doubloon 200 Golden Doubloon").unwrap();
    assert_eq!(coins.things, [(Some(500), "Silver Doubloon"), (Some(200), "Golden Doubloon")]);
    let rare = HandIn::read(
        "The Spawn of Whisperdoom, Turn in Silver Goblet to the Ungurz Lieutenant for a small chance to get it",
    )
    .unwrap();
    assert!(rare.is_small_chance);
    assert_eq!(rare.giver, Some("the Ungurz Lieutenant"));
    assert_eq!(rare.things, [(None, "Silver Goblet")]);
    let common = HandIn::read("Hall, Turn in 1 Ore for a small chancellor").unwrap();
    assert!(!common.is_small_chance);
    let shards = HandIn::read("The Marketplace, TURN IN 10 Planar Shards from The Subterrane").unwrap();
    assert_eq!(shards.giver, None);
    assert_eq!(shards.things, [(Some(10), "Planar Shards")]);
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
        assert!(HandIn::read(&format!("Hall, Turn in {clause}")).is_err(), "{clause}");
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
        },
    )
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
