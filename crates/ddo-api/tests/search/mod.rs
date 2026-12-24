use super::{app, authored_db_path, effect_name_fixture_state, fixture_state, get_from_router, AppState, StatusCode};
use axum::Router;
use ddo_api::request_paths::NestedCollection;
use ddo_model::search_words::{SearchLines, SearchRank, TypedSearch};
use rusqlite::trace::TraceEventCodes;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};

const SEARCH_WORD_LIMIT: usize = 20;
const LISTS_SEARCHING_MORE_THAN_NAMES: [&str; 2] = ["/v1/effects", "/v1/items"];
const LISTS_STILL_SEARCHING_FOR_ONE_PHRASE: [&str; 1] = ["/v1/items"];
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
            methods["get"]["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|parameter| parameter["in"] == "query" && parameter["name"] == "q")
        })
        .map(|(route, _)| route.clone())
        .collect::<Vec<_>>();
    assert!(searchable.len() > LISTS_SEARCHING_MORE_THAN_NAMES.len());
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
    list.rows.iter().map(Value::to_string).collect()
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
        if LISTS_STILL_SEARCHING_FOR_ONE_PHRASE.contains(&route.as_str()) {
            continue;
        }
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
        .filter_map(|row| Some((typed.rank(&SearchLines::of_name(served_name(row)))?, row.clone())))
        .collect::<Vec<_>>();
    ranked_rows.sort_by_key(|(rank, _)| (*rank).min(SearchRank::WordsInName));
    ranked_rows.into_iter().map(|(_, row)| row).collect()
}

fn name_whose_search_changes_the_usual_order(list: &ServedList) -> Option<&str> {
    let lines = list.names().map(SearchLines::of_name).collect::<Vec<_>>();
    list.names().enumerate().find_map(|(position, name)| {
        let typed = TypedSearch::from_text(name)?;
        lines[..position]
            .iter()
            .any(|earlier| typed.rank(earlier).is_some_and(|rank| rank > SearchRank::NameStart))
            .then_some(name)
    })
}

#[tokio::test]
async fn an_exact_name_then_names_starting_with_the_text_come_before_a_lists_usual_order() {
    let router = authored_router();
    let mut reordered_routes = BTreeSet::new();
    for route in searchable_routes(&router).await {
        if LISTS_SEARCHING_MORE_THAN_NAMES.contains(&route.as_str()) {
            continue;
        }
        for path in served_paths(&router, &route).await {
            let list = ServedList::from_path(&router, &path, &[]).await;
            let Some(name) = name_whose_search_changes_the_usual_order(&list) else { continue };
            let found = list.searched(&router, name, &[]).await;
            assert_eq!(found.rows, rows_expected_for(name, &list), "{path} {name:?}");
            assert_eq!(served_name(&found.rows[0]), name, "{path}");
            let sort = [("sort", "-name")];
            let sorted_list = ServedList::from_path(&router, &path, &sort).await;
            let typed = TypedSearch::from_text(name).unwrap();
            let expected_names = sorted_list
                .names()
                .filter(|name| typed.rank(&SearchLines::of_name(name)).is_some())
                .collect::<Vec<_>>();
            let sorted_search = list.searched(&router, name, &sort).await;
            assert_eq!(sorted_search.names().collect::<Vec<_>>(), expected_names, "{path} {name:?}");
            reordered_routes.insert(route.clone());
        }
    }
    for route in ["/v1/spells", "/v1/optional-buffs", "/v1/random-effects"] {
        assert!(reordered_routes.contains(route), "{route} is not in {reordered_routes:?}");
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
        let ranks = found.names().map(|name| typed_words.rank(&SearchLines::of_name(name))).collect::<Vec<_>>();
        let own_name_count = ranks.iter().flatten().count();
        assert!(own_name_count > 0, "{typed:?}");
        assert!(ranks[..own_name_count].is_sorted(), "{typed:?}: {ranks:?}");
        assert!(ranks[own_name_count..].iter().all(Option::is_none), "{typed:?}: {ranks:?}");
        let own_name_is_missing = effects
            .rows
            .iter()
            .filter(|row| typed_words.rank(&SearchLines::of_name(served_name(row))).is_some())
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
