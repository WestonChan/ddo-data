use super::{app, authored_db_path, fixture_db_path, get_from_router, AppState, StatusCode};
use ddo_model::enums::CostLineKind;
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

fn rows(db: &Connection, sql: &str) -> Vec<Value> {
    let mut statement = db.prepare(sql).unwrap();
    let columns = statement.column_names().into_iter().map(str::to_owned).collect::<Vec<_>>();
    let result = statement
        .query_map([], |row| {
            let mut fields = serde_json::Map::new();
            for (index, name) in columns.iter().enumerate() {
                let value = match row.get_ref(index)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(value) => json!(value),
                    ValueRef::Real(value) => json!(value),
                    ValueRef::Text(value) => json!(std::str::from_utf8(value).unwrap()),
                    ValueRef::Blob(_) => panic!("cost contract does not read blobs"),
                };
                fields.insert(name.clone(), value);
            }
            Ok(Value::Object(fields))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    result
}

fn id(row: &Value, column: &str) -> i64 {
    row[column].as_i64().unwrap()
}

struct StoredCosts {
    recipes: BTreeMap<i64, Value>,
    prices: BTreeMap<(i64, i64), Value>,
    item_links: Vec<Value>,
    augment_links: Vec<Value>,
    source_links: Vec<Value>,
    options: BTreeMap<i64, Vec<i64>>,
    option_sets: BTreeMap<String, Vec<i64>>,
    option_ids: BTreeMap<(String, i64), i64>,
}

impl StoredCosts {
    fn from_db(db: &Connection) -> Self {
        let references = CostLineKind::ALL
            .iter()
            .map(|kind| {
                let entities = rows(db, &format!("SELECT * FROM {}", kind.table_name()))
                    .into_iter()
                    .map(|row| (id(&row, "id"), row))
                    .collect::<BTreeMap<_, _>>();
                (kind.as_str(), entities)
            })
            .collect::<BTreeMap<_, _>>();
        let line = |row: &Value, crafting: bool| {
            let kinds = CostLineKind::ALL.iter().filter(|kind| !row[kind.column()].is_null()).collect::<Vec<_>>();
            assert_eq!(kinds.len(), 1, "stored line: {row}");
            let kind = kinds[0];
            let entity = &references[kind.as_str()][&id(row, kind.column())];
            let mut result = json!({"kind":kind.as_str(),"id":entity["id"],"slug":entity["slug"],"name":entity["name"],"quantity":row["quantity"]});
            if crafting {
                result["tier"] =
                    if *kind == CostLineKind::Ingredient { entity["tier"].clone() } else { row["tier"].clone() };
            }
            result
        };
        let mut recipes = rows(
            db,
            "SELECT r.*,g.name AS recipe_group,g.slot_id,s.name AS system
            FROM crafting_recipes r LEFT JOIN crafting_recipe_groups g ON g.id=r.recipe_group_id
            JOIN crafting_systems s ON s.id=r.system_id",
        )
        .into_iter()
        .map(|mut row| {
            row["cost"] = json!([]);
            (id(&row, "id"), row)
        })
        .collect::<BTreeMap<_, _>>();
        for cost in rows(db, "SELECT * FROM crafting_recipe_effective_costs ORDER BY recipe_id,is_inherited,sort_order")
        {
            recipes.get_mut(&id(&cost, "recipe_id")).unwrap()["cost"].as_array_mut().unwrap().push(line(&cost, true));
        }
        let mut prices = rows(db, "SELECT * FROM vendor_offers")
            .into_iter()
            .map(|row| ((id(&row, "item_id"), id(&row, "vendor_id")), json!([])))
            .collect::<BTreeMap<_, _>>();
        for cost in rows(
            db,
            "SELECT cost.*,offer.item_id AS offered_item,offer.vendor_id
            FROM vendor_offer_costs cost JOIN vendor_offers offer ON offer.id=cost.offer_id
            ORDER BY cost.offer_id,cost.sort_order",
        ) {
            prices
                .get_mut(&(id(&cost, "offered_item"), id(&cost, "vendor_id")))
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(line(&cost, false));
        }
        let links = rows(db, "SELECT * FROM crafting_recipe_set_options");
        let mut options = BTreeMap::new();
        let mut option_sets = BTreeMap::<String, Vec<i64>>::new();
        let mut option_ids = BTreeMap::new();
        for option in rows(
            db,
            "SELECT o.id,o.option_order,s.slug,s.slot_id FROM socket_options o
            JOIN socket_option_sets s ON s.id=o.set_id ORDER BY o.set_id,o.option_order",
        ) {
            let owner = id(&option, "id");
            let linked = links
                .iter()
                .filter(|link| id(link, "option_id") == owner)
                .map(|link| id(link, "recipe_id"))
                .collect::<BTreeSet<_>>();
            let ids = if linked.is_empty() {
                let mut groups = BTreeMap::<i64, Vec<i64>>::new();
                for recipe in recipes.values().filter(|recipe| {
                    recipe["slot_id"] == option["slot_id"]
                        && !links.iter().any(|link| id(link, "recipe_id") == id(recipe, "id"))
                }) {
                    groups.entry(id(recipe, "recipe_group_id")).or_default().push(id(recipe, "id"));
                }
                groups.into_values().filter(|group| group.len() == 1).flatten().collect()
            } else {
                linked.into_iter().filter(|recipe| recipes[recipe]["slot_id"] == option["slot_id"]).collect()
            };
            options.insert(owner, ids);
            let slug = option["slug"].as_str().unwrap().to_owned();
            option_sets.entry(slug.clone()).or_default().push(owner);
            option_ids.insert((slug, id(&option, "option_order")), owner);
        }
        let mut result = Self {
            recipes,
            prices,
            options,
            option_sets,
            option_ids,
            item_links: rows(db, "SELECT * FROM crafting_recipe_items"),
            augment_links: rows(db, "SELECT * FROM crafting_recipe_augments"),
            source_links: rows(db, "SELECT * FROM crafting_outputs"),
        };
        let recipes = &result.recipes;
        for ids in result.options.values_mut() {
            ids.sort_by_key(|recipe_id| {
                (recipes[recipe_id]["system"].as_str().unwrap(), id(&recipes[recipe_id], "sort_order"), *recipe_id)
            });
        }
        result
    }

    fn item_detail_representatives(&self, db: &Connection) -> BTreeSet<i64> {
        let mut consumers = BTreeMap::<i64, Vec<(&str, &Value)>>::new();
        for ((item, _), price) in &self.prices {
            consumers.entry(*item).or_default().push(("source price", price));
            consumers.entry(*item).or_default().push(("vendor price", price));
        }
        for link in &self.item_links {
            consumers
                .entry(id(link, "item_id"))
                .or_default()
                .push(("source recipe", &self.recipes[&id(link, "recipe_id")]["cost"]));
        }
        for slot in rows(
            db,
            "SELECT socket.item_id,kind.kind,sets.slug FROM item_augment_slots socket
            JOIN item_slot_kinds kind ON kind.item_id=socket.item_id AND kind.sort_order=socket.sort_order
            JOIN socket_option_sets sets ON sets.id=socket.option_set_id",
        ) {
            let consumer = match slot["kind"].as_str().unwrap() {
                "crafting_slot" => "crafting slot recipe",
                "random_effect" => "random effect recipe",
                kind => panic!("unexpected option-bearing slot kind {kind}"),
            };
            for option in self.option_sets.get(slot["slug"].as_str().unwrap()).into_iter().flatten() {
                for recipe in &self.options[option] {
                    consumers.entry(id(&slot, "item_id")).or_default().push((consumer, &self.recipes[recipe]["cost"]));
                }
            }
        }
        let mut first = BTreeMap::new();
        let items = rows(db, "SELECT id FROM items ORDER BY slug");
        for item in &items {
            let owner = id(item, "id");
            for (consumer, cost) in consumers.get(&owner).into_iter().flatten() {
                let lines = cost.as_array().unwrap();
                if lines.is_empty() {
                    first.entry((*consumer, "empty")).or_insert(owner);
                }
                for line in lines {
                    first.entry((*consumer, line["kind"].as_str().unwrap())).or_insert(owner);
                }
            }
        }
        let mut selected = first.into_values().collect::<BTreeSet<_>>();
        if let Some(item) = items.first() {
            selected.insert(id(item, "id"));
        }
        selected
    }

    fn ordered(&self, ids: impl Iterator<Item = i64>) -> Vec<i64> {
        let mut ids = ids.collect::<Vec<_>>();
        ids.sort_by_key(|recipe_id| {
            (
                self.recipes[recipe_id]["system"].as_str().unwrap(),
                id(&self.recipes[recipe_id], "sort_order"),
                *recipe_id,
            )
        });
        ids
    }

    fn assert_recipes(&self, actual: &Value, expected: &[i64], address: &str) {
        let actual = actual.as_array().unwrap_or_else(|| panic!("{address}: missing recipe array: {actual}"));
        assert_eq!(actual.len(), expected.len(), "{address}: recipe count");
        for (actual, recipe_id) in actual.iter().zip(expected) {
            let stored = &self.recipes[recipe_id];
            for key in ["option", "tier", "recipe_group", "cost"] {
                assert_eq!(actual[key], stored[key], "{address}: recipe {recipe_id} {key}");
            }
        }
    }

    fn assert_sources(&self, value: &Value, augment: bool, address: &str) {
        let owner = id(value, "id");
        let (links, column) = if augment { (&self.augment_links, "augment_id") } else { (&self.item_links, "item_id") };
        let mut vendors = BTreeSet::new();
        for source in value["sources"].as_array().unwrap() {
            let expected = self.ordered(
                links
                    .iter()
                    .filter(|link| {
                        id(link, column) == owner
                            && source["kind"] == "crafting_system"
                            && self.recipes[&id(link, "recipe_id")]["system_id"] == source["id"]
                    })
                    .map(|link| id(link, "recipe_id")),
            );
            self.assert_recipes(&source["recipes"], &expected, address);
            let price = if source["kind"] == "vendor" && !augment {
                vendors.insert(id(source, "id"));
                self.prices[&(owner, id(source, "id"))].clone()
            } else {
                json!([])
            };
            assert_eq!(source["price"], price, "{address}: source price {}", source["slug"]);
        }
        let source_systems = value["sources"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|source| source["kind"] == "crafting_system")
            .map(|source| id(source, "id"))
            .collect::<BTreeSet<_>>();
        let expected_systems = self
            .source_links
            .iter()
            .filter(|link| {
                link["owner_kind"] == if augment { "augment" } else { "item" } && id(link, "owner_id") == owner
            })
            .map(|link| id(link, "crafting_system_id"))
            .collect::<BTreeSet<_>>();
        assert_eq!(source_systems, expected_systems, "{address}: crafting sources");
        if !augment {
            assert_eq!(
                vendors,
                self.prices.keys().filter(|(item, _)| *item == owner).map(|(_, vendor)| *vendor).collect(),
                "{address}: vendor sources"
            );
            let mut actual = BTreeSet::new();
            for vendor in value["vendors"].as_array().unwrap() {
                actual.insert(id(vendor, "id"));
                assert_eq!(
                    vendor["price"],
                    self.prices[&(owner, id(vendor, "id"))],
                    "{address}: vendor price {}",
                    vendor["slug"]
                );
            }
            assert_eq!(actual, vendors, "{address}: vendor list");
        }
    }

    fn assert_augment(&self, value: &Value, address: &str) {
        let expected = self.ordered(
            self.augment_links
                .iter()
                .filter(|link| id(link, "augment_id") == id(value, "id"))
                .map(|link| id(link, "recipe_id")),
        );
        self.assert_recipes(&value["crafting"], &expected, address);
    }

    fn assert_options(&self, value: &Value, set: &str, address: &str) {
        let actual = value.as_array().unwrap();
        let expected = self.option_sets.get(set).cloned().unwrap_or_default();
        assert_eq!(actual.len(), expected.len(), "{address}: option count");
        for (option, owner) in actual.iter().zip(expected) {
            self.assert_recipes(&option["crafting"], &self.options[&owner], address);
        }
    }

    fn assert_option(&self, option: &Value, address: &str) {
        let key = (option["option_set"]["slug"].as_str().unwrap().to_owned(), id(option, "position"));
        let owner = self.option_ids[&key];
        self.assert_recipes(&option["crafting"], &self.options[&owner], address);
    }

    fn assert_item(&self, value: &Value, address: &str) {
        self.assert_sources(value, false, address);
        for kind in ["crafting_slots", "random_effects"] {
            for slot in value[kind].as_array().unwrap() {
                if let Some(set) = slot["option_set_slug"].as_str() {
                    self.assert_options(&slot["options"], set, address);
                } else {
                    assert_eq!(slot["options"], json!([]));
                }
            }
        }
    }
}

async fn detail(router: &axum::Router, address: &str) -> Value {
    let (status, _, value) = get_from_router(router, address).await;
    assert_eq!(status, StatusCode::OK, "{address}: {value}");
    value
}

async fn page_rows(router: &axum::Router, address: &str, key: &str) -> Vec<Value> {
    let mut all = Vec::new();
    loop {
        let separator = if address.contains('?') { '&' } else { '?' };
        let page = detail(router, &format!("{address}{separator}limit=200&offset={}", all.len())).await;
        let values = page[key].as_array().unwrap_or_else(|| panic!("{address}: missing {key} array"));
        assert!(
            !values.is_empty() || all.len() == page["total"].as_u64().unwrap() as usize,
            "{address}: incomplete page"
        );
        all.extend(values.iter().cloned());
        if all.len() == page["total"].as_u64().unwrap() as usize {
            return all;
        }
    }
}

#[tokio::test]
async fn every_cost_consumer_preserves_every_stored_line_in_order() {
    for path in [fixture_db_path(), authored_db_path()] {
        let db = Connection::open(path).unwrap();
        let stored = StoredCosts::from_db(&db);
        let router = app(AppState::open(path).unwrap());
        if path == fixture_db_path() {
            let actual = stored
                .prices
                .values()
                .flat_map(|price| price.as_array().unwrap())
                .map(|line| line["kind"].as_str().unwrap())
                .collect::<BTreeSet<_>>();
            assert_eq!(
                actual,
                CostLineKind::ALL.iter().map(|kind| kind.as_str()).collect(),
                "fixture vendor prices exercise every cost kind"
            );
        }
        for system in rows(&db, "SELECT id,slug FROM crafting_systems") {
            let address = format!("/v1/crafting-systems/{}", system["slug"].as_str().unwrap());
            let body = detail(&router, &address).await;
            let expected = stored.ordered(
                stored
                    .recipes
                    .values()
                    .filter(|recipe| recipe["system_id"] == system["id"])
                    .map(|recipe| id(recipe, "id")),
            );
            stored.assert_recipes(&body["recipes"], &expected, &address);
            for suffix in ["augments", "options"] {
                for row in page_rows(&router, &format!("{address}/{suffix}"), suffix).await {
                    if suffix == "augments" {
                        stored.assert_augment(&row, &address);
                    } else {
                        stored.assert_option(&row, &address);
                    }
                }
            }
        }
        for vendor in rows(&db, "SELECT id,slug FROM vendors") {
            let address = format!("/v1/vendors/{}", vendor["slug"].as_str().unwrap());
            let body = detail(&router, &address).await;
            let actual = body["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|item| {
                    assert_eq!(
                        item["price"],
                        stored.prices[&(id(item, "id"), id(&vendor, "id"))],
                        "{address}: {} price",
                        item["slug"]
                    );
                    id(item, "id")
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(
                actual,
                stored.prices.keys().filter(|(_, owner)| *owner == id(&vendor, "id")).map(|(item, _)| *item).collect(),
                "{address}: offers"
            );
        }
        let items = page_rows(&router, "/v1/items?view=full&include_legacy=true&sort=id", "items").await;
        assert_eq!(
            items.iter().map(|row| id(row, "id")).collect::<BTreeSet<_>>(),
            rows(&db, "SELECT id FROM items").iter().map(|row| id(row, "id")).collect(),
            "every stored item is checked"
        );
        let detail_ids = if path == fixture_db_path() {
            items.iter().map(|item| id(item, "id")).collect()
        } else {
            stored.item_detail_representatives(&db)
        };
        eprintln!("cost contract {}: {} full items, {} item details", path.display(), items.len(), detail_ids.len());
        for item in items {
            stored.assert_item(&item, "/v1/items?view=full");
            if detail_ids.contains(&id(&item, "id")) {
                let address = format!("/v1/items/{}", item["slug"].as_str().unwrap());
                stored.assert_item(&detail(&router, &address).await, &address);
            }
        }
        let augments = page_rows(&router, "/v1/augments?sort=id", "augments").await;
        assert_eq!(
            augments.iter().map(|row| id(row, "id")).collect::<BTreeSet<_>>(),
            rows(&db, "SELECT id FROM augments").iter().map(|row| id(row, "id")).collect(),
            "every stored augment is checked"
        );
        for augment in augments {
            stored.assert_augment(&augment, "/v1/augments");
            let address = format!("/v1/augments/{}", augment["slug"].as_str().unwrap());
            let body = detail(&router, &address).await;
            stored.assert_augment(&body, &address);
            stored.assert_sources(&body, true, &address);
        }
        for set in rows(&db, "SELECT slug FROM socket_option_sets") {
            let slug = set["slug"].as_str().unwrap();
            let address = format!("/v1/socket-option-sets/{slug}");
            stored.assert_options(&detail(&router, &address).await["options"], slug, &address);
        }
        for option in page_rows(&router, "/v1/random-effects", "random_effects").await {
            stored.assert_option(&option, "/v1/random-effects");
        }
        for slot in rows(&db, "SELECT id,slug FROM augment_slot_types") {
            let address = format!("/v1/augment-slot-types/{}", slot["slug"].as_str().unwrap());
            let body = detail(&router, &address).await;
            let expected = stored.ordered(
                stored
                    .recipes
                    .values()
                    .filter(|recipe| {
                        recipe["slot_id"] == slot["id"]
                            && !stored.augment_links.iter().any(|link| link["recipe_id"] == recipe["id"])
                    })
                    .map(|recipe| id(recipe, "id")),
            );
            stored.assert_recipes(&body["recipes"], &expected, &address);
            for augment in body["augments"].as_array().unwrap() {
                stored.assert_augment(augment, &address);
            }
        }
    }
}
