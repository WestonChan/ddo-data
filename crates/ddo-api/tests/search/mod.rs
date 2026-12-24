use super::{
    app, authored_db_path, effect_name_fixture_state, fixture_db_path, fixture_state, fixture_state_with_data_edits,
    get_from_router, AppState, StatusCode,
};
use axum::Router;
use ddo_api::request_paths::NestedCollection;
use ddo_api::{bonus_type_line_word, BonusTypeWording};
use ddo_model::search_words::{SearchLines, SearchRank, TypedSearch};
use rusqlite::trace::TraceEventCodes;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

const SEARCH_WORD_LIMIT: usize = 20;
const LISTS_SEARCHING_MORE_THAN_NAMES: [&str; 2] = ["/v1/effects", "/v1/items"];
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

fn searched_items_by_id(database_path: &Path) -> BTreeMap<i64, Vec<BTreeSet<String>>> {
    let db = Connection::open(database_path).unwrap();
    let mut statement = db.prepare("SELECT item_id, lines FROM item_search_lines").unwrap();
    let rows = statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))).unwrap();
    rows.map(|row| {
        let (item_id, lines) = row.unwrap();
        (item_id, lines.lines().map(|line| line.split(' ').map(str::to_string).collect()).collect())
    })
    .collect()
}

fn words_of(texts: &[&Value]) -> BTreeSet<String> {
    texts
        .iter()
        .filter_map(|text| TypedSearch::from_text(text.as_str()?))
        .flat_map(|typed| typed.distinct_words().to_vec())
        .collect()
}

fn enchantment_line_words(line: &Value) -> BTreeSet<String> {
    let bonuses = line["bonuses"].as_array().unwrap();
    let bonus_texts = bonuses.iter().flat_map(|bonus| [&bonus["stat"], &bonus["bonus_type"], &bonus["group"]["name"]]);
    let line_texts = [&line["verbose_name"], &line["name"], &line["bonus_type"]];
    words_of(&line_texts.into_iter().chain(bonus_texts).collect::<Vec<_>>())
}

fn missing_lines<'a>(
    page_lines: impl IntoIterator<Item = &'a BTreeSet<String>>,
    stored_lines: &[BTreeSet<String>],
) -> Vec<&'a BTreeSet<String>> {
    page_lines.into_iter().filter(|line| !stored_lines.iter().any(|stored| stored.is_superset(line))).collect()
}

async fn full_fixture_items(router: &Router) -> Vec<Value> {
    let mut items = Vec::new();
    loop {
        let path = format!("/v1/items?view=full&include_legacy=true&limit=50&offset={}", items.len());
        let (_, _, page) = get_from_router(router, &path).await;
        items.extend(page["items"].as_array().unwrap().iter().cloned());
        if page["total"] == items.len() {
            return items;
        }
        assert!(!page["items"].as_array().unwrap().is_empty(), "{path}");
    }
}

#[tokio::test]
async fn every_word_on_a_fixture_items_page_is_in_its_search_lines() {
    let stored_items = searched_items_by_id(fixture_db_path());
    for item in full_fixture_items(&app(fixture_state())).await {
        let mut page_lines = vec![
            words_of(&[&item["name"]]),
            words_of(&[&item["slot"]]),
            words_of(&[&item["category"], &item["item_type"]]),
            words_of(&[&item["material"]]),
        ];
        for named in ["sets", "adventure_packs"].iter().flat_map(|field| item[*field].as_array().unwrap()) {
            page_lines.push(words_of(&[&named["name"]]));
        }
        page_lines.extend(item["effects"].as_array().unwrap().iter().map(enchantment_line_words));
        let missing = missing_lines(&page_lines, &stored_items[&item["id"].as_i64().unwrap()]);
        assert!(missing.is_empty(), "{}: {missing:?}", item["name"]);
    }
}

#[tokio::test]
async fn every_word_authored_items_serve_is_in_their_search_lines() {
    let stored_items = searched_items_by_id(authored_db_path());
    let items = ServedList::from_path(&authored_router(), "/v1/items", &[("include_legacy", "true")]).await;
    let db = Connection::open(authored_db_path()).unwrap();
    let enchantments = ddo_api::served_effect_lines(&db, "item_effects", "item_id").unwrap();
    assert_eq!(items.rows.len(), stored_items.len());
    let mut findings = Vec::new();
    for item in &items.rows {
        let item_id = item["id"].as_i64().unwrap();
        let mut page_lines = vec![
            words_of(&[&item["name"]]),
            words_of(&[&item["slot"]]),
            words_of(&[&item["category"], &item["item_type"]]),
            words_of(&[&item["pack"]]),
        ];
        page_lines.extend(item["sets"].as_array().unwrap().iter().map(|name| words_of(&[name])));
        page_lines
            .extend(enchantments.get(&item_id).into_iter().flatten().map(|(_, line)| enchantment_line_words(line)));
        let missing = missing_lines(&page_lines, &stored_items[&item_id]);
        if !missing.is_empty() {
            findings.push(format!("{}: {missing:?}", item["name"]));
        }
    }
    assert!(findings.is_empty(), "{} items\n{}", findings.len(), findings.join("\n"));
}

#[tokio::test]
async fn search_lines_hold_only_words_of_the_page_and_of_the_names_behind_it() {
    let router = app(fixture_state());
    let stored_items = searched_items_by_id(fixture_db_path());
    let effects = ServedList::from_path(&router, "/v1/effects", &[]).await;
    let words_by_effect_name = effects
        .rows
        .iter()
        .map(|effect| {
            let aliases = effect["aliases"].as_array().unwrap();
            (served_name(effect), words_of(&aliases.iter().chain([&effect["name"]]).collect::<Vec<_>>()))
        })
        .collect::<BTreeMap<_, _>>();
    let effect_name_by_slug = effects
        .rows
        .iter()
        .map(|effect| (effect["slug"].as_str().unwrap(), served_name(effect)))
        .collect::<BTreeMap<_, _>>();
    let packs = ServedList::from_path(&router, "/v1/adventure-packs", &[]).await;
    let mut pack_words_by_item = BTreeMap::<i64, BTreeSet<String>>::new();
    for pack in packs.names() {
        for item in
            ServedList::from_path(&router, "/v1/items", &[("include_legacy", "true"), ("pack", pack)]).await.rows
        {
            pack_words_by_item
                .entry(item["id"].as_i64().unwrap())
                .or_default()
                .extend(words_of(&[&Value::String(pack.to_string())]));
        }
    }
    for item in full_fixture_items(&router).await {
        let item_id = item["id"].as_i64().unwrap();
        let mut explained =
            words_of(&[&item["name"], &item["slot"], &item["category"], &item["item_type"], &item["material"]]);
        explained.extend(item["sets"].as_array().unwrap().iter().flat_map(|set| words_of(&[&set["name"]])));
        explained.extend(pack_words_by_item.remove(&item_id).unwrap_or_default());
        for line in item["effects"].as_array().unwrap() {
            explained.extend(enchantment_line_words(line));
            explained.extend(words_by_effect_name[effect_name_by_slug[line["effect_slug"].as_str().unwrap()]].clone());
            let bonuses = line["bonuses"].as_array().unwrap();
            explained
                .extend(bonuses.iter().flat_map(|bonus| words_by_effect_name[bonus["stat"].as_str().unwrap()].clone()));
            let groups = bonuses.iter().filter_map(|bonus| bonus["group"].as_str());
            explained.extend(groups.flat_map(|group| words_by_effect_name[group].clone()));
            for bonus_type in bonuses.iter().map(|bonus| &bonus["bonus_type"]).chain([&line["bonus_type"]]) {
                let line_word = bonus_type
                    .as_str()
                    .and_then(|name| bonus_type_line_word(name, None, BonusTypeWording::Enchantment));
                explained.extend(words_of(&[&serde_json::json!(line_word)]));
            }
        }
        let unexplained =
            stored_items[&item_id].iter().flatten().filter(|word| !explained.contains(*word)).collect::<Vec<_>>();
        assert!(unexplained.is_empty(), "{}: {unexplained:?}", item["name"]);
    }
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

fn ranked_items_state() -> AppState {
    fixture_state_with_data_edits("item-search-ranks", |root| {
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
    let router = app(ranked_items_state());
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
