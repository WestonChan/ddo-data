use fixture::input_file;

mod fixture;

use ddo_etl::build::{build_database, unlinked_drop_segment_heads, unlinked_reward_givers, BuildReport};
use ddo_etl::corrections::Corrections;
use ddo_etl::map::source_alias::SourceAliases;
use ddo_etl::wiki::{WikiAdventurePack, WikiOverrides};
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::path::{Path, PathBuf};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn built_with(wiki: &WikiOverrides) -> (Connection, BuildReport) {
    built_from(&fixtures_dir().join("DataFiles"), wiki)
}

fn built_from(data_files_dir: &Path, wiki: &WikiOverrides) -> (Connection, BuildReport) {
    let mut db = Connection::open_in_memory().unwrap();
    let dataset_version = DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-02T00:00:00Z".into() };
    let report =
        build_database(fixture::groupings(), data_files_dir, wiki, &Corrections::default(), &mut db, &dataset_version)
            .unwrap();
    (db, report)
}

fn built_with_fixture_wiki() -> (Connection, BuildReport) {
    built_with(&WikiOverrides::from_database(&fixture::database(|_| {})).unwrap())
}

fn xml_source_with_eveningstar_challenges() -> tempfile::TempDir {
    let source = fixture::xml_source();
    let path = input_file(source.path(), "Challenges.xml");
    let original = std::fs::read_to_string(&path).unwrap();
    let changed = original.replace("Secrets of the Artificers", "Eveningstar Challenge Pack");
    assert_ne!(changed, original);
    std::fs::write(path, changed).unwrap();
    source
}

fn set_orb_crafting_source(root: &std::path::Path, system: &str) {
    let path = input_file(root, "packs/shared/crafting/thunder-forged/gear/thunder-forged-orb.toml");
    let original = std::fs::read_to_string(&path).unwrap();
    let changed = original.replace("name = \"Thunder-Forged\"", &format!("name = {system:?}"));
    assert_ne!(changed, original);
    std::fs::write(path, changed).unwrap();
}

fn source_rows(db: &Connection, loot_name: &str) -> Vec<String> {
    let mut statement = db
        .prepare(
            "SELECT s.kind || ' ' || COALESCE(q.name, c.name, sg.name, p.name, cs.name, v.name, e.name, s.character_level)
                    || ' ' || s.is_rare
               FROM sources s LEFT JOIN quests q ON q.id = s.quest_id LEFT JOIN quest_chains c ON c.id = s.chain_id
               LEFT JOIN sagas sg ON sg.id = s.saga_id LEFT JOIN adventure_packs p ON p.id = s.pack_id
               LEFT JOIN crafting_systems cs ON cs.id = s.crafting_system_id
               LEFT JOIN vendors v ON v.id = s.vendor_id LEFT JOIN events e ON e.id = s.event_id
               LEFT JOIN items i ON i.id = s.item_id LEFT JOIN augments a ON a.id = s.augment_id
              WHERE COALESCE(i.name, a.name) = ?1 ORDER BY 1",
        )
        .unwrap();
    statement.query_map([loot_name], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

fn unlinked_heads(db: &Connection) -> Vec<String> {
    unlinked_drop_segment_heads(db).unwrap().into_iter().map(|head| head.head).collect()
}

#[test]
fn series_rewards_require_every_quest_to_be_free() {
    let source = fixture::xml_source();
    let challenges = input_file(source.path(), "Challenges.xml");
    let xml = std::fs::read_to_string(&challenges).unwrap();
    std::fs::write(challenges, xml.replace("<AdventurePack>Free to Play</AdventurePack>", "")).unwrap();
    let mut wiki = WikiOverrides::from_database(&fixture::database(|_| {})).unwrap();
    for (other, expected) in
        [("Project Nemesis", false), ("Dr. Rushmore's Mansion - Behind the Door", false), ("Redemption", true)]
    {
        let quests = vec!["The Grotto".to_string(), other.to_string()];
        wiki.quest_chains[0].quests = quests.clone();
        wiki.sagas.iter_mut().find(|saga| saga.name == "Masterminds of Sharn").unwrap().quests = quests;
        let (db, _) = built_from(source.path(), &wiki);
        for kind in ["quest_chain", "saga"] {
            let free: bool = db
                .query_row(
                    "SELECT coalesce(max(p.is_free_to_play), 0) FROM sources s
                 LEFT JOIN sagas saga ON saga.id = s.saga_id
                 LEFT JOIN loot_adventure_packs lp ON lp.source_id = s.id
                 LEFT JOIN adventure_packs p ON p.id = lp.pack_id
                 WHERE s.kind = ?1 AND (s.chain_id IS NOT NULL OR saga.name = 'Masterminds of Sharn') GROUP BY s.kind",
                    [kind],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(free, expected, "{kind} with {other}");
        }
    }
}

#[test]
fn loot_adventure_packs_has_one_row_per_loot_pack_and_source() {
    let mut wiki = WikiOverrides::from_database(&fixture::database(|_| {})).unwrap();
    wiki.crafting_systems.iter_mut().find(|system| system.name == "Thunder-Forged").unwrap().pack =
        Some("Free to Play".into());
    wiki.quest_chains[0].pack = Some("Masterminds of Sharn".into());
    let (db, _) = built_from(xml_source_with_eveningstar_challenges().path(), &wiki);
    let mut statement = db
        .prepare(
            "SELECT p.name, packs.source_kind FROM loot_adventure_packs packs
         JOIN adventure_packs p ON p.id = packs.pack_id
         LEFT JOIN items i ON i.id = packs.item_id LEFT JOIN augments a ON a.id = packs.augment_id
         WHERE COALESCE(i.name, a.name) = ?1 ORDER BY p.name, packs.source_kind, packs.source_id",
        )
        .unwrap();
    for (loot_name, expected_packs) in [
        ("Acrobat's Ring", vec![("Free to Play", "quest_chain")]),
        ("Thunder-Forged Orb", vec![("Free to Play", "crafting_system")]),
        ("Ethereal Great Crossbow", vec![("Free to Play", "vendor")]),
        ("Alarphon's Staff", vec![("Eveningstar Challenge Pack", "challenge")]),
        ("Light Crossbow of the Golden Age", vec![("Magic of Myth Drannor", "adventure_pack")]),
        ("Lunar Gem of Magical Protection (Heroic)", vec![("Magic of Myth Drannor", "quest")]),
        ("Bold Trinket", vec![]),
        ("Blood-Red Lenses", vec![]),
        ("Visor of Fraz-Urb'luu", vec![]),
    ] {
        let packs = statement
            .query_map([loot_name], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let expected_packs: Vec<_> =
            expected_packs.into_iter().map(|(pack, kind)| (pack.to_string(), kind.to_string())).collect();
        assert_eq!(packs, expected_packs, "{loot_name}");
    }
    let duplicated_rows: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM (SELECT 1 FROM loot_adventure_packs
         GROUP BY item_id, augment_id, pack_id, source_kind, source_id HAVING COUNT(*) > 1)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(duplicated_rows, 0);
    let mismatched_sources: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM loot_adventure_packs packs LEFT JOIN sources s ON s.id = packs.source_id
         WHERE s.id IS NULL OR s.kind <> packs.source_kind
         OR s.item_id IS NOT packs.item_id OR s.augment_id IS NOT packs.augment_id",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(mismatched_sources, 0);
    let saga_rows: Vec<(String, i64)> = db
        .prepare(
            "SELECT p.name, COUNT(*) FROM loot_adventure_packs packs JOIN adventure_packs p ON p.id = packs.pack_id
         JOIN items i ON i.id = packs.item_id WHERE i.name = 'Five Rings' AND packs.source_kind = 'saga'
         GROUP BY p.id ORDER BY p.name",
        )
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(saga_rows, [("Chill of Ravenloft".into(), 2), ("Masterminds of Sharn".into(), 2)]);
}

#[test]
fn links_an_item_to_the_crafting_system_its_drop_text_or_station_names() {
    let (db, report) = built_with_fixture_wiki();
    assert_eq!(
        source_rows(&db, "Visor of Fraz-Urb'luu"),
        ["crafting_system Catalyst Crafting 0"],
        "'Catalyst Crafting, Turn in Visor of the Flesh Render Guards, ...'"
    );
    assert_eq!(
        source_rows(&db, "Thunder-Forged Orb"),
        ["crafting_system Thunder-Forged 0"],
        "'Magma Forge, Crafted from various ingredients', Magma Forge being Thunder-Forged's station"
    );
    assert_eq!(source_rows(&db, "Test Cannith Crafted Ring"), ["crafting_system Test Upgrade Altar 0"]);
    assert_eq!(report.drop_text_crafting_system_source_count, 4);
    let heads = unlinked_heads(&db);
    assert!(!heads.iter().any(|head| head == "Catalyst Crafting" || head == "Magma Forge"), "{heads:?}");
}

#[test]
fn links_a_wiki_item_to_the_crafting_system_its_drop_text_names() {
    let ours = fixture::database(|root| {
        std::fs::write(
            root.join("packs/unsourced/gear/test-catalysed-ring.toml"),
            r#"
name = "Test Catalysed Ring"
is_wiki_only = true
slot = "Ring"
item_category = "Jewelry"
minimum_level = 30
drop_location = "Catalyst Crafting, Turn in a test ring at the Strange Catalyst Forge"
"#,
        )
        .unwrap();
    });
    let (db, report) = built_with(&WikiOverrides::from_database(&ours).unwrap());
    assert_eq!(source_rows(&db, "Test Catalysed Ring"), ["crafting_system Catalyst Crafting 0"]);
    assert_eq!(report.drop_text_crafting_system_source_count, 5);
}

#[test]
fn links_no_crafting_system_the_data_files_lack() {
    let (db, report) = built_with(&WikiOverrides::default());
    assert_eq!(source_rows(&db, "Visor of Fraz-Urb'luu"), Vec::<String>::new());
    assert_eq!(report.drop_text_crafting_system_source_count, 0);
    assert!(unlinked_heads(&db).iter().any(|head| head == "Catalyst Crafting"));
}

#[test]
fn every_crafting_station_and_vendor_alias_names_a_wiki_crafting_system_or_vendor() {
    let ours = fixture::authored_database::read_only_authored_database();
    let wiki = WikiOverrides::from_database(&ours).unwrap();
    let crafting_system_names: Vec<String> = wiki.crafting_systems.into_iter().map(|system| system.name).collect();
    let vendor_names: Vec<String> = wiki.vendors.into_iter().map(|vendor| vendor.name).collect();
    let aliases = SourceAliases::embedded().unwrap();
    assert!(!aliases.crafting_systems.is_empty() && !aliases.challenges.is_empty() && !aliases.vendors.is_empty());
    for alias in &aliases.crafting_systems {
        assert!(crafting_system_names.contains(&alias.system), "{alias:?} names no system in the canonical data tree");
    }
    for alias in &aliases.vendors {
        assert!(vendor_names.contains(&alias.vendor), "{alias:?} names no vendor in the canonical data tree");
    }
}

#[test]
fn no_alias_repeats_the_name_of_a_wiki_crafting_system() {
    let ours = fixture::authored_database::read_only_authored_database();
    let wiki = WikiOverrides::from_database(&ours).unwrap();
    let aliases = SourceAliases::embedded().unwrap();
    let challenge_texts = aliases.challenges.iter().map(|alias| &alias.text);
    let crafting_system_texts = aliases.crafting_systems.iter().map(|alias| &alias.text);
    let vendor_texts = aliases.vendors.iter().map(|alias| &alias.text);
    let repeated_names: Vec<&String> = challenge_texts
        .chain(crafting_system_texts)
        .chain(vendor_texts)
        .filter(|text| wiki.crafting_systems.iter().any(|system| system.name.eq_ignore_ascii_case(text)))
        .collect();
    assert!(repeated_names.is_empty(), "a segment naming these systems needs no alias: {repeated_names:?}");
}

#[test]
fn rejects_an_alias_file_with_an_unknown_field_a_blank_text_or_a_repeated_text() {
    let alias = |text: &str| {
        format!("[[crafting_system]]\ntext = {text:?}\nsystem = \"Thunder-Forged\"\nreason = \"Its station.\"\n")
    };
    for (alias_file, broken_rule) in [
        (format!("{}colour = \"red\"\n", alias("Magma Forge")), "an unknown field"),
        (alias(" "), "a blank text"),
        (format!("{}{}", alias("Magma Forge"), alias("magma forge")), "a text listed twice"),
    ] {
        assert!(SourceAliases::from_toml_str(&alias_file).is_err(), "{broken_rule} must fail: {alias_file}");
    }
}

#[test]
fn links_an_item_his_text_gives_for_challenge_commendations_to_the_challenge_pack() {
    let (db, report) = built_from(xml_source_with_eveningstar_challenges().path(), &WikiOverrides::default());
    assert_eq!(
        source_rows(&db, "Alarphon's Staff"),
        ["challenge Eveningstar Challenge Pack 0"],
        "'Eveningstar, Turn in 15 Commendations: ...' names the Eveningstar challenges' pack"
    );
    assert_eq!(report.drop_text_challenge_source_count, 1);
    assert!(!unlinked_heads(&db).iter().any(|head| head == "Eveningstar"));
}

fn chest_from_drop_location(drop_location: &str, source_kind: &str, source_slug: &str) -> Option<String> {
    let source = xml_source_with_eveningstar_challenges();
    let path = input_file(source.path(), "Items/Epic Ring of the Stalker.item");
    let original = std::fs::read_to_string(&path).unwrap();
    let changed = original.replace("Vaults of the Artificers, Turn in various ingredients", drop_location);
    assert_ne!(changed, original);
    std::fs::write(path, changed).unwrap();
    let mut wiki = WikiOverrides::default();
    wiki.adventure_packs
        .push(WikiAdventurePack { name: "The Isle of Dread".into(), file_name: "the-isle-of-dread".into() });
    let (db, _) = built_from(source.path(), &wiki);
    db.query_row(
        "SELECT s.chest FROM sources s JOIN items i ON i.id = s.item_id
         LEFT JOIN adventure_packs p ON p.id = s.pack_id LEFT JOIN quests q ON q.id = s.quest_id
         WHERE i.slug = 'epic-ring-of-the-stalker' AND s.kind = ?1 AND COALESCE(p.slug, q.slug) = ?2
           AND s.loot_type = 'chest'",
        [source_kind, source_slug],
        |row| row.get(0),
    )
    .unwrap()
}

#[test]
fn cormyrian_docents_turn_in_does_not_name_a_pack_chest() {
    let text = "Eveningstar Challenge Pack, Turn in various Eveningstar Challenge Pack ingredients";
    assert_eq!(chest_from_drop_location(text, "adventure_pack", "eveningstar-challenge-pack"), None);
}

#[test]
fn a_pack_alias_in_a_turn_in_does_not_start_a_new_chest() {
    let text = "The Isle of Dread, Turn in 10 Isle of Dread tokens";
    assert_eq!(chest_from_drop_location(text, "adventure_pack", "the-isle-of-dread"), None);
}

#[test]
fn a_quest_repeated_inside_a_turn_in_has_no_chest_until_a_separate_drop_names_one() {
    let text = "Book Burning, Turn in 10 Book Burning tokens";
    for (suffix, expected) in [
        ("", None),
        ("; Book Burning, end chest", Some("end chest")),
        (". Book Burning, side chest", Some("side chest")),
    ] {
        assert_eq!(chest_from_drop_location(&format!("{text}{suffix}"), "quest", "book-burning").as_deref(), expected);
    }
}

#[test]
fn reports_a_challenge_alias_whose_pack_the_build_lacks() {
    let (db, report) = built_with(&WikiOverrides::default());
    assert_eq!(source_rows(&db, "Alarphon's Staff"), Vec::<String>::new());
    assert_eq!(report.drop_text_challenge_source_count, 0);
    assert!(
        report.unresolved_source_aliases.iter().any(|alias| alias == "Eveningstar"),
        "the fixtures carry no Eveningstar Challenge Pack: {:?}",
        report.unresolved_source_aliases
    );
}

#[test]
fn links_an_iconic_starter_item_to_the_level_that_earns_it() {
    let (db, report) = built_with(&WikiOverrides::default());
    assert_eq!(source_rows(&db, "Blood-Red Lenses"), ["starter 15 0"], "'Advance to level 15, End reward'");
    assert_eq!(report.drop_text_starter_source_count, 1);
    assert!(!unlinked_heads(&db).iter().any(|head| head.starts_with("Advance to level")));
    let reward_giver_names: Vec<String> =
        unlinked_reward_givers(&db).unwrap().into_iter().map(|reward_giver| reward_giver.name).collect();
    assert!(!reward_giver_names.iter().any(|name| name.starts_with("Advance to level")), "{reward_giver_names:?}");
}

fn vendor_prices(db: &Connection) -> Vec<(String, Option<String>, Option<i64>)> {
    let mut query = db
        .prepare(&format!(
            "SELECT item.name AS offered_item_name,{},cost.quantity
         FROM vendor_offers offer JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id
         LEFT JOIN vendor_offer_costs cost ON cost.offer_id=offer.id {}
         ORDER BY item.name,cost.sort_order",
            ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
            ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str()
        ))
        .unwrap();
    query
        .query_map([], |row| Ok((row.get("offered_item_name")?, row.get("name")?, row.get("quantity")?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn writes_the_wiki_vendors_and_events_with_the_items_they_list_and_his_text_names() {
    let (db, report) = built_with_fixture_wiki();
    let vendor: (String, String, String, String, String) = db
        .query_row(
            "SELECT v.name, v.location, p.name, v.provenance, v.wiki_url FROM vendors v JOIN adventure_packs p ON p.id = v.pack_id",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        vendor,
        (
            "Morten Edgewright".into(),
            "House Jorasco".into(),
            "Free to Play".into(),
            "wiki".into(),
            "https://ddowiki.com/page/Morten_Edgewright".into()
        )
    );
    assert_eq!(
        source_rows(&db, "Ethereal Great Crossbow"),
        ["vendor Morten Edgewright 0"],
        "'Morten Edgewright, Turn in 1 Ethereal Ingot', which the wiki file also lists"
    );
    assert!(source_rows(&db, "Alabaster of the Twelve").contains(&"vendor Morten Edgewright 0".to_string()));
    assert_eq!(
        vendor_prices(&db),
        [
            ("Alabaster of the Twelve".into(), Some("Planar Shard".into()), Some(10)),
            ("Alabaster of the Twelve".into(), Some("Fixture Trade Items".into()), Some(2)),
            ("Alabaster of the Twelve".into(), Some("Test Upgrade Token".into()), Some(3)),
            ("Alabaster of the Twelve".into(), Some("Ethereal Great Crossbow".into()), Some(1)),
            ("Alabaster of the Twelve".into(), Some("Fixture Attuned Weapons".into()), Some(1)),
            ("Ethereal Great Crossbow".into(), Some("Ethereal Ingot".into()), Some(1))
        ]
    );
    assert_eq!(source_rows(&db, "Bold Trinket"), ["event Treasure of Crystal Cove 0"]);
    assert!(source_rows(&db, "Acrobat's Ring").contains(&"event Treasure of Crystal Cove 0".to_string()));
    assert_eq!((report.wiki_vendor_count, report.vendor_item_count), (1, 2));
    assert_eq!((report.wiki_event_count, report.event_item_count), (1, 3));
    assert_eq!(
        (report.drop_text_vendor_source_count, report.drop_text_event_source_count),
        (1, 2),
        "the Crossbow; Bold Trinket and Ratkiller (legacy)"
    );
    let heads = unlinked_heads(&db);
    assert!(!heads.iter().any(|head| head == "Morten Edgewright" || head == "Treasure of Crystal Cove"), "{heads:?}");
}

#[test]
fn a_vendor_may_stand_in_a_pack_only_our_data_has() {
    let ours = fixture::database(|root| {
        for (path, contents) in [
            ("packs/our-own-pack/pack.toml", "name = \"Our Own Pack\"\n"),
            (
                "packs/our-own-pack/vendors/test-vendor/vendor.toml",
                "name = \"Test Vendor\"\nlocation = \"Test location\"\npack = \"Our Own Pack\"\n[[citation]]\nurl = \"https://ddowiki.com/page/Test\"\nread = \"2026-10-02\"\n",
            ),
        ] {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
    });
    let (db, _) = built_with(&WikiOverrides::from_database(&ours).unwrap());
    let vendor_pack: String = db
        .query_row(
            "SELECT pack.name FROM vendors vendor JOIN adventure_packs pack ON pack.id = vendor.pack_id WHERE vendor.name = 'Test Vendor'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(vendor_pack, "Our Own Pack");
}

#[test]
fn rejects_a_vendor_or_event_naming_an_item_or_pack_his_files_lack() {
    for (kind, missing_name) in [
        ("vendor", "No Such Item"),
        ("event", "No Such Item"),
        ("vendor", "Devil Assault"),
        ("event", "Cosmetic Jackorb"),
    ] {
        let ours = fixture::database(|root| {
            let owner = format!("Test {kind}");
            let path = root.join(format!("packs/shared/{kind}s/test-{kind}/{kind}.toml"));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let location = if kind == "vendor" { "location = \"Test location\"\n" } else { "" };
            let pack = if missing_name == "Devil Assault" { "pack = \"Devil Assault\"\n" } else { "" };
            std::fs::write(path, format!("name = {owner:?}\n{location}{pack}[[citation]]\nurl = \"https://ddowiki.com/page/Test\"\nread = \"2026-10-02\"\n")).unwrap();
            if missing_name != "Devil Assault" {
                if missing_name == "Cosmetic Jackorb" {
                    std::fs::write(root.join("upstream/excluded-items.toml"), "row = []\n").unwrap();
                }
                let path = root.join(format!("packs/unsourced/gear/{}.toml", ddo_etl::tree::slug(missing_name)));
                std::fs::write(path, format!("name = {missing_name:?}\nslot = \"Ring\"\nitem_category = \"Jewelry\"\nminimum_level = 1\n[[source]]\nkind = {kind:?}\nname = {owner:?}\n")).unwrap();
            }
        });
        let wiki = WikiOverrides::from_database(&ours).unwrap();
        let owner_file = if kind == "vendor" {
            &wiki.vendors.iter().find(|vendor| vendor.name == "Test vendor").unwrap().file_name
        } else {
            &wiki.events.iter().find(|event| event.name == "Test event").unwrap().file_name
        };
        let source = fixture::xml_source();
        if missing_name == "Devil Assault" {
            let quests_path = input_file(source.path(), "Quests.xml");
            let quests = std::fs::read_to_string(&quests_path).unwrap();
            std::fs::write(quests_path, quests.replace(missing_name, "Vault of Night")).unwrap();
        }
        let mut db = Connection::open_in_memory().unwrap();
        let dataset_version =
            DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-02T00:00:00Z".into() };
        let error = build_database(
            fixture::groupings(),
            source.path(),
            &wiki,
            &Corrections::default(),
            &mut db,
            &dataset_version,
        )
        .unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(missing_name) && message.contains(owner_file), "{message}");
        if missing_name == "Cosmetic Jackorb" {
            assert!(message.contains("left out of the items on purpose (cosmetic shield)"), "{message}");
        }
    }
}

#[test]
fn links_an_item_turned_in_at_a_place_to_the_vendor_an_alias_names_for_its_head_and_turn_in() {
    let ours = fixture::database(|root| {
        for name in ["Raam Lukresh", "Osah Lukresh", "Squire Rale", "Balkar Aislin"] {
            let path = root.join(format!("packs/shared/vendors/{}/vendor.toml", ddo_etl::tree::slug(name)));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("name = {name:?}\nlocation = \"Test location\"\n[[citation]]\nurl = \"https://ddowiki.com/page/Test_vendor\"\nread = \"2026-10-02\"\n")).unwrap();
        }
    });
    let (db, report) = built_with(&WikiOverrides::from_database(&ours).unwrap());
    assert_eq!(
        source_rows(&db, "Macabre Great Crossbow"),
        ["vendor Raam Lukresh 0"],
        "'Blue Water Inn, Turn in 40 Vistani Talismans'"
    );
    assert_eq!(
        source_rows(&db, "Nightmother's Great Crossbow"),
        ["vendor Osah Lukresh 0"],
        "'Blue Water Inn, Turn in 80 Vistani Totems', the same head as Raam Lukresh's"
    );
    assert_eq!(source_rows(&db, "Minos Legens"), ["vendor Balkar Aislin 0"]);
    assert_eq!(
        source_rows(&db, "Righteous Bracers"),
        ["vendor Squire Rale 0"],
        "'Necropolis, Turn in Dark Scarab Powder'"
    );
    assert_eq!(report.drop_text_vendor_source_count, 5, "the four above and the Ethereal Great Crossbow");
    let heads = unlinked_heads(&db);
    assert!(
        !heads.iter().any(|head| ["Blue Water Inn", "Tattered Tapestries", "Necropolis"].contains(&head.as_str())),
        "{heads:?}"
    );
}

#[test]
fn rejects_a_vendor_alias_repeating_a_head_and_turn_in_but_keeps_one_whose_turn_in_differs() {
    let alias = |contains: &str, vendor: &str| {
        format!(
            "[[vendor]]\ntext = \"Blue Water Inn\"\ncontains = {contains:?}\nvendor = {vendor:?}\nreason = \"Its turn-in.\"\n"
        )
    };
    let distinct_turn_ins =
        format!("{}{}", alias("Vistani Talismans", "Raam Lukresh"), alias("Vistani Totems", "Osah Lukresh"));
    let aliases = SourceAliases::from_toml_str(&distinct_turn_ins).unwrap();
    assert_eq!(aliases.vendors.len(), 2);
    let repeated = format!("{}{}", alias("Vistani Totems", "Raam Lukresh"), alias("vistani totems", "Osah Lukresh"));
    assert!(SourceAliases::from_toml_str(&repeated).is_err(), "{repeated}");
    assert!(SourceAliases::from_toml_str(&alias(" ", "Raam Lukresh")).is_err(), "a blank contains must fail");
}

#[test]
fn a_segment_naming_a_crafting_system_links_no_event() {
    let ours = fixture::database(|root| {
        set_orb_crafting_source(root, "Dusty System");
        for (directory, file, name, page_field) in [
            ("events/shared-event", "event.toml", "Shared Event", "wiki_url"),
            ("crafting/dusty-system", "crafting.toml", "Dusty System", "page"),
        ] {
            let path = root.join("packs/shared").join(directory).join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                path,
                format!("name = {name:?}\n{page_field} = \"https://ddowiki.com/page/Test_crafting\"\ncitation = []\n"),
            )
            .unwrap();
        }
    });
    let source = fixture::xml_source();
    for (item, original, replacement) in [
        (
            "Thunder-Forged Orb",
            "Magma Forge, Crafted from various ingredients",
            "Shared Event, Turn in 500 Copper Doubloon at Dusty System",
        ),
        ("Green Steel Weave Boots", "Altar of Fecundity, Manufactured Ingredient Recipes", "Shared Event, Chest"),
    ] {
        let path = input_file(source.path(), format!("Items/{item}.item"));
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains(original));
        std::fs::write(path, contents.replace(original, replacement)).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    build_database(
        fixture::groupings(),
        source.path(),
        &WikiOverrides::from_database(&ours).unwrap(),
        &Corrections::default(),
        &mut db,
        &DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-02T00:00:00Z".into() },
    )
    .unwrap();
    assert_eq!(source_rows(&db, "Thunder-Forged Orb"), ["crafting_system Dusty System 0"]);
    assert_eq!(source_rows(&db, "Green Steel Weave Boots"), ["event Shared Event 0"]);
}

#[test]
fn a_segment_naming_a_pack_chest_and_a_crafting_system_keeps_both_sources() {
    let ours = fixture::database(|root| {
        set_orb_crafting_source(root, "Cauldron of Cadence");
        let path = root.join("packs/shared/crafting/cauldron-of-cadence/crafting.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            path,
            "name = \"Cauldron of Cadence\"\npage = \"https://ddowiki.com/page/Cauldron_of_Cadence\"\ncitation = []\n",
        )
        .unwrap();
    });
    let source = fixture::xml_source();
    let quests_path = input_file(source.path(), "Quests.xml");
    let quests = std::fs::read_to_string(&quests_path).unwrap();
    std::fs::write(
        quests_path,
        quests.replace(
            "</Quests>",
            "<Quest><Name>Feywild source probe</Name><Patron>None</Patron><AdventurePack>Fables of the Feywild</AdventurePack><Favor>0</Favor><Levels size=\"1\">1</Levels><DoNotShow /></Quest></Quests>",
        ),
    )
    .unwrap();
    let item_path = input_file(source.path(), "Items/Thunder-Forged Orb.item");
    let contents = std::fs::read_to_string(&item_path).unwrap();
    let original = "Magma Forge, Crafted from various ingredients";
    assert!(contents.contains(original));
    std::fs::write(
        item_path,
        contents.replace(
            original,
            "Fables of the Feywild, any chest, or turn in 20 Chunks of Ferrocrystal at the Cauldron of Cadence",
        ),
    )
    .unwrap();
    let mut db = Connection::open_in_memory().unwrap();
    build_database(
        fixture::groupings(),
        source.path(),
        &WikiOverrides::from_database(&ours).unwrap(),
        &Corrections::default(),
        &mut db,
        &DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-02T00:00:00Z".into() },
    )
    .unwrap();
    assert_eq!(
        source_rows(&db, "Thunder-Forged Orb"),
        ["adventure_pack Fables of the Feywild 0", "crafting_system Cauldron of Cadence 0"]
    );
}

#[test]
fn a_segment_a_crafting_system_alias_matches_links_no_pack_or_challenge() {
    let ours = fixture::database(|root| {
        for name in ["Green Steel items", "Vaults of the Artificers"] {
            let path = root.join(format!("packs/shared/crafting/{}/crafting.toml", ddo_etl::tree::slug(name)));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                path,
                format!("name = {name:?}\npage = \"https://ddowiki.com/page/Test_crafting\"\ncitation = []\n"),
            )
            .unwrap();
        }
    });
    let source = xml_source_with_eveningstar_challenges();
    let quests_path = input_file(source.path(), "Quests.xml");
    let mut quests = std::fs::read_to_string(&quests_path).unwrap();
    for pack in ["Magma Forge", "Altar of Fecundity"] {
        quests = quests.replace("</Quests>", &format!("<Quest><Name>{pack} probe</Name><Patron>None</Patron><AdventurePack>{pack}</AdventurePack><Favor>0</Favor><Levels size=\"1\">1</Levels><DoNotShow /></Quest></Quests>"));
    }
    std::fs::write(quests_path, quests).unwrap();
    for (item, original, replacement) in [
        ("Alarphon's Staff", "Eveningstar, Turn in", "Eveningstar, Thunder-Forged, Turn in"),
        ("Thunder-Forged Orb", "Magma Forge, Crafted from various ingredients", "Magma Forge, Chest"),
        ("Green Steel Weave Boots", "Altar of Fecundity, Manufactured Ingredient Recipes", "Altar of Fecundity, Chest"),
        (
            "Legendary Green Steel Belt",
            "Altar of Fecundity, Manufactured Ingredient Recipes",
            "Altar of Fecundity, Chest",
        ),
    ] {
        let path = input_file(source.path(), format!("Items/{item}.item"));
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(contents.contains(original));
        std::fs::write(path, contents.replace(original, replacement)).unwrap();
    }
    let mut db = Connection::open_in_memory().unwrap();
    build_database(
        fixture::groupings(),
        source.path(),
        &WikiOverrides::from_database(&ours).unwrap(),
        &Corrections::default(),
        &mut db,
        &DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-10-02T00:00:00Z".into() },
    )
    .unwrap();
    let actual = [
        "Alarphon's Staff",
        "Thunder-Forged Orb",
        "Epic Ring of the Stalker",
        "Green Steel Weave Boots",
        "Legendary Green Steel Belt",
    ]
    .map(|name| source_rows(&db, name));
    assert_eq!(
        actual,
        [
            vec!["crafting_system Thunder-Forged 0"],
            vec!["crafting_system Thunder-Forged 0"],
            vec!["crafting_system Vaults of the Artificers 0"],
            vec!["crafting_system Green Steel items 0"],
            vec!["adventure_pack Altar of Fecundity 0"],
        ]
    );
}

#[test]
fn links_an_item_made_at_a_station_two_systems_share_to_the_one_its_minimum_level_falls_in() {
    let ours = fixture::database(|root| {
        for name in ["Green Steel items", "Legendary Green Steel items"] {
            let path = root.join(format!("packs/shared/crafting/{}/crafting.toml", ddo_etl::tree::slug(name)));
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("name = {name:?}\npage = \"https://ddowiki.com/page/Test_crafting\"\n[[citation]]\nurl = \"https://ddowiki.com/page/Test_crafting\"\nread = \"2026-10-02\"\n")).unwrap();
        }
    });
    let (db, report) = built_with(&WikiOverrides::from_database(&ours).unwrap());
    assert_eq!(
        source_rows(&db, "Green Steel Weave Boots"),
        ["crafting_system Green Steel items 0"],
        "'Altar of Fecundity, Manufactured Ingredient Recipes' at minimum level 11"
    );
    assert_eq!(
        source_rows(&db, "Legendary Green Steel Belt"),
        ["crafting_system Legendary Green Steel items 0"],
        "the same text at minimum level 26"
    );
    assert_eq!(report.drop_text_crafting_system_source_count, 6);
    assert!(!unlinked_heads(&db).iter().any(|head| head == "Altar of Fecundity"));
}

#[test]
fn rejects_crafting_system_aliases_whose_minimum_levels_overlap_but_keeps_ones_that_split_them() {
    let alias = |levels: &str, system: &str| {
        format!("[[crafting_system]]\ntext = \"Altar of Fecundity\"\n{levels}system = {system:?}\nreason = \"Its blanks.\"\n")
    };
    let split = format!(
        "{}{}",
        alias("max_minimum_level = 20\n", "Green Steel items"),
        alias("min_minimum_level = 21\n", "Legendary Green Steel items")
    );
    assert_eq!(SourceAliases::from_toml_str(&split).unwrap().crafting_systems.len(), 2);
    let overlapping = format!(
        "{}{}",
        alias("max_minimum_level = 21\n", "Green Steel items"),
        alias("min_minimum_level = 21\n", "Legendary Green Steel items")
    );
    assert!(SourceAliases::from_toml_str(&overlapping).is_err(), "{overlapping}");
    let empty_range = alias("min_minimum_level = 21\nmax_minimum_level = 20\n", "Green Steel items");
    assert!(SourceAliases::from_toml_str(&empty_range).is_err(), "{empty_range}");
}
