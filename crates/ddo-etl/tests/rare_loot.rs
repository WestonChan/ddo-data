mod fixture;
use ddo_etl::build::{build_database, BuildReport};
use ddo_etl::corrections::Corrections;
use ddo_etl::map::drop_location::{
    chest_following, chest_label, drop_text_in_description, marks_rare_loot, names_saga, quest_name_spans,
    reward_giver_name, saga_tier_credited_to,
};
use ddo_etl::wiki::WikiOverrides;
use ddo_model::enums::SagaTier;
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::path::PathBuf;

fn built_without_wiki() -> (Connection, BuildReport) {
    let mut db = Connection::open_in_memory().unwrap();
    let data_files_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles");
    let dataset_version = DatasetVersion { upstream_sha: "31ef0201".into(), built_at: "2026-09-20T00:00:00Z".into() };
    let report = build_database(
        fixture::groupings(),
        &data_files_dir,
        &WikiOverrides::default(),
        &Corrections::default(),
        &mut db,
        &dataset_version,
    )
    .unwrap();
    (db, report)
}

fn is_rare(db: &Connection, quest: &str, item: &str) -> Option<bool> {
    db.query_row(
        "SELECT ql.is_rare FROM sources ql JOIN quests q ON q.id = ql.quest_id JOIN items i ON i.id = ql.item_id
          WHERE q.name = ?1 AND i.name = ?2",
        [quest, item],
        |r| r.get(0),
    )
    .ok()
}

#[test]
fn marks_a_rare_chest_drop_from_maetrims_text_alone() {
    let (db, report) = built_without_wiki();
    assert_eq!(is_rare(&db, "Book Burning", "Buckler of the Golden Age"), Some(true), "'end chest (rare)'");
    assert_eq!(report.drop_text_rare_link_count, 1);
}

#[test]
fn leaves_unmarked_and_rare_encounter_drops_common() {
    let (db, _) = built_without_wiki();
    assert_eq!(is_rare(&db, "The Cursed Crypt", "Docent of Defiance"), Some(false));
    assert_eq!(
        is_rare(&db, "Land of Lamordia", "Gravekeeper's Docent"),
        Some(false),
        "'red-named rare encounter chests' names a rare monster, not rare loot"
    );
}

#[test]
fn classifies_drop_text_segments_by_their_rarity_marker() {
    for rare in [
        "Book Burning, end chest (rare)",
        "The Final Draw, end chest (rare )",
        "Ruins of Myth Drannor, Yegora 's chest (RARE)",
        "Magic of Myth Drannor, rare drop in any end chest",
        "also Rare Drop in any Sharn quest",
    ] {
        assert!(marks_rare_loot(rare), "{rare}");
    }
    for common in [
        "The Cursed Crypt, End Chest",
        "Land of Lamordia, red-named rare encounter chests",
        "The Borderlands, chest (Rare Encounters)",
        "Three-Barrel Cove (heroic), Brine 's Chest (Rare Encounter)",
        "Korthos Island, Any of the Rares",
    ] {
        assert!(!marks_rare_loot(common), "{common}");
    }
}

#[test]
fn labels_the_chest_named_after_a_quest_without_rarity_or_asides() {
    for (text_after_quest_name, expected_chest) in [
        (", end chest", Some("end chest")),
        (", End Chest", Some("end chest")),
        (", Althea's chest", Some("althea's chest")),
        (", Vornir Frosthelm's chest (rare)", Some("vornir frosthelm's chest")),
        (", end chest (rare )", Some("end chest")),
        (", rare drop in any end chest", Some("any end chest")),
        (" (heroic), Brine 's Chest (Rare Encounter)", Some("brine's chest")),
        (", red-named rare encounter chests", Some("red-named rare encounter chests")),
        (": Any Feywild rare encounter chest.", Some("any feywild rare encounter chest")),
        ("", None),
        (" (rare)", None),
        (",  ", None),
        (" and ", None),
        (", Rantha 's chest &amp", Some("rantha's chest")),
        (" (wilderness), Rare Chests, and ", Some("rare chests")),
        (", any legendary end chest or ", Some("any legendary end chest")),
        (", end chest, and, ", Some("end chest")),
        (" and visits to the Cerulean Hills and ", None),
        (", or ", None),
        (", End Chest, End Reward", Some("end chest")),
        (", end chest,end reward", Some("end chest")),
        (", end reward,end chest", Some("end chest")),
        (", end reward", None),
        (", Reward", None),
        (", end chest and end reward", Some("end chest")),
    ] {
        assert_eq!(chest_label(text_after_quest_name).as_deref(), expected_chest, "{text_after_quest_name:?}");
    }
}

#[test]
fn chest_labels_join_possessives_and_preserve_opening_quotes() {
    for (text, expected) in [
        ("Althea (rare)  's chest", "althea's chest"),
        ("Althea 's: end chest", "althea's: end chest"),
        ("Hero 's-chest", "hero's-chest"),
        ("Dragon ’s: left chest", "dragon’s: left chest"),
        ("Bluto 's+end chest", "bluto's+end chest"),
        ("Garos ' chest", "garos' chest"),
        ("Dinks ' chest", "dinks' chest"),
        ("Dorris ’ chests", "dorris’ chests"),
        ("Brine ’s chest", "brine’s chest"),
        ("Ancient Mummy 's, Dragon 's or Whisper 's chest", "ancient mummy's, dragon's or whisper's chest"),
        ("Kukennama 's/eliminate the clan chest", "kukennama's/eliminate the clan chest"),
        ("maz'il'tilnik 's or herli'nak the untamed 's chest", "maz'il'tilnik's or herli'nak the untamed's chest"),
        ("end chest, 'granny' optional chest", "end chest, 'granny' optional chest"),
        ("'supply camp' end chest", "'supply camp' end chest"),
        ("the 'supply camp' end chest", "the 'supply camp' end chest"),
    ] {
        assert_eq!(chest_label(text).as_deref(), Some(expected), "{text}");
        assert_eq!(chest_label(expected).as_deref(), Some(expected), "{expected}");
    }
}

#[test]
fn chest_labels_end_at_the_last_clause_naming_a_chest() {
    for (text, expected) in [
        (", any chest, or turn in 20 Chunks of Ferrocrystal at the Cauldron of Cadence", "any chest"),
        (", any chest or trade with Steps Obliss", "any chest"),
        (", end chest, or Legendary version of Epic Privateer's Leathers", "end chest"),
        (", End chest or Legendary version of Epic Belt of the Black Abishai", "end chest"),
        (", end chest, or Legendary version of Sir Squilliam IV, Esq", "end chest"),
        (", Sahuagin High Priestess 's chest, Non-Warforged Clerics, Favored Souls, Fighters, and Paladins", "sahuagin high priestess's chest"),
        (", End chest, Strahd Rune turn-in", "end chest"),
        (" : Random spawn after opening any chest. Default spawn rate is 0% on Normal, 2.5% on Hard, and 5% on Elite.", "random spawn after opening any chest"),
        (", end chest or chestnuts", "end chest"),
        (", chest after defeating Burket and Snarla", "chest after defeating burket and snarla"),
        (", end reward or side chest and end reward, last chest, extra", "side chest, last chest"),
    ] {
        assert_eq!(chest_label(text).as_deref(), Some(expected), "{text}");
    }
}

#[test]
fn other_ways_to_get_an_item_and_continued_source_lists_have_no_chest() {
    for text in [
        ", Turn in 10 Adamantine Ore",
        ", Turn in given by Rudolph van Richten",
        ", Special quest only temporary weapon",
        ", Upgraded form of Dull Dagger",
        ", turn in",
        ", end reward, or turn in 12 adamantine ore",
        " or Getting Ahead in Lordsmarch Palace",
        " and the Lich, Hayweird Foundry, or Getting Ahead in Lordsmarch Palace",
    ] {
        assert_eq!(chest_label(text), None, "{text}");
    }
}

#[test]
fn chest_labels_keep_whole_lists_and_places_without_the_word_chest() {
    for label in [
        "end chest, the other chest",
        "end chest and chestnuts",
        "chest after defeating burket and snarla",
        "theater, rest room or end chests",
        "first 2 cultists, supply room chest",
        "end chest + some other chests",
        "cholthulzz chest, mentau chest, high priest of vol chest, cinnis chest",
        "chest in any of the three rooms after the 2nd aspect",
        "end chest, rescue yesper from the dungeons optional chest",
        "either end-chest",
        "all rare encounters",
        "green key room",
        "phase 1",
        "found in fire pit",
        "turn inside the gate",
        "turn in the hall, side chest",
        "orchard",
        "chestnut grove, west wing",
    ] {
        assert_eq!(chest_label(label).as_deref(), Some(label), "{label}");
    }
}

#[test]
fn a_second_mention_of_relentless_does_not_extend_the_chest_into_the_turn_in() {
    let text = "Relentless, staff quarters chests, or turn in 25 Legendary Bleak Alternators, Conductors, Insulators, Resistors and Mementos at Wicked Viktranium Experiment Crafting in Ludendorf Wax Museum or the opening room of Relentless";
    let spans = quest_name_spans(text, "Relentless");
    assert_eq!(spans.len(), 2);
    assert_eq!(chest_following(text, spans[0].end, &spans).as_deref(), Some("staff quarters chests"));
}

#[test]
fn a_source_repeated_inside_another_way_to_get_an_item_gives_no_chest() {
    for text in [
        "Eveningstar Challenge Pack, Turn in various Eveningstar Challenge Pack ingredients",
        "Book Burning, Turn in 10 Book Burning tokens",
        "Book Burning, Upgraded form of Book Burning gear",
        "Book Burning, Special quest only Book Burning weapon",
    ] {
        let source = text.split_once(',').unwrap().0;
        let spans = quest_name_spans(text, source);
        assert_eq!(spans.len(), 2);
        assert_eq!(chest_following(text, spans[0].end, &spans), None, "{text}");
    }
}

#[test]
fn a_later_mention_can_supply_the_chest_after_a_connector_aside_or_reward() {
    for between in [", ", " and ", " or ", " (Heroic), ", ", and ", ", end reward or "] {
        let text = format!("The Chronoscope{between}The Chronoscope (Legendary), optional chests");
        let spans = quest_name_spans(&text, "The Chronoscope");
        assert_eq!(chest_following(&text, spans[0].end, &spans).as_deref(), Some("optional chests"), "{text}");
    }
}

#[test]
fn the_snitch_has_no_chest_in_the_night_revels_list() {
    let text = "obtained in The Snitch and the Lich, Hayweird Foundry, or Getting Ahead in Lordsmarch Palace";
    let spans = quest_name_spans(text, "The Snitch");
    assert_eq!(chest_following(text, spans[0].end, &spans), None);
}

#[test]
fn gives_quests_listed_together_the_chest_named_after_the_last_of_them() {
    let drop_location =
        "Lines of Supply, Breaking the Ranks and A Break in the Ice, end chest; Cold Snap, Althea's chest";
    let quest_name_spans: Vec<std::ops::Range<usize>> =
        ["Lines of Supply", "Breaking the Ranks", "A Break in the Ice", "Cold Snap"]
            .iter()
            .map(|quest_name| {
                let start = drop_location.find(quest_name).unwrap();
                start..start + quest_name.len()
            })
            .collect();
    let chests: Vec<Option<String>> =
        quest_name_spans.iter().map(|span| chest_following(drop_location, span.end, &quest_name_spans)).collect();
    assert_eq!(
        chests.iter().map(Option::as_deref).collect::<Vec<_>>(),
        [Some("end chest"), Some("end chest"), Some("end chest"), Some("althea's chest")]
    );
}

#[test]
fn finds_a_quest_name_spelt_with_other_capitals_or_spacing_only_as_whole_words() {
    let spans_of = |drop_text: &str, quest_name: &str| -> Vec<String> {
        quest_name_spans(drop_text, quest_name).into_iter().map(|span| drop_text[span].to_string()).collect()
    };
    assert_eq!(
        spans_of("Lines of Supply, A Break In the Ice, end chest", "A Break in the Ice"),
        ["A Break In the Ice"]
    );
    assert_eq!(spans_of("Quest: Wake me up  Inside", "Wake Me Up Inside"), ["Wake me up  Inside"]);
    assert!(
        spans_of("Fables of the Feywild, any chest", "The Feywild").is_empty(),
        "a lower-case first letter is prose"
    );
    assert!(spans_of("The pitiless ice", "The Pit").is_empty(), "a folded match must end at a word boundary");
    assert_eq!(spans_of("The Pitiless", "The Pit"), ["The Pit"], "an exact match needs no boundary, as before");
    assert_eq!(
        spans_of("and ToEE: Lower\nTemple Complex, rare encounter chests", "ToEE: Lower Temple Complex"),
        ["ToEE: Lower\nTemple Complex"],
        "a name his text wraps onto the next line"
    );
}

#[test]
fn gives_each_quest_its_own_chest_when_the_text_names_one_after_each() {
    let drop_location = "Isle of Dread (wilderness), Rare Chests, and All Hail the King end chest";
    let quest_name_spans: Vec<std::ops::Range<usize>> = ["Isle of Dread", "All Hail the King"]
        .iter()
        .flat_map(|quest_name| quest_name_spans(drop_location, quest_name))
        .collect();
    let chests: Vec<Option<String>> =
        quest_name_spans.iter().map(|span| chest_following(drop_location, span.end, &quest_name_spans)).collect();
    assert_eq!(chests.iter().map(Option::as_deref).collect::<Vec<_>>(), [Some("rare chests"), Some("end chest")]);
}

#[test]
fn reads_the_drop_text_after_drops_in_in_an_augment_description() {
    for (description, expected_drop_text) in [
        (
            "+2 Artifact Bonus to Strength\nDrops in: The House of Gems, end chest\nDinosaur Crisis, optional chest",
            Some("The House of Gems, end chest\nDinosaur Crisis, optional chest"),
        ),
        (
            "Wards against Slows.\nDrops in U48 Quest: The Knight who Cried Windmill",
            Some("The Knight who Cried Windmill"),
        ),
        (
            "Grants the feat \"Quick Draw\"\nDrops in U48: Any Feywild rare encounter chest.",
            Some("Any Feywild rare encounter chest."),
        ),
        ("Artifact bonus.\nDrops in; Dinosaur Crisis, optional chest", Some("Dinosaur Crisis, optional chest")),
        ("Drops in: Drop Location: ToEE: Lower\nTemple Complex", Some("ToEE: Lower\nTemple Complex")),
        ("Drops in; Isle of Dread, any chest", Some("Isle of Dread, any chest")),
        ("Drops in Isle of Dread, any chest", Some("Isle of Dread, any chest")),
        (
            "Acid on crits.\nDrops in: Drop Location: ToEE: First Level and Earth Temple",
            Some("ToEE: First Level and Earth Temple"),
        ),
        ("+2 Profane Bonus to Evocation DCs\nDrops in: ?", Some("?")),
        (
            "Crushing Wave.\nDrop Location: Ghost of a Chance (epic), puzzle chest",
            Some("Ghost of a Chance (epic), puzzle chest"),
        ),
        ("Drop Location: The Grotto\nDrops in U49 Quest: Book Burning", Some("The Grotto\nBook Burning")),
        ("Drops in: Book Burning\nDrop Location: The Grotto", Some("Book Burning\nThe Grotto")),
        ("Drop Location: The Grotto; Drops in: Book Burning", Some("The Grotto; Drops in: Book Burning")),
        ("+2 Artifact Bonus to Strength", None),
    ] {
        assert_eq!(drop_text_in_description(description).as_deref(), expected_drop_text, "{description:?}");
    }
}

#[test]
fn names_the_quest_chain_or_saga_a_reward_segment_credits() {
    for (segment, expected_name, is_saga) in [
        ("The Lost Seekers, End reward", Some("The Lost Seekers"), false),
        (" Masterminds of Sharn saga: Epic end reward", Some("Masterminds of Sharn"), true),
        (" or Dread saga legendary end reward", Some("Dread"), true),
        (" The Haunting of Saltmarsh (Epic) saga end reward", Some("The Haunting of Saltmarsh"), true),
        (" Return to Gianthold quest chain end reward", Some("Return to Gianthold"), false),
        (" The Ruins of Gianthold chain end reward", Some("The Ruins of Gianthold"), false),
        ("\nShadow Over Wheloon, Quest chain end reward (Heroic)", Some("Shadow Over Wheloon"), false),
        (" Masterminds of Sharn (Epic) end reward", Some("Masterminds of Sharn"), false),
        (
            " Menace of the Underdark: The Darkening, Quest chain end reward",
            Some("Menace of the Underdark: The Darkening"),
            false,
        ),
        (" rare drop in any legendary Sharn quest", None, false),
    ] {
        assert_eq!(reward_giver_name(segment).as_deref(), expected_name, "{segment:?}");
        assert_eq!(names_saga(segment), is_saga, "{segment:?}");
    }
}

#[test]
fn takes_a_saga_rewards_tier_from_the_words_after_the_sagas_last_mention() {
    for (segment, saga_name, expected_tier) in [
        (" Masterminds of Sharn saga: Epic end reward", "Masterminds of Sharn", Some(SagaTier::Epic)),
        (" or Dread saga legendary end reward", "Dread", Some(SagaTier::Legendary)),
        (
            "Vecna Unleashed, any legendary end chest or Vecna Unleashed (epic) saga end reward (Epic Hard or above)",
            "Vecna Unleashed",
            Some(SagaTier::Epic),
        ),
        ("Legendary loot; Some Saga saga end reward", "Some Saga", None),
    ] {
        assert_eq!(saga_tier_credited_to(segment, saga_name), expected_tier, "{segment:?}");
    }
}
