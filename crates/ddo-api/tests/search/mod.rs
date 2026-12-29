mod evidence;
mod matching_filters;
mod required_words;

use super::{
    app, authored_db_path, effect_name_fixture_state, fixture_db_path, fixture_state, fixture_state_with_data_edits,
    get_from_router, AppState, StatusCode,
};
use axum::Router;
use ddo_api::request_paths::NestedCollection;
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{MatchRank, SearchableText, TypedSearch};
use rusqlite::trace::TraceEventCodes;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

const SEARCH_WORD_LIMIT: usize = 20;
pub(super) fn card_lists(kind: SearchedKind) -> &'static [&'static str] {
    match kind {
        SearchedKind::AdventurePack => &["/v1/adventure-packs"],
        SearchedKind::Augment => &["/v1/augments", "/v1/crafting-systems/{slug}/augments"],
        SearchedKind::Class => &["/v1/classes"],
        SearchedKind::Clickie => &["/v1/clickies"],
        SearchedKind::CraftingSystem => &["/v1/crafting-systems"],
        SearchedKind::Effect => &["/v1/effects"],
        SearchedKind::EnhancementTree => &["/v1/enhancement-trees"],
        SearchedKind::Event => &["/v1/events"],
        SearchedKind::Feat => &["/v1/feats"],
        SearchedKind::Filigree => &["/v1/filigrees"],
        SearchedKind::GuildBuff => &["/v1/guild-buffs"],
        SearchedKind::Item => &["/v1/items"],
        SearchedKind::OptionalBuff => &["/v1/optional-buffs"],
        SearchedKind::Quest => &["/v1/quests"],
        SearchedKind::QuestChain => &["/v1/quest-chains"],
        SearchedKind::Race => &["/v1/races"],
        SearchedKind::Saga => &["/v1/sagas"],
        SearchedKind::SentientGem => &["/v1/sentient-gems"],
        SearchedKind::Set => &["/v1/sets"],
        SearchedKind::SocketOption => &["/v1/random-effects", "/v1/crafting-systems/{slug}/options"],
        SearchedKind::SocketOptionSet => &["/v1/socket-option-sets"],
        SearchedKind::Spell => &["/v1/spells"],
        SearchedKind::Stance => &["/v1/stances"],
        SearchedKind::Vendor => &["/v1/vendors"],
    }
}

const FIXTURE_LISTS_WITHOUT_A_NAME_OF_SEVERAL_WORDS: [&str; 4] =
    ["/v1/damage-types", "/v1/item-materials", "/v1/races", "/v1/weapon-abilities"];

fn authored_router() -> Router {
    app(AppState::open(authored_db_path()).unwrap())
}

async fn searchable_routes(router: &Router) -> Vec<String> {
    let (_, _, document) = get_from_router(router, "/v1/openapi.json").await;
    let searchable = document["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, methods)| {
            ["q", "limit"].iter().all(|name| {
                methods["get"]["parameters"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|parameter| parameter["in"] == "query" && parameter["name"] == *name)
            })
        })
        .map(|(route, _)| route.clone())
        .collect::<Vec<_>>();
    let listed = searchable.iter().map(String::as_str).collect::<BTreeSet<_>>();
    let cards = SearchedKind::ALL.into_iter().flat_map(card_lists).copied().collect::<BTreeSet<_>>();
    assert!(cards.is_subset(&listed), "{:?}", cards.difference(&listed));
    assert_eq!(listed.difference(&cards).count(), 8, "{:?}", listed.difference(&cards));
    searchable
}

async fn served_paths(router: &Router, route: &str) -> Vec<String> {
    match NestedCollection::for_route(route).unwrap() {
        None => vec![route.to_string()],
        Some(collection) => {
            collection.enumerate(|path| async move { Ok(get_from_router(router, &path).await.2) }).await.unwrap()
        }
    }
}

struct ServedList {
    path: String,
    rows: Vec<Value>,
}

impl ServedList {
    async fn from_path(router: &Router, path: &str, parameters: &[(&str, &str)]) -> Self {
        let parameters = [&[("limit", "10000")], parameters].concat();
        let query = serde_urlencoded::to_string(parameters).unwrap();
        let (status, _, page) = get_from_router(router, &format!("{path}?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{path}?{query}: {page}");
        let rows = page.as_object().unwrap().values().find_map(Value::as_array).unwrap().clone();
        assert_eq!(page["total"], rows.len(), "{path}?{query}");
        Self { path: path.to_string(), rows }
    }

    async fn searched(&self, router: &Router, typed: &str, parameters: &[(&str, &str)]) -> Self {
        Self::from_path(router, &self.path, &[&[("q", typed)], parameters].concat()).await
    }

    fn names(&self) -> impl Iterator<Item = &str> {
        self.rows.iter().map(served_name)
    }
}

fn served_name(row: &Value) -> &str {
    row["name"].as_str().or_else(|| row["label"].as_str()).unwrap()
}

fn rows_in_any_order(list: &ServedList) -> BTreeSet<String> {
    list.rows
        .iter()
        .cloned()
        .map(|mut row| {
            if row["matched"]["search"]["words"].is_array() {
                let words = row["matched"]["search"]["words"].as_array_mut().unwrap();
                words.sort_by_key(Value::to_string);
                let reasons = row["matched"]["reasons"].as_array_mut().unwrap();
                for reason in &mut *reasons {
                    reason["words"].as_array_mut().unwrap().sort_by_key(Value::to_string);
                }
                reasons.sort_by_key(Value::to_string);
            }
            row.to_string()
        })
        .collect()
}

fn with_words_reversed(name: &str) -> String {
    name.split_whitespace().rev().collect::<Vec<_>>().join(" ")
}

fn has_several_words(name: &str) -> bool {
    name.split_whitespace()
        .filter(|word| word.contains(char::is_alphabetic))
        .map(str::to_lowercase)
        .collect::<BTreeSet<_>>()
        .len()
        > 1
}

#[tokio::test]
async fn a_name_with_its_words_reversed_finds_the_same_rows_on_every_list() {
    let router = app(fixture_state());
    let mut findings = Vec::new();
    let mut lists_without_such_a_name = Vec::new();
    for route in searchable_routes(&router).await {
        let mut checked = false;
        for path in served_paths(&router, &route).await {
            let list = ServedList::from_path(&router, &path, &[]).await;
            let Some(name) = list.names().find(|name| has_several_words(name)) else { continue };
            checked = true;
            let in_order = list.searched(&router, name, &[]).await;
            let reversed = list.searched(&router, &with_words_reversed(name), &[]).await;
            if rows_in_any_order(&in_order) != rows_in_any_order(&reversed) || !reversed.names().any(|row| row == name)
            {
                let counts = (in_order.rows.len(), reversed.rows.len());
                findings.push(format!("{path} {name:?}: {} rows, reversed {}", counts.0, counts.1));
            }
        }
        if !checked {
            lists_without_such_a_name.push(route);
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
    assert_eq!(lists_without_such_a_name, FIXTURE_LISTS_WITHOUT_A_NAME_OF_SEVERAL_WORDS);
}

fn different_words(count: usize) -> String {
    (0..count).map(|number| format!("word{number}")).collect::<Vec<_>>().join(" ")
}

#[tokio::test]
async fn every_list_rejects_more_different_words_than_the_limit() {
    let router = app(fixture_state());
    let mut findings = Vec::new();
    for route in searchable_routes(&router).await {
        let path = ddo_api::request_paths::example_request_path(&router, &route).await.unwrap();
        let most_words = different_words(SEARCH_WORD_LIMIT);
        for (typed, expected_error) in [
            (most_words.clone(), None),
            (format!("{most_words} WORD0"), None),
            (
                different_words(SEARCH_WORD_LIMIT + 1),
                Some(format!("too many q words: 21; a search takes at most {SEARCH_WORD_LIMIT}")),
            ),
        ] {
            let query = serde_urlencoded::to_string([("q", &typed)]).unwrap();
            let (status, _, answer) = get_from_router(&router, &format!("{path}?{query}")).await;
            let expected_status = if expected_error.is_some() { StatusCode::BAD_REQUEST } else { StatusCode::OK };
            if status != expected_status || answer["error"].as_str() != expected_error.as_deref() {
                findings.push(format!("{route} {typed:?}: {status} {}", answer["error"]));
            }
            if status == StatusCode::OK && answer["total"] != 0 {
                findings.push(format!("{route} {typed:?}: {} rows hold none of the words", answer["total"]));
            }
        }
    }
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

#[tokio::test]
async fn too_many_words_are_rejected_before_the_database_is_read() {
    static STATEMENT_COUNT: AtomicUsize = AtomicUsize::new(0);
    let state = fixture_state();
    state
        .read_db(|db| {
            db.trace_v2(
                TraceEventCodes::SQLITE_TRACE_STMT,
                Some(|_| {
                    STATEMENT_COUNT.fetch_add(1, Ordering::SeqCst);
                }),
            );
            Ok(())
        })
        .await
        .unwrap();
    let router = app(state);
    for (word_count, reads_the_database) in [(SEARCH_WORD_LIMIT, true), (SEARCH_WORD_LIMIT + 1, false)] {
        let query = serde_urlencoded::to_string([("q", different_words(word_count))]).unwrap();
        for path in ["/v1/items", "/v1/effects", "/v1/spells"] {
            STATEMENT_COUNT.store(0, Ordering::SeqCst);
            get_from_router(&router, &format!("{path}?{query}")).await;
            assert_eq!(STATEMENT_COUNT.load(Ordering::SeqCst) > 0, reads_the_database, "{path} {word_count} words");
        }
    }
}

#[tokio::test]
async fn the_introduction_states_the_word_limit() {
    let (_, _, document) = get_from_router(&app(fixture_state()), "/v1/openapi.json").await;
    let introduction = document["info"]["description"].as_str().unwrap();
    for phrase in ["card text", "one set", "one compatible augment", "weakest word"] {
        assert!(introduction.contains(phrase), "missing {phrase} in the introduction");
    }
    assert!(introduction.contains(&format!("takes at most {SEARCH_WORD_LIMIT} different words")), "{introduction}");
}

#[tokio::test]
async fn every_served_name_can_be_searched_for_whole() {
    let router = authored_router();
    let mut searched_name_by_path = BTreeMap::new();
    for route in searchable_routes(&router).await {
        for path in served_paths(&router, &route).await {
            let parameters = if route == "/v1/items" { &[("include_legacy", "true")][..] } else { &[] };
            let list = ServedList::from_path(&router, &path, parameters).await;
            let word_count = |name: &&str| TypedSearch::from_text(name).map_or(0, |typed| typed.distinct_words().len());
            let Some(name) = list.names().max_by_key(word_count) else { continue };
            searched_name_by_path.insert(path.clone(), name.to_string());
            list.searched(&router, name, parameters).await;
        }
    }
    assert!(searched_name_by_path.len() > 30, "{searched_name_by_path:#?}");
}

fn rows_expected_for(typed: &str, list: &ServedList) -> Vec<Value> {
    let typed = TypedSearch::from_text(typed).unwrap();
    let mut ranked_rows = list
        .rows
        .iter()
        .filter_map(|row| Some((typed.rank(&SearchableText::of_name(served_name(row)))?, row.clone())))
        .collect::<Vec<_>>();
    ranked_rows.sort_by_key(|(rank, _)| *rank);
    ranked_rows.into_iter().map(|(_, row)| row).collect()
}

fn name_whose_search_changes_the_usual_order(list: &ServedList) -> Option<&str> {
    let lines = list.names().map(SearchableText::of_name).collect::<Vec<_>>();
    list.names().enumerate().find_map(|(position, name)| {
        let typed = TypedSearch::from_text(name)?;
        lines[..position]
            .iter()
            .any(|earlier| typed.rank(earlier).is_some_and(|rank| rank > MatchRank::NameStart))
            .then_some(name)
    })
}

#[tokio::test]
async fn an_exact_name_then_names_starting_with_the_text_come_before_a_lists_usual_order() {
    let router = authored_router();
    let mut reordered_routes = BTreeSet::new();
    for route in searchable_routes(&router).await {
        if matches!(route.as_str(), "/v1/items" | "/v1/effects") {
            continue;
        }
        for path in served_paths(&router, &route).await {
            let list = ServedList::from_path(&router, &path, &[]).await;
            let Some(name) = name_whose_search_changes_the_usual_order(&list) else { continue };
            let found = list.searched(&router, name, &[]).await;
            let name_matches = rows_expected_for(name, &list);
            if !SearchedKind::ALL.into_iter().flat_map(card_lists).any(|&card| card == route) {
                assert_eq!(found.rows, name_matches, "{path} {name:?}");
            }
            assert!(found.rows.starts_with(&name_matches), "{path} {name:?}");
            let typed = TypedSearch::from_text(name).unwrap();
            assert!(
                found.rows[name_matches.len()..]
                    .iter()
                    .all(|row| typed.rank(&SearchableText::of_name(served_name(row))).is_none()),
                "{path} {name:?}"
            );
            assert_eq!(served_name(&found.rows[0]), name, "{path}");
            let sort = [("sort", "-name")];
            let sorted_list = ServedList::from_path(&router, &path, &sort).await;
            let expected_rows =
                sorted_list.rows.iter().filter(|row| found.rows.contains(row)).cloned().collect::<Vec<_>>();
            let sorted_search = list.searched(&router, name, &sort).await;
            assert_eq!(sorted_search.rows, expected_rows, "{path} {name:?}");
            reordered_routes.insert(route.clone());
        }
    }
    for route in ["/v1/spells", "/v1/optional-buffs", "/v1/random-effects"] {
        assert!(reordered_routes.contains(route), "{route} is not in {reordered_routes:?}");
    }
}

#[tokio::test]
async fn effect_descriptions_follow_names_and_skip_placeholders() {
    let router = app(fixture_state());
    let effects = ServedList::from_path(&router, "/v1/effects", &[]).await;
    let fire = effects.searched(&router, "fire", &[]).await;
    let barrier =
        fire.rows.iter().position(|row| row["name"] == "Legendary Ice Barrier").expect("Fire in the description");
    assert!(barrier > 0);
    assert!(fire.names().skip(barrier).all(|name| !name.to_lowercase().contains("fire")));
    assert_eq!(fire.rows[barrier]["matched_alias"], Value::Null);
    for typed in ["dexterity b1", "dexterity 1", "linguistics negotiator bluff fire"] {
        assert!(effects.searched(&router, typed, &[]).await.rows.is_empty(), "{typed}");
    }
}

#[tokio::test]
async fn effect_words_may_be_split_over_its_name_aliases_and_granted_stats() {
    let router = app(effect_name_fixture_state());
    let effects = ServedList::from_path(&router, "/v1/effects", &[]).await;
    for (typed, matched_alias) in [
        ("skills strength", None),
        ("athletics", Some("Mighty Athletics")),
        ("mighty", Some("Mighty Skills Bonus")),
        ("bonus mighty", Some("Mighty Skills Bonus")),
        ("ATHLETICS, mighty", Some("Mighty Athletics")),
        ("strength athletics", None),
        ("jump swim", None),
        ("athletics jump", None),
    ] {
        let found = effects.searched(&router, typed, &[]).await;
        let group = found.rows.iter().find(|row| row["name"] == "Strength Skills");
        let group = group.unwrap_or_else(|| panic!("{typed:?} does not find Strength Skills: {:?}", found.rows));
        assert_eq!(group["matched_alias"].as_str(), matched_alias, "{typed:?}");
        for sort in ["matched_alias", "-matched_alias"] {
            let sorted = effects.searched(&router, typed, &[("sort", sort)]).await;
            assert_eq!(rows_in_any_order(&sorted), rows_in_any_order(&found), "{typed:?} sort={sort}");
            let aliases = sorted.rows.iter().map(|row| row["matched_alias"].as_str()).collect::<Vec<_>>();
            let alias_count = aliases.iter().flatten().count();
            assert!(aliases[..alias_count].iter().all(Option::is_some), "{typed:?} sort={sort}: {aliases:?}");
        }
    }
    let unmatched = effects.searched(&router, "strength athletics unknown", &[]).await;
    assert!(unmatched.rows.is_empty(), "{:?}", unmatched.rows);
}

#[tokio::test]
async fn an_effect_is_found_by_the_members_of_a_group_it_grants() {
    let router = app(fixture_state());
    for typed in ["command haggle", "bluff command", "charisma command diplomacy"] {
        let query = serde_urlencoded::to_string([("q", typed)]).unwrap();
        let (_, _, page) = get_from_router(&router, &format!("/v1/effects?{query}")).await;
        assert_eq!(page["total"], 1, "{typed:?}: {page}");
        assert_eq!(page["effects"][0]["name"], "Command", "{typed:?}");
        assert_eq!(page["effects"][0]["matched_alias"], Value::Null, "{typed:?}");
    }
}

#[tokio::test]
async fn effects_with_every_word_in_their_own_name_come_first() {
    let router = app(effect_name_fixture_state());
    let effects = ServedList::from_path(&router, "/v1/effects", &[]).await;
    for typed in ["strength", "strength skills", "lore spell", "resistance"] {
        let typed_words = TypedSearch::from_text(typed).unwrap();
        let found = effects.searched(&router, typed, &[]).await;
        let ranks = found.names().map(|name| typed_words.rank(&SearchableText::of_name(name))).collect::<Vec<_>>();
        let own_name_count = ranks.iter().flatten().count();
        assert!(own_name_count > 0, "{typed:?}");
        assert!(ranks[..own_name_count].is_sorted(), "{typed:?}: {ranks:?}");
        assert!(ranks[own_name_count..].iter().all(Option::is_none), "{typed:?}: {ranks:?}");
        let own_name_is_missing = effects
            .rows
            .iter()
            .filter(|row| typed_words.rank(&SearchableText::of_name(served_name(row))).is_some())
            .any(|row| !found.names().any(|name| name == served_name(row)));
        assert!(!own_name_is_missing, "{typed:?}");
    }
}

#[tokio::test]
async fn a_stat_is_never_found_through_the_effects_that_grant_it() {
    let router = app(effect_name_fixture_state());
    let stats = ServedList::from_path(&router, "/v1/effects", &[("kind", "stat")]).await;
    for typed in ["strength skills", "mighty", "jump athletics"] {
        assert!(stats.searched(&router, typed, &[("kind", "stat")]).await.rows.is_empty(), "{typed:?}");
    }
    assert_eq!(stats.searched(&router, "jump", &[("kind", "stat")]).await.names().collect::<Vec<_>>(), ["Jump"]);
}

#[tokio::test]
async fn only_one_slot_prioritizes_what_the_choice_gives() {
    let router = app(fixture_state());
    for (word, parameters, direct_first) in [
        ("tem", &[][..], false),
        ("tem", &[("slot", "red"), ("slot", "orange")], false),
        ("tem", &[("slot", "red"), ("sort", "-name")], false),
        ("tem", &[("slot", "red")], true),
        ("tem", &[("slot", "red"), ("slot", "RED")], true),
        ("tem e", &[("slot", "red")], true),
        ("tem red", &[("slot", "red")], false),
    ] {
        let query = [&[("q", word)][..], parameters].concat();
        let rows = ServedList::from_path(&router, "/v1/augments", &query).await.rows;
        let position = |slug: &str| rows.iter().position(|row| row["slug"] == slug).unwrap();
        assert_eq!(position("perfect-silence") < position("ruby-of-acid-blast"), direct_first, "{query:?}");
    }

    let set = "crafting-variant-prismatic-cloak-grey-level-27";
    for (parameters, expected) in [
        (&[][..], [4, 0, 1]),
        (&[("option_set", set), ("sort", "name")], [0, 1, 2]),
        (&[("slot", "crafting: variant")], [4, 9, 13]),
        (&[("option_set", set)], [4, 9, 13]),
        (&[("option_set", set), ("option_set", set)], [4, 9, 13]),
    ] {
        let query = [&[("q", "le")][..], parameters].concat();
        let rows = ServedList::from_path(&router, "/v1/random-effects", &query).await.rows;
        let first = rows.iter().take(3).map(|row| row["position"].as_i64().unwrap()).collect::<Vec<_>>();
        assert_eq!(first, expected, "{query:?}");
    }
}

#[tokio::test]
async fn choice_search_finds_every_row_granting_a_stat() {
    let router = app(fixture_state());
    let mut missing = Vec::new();
    for (path, stat) in [
        ("/v1/augments", "Healing Amplification"),
        ("/v1/crafting-systems/dinosaur-bone-crafting/augments", "Healing Amplification"),
        ("/v1/crafting-systems/test-upgrade-altar/options", "Stun DC"),
        ("/v1/random-effects", "Spell Points"),
    ] {
        let list = ServedList::from_path(&router, path, &[]).await;
        let grants = |row: &&Value| {
            row["effects"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|line| line["bonuses"].as_array().unwrap())
                .any(|bonus| bonus["stat"]["name"] == stat)
        };
        let expected = list.rows.iter().filter(grants).collect::<Vec<_>>();
        assert!(expected.iter().any(|row| !served_name(row).contains(stat)), "{path} {stat}");
        let found = list.searched(&router, stat, &[]).await;
        for row in expected {
            if !found.rows.contains(row) {
                missing.push(format!("{path} {stat}: {}", served_name(row)));
            }
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

#[tokio::test]
async fn character_and_ability_lists_find_the_text_of_their_own_cards() {
    let router = app(fixture_state());
    let mut missing = vec![];
    for (route, typed, expected) in [
        ("feats", "docents you equip", "Adamantine Body"),
        ("spells", "temporary hit points", "Aid"),
        ("races", "built for war", "Bladeforged"),
        ("classes", "variant cleric", "Dark Apostate"),
        ("enhancement-trees", "venomed blades", "Assassin"),
        ("clickies", "directional breakable", "Acid Shot"),
        ("filigrees", "rare mrr", "The Inevitable Grave: +1 Intelligence"),
        ("sentient-gems", "Rachel Butera", "Sentient Jewel of the Hopeful"),
        ("guild-buffs", "fire resistance", "Sign of the Silver Flame I"),
        ("optional-buffs", "natural armor", "Barkskin"),
        ("stances", "weapon in each hand", "Two Weapon Fighting"),
    ] {
        let found = ServedList::from_path(&router, &format!("/v1/{route}"), &[("q", typed)]).await;
        if !found.names().any(|name| name == expected) {
            missing.push((route, typed, expected));
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
}

#[tokio::test]
async fn recipe_inputs_find_the_system_and_the_upgrade_but_do_not_travel_through_a_choice() {
    let router = authored_router();
    for (typed, system) in [("the invisible cloak of strahd", "Soulforge"), ("battered phiarlan", "Stone of Change")] {
        let found = ServedList::from_path(&router, "/v1/crafting-systems", &[("q", typed)]).await;
        assert!(found.names().any(|name| name == system), "{typed}: {system}");
    }
    let queries = [("q", "Toven's Hammer (Craftable)")];
    let found = ServedList::from_path(&router, "/v1/crafting-systems/alchemical-crafting/options", &queries).await;
    assert!(found.names().any(|name| name == "Adds Insightful Intelligence +2"));
    let items = ServedList::from_path(&router, "/v1/items", &queries).await;
    assert!(items.names().any(|name| name == queries[0].1));
    assert!(!items.names().any(|name| name == "Toven's Hammer"));
}

#[tokio::test]
async fn only_the_trees_own_version_ranks_as_a_figure() {
    use ddo_model::search_words::Section;
    let trees = ServedList::from_path(&authored_router(), "/v1/enhancement-trees", &[]).await;
    let db = Connection::open(authored_db_path()).unwrap();
    let texts = stored_texts(&db, SearchedKind::EnhancementTree);
    for tree in trees.rows {
        let card = SearchableText::from_stored(&texts[&tree["id"].as_i64().unwrap()]).unwrap();
        assert_eq!(card.lines(Section::Figures).collect::<Vec<_>>(), [tree["version"].to_string()], "{}", tree["name"]);
    }
}

#[tokio::test]
async fn recipe_group_effects_find_their_system_as_members() {
    let found = ServedList::from_path(&authored_router(), "/v1/crafting-systems", &[("q", "bane of dragons")]).await;
    let system = found.rows.iter().find(|row| row["name"] == "Thunder-Forged").expect("Thunder-Forged");
    let db = Connection::open(authored_db_path()).unwrap();
    let texts = stored_texts(&db, SearchedKind::CraftingSystem);
    let card = SearchableText::from_stored(&texts[&system["id"].as_i64().unwrap()]).unwrap();
    assert!(matches!(
        TypedSearch::from_text("bane of dragons").unwrap().rank(&card),
        Some(MatchRank::Own { weakest: ddo_model::search_words::WordStrength::Member, .. })
    ));
}

#[tokio::test]
async fn options_match_their_own_crafting_system() {
    let router = authored_router();
    let options = ServedList::from_path(&router, "/v1/crafting-systems/fountain-of-necrotic-might/options", &[]).await;
    let name = "Fountain of Necrotic Might";
    let found = options.searched(&router, name, &[]).await;
    let expected = options
        .rows
        .iter()
        .filter(|row| row["crafting"].as_array().unwrap().iter().any(|recipe| recipe["system"]["name"] == name))
        .collect::<Vec<_>>();
    assert!(!expected.is_empty());
    for row in expected {
        assert!(found.rows.contains(row), "{}", row["name"]);
    }
}

#[tokio::test]
async fn classification_labels_do_not_find_stances_or_effects() {
    let router = app(fixture_state());
    let stances = ServedList::from_path(&router, "/v1/stances", &[("q", "auto controlled")]).await;
    let effects = ServedList::from_path(&router, "/v1/effects", &[("q", "effect")]).await;
    assert!(!effects.names().any(|name| name == "Lightning Strike"));
    assert!(stances.rows.is_empty(), "{:?}", stances.names().collect::<Vec<_>>());
}

#[tokio::test]
async fn costs_find_the_system_using_the_input_but_never_the_vendor_charging_it() {
    let router = app(fixture_state());
    for (typed, system) in
        [("fixture attuned weapons", "Test Upgrade Altar"), ("fixture trade items", "Thunder-Forged")]
    {
        let vendors = ServedList::from_path(&router, "/v1/vendors", &[("q", typed)]).await;
        assert!(vendors.rows.is_empty(), "{typed}: {:?}", vendors.names().collect::<Vec<_>>());
        let systems = ServedList::from_path(&router, "/v1/crafting-systems", &[("q", typed)]).await;
        assert_eq!(systems.names().collect::<Vec<_>>(), [system]);
    }
}

#[tokio::test]
async fn quests_match_loot_names_after_quest_names_but_never_loot_descriptions() {
    let router = app(fixture_state());
    let quests = ServedList::from_path(&router, "/v1/quests", &[]).await;
    let found = quests.searched(&router, "win", &[]).await;
    let windmill = found.names().position(|name| name == "The Knight Who Cried Windmill").unwrap();
    let winter = found.names().position(|name| name == "Combatting Corruption").expect("Legendary Cloak of Winter");
    assert!(windmill < winter);
    assert!(quests.searched(&router, "once-living foliage", &[]).await.rows.is_empty());
}

#[tokio::test]
async fn set_search_finds_a_tier_and_a_member_but_not_a_members_description() {
    let router = app(fixture_state());
    let sets = ServedList::from_path(&router, "/v1/sets", &[]).await;
    for typed in ["universal spell power", "fried sword fish"] {
        assert!(sets.searched(&router, typed, &[]).await.names().any(|name| name == "Cooking By the Book"), "{typed}");
    }
    assert!(sets.searched(&router, "pretty fishy", &[]).await.rows.is_empty());
}

fn stored_texts(db: &Connection, kind: SearchedKind) -> BTreeMap<i64, String> {
    let mut statement = db.prepare("SELECT owner_id, text FROM search_texts WHERE owner_kind=?1").unwrap();
    statement
        .query_map([kind.table_name()], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

async fn first_list_row(router: &Router, route: &str) -> Value {
    for path in served_paths(router, route).await {
        let (status, _, page) = get_from_router(router, &format!("{path}?limit=1")).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        if let Some(row) = page.as_object().unwrap().values().find_map(Value::as_array).unwrap().first() {
            return row.clone();
        }
    }
    panic!("no record to compare for {route}")
}

struct CardCheck<'a> {
    option_examples: BTreeMap<(String, i64), Value>,
    db: &'a Connection,
    names: ddo_api::SearchNames,
    packs: BTreeMap<i64, Vec<String>>,
    required: required_words::RequiredWords,
    stored: BTreeMap<SearchedKind, BTreeMap<i64, String>>,
    unseen: BTreeSet<(SearchedKind, i64)>,
}

fn printed_loot(source: &Value) -> Option<&'static str> {
    match (source["kind"].as_str().unwrap(), source["loot_type"].as_str()) {
        ("quest", Some("raid")) => Some("Raid"),
        ("quest", Some("reward")) => Some("End reward"),
        ("quest_chain", _) => Some("Chain end reward"),
        ("saga", _) => Some("Saga reward"),
        ("adventure_pack", _) => Some("Anywhere in the pack"),
        ("crafting_system", _) => Some("Crafted at"),
        ("challenge", _) => Some("Challenge rewards"),
        ("vendor", _) => Some("Sold by"),
        ("event", _) => Some("Event reward"),
        ("quest", Some("chest")) | ("starter", _) => None,
        _ => panic!("unexpected source {source}"),
    }
}

impl CardCheck<'_> {
    fn check(&mut self, kind: SearchedKind, id: i64, record: &Value) {
        self.required.check(kind, id, record, &self.stored[&kind][&id]);
        let (text, sources) = self.names.text_with_sources(kind, id, record).unwrap();
        if matches!(kind, SearchedKind::Item | SearchedKind::Augment) {
            let paths = sources.iter().map(|source| source.path.as_str()).collect::<BTreeSet<_>>();
            for (i, source) in record["sources"].as_array().into_iter().flatten().enumerate() {
                assert_eq!(
                    source.get("loot_label"),
                    Some(&serde_json::json!(printed_loot(source))),
                    "{kind:?} {id} {source}"
                );
                assert!(!paths.contains(format!("/sources/{i}/loot_type").as_str()));
                let path = format!("/sources/{i}/loot_label");
                let printed =
                    sources.iter().filter(|line| line.path == path).map(|line| line.text.as_str()).collect::<Vec<_>>();
                assert_eq!(printed, printed_loot(source).as_slice(), "{kind:?} {id} {path}");
                for (j, _) in source["recipes"].as_array().into_iter().flatten().enumerate() {
                    for field in ["recipe_group", "option"] {
                        let path = format!("/sources/{i}/recipes/{j}/{field}");
                        assert!(!paths.contains(path.as_str()), "{kind:?} {id} {path}");
                    }
                }
            }
            for (i, slot) in record["crafting_slots"].as_array().into_iter().flatten().enumerate() {
                let named = slot["name"].as_str().is_some_and(|s| !s.is_empty());
                for (key, shown) in [("label", !named), ("name", named)] {
                    let path = format!("/crafting_slots/{i}/{key}");
                    assert_eq!(paths.contains(path.as_str()), shown, "{id} {path}");
                }
            }
            let shield = record["armor"].is_object()
                && (record["category"] == "Shield" || !record["armor"]["shield_bonus"].is_null());
            let weapon = &record["weapon"];
            if weapon.is_object() {
                for key in ["handedness", "damage", "critical"] {
                    let path = format!("/weapon/{key}");
                    assert_eq!(paths.contains(path.as_str()), !shield && !weapon[key].is_null(), "{id} {path}");
                }
                for key in ["attack_abilities", "damage_abilities"] {
                    for i in 0..weapon[key].as_array().unwrap().len() {
                        let path = format!("/weapon/{key}/{i}");
                        assert_eq!(paths.contains(path.as_str()), !shield, "{id} {path}");
                    }
                }
            }
        }
        let expected = match kind {
            SearchedKind::Item => {
                let ordered = ddo_model::search_words::Section::ALL
                    .into_iter()
                    .flat_map(|section| sources.iter().filter(move |source| source.section == section));
                Some(serde_json::json!(ordered
                    .map(|source| (&source.path, &source.text, &source.names))
                    .collect::<Vec<_>>()))
            }
            SearchedKind::Set => {
                let mut tiers = Vec::new();
                for (tier_index, tier) in record["tiers"].as_array().unwrap().iter().enumerate() {
                    for (position, effect) in tier["effects"].as_array().unwrap().iter().enumerate() {
                        let path = format!("/tiers/{tier_index}/effects/{position}");
                        let source = sources.iter().find(|source| source.path == path).unwrap();
                        let mut names = source.names.clone();
                        names.push(effect["verbose_name"].as_str().unwrap().to_owned());
                        tiers.push((&tier["equipped_count"], position, names));
                    }
                }
                Some(serde_json::json!(tiers))
            }
            SearchedKind::Augment | SearchedKind::SocketOption => {
                let names = sources
                    .iter()
                    .filter(|source| source.section == ddo_model::search_words::Section::Gives)
                    .flat_map(|source| source.names.iter().chain([&source.text]))
                    .collect::<Vec<_>>();
                Some(serde_json::json!(names))
            }
            _ => None,
        };
        if let Some(expected) = expected {
            let stored: String = self
                .db
                .prepare_cached("SELECT text FROM search_sources WHERE owner_kind=?1 AND owner_id=?2")
                .unwrap()
                .query_row((kind.table_name(), id), |row| row.get(0))
                .unwrap();
            assert_eq!(serde_json::from_str::<Value>(&stored).unwrap(), expected, "{kind:?} {id}");
        }
        for section in ddo_model::search_words::Section::ALL {
            let origins = sources.iter().filter(|source| source.section == section).collect::<Vec<_>>();
            assert_eq!(text.lines(section).count(), origins.len(), "{kind:?} {id} {section:?}");
            for (source, line) in origins.into_iter().zip(text.lines(section)) {
                if section == ddo_model::search_words::Section::Gives {
                    let display = SearchableText::of_name(&source.text);
                    for word in line.split_whitespace() {
                        assert!(
                            display.ranked_word(word).is_some()
                                || source
                                    .names
                                    .iter()
                                    .any(|name| SearchableText::of_name(name).ranked_word(word).is_some()),
                            "{kind:?} {id} {} {word}",
                            source.path
                        );
                    }
                }
                if let Some(pack) = source.path.strip_prefix("/packs/") {
                    assert_eq!(source.text, self.packs[&id][pack.parse::<usize>().unwrap()]);
                } else {
                    let field = record.pointer(&source.path).unwrap_or_else(|| panic!("{kind:?} {id} {}", source.path));
                    assert!(!field.is_null(), "{kind:?} {id} {}", source.path);
                    if section == ddo_model::search_words::Section::Figures {
                        let value = field.as_str().map_or_else(|| field.to_string(), str::to_owned);
                        assert_eq!(source.text, value, "{kind:?} {id} {}", source.path);
                        let query = TypedSearch::from_text(&value).unwrap();
                        assert_eq!(line, query.distinct_words().join(" "), "{kind:?} {id} {}", source.path);
                    } else if kind == SearchedKind::Item {
                        if let Some(original) = field.as_str() {
                            assert_eq!(source.text, original, "{id} {}", source.path);
                        }
                    }
                    if let Some(name) = field["verbose_name"].as_str() {
                        assert_eq!(source.text, name, "{kind:?} {id} {}", source.path);
                    }
                }
            }
        }
        assert_eq!(self.stored[&kind].get(&id), Some(&text.as_stored()), "{kind:?} {id} {}", record["name"]);
        assert!(self.unseen.remove(&(kind, id)), "duplicate {kind:?} {id}");
    }

    fn stances(&mut self, owner: &str, record: &Value) {
        let mut statement = self
            .db
            .prepare_cached("SELECT id FROM stances WHERE owner_kind=?1 AND owner_id=?2 ORDER BY sort_order")
            .unwrap();
        let ids = statement
            .query_map((owner, record["id"].as_i64().unwrap()), |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let stances = record["stances"].as_array().unwrap();
        assert_eq!(ids.len(), stances.len());
        for (id, stance) in ids.into_iter().zip(stances) {
            self.check(SearchedKind::Stance, id, stance);
        }
    }

    fn options(&mut self, set: &Value) {
        let mut statement = self
            .db
            .prepare_cached("SELECT id, option_order FROM socket_options WHERE set_id=?1 ORDER BY option_order")
            .unwrap();
        let ids = statement
            .query_map([set["id"].as_i64().unwrap()], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let options = set["options"].as_array().unwrap();
        assert_eq!(ids.len(), options.len());
        for ((id, position), option) in ids.into_iter().zip(options) {
            let mut row = option.clone();
            row["slot"] = set["label"].clone();
            row["option_set"] = serde_json::json!({"id":set["id"],"name": set["name"], "slug":set["slug"]});
            row["position"] = position.into();
            if let Some(example) = self.option_examples.remove(&(set["slug"].as_str().unwrap().to_owned(), position)) {
                row["matched"] = Value::Null;
                assert_eq!(row, example);
            }
            self.check(SearchedKind::SocketOption, id, &row);
        }
    }

    fn record(&mut self, kind: SearchedKind, record: &Value) {
        let id = record["id"].as_i64().unwrap();
        self.check(kind, id, record);
        match kind {
            SearchedKind::SocketOptionSet => self.options(record),
            SearchedKind::Feat => self.stances("feat", record),
            SearchedKind::Spell => self.stances("spell", record),
            SearchedKind::EnhancementTree => {
                for enhancement in record["enhancements"].as_array().unwrap() {
                    self.stances("enhancement", enhancement);
                    for selection in enhancement["selections"].as_array().unwrap() {
                        self.stances("enhancement_selection", selection);
                    }
                }
            }
            _ => {}
        }
    }

    async fn items(&mut self, router: &Router) {
        let total = self.stored[&SearchedKind::Item].len();
        let mut offset = 0;
        loop {
            let path = format!("/v1/items?view=full&include_legacy=true&limit=50&offset={offset}");
            let (_, _, mut page) = get_from_router(router, &path).await;
            assert_eq!(page["total"], total, "{path}");
            let items = page["items"].as_array_mut().unwrap();
            for item in &mut *items {
                assert_eq!(item.as_object_mut().unwrap().remove("matched"), Some(Value::Null));
                self.record(SearchedKind::Item, item);
            }
            offset += items.len();
            if offset == total {
                break;
            }
            assert!(!items.is_empty() && offset < total, "{path}");
        }
    }
}

#[tokio::test]
async fn fixture_card_text_agrees_with_every_served_record_in_both_directions() {
    check_card_text(fixture_db_path()).await;
}

#[tokio::test]
async fn authored_card_text_agrees_with_every_served_record_in_both_directions() {
    check_card_text(authored_db_path()).await;
}

async fn check_card_text(path: &std::path::Path) {
    let router = app(AppState::open(path).unwrap());
    let db = Connection::open(path).unwrap();
    let names = ddo_api::SearchNames::new(&db).unwrap();
    let stored = SearchedKind::ALL.into_iter().map(|kind| (kind, stored_texts(&db, kind))).collect::<BTreeMap<_, _>>();
    let unseen = stored.iter().flat_map(|(&kind, rows)| rows.keys().map(move |&id| (kind, id))).collect();
    let mut option_examples = BTreeMap::new();
    for route in card_lists(SearchedKind::SocketOption) {
        let row = first_list_row(&router, route).await;
        let key = (row["option_set"]["slug"].as_str().unwrap().to_owned(), row["position"].as_i64().unwrap());
        assert!(option_examples.insert(key, row).is_none(), "{route}");
    }
    let mut packs = BTreeMap::<i64, Vec<String>>::new();
    let mut statement = db.prepare("SELECT DISTINCT loot.item_id, pack.name FROM loot_adventure_packs loot
        JOIN adventure_packs pack ON pack.id=loot.pack_id WHERE loot.item_id IS NOT NULL ORDER BY loot.item_id,pack.name").unwrap();
    let mut rows = statement.query([]).unwrap();
    while let Some(row) = rows.next().unwrap() {
        packs.entry(row.get(0).unwrap()).or_default().push(row.get(1).unwrap());
    }
    let mut check = CardCheck {
        packs,
        db: &db,
        names,
        required: required_words::RequiredWords::new(&db),
        stored,
        unseen,
        option_examples,
    };
    let (_, _, doc) = get_from_router(&router, "/v1/openapi.json").await;
    for kind in SearchedKind::ALL {
        match kind {
            SearchedKind::Item => {
                check.items(&router).await;
                continue;
            }
            SearchedKind::SocketOption => continue,
            _ => {}
        }
        let (route, shared) = card_lists(kind).split_first().unwrap();
        let list = ServedList::from_path(&router, route, &[]).await;
        for other in shared {
            let example = first_list_row(&router, other).await;
            assert!(list.rows.contains(&example), "{other} differs from {route}: {example}");
        }
        let has_details = doc["paths"].get(format!("{route}/{{slug}}")).is_some();
        for summary in list.rows {
            if has_details {
                let path = format!("{route}/{}", summary["slug"].as_str().unwrap());
                let (status, _, record) = get_from_router(&router, &path).await;
                assert_eq!(status, StatusCode::OK, "{path}");
                assert_eq!(record["id"], summary["id"], "{path}");
                check.record(kind, &record);
            } else {
                check.record(kind, &summary);
            }
        }
    }
    assert!(check.option_examples.is_empty(), "{:?}", check.option_examples);
    assert!(check.unseen.is_empty(), "{:?}", check.unseen);
}
#[tokio::test]
async fn card_search_finds_every_two_handed_weapon_minor_artifact_and_quest_reward() {
    let router = authored_router();
    let db = Connection::open(authored_db_path()).unwrap();
    let quest_reward = "id IN (SELECT item_id FROM sources WHERE kind='quest' AND loot_type='reward')";
    for (typed, condition) in [
        ("two-handed", "id IN (SELECT item_id FROM item_weapon_stats WHERE handedness='Two-handed')"),
        ("minor artifact", "is_minor_artifact"),
        ("reward", quest_reward),
        ("end reward", quest_reward),
    ] {
        let expected = db
            .prepare(&format!("SELECT id FROM items WHERE NOT is_legacy AND {condition}"))
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<BTreeSet<_>>>()
            .unwrap();
        let found = item_ids(&ServedList::from_path(&router, "/v1/items", &[("q", typed)]).await);
        assert!(!expected.is_empty());
        assert!(
            expected.is_subset(&found),
            "{typed}: missing {} of {}",
            expected.difference(&found).count(),
            expected.len()
        );
    }
}

#[tokio::test]
async fn reward_searches_find_the_items_with_each_printed_label() {
    let router = app(fixture_state());
    let slugs = ["rusted-crown", "kundarak-delving-boots", "buckler-of-the-golden-age", "blood-red-lenses"];
    let mut parameters = slugs.map(|slug| ("slug", slug)).to_vec();
    parameters.push(("view", "full"));
    let items = ServedList::from_path(&router, "/v1/items", &parameters).await;
    assert_eq!(items.rows.len(), slugs.len());
    for typed in ["end reward", "chain end reward"] {
        let mut expected = BTreeSet::new();
        for item in &items.rows {
            for source in item["sources"].as_array().unwrap() {
                if source["loot_label"].as_str().is_some_and(|label| label.to_lowercase().contains(typed)) {
                    expected.insert(item["id"].as_i64().unwrap());
                }
            }
        }
        let found = items.searched(&router, typed, &parameters).await;
        assert_eq!(item_ids(&found), expected, "{typed}");
        assert!(!expected.is_empty());
        for item in found.rows {
            let reasons = item["matched"]["reasons"].as_array().unwrap();
            assert_eq!(reasons.len(), 1, "{typed} {reasons:?}");
            let path = reasons[0]["source"]["path"].as_str().unwrap();
            assert!(path.ends_with("/loot_label"));
            assert_eq!(item.pointer(path).unwrap(), &reasons[0]["text"]);
        }
    }
}

#[tokio::test]
async fn figure_reasons_point_to_the_printed_value() {
    let router = app(fixture_state());
    for (slug, word, path) in [
        ("battle-axe-of-the-oozing-hunger", "29", "/minimum_level"),
        ("grudgebearers-plate", "12", "/armor/armor_bonus"),
        ("attuned-bone-greataxe", "1d12", "/weapon/damage"),
        ("attuned-bone-greataxe", "x3", "/weapon/critical"),
    ] {
        let page = ServedList::from_path(&router, "/v1/items", &[("view", "full"), ("slug", slug), ("q", word)]).await;
        assert_eq!(page.rows.len(), 1, "{slug} {word}");
        let item = &page.rows[0];
        let value = item.pointer(path).unwrap();
        let reason = &item["matched"]["reasons"][0];
        assert_eq!(reason["source"], serde_json::json!({"kind":"field","path":path}));
        assert_eq!(reason["text"], value.as_str().map_or_else(|| value.to_string(), str::to_owned));
        assert_eq!(reason["matching_names"], serde_json::json!([]));
    }
}

#[tokio::test]
async fn end_reward_points_to_the_quest_loot() {
    let router = app(fixture_state());
    for typed in ["end reward", "reward"] {
        let page =
            ServedList::from_path(&router, "/v1/items", &[("view", "full"), ("slug", "rusted-crown"), ("q", typed)])
                .await;
        assert_eq!(page.rows.len(), 1, "{typed}");
        let item = &page.rows[0];
        let reasons = item["matched"]["reasons"].as_array().unwrap();
        assert_eq!(reasons.len(), 1, "{typed} {reasons:?}");
        let reason = &reasons[0];
        assert_eq!(reason["text"], "End reward");
        let index = item["sources"]
            .as_array()
            .unwrap()
            .iter()
            .position(|s| s["kind"] == "quest" && s["loot_type"] == "reward")
            .unwrap();
        assert_eq!(reason["source"], serde_json::json!({"kind":"field","path":format!("/sources/{index}/loot_label")}));
    }
}

#[tokio::test]
async fn card_search_finds_descriptions_clickies_notes_and_sources() {
    for (router, examples) in [
        (
            app(fixture_state()),
            [
                ("airship ready for flight", "Ship Kickers"),
                ("missile of acid that corrodes", "Acid Rune Arm"),
                ("breaking the ranks", "Prismatic Cloak, Grey (Level 27)"),
                ("tavern brawl", "Ship Kickers"),
            ],
        ),
        (
            authored_router(),
            [
                ("game intentionally show", "Heartwood"),
                ("vistani", "Macabre Warhammer"),
                ("raam lukresh", "Macabre Warhammer"),
                ("mists of ravenloft", "Macabre Warhammer"),
            ],
        ),
    ] {
        for (typed, name) in examples {
            let found = ServedList::from_path(&router, "/v1/items", &[("q", typed)]).await;
            assert!(found.names().any(|found| found == name), "{typed}: {name}");
        }
    }
    assert_eq!(item_total(&authored_router(), &[("q", "agents of argonnessen")]).await, 0);
    let router = app(fixture_state());
    let query = ("q", "rebellious elves");
    assert_eq!(item_total(&router, &[query]).await, 0);
    assert_eq!(item_total(&router, &[query, ("include_legacy", "true")]).await, 1);
}

#[tokio::test]
async fn card_search_needs_one_set_or_choice_to_supply_all_the_missing_words() {
    let router = app(fixture_state_with_data_edits("search-related-words", |root| {
        let path = root.join("packs/unsourced/gear/fried-sword-fish.toml");
        let fish = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, format!("{fish}\n[[socket]]\nslot = 'green'\n")).unwrap();
    }));
    for (typed, expected) in [
        ("fried fish universal", 1),
        ("fried fish ability scores", 1),
        ("fried fish universal scores", 0),
        ("fried fish perfect silence", 1),
        ("fried fish scores silence", 0),
        ("prismatic cloak concentration", 1),
        ("prismatic cloak spellcraft", 1),
        ("prismatic cloak concentration spellcraft", 0),
        ("prismatic cloak diplomacy haggle", 1),
        ("prismatic cloak epic hard", 0),
        ("second test crafted ring thread of fate", 1),
        ("ship kickers threads of fate", 0),
        ("ship kickers air elemental", 0),
        ("ship kickers perfect silence", 1),
        ("ship kickers storms bulwark", 1),
        ("ship kickers silence bulwark", 0),
        ("fabricators gauntlets ingenuity", 1),
        ("fabricators gauntlets fortification", 0),
    ] {
        assert_eq!(item_total(&router, &[("q", typed)]).await, expected, "{typed}");
    }
}

#[tokio::test]
async fn card_search_uses_the_best_relation_even_when_a_choice_and_set_both_match() {
    let router = app(fixture_state_with_data_edits("search-best-relation", |root| {
        let set = root.join("packs/shared/sets/cooking-by-the-book.toml");
        let contents = std::fs::read_to_string(&set).unwrap();
        let membership = format!(
            "{contents}\n[[item]]\nname = 'Prismatic Cloak, Grey (Level 27)'\n\
             [[tier.effect]]\neffect = 'Natural Armor'\nbonus_type = 'Artifact'\nvalue = 3\n"
        );
        std::fs::write(set, membership).unwrap();
        let options = root.join("packs/shared/sockets/crafting-nearly-finished/fabricators-gauntlets.toml");
        let contents = std::fs::read_to_string(&options).unwrap();
        std::fs::write(
            options,
            format!("{contents}\n[[option]]\nname = 'Natural Armor'\ndescription = 'Natural Armor bonus'\n"),
        )
        .unwrap();
    }));
    let found = ServedList::from_path(&router, "/v1/items", &[("q", "natural armor")]).await;
    let order = ["Prismatic Cloak, Grey (Level 27)", "Fabricator's Gauntlets", "Ship Kickers"];
    assert_eq!(found.names().filter(|name| order.contains(name)).collect::<Vec<_>>(), order);
}

#[tokio::test]
async fn real_card_fields_rank_in_relevance_order() {
    let router = authored_router();
    let cases: &[(&str, &str, &[&str])] = &[
        ("items", "transmutation", &["zuggtmoys-reign", "legendary-scarlet-scale-bracers"]),
        ("items", "plundering", &["walking-ancestors-helmet", "legendary-wreckage-of-the-drowned-rat"]),
        ("items", "unbreakable", &["mythic-seraphim", "black-earth-guardians-lenses"]),
        ("items", "29", &["nightmothers-great-crossbow", "chaos-in-a-bottle"]),
        ("items", "dex", &["1-ember-repeating-light-crossbow", "legendary-green-steel-bastard-sword"]),
        (
            "items",
            "constitution",
            &["ward-inscribed-pendant", "vulkoorim-pendant", "celestial-sapphire-ring", "a-garbage-can-lid"],
        ),
        ("quests", "stormreaver", &["the-fall-of-truth", "gianthold-tor"]),
        ("adventure-packs", "mo", &["vault-of-night", "the-isle-of-dread"]),
        ("sets", "fortification", &["wallwatch", "shards-of-mechanus"]),
        ("classes", "spellcasting", &["wizard", "alchemist"]),
        ("augments", "positive", &["the-eye-of-lamannia", "9-quality-bonus-to-mrr"]),
        (
            "crafting-systems/nearly-finished/options",
            "power",
            &["crafting-almost-there-the-eclipse-itself:1", "crafting-nearly-finished-fabricators-bracers:0"],
        ),
    ];
    let mut failures = Vec::new();
    for &(route, typed, expected) in cases {
        let found = ServedList::from_path(&router, &format!("/v1/{route}"), &[("q", typed)]).await;
        let order = found
            .rows
            .iter()
            .map(|row| {
                if let Some(slug) = row["slug"].as_str() {
                    slug.to_owned()
                } else {
                    format!("{}:{}", row["option_set"]["slug"].as_str().unwrap(), row["position"])
                }
            })
            .filter(|key| expected.contains(&key.as_str()))
            .collect::<Vec<_>>();
        if order != expected {
            failures.push(format!("{route}?q={typed} expected {expected:?}, got {order:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[tokio::test]
async fn card_search_ranks_all_own_words_before_related_hits() {
    let stored = stored_texts(&Connection::open(authored_db_path()).unwrap(), SearchedKind::Item);
    let typed = TypedSearch::from_text("constitution").unwrap();
    let mut own = stored
        .iter()
        .filter_map(|(&id, text)| {
            let card = ddo_model::search_words::SearchableText::from_stored(text).unwrap();
            typed.rank(&card).map(|rank| (id, rank))
        })
        .collect::<BTreeMap<_, _>>();
    let found =
        ServedList::from_path(&authored_router(), "/v1/items", &[("q", "constitution"), ("include_legacy", "true")])
            .await;
    assert!(!own.is_empty() && own.len() < found.rows.len());
    let ranks = found
        .rows
        .iter()
        .map(|row| own.remove(&row["id"].as_i64().unwrap()).unwrap_or(ddo_model::search_words::MatchRank::Set))
        .collect::<Vec<_>>();
    assert!(own.is_empty());
    assert!(ranks.is_sorted());
}

async fn item_total(router: &Router, parameters: &[(&str, &str)]) -> u64 {
    let query = serde_urlencoded::to_string([parameters, &[("limit", "1")]].concat()).unwrap();
    let (status, _, page) = get_from_router(router, &format!("/v1/items?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {page}");
    page["total"].as_u64().unwrap()
}

async fn vocabulary_names(router: &Router, path: &str, parameters: &[(&str, &str)]) -> Vec<String> {
    ServedList::from_path(router, path, parameters).await.names().map(str::to_string).collect()
}

async fn filters_naming_searchable_text(router: &Router) -> Vec<(&'static str, String)> {
    let mut filters = Vec::new();
    for (filter, path, parameters) in [
        ("bonus", "/v1/effects", &[("kind", "stat")][..]),
        ("bonus", "/v1/effects", &[("kind", "group")]),
        ("slot", "/v1/equipment-slots", &[]),
        ("material", "/v1/item-materials", &[]),
        ("pack", "/v1/adventure-packs", &[]),
    ] {
        let names = vocabulary_names(router, path, parameters).await;
        assert!(!names.is_empty(), "{path}");
        filters.extend(names.into_iter().map(|name| (filter, name)));
    }
    for kind in ["stat", "group"] {
        let effects = ServedList::from_path(router, "/v1/effects", &[("kind", kind)]).await;
        let aliases = effects.rows.iter().flat_map(|effect| effect["aliases"].as_array().unwrap());
        filters.extend(aliases.map(|alias| ("bonus", alias.as_str().unwrap().to_string())));
    }
    filters
        .extend(ddo_model::enums::ItemCategory::ALL.iter().map(|category| ("category", category.as_str().to_string())));
    let sets = ServedList::from_path(router, "/v1/sets", &[]).await;
    filters.extend(sets.rows.iter().map(|set| ("set", served_name(set).to_string())));
    filters
}

async fn names_whose_search_misses_filtered_items(router: &Router) -> Vec<String> {
    let mut pending = Vec::new();
    for (filter, name) in filters_naming_searchable_text(router).await {
        for include_legacy in ["false", "true"] {
            let (router, name) = (router.clone(), name.clone());
            pending.push(tokio::spawn(async move {
                let filtered = [(filter, name.as_str()), ("include_legacy", include_legacy)];
                let filtered_total = item_total(&router, &filtered).await;
                let found_total = item_total(&router, &[&filtered[..], &[("q", &name)]].concat()).await;
                (found_total != filtered_total).then(|| {
                    format!("{filter}={name} include_legacy={include_legacy}: {found_total} of {filtered_total}")
                })
            }));
        }
    }
    let mut findings = Vec::new();
    for finding in pending {
        findings.extend(finding.await.unwrap());
    }
    findings
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stat_slot_material_set_or_packs_name_finds_every_item_its_filter_finds() {
    for router in [app(fixture_state()), authored_router()] {
        let findings = names_whose_search_misses_filtered_items(&router).await;
        assert!(findings.is_empty(), "{} names\n{}", findings.len(), findings.join("\n"));
    }
}

fn ranked_items_state(name: &str) -> AppState {
    fixture_state_with_data_edits(name, |root| {
        let ring = |name: &str, slot: &str, enchantments: &[&str]| {
            let lines = enchantments
                .iter()
                .map(|effect| format!("\n[[effect]]\nname = {effect:?}\nbonus_type = \"Enhancement\"\nvalue = 3\n"))
                .collect::<String>();
            let slug = name.to_lowercase().replace(' ', "-");
            std::fs::write(
                root.join(format!("packs/unsourced/gear/{slug}.toml")),
                format!("name = {name:?}\nitem_category = \"Jewelry\"\nslot = {slot:?}\nminimum_level = 5\n{lines}"),
            )
            .unwrap();
        };
        ring("Cloth of Zed", "Waist", &["Cold Spell Power"]);
        ring("Cloth of Abel", "Waist", &["Cold Spell Power"]);
        ring("Amber Loop", "Ring", &["Cold Resistance"]);
        ring("Istria Loop", "Ring", &["Cold Spell Power"]);
        ring("Cold Ist Loop", "Ring", &[]);
        ring("Ist Cold Loop", "Ring", &[]);
        ring("Ist Cold", "Ring", &[]);
        ring("Istria Band", "Ring", &["Fire Spell Power"]);
    })
}

#[tokio::test]
async fn items_come_in_order_of_how_closely_they_match() {
    let router = app(ranked_items_state("item-search-ranks"));
    let items = ServedList::from_path(&router, "/v1/items", &[]).await;
    let added = |list: &ServedList| {
        let names = ["Cloth of", "Amber Loop", "Istria", "Cold Ist", "Ist Cold"];
        list.names()
            .filter(|name| names.iter().any(|start| name.starts_with(start)))
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    let best_first =
        ["Ist Cold", "Ist Cold Loop", "Cold Ist Loop", "Istria Loop", "Amber Loop", "Cloth of Abel", "Cloth of Zed"];
    let found = items.searched(&router, "ist cold", &[]).await;
    assert_eq!(added(&found), best_first);
    let mut by_name = best_first;
    by_name.sort_unstable();
    assert_eq!(added(&items.searched(&router, "ist cold", &[("sort", "name")]).await), by_name);
    assert!(items.searched(&router, "ist cold unknown", &[]).await.rows.is_empty());
}

fn item_ids(list: &ServedList) -> BTreeSet<i64> {
    list.rows.iter().map(|item| item["id"].as_i64().unwrap()).collect()
}

#[tokio::test]
async fn an_item_search_combines_with_every_filter_and_view() {
    let router = app(fixture_state());
    let all_items = ServedList::from_path(&router, "/v1/items", &[("include_legacy", "true")]).await;
    let found = all_items.searched(&router, "ring", &[("include_legacy", "true")]).await;
    for filter in [
        ("include_legacy", "false"),
        ("slot", "Ring"),
        ("category", "Jewelry"),
        ("material", "Gold"),
        ("pack", "Free to Play"),
        ("bonus", "Jump"),
        ("min_level", "5"),
        ("max_level", "10"),
    ] {
        let legacy = if filter.0 == "include_legacy" { &[][..] } else { &[("include_legacy", "true")] };
        let parameters = [&[filter], legacy].concat();
        let filtered = ServedList::from_path(&router, "/v1/items", &parameters).await;
        let both = all_items.searched(&router, "ring", &parameters).await;
        let expected = item_ids(&found).intersection(&item_ids(&filtered)).copied().collect::<BTreeSet<_>>();
        assert!(!expected.is_empty(), "{filter:?}");
        assert_eq!(item_ids(&both), expected, "{filter:?}");
    }
    let (_, _, full_page) = get_from_router(&router, "/v1/items?q=ring&include_legacy=true&view=full").await;
    let full_names = full_page["items"].as_array().unwrap().iter().map(served_name).collect::<Vec<_>>();
    assert_eq!(full_names, found.names().take(50).collect::<Vec<_>>());
}

#[tokio::test]
async fn punctuation_beside_the_words_changes_no_item_search() {
    let router = app(fixture_state());
    let items = ServedList::from_path(&router, "/v1/items", &[]).await;
    for (typed, plain) in [("ring -", "ring"), ("(cold)", "cold"), ("%", ""), ("free-to-play", "free to play")] {
        let found = items.searched(&router, typed, &[]).await;
        assert!(!found.rows.is_empty(), "{typed:?}");
        assert_eq!(found.rows, items.searched(&router, plain, &[]).await.rows, "{typed:?}");
    }
}
