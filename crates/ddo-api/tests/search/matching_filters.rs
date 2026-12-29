use super::*;
use ddo_api::schema_validation::response_matches_schema;
use serde_json::json;

const ROUTE: &str = "/v1/matching-filters";

async fn answer(router: &Router, document: &Value, parameters: &[(&str, &str)]) -> Value {
    let query = serde_urlencoded::to_string(parameters).unwrap();
    let (status, _, body) = get_from_router(router, &format!("{ROUTE}?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    let schema = &document["paths"][ROUTE]["get"]["responses"]["200"]["content"]["application/json"]["schema"];
    response_matches_schema(&body, schema, document["components"]["schemas"].as_object().unwrap(), ROUTE).unwrap();
    body
}

fn menus(document: &Value) -> impl Iterator<Item = (&str, &str, &Value)> {
    document["paths"].as_object().unwrap().iter().flat_map(|(list, methods)| {
        methods["get"]["parameters"].as_array().into_iter().flatten().filter_map(move |parameter| {
            Some((list.as_str(), parameter["name"].as_str()?, parameter.get("x-filter-menu")?))
        })
    })
}

#[tokio::test]
async fn matching_filters_only_take_a_list_and_search_text() {
    let router = app(fixture_state());
    let document = get_from_router(&router, "/v1/openapi.json").await.2;
    for query in [vec![], vec![("q", "")], vec![("q", "...")]] {
        assert_eq!(answer(&router, &document, &query).await, json!({"words":[],"matching_filters":[]}));
    }
    let all = answer(&router, &document, &[("q", "Ring, RING!")]).await;
    assert_eq!(all["words"], json!(["ring"]));
    assert_eq!(answer(&router, &document, &[("list", " "), ("q", "ring")]).await, all);
    let lists = menus(&document).map(|(list, ..)| list).collect::<BTreeSet<_>>();
    for list in ["/v1/sets", "outside"] {
        let (status, _, error) = get_from_router(&router, &format!("{ROUTE}?list={list}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            error["error"],
            format!("unknown list {list:?}; accepted values: {}", lists.iter().copied().collect::<Vec<_>>().join(", "))
        );
    }
    for query in ["slot=Ring", "q=ring&limit=1", "q=a&q=b"] {
        assert_eq!(get_from_router(&router, &format!("{ROUTE}?{query}")).await.0, StatusCode::BAD_REQUEST);
    }
    let query = serde_urlencoded::to_string([("q", different_words(21))]).unwrap();
    let (status, _, error) = get_from_router(&router, &format!("{ROUTE}?{query}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"], "too many q words: 21; a search takes at most 20");
}

#[tokio::test]
async fn only_the_raid_socket_and_crafting_menus_of_items_are_narrowed() {
    let document = get_from_router(&app(fixture_state()), "/v1/openapi.json").await.2;
    let narrowed_menus = menus(&document)
        .filter(|(.., menu)| menu["rows"] != json!({}))
        .map(|(list, key, menu)| ((list, key), menu["rows"].clone()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(
        narrowed_menus,
        BTreeMap::from([
            (("/v1/items", "quest"), json!({"is_raid":[true]})),
            (("/v1/items", "socket"), json!({"family":["dino","lamordia","standard","upgrade"]})),
            (("/v1/items", "crafting_system"), json!({"has_items":[true]})),
        ])
    );
}

#[tokio::test]
async fn quest_raid_filter_lists_the_items_raid_menu() {
    for router in [app(fixture_state()), authored_router()] {
        let document = get_from_router(&router, "/v1/openapi.json").await.2;
        let (_, _, menu) = menus(&document).find(|(list, key, _)| *list == "/v1/items" && *key == "quest").unwrap();
        let raids = ServedList::from_path(&router, "/v1/quests", &[("is_raid", "true")]).await;
        assert_eq!(raids.rows, listed(&router, menu, "").await);
    }
}

#[tokio::test]
async fn item_filters_answer_the_words_their_menus_hold() {
    let router = authored_router();
    let document = get_from_router(&router, "/v1/openapi.json").await.2;
    let items = "/v1/items";
    for (text, key, words) in [
        ("ring wisdom", "bonus", json!(["wisdom"])),
        ("ring wisdom", "slot", json!(["ring"])),
        ("ring wisdom", "set", json!(["ring", "wisdom"])),
        ("killing time", "quest", json!(["killing", "time"])),
        ("green steel", "socket", json!(["green"])),
        ("of", "slot", json!(["of"])),
    ] {
        let response = answer(&router, &document, &[("list", items), ("q", text)]).await;
        let filters = response["matching_filters"].as_array().unwrap();
        assert!(filters.iter().all(|filter| filter["list"] == items));
        let filter = filters.iter().find(|filter| filter["parameter"] == key).unwrap();
        assert_eq!(filter["words"], words, "{key}");
        if text == "of" {
            assert_eq!(filter["first"]["name"], "Off Hand");
        }
    }
}

struct MenuValue {
    value: String,
    name: String,
    id: Option<i64>,
    stored: String,
}

async fn listed(router: &Router, menu: &Value, q: &str) -> Vec<Value> {
    let path = menu["route"].as_str().unwrap();
    let query = serde_urlencoded::to_string([("q", q), ("limit", "10000")]).unwrap();
    let (status, _, mut page) = get_from_router(router, &format!("{path}?{query}")).await;
    assert_eq!(status, StatusCode::OK, "{path} {page}");
    let rows = page[menu["rows_key"].as_str().unwrap()].as_array_mut().unwrap();
    let rows = std::mem::take(rows);
    assert_eq!(page["total"], rows.len());
    rows.into_iter()
        .filter(|row| {
            menu["rows"]
                .as_object()
                .unwrap()
                .iter()
                .all(|(key, allowed)| allowed.as_array().unwrap().contains(&row[key]))
        })
        .collect()
}

async fn menu_values(
    router: &Router,
    db: &Connection,
    list: &str,
    key: &str,
    menu: &Value,
    kind: Option<SearchedKind>,
) -> Vec<MenuValue> {
    if menu["route"].is_null() {
        let (status, _, error) = get_from_router(router, &format!("{list}?{key}=unknown-filter-value")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (_, names) = error["error"].as_str().unwrap().split_once("; accepted values: ").unwrap();
        if names.is_empty() {
            return vec![];
        }
        return names
            .split(", ")
            .map(|name| MenuValue {
                value: name.into(),
                name: name.into(),
                id: None,
                stored: SearchableText::of_name(name).as_stored(),
            })
            .collect();
    }
    let mut texts = db.prepare("SELECT text FROM search_texts WHERE owner_kind=?1 AND owner_id=?2").unwrap();
    listed(router, menu, "")
        .await
        .into_iter()
        .map(|row| {
            let name = row[menu["name_key"].as_str().unwrap()].as_str().unwrap();
            let value = row[menu["value_key"].as_str().unwrap()].as_str().unwrap();
            let id = row["id"].as_i64();
            let stored = match kind {
                Some(kind) => texts.query_row((kind.table_name(), id.unwrap()), |row| row.get(0)).unwrap(),
                None => SearchableText::of_name(name).as_stored(),
            };
            MenuValue { name: name.into(), value: value.into(), stored, id }
        })
        .collect()
}

#[tokio::test]
async fn matching_filters_agree_with_every_menu() {
    for path in [fixture_db_path(), authored_db_path()] {
        let db = Connection::open(path).unwrap();
        let mut names = ddo_api::SearchNames::new(&db).unwrap();
        let router = app(AppState::open(path).unwrap());
        let doc = get_from_router(&router, "/v1/openapi.json").await.2;
        let mut searches = Vec::new();
        for text in ["ring wisdom", "sight", "green steel", "killing time", "of", "e", "dri", "pal", "con", "zzzzzzzzz"]
        {
            let response = answer(&router, &doc, &[("q", text)]).await;
            let typed = TypedSearch::from_text(text).unwrap();
            assert_eq!(response["words"], json!(typed.distinct_words()));
            searches.push((typed, response));
        }
        let mut checked = BTreeSet::new();
        let mut expected_order = vec![Vec::new(); searches.len()];
        for (list, key, menu) in menus(&doc) {
            let route = menu["route"].as_str().unwrap_or_default();
            let kind = SearchedKind::ALL.into_iter().find(|kind| card_lists(*kind).contains(&route));
            let values = menu_values(&router, &db, list, key, menu, kind).await;
            if let Some(first) = values.first() {
                let response = answer(&router, &doc, &[("list", list), ("q", &first.name)]).await;
                assert!(
                    response["matching_filters"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|filter| filter["list"] == list && filter["parameter"] == key),
                    "{list} {key} {}",
                    first.name
                );
            }
            for ((typed, response), order) in searches.iter().zip(&mut expected_order) {
                let masks = values.iter().map(|row| typed.given_word_bits(&row.stored)).collect::<Vec<_>>();
                let largest = masks.iter().map(|mask| mask.count_ones()).max().unwrap_or_default();
                let filter = response["matching_filters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| row["list"] == list && row["parameter"] == key);
                assert_eq!(filter.is_some(), largest != 0, "{list} {key} {:?}", typed.distinct_words());
                let Some(filter) = filter else { continue };
                order.push((list, key));
                let words =
                    filter["words"].as_array().unwrap().iter().map(|word| word.as_str().unwrap()).collect::<Vec<_>>();
                assert_eq!(words.len(), largest as usize);
                assert!(masks.iter().any(|mask| typed
                    .distinct_words()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, word)| (mask & (1 << i) != 0).then_some(word.as_str()))
                    .eq(words.iter().copied())));
                let q = words.join(" ");
                let first = &filter["first"];
                let (count, value, name, id) = if route.is_empty() {
                    let query = TypedSearch::from_text(&q).unwrap();
                    let mut ranked = values
                        .iter()
                        .filter_map(|row| Some((query.rank(&SearchableText::of_name(&row.name))?, row)))
                        .collect::<Vec<_>>();
                    ranked.sort_by_key(|(rank, row)| (*rank, &row.name));
                    let row = ranked[0].1;
                    (ranked.len(), row.value.clone(), row.name.clone(), row.id)
                } else {
                    let rows = listed(&router, menu, &q).await;
                    let row = &rows[0];
                    (
                        rows.len(),
                        row[menu["value_key"].as_str().unwrap()].as_str().unwrap().into(),
                        row[menu["name_key"].as_str().unwrap()].as_str().unwrap().into(),
                        row["id"].as_i64(),
                    )
                };
                assert_eq!(filter["count"], count, "{filter}");
                assert_eq!(first["value"], value, "{filter}");
                assert_eq!(first["name"], name, "{filter}");
                evidence::assert_names_needed(&name, words.into_iter(), &first["matching_names"]);
                let hidden = first["matching_names"].as_array().unwrap();
                if !hidden.is_empty() {
                    let id = id.unwrap();
                    let (status, _, record) = get_from_router(&router, &format!("{route}/{id}")).await;
                    assert_eq!(status, StatusCode::OK);
                    let (_, lines) = names.text_with_sources(kind.unwrap(), id, &record).unwrap();
                    for name in hidden {
                        assert!(
                            lines.iter().any(|line| *name == line.text || line.names.iter().any(|n| name == n)),
                            "{filter}"
                        );
                    }
                }
            }
            checked.insert((list, key));
        }
        assert!(!checked.is_empty());
        for ((_, response), expected) in searches.iter().zip(expected_order) {
            let actual = response["matching_filters"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| (row["list"].as_str().unwrap(), row["parameter"].as_str().unwrap()))
                .collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
    }
}
