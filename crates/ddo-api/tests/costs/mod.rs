use super::{app, authored_db_path, fixture_db_path, get_from_router, AppState, StatusCode};
use ddo_model::enums::CostLineKind;
use rusqlite::{types::ValueRef, Connection};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

const PARALLEL_REQUESTS: usize = 16;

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

fn values_by_owner(rows: &[Value], owner_column: &str, value_column: &str) -> BTreeMap<i64, Vec<i64>> {
    let mut values_by_owner = BTreeMap::<i64, Vec<i64>>::new();
    for row in rows {
        values_by_owner.entry(id(row, owner_column)).or_default().push(id(row, value_column));
    }
    values_by_owner
}

fn entries_of_owner<V>(map: &BTreeMap<(i64, i64), V>, owner: i64) -> impl Iterator<Item = (i64, &V)> {
    map.range((owner, i64::MIN)..=(owner, i64::MAX)).map(|((_, member), value)| (*member, value))
}

struct StoredCosts {
    recipes: BTreeMap<i64, Value>,
    prices: BTreeMap<(bool, i64, i64), Value>,
    recipes_by_made_item: BTreeMap<i64, Vec<i64>>,
    recipes_by_made_augment: BTreeMap<i64, Vec<i64>>,
    augment_making_recipes: BTreeSet<i64>,
    systems_by_sourced_item: BTreeMap<i64, Vec<i64>>,
    systems_by_sourced_augment: BTreeMap<i64, Vec<i64>>,
    options: BTreeMap<i64, Vec<i64>>,
    option_sets: BTreeMap<String, Vec<i64>>,
    option_ids: BTreeMap<(String, i64), i64>,
    option_upgrades: BTreeMap<(i64, i64), BTreeSet<i64>>,
    recipe_upgrades: BTreeMap<i64, BTreeSet<i64>>,
    reasons_by_option: BTreeMap<i64, Vec<Value>>,
    item_references: Vec<Value>,
    item_reference_positions: BTreeMap<i64, usize>,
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
            "SELECT r.*,g.name AS recipe_group,g.consumed_outputs,g.slot_id,s.name AS system,s.slug AS system_slug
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
            .map(|row| ((row["owner_kind"] == "augment", id(&row, "owner_id"), id(&row, "vendor_id")), json!([])))
            .collect::<BTreeMap<_, _>>();
        for cost in rows(
            db,
            "SELECT cost.*,offer.owner_kind,offer.owner_id,offer.vendor_id
            FROM vendor_offer_costs cost JOIN vendor_offers offer ON offer.id=cost.offer_id
            ORDER BY cost.offer_id,cost.sort_order",
        ) {
            prices
                .get_mut(&(cost["owner_kind"] == "augment", id(&cost, "owner_id"), id(&cost, "vendor_id")))
                .unwrap()
                .as_array_mut()
                .unwrap()
                .push(line(&cost, false));
        }
        let links = rows(db,
            "SELECT link.recipe_id,link.item_id,link.option_id FROM crafting_recipe_upgrade_options link
             UNION SELECT recipe.id,socket.item_id,choice.id FROM crafting_recipes recipe
             JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id
             JOIN item_augment_slots socket ON socket.slot_id=recipe_group.slot_id
             JOIN socket_options choice ON choice.set_id=socket.option_set_id
             WHERE (SELECT COUNT(*) FROM crafting_recipes sibling WHERE sibling.recipe_group_id=recipe.recipe_group_id)=1
             AND NOT EXISTS(SELECT 1 FROM crafting_recipe_augments augment WHERE augment.recipe_id=recipe.id)");
        let mut option_upgrades = BTreeMap::<(i64, i64), BTreeSet<i64>>::new();
        for link in links {
            option_upgrades
                .entry((id(&link, "option_id"), id(&link, "recipe_id")))
                .or_default()
                .insert(id(&link, "item_id"));
        }
        let mut options = BTreeMap::new();
        let mut option_sets = BTreeMap::<String, Vec<i64>>::new();
        let mut option_ids = BTreeMap::new();
        for option in rows(db,"SELECT o.id,o.option_order,s.slug FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id ORDER BY o.set_id,o.option_order") {
            let owner = id(&option,"id");
            options.insert(owner,entries_of_owner(&option_upgrades,owner).map(|(recipe,_)| recipe).collect::<Vec<_>>());
            let slug = option["slug"].as_str().unwrap().to_owned();
            option_sets.entry(slug.clone()).or_default().push(owner);
            option_ids.insert((slug,id(&option,"option_order")),owner);
        }
        let mut recipe_upgrades = BTreeMap::<i64, BTreeSet<i64>>::new();
        for link in rows(db,"SELECT recipe_id,item_id FROM crafting_recipe_upgrades UNION SELECT recipe.id,socket.item_id FROM crafting_recipes recipe JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id JOIN item_augment_slots socket ON socket.slot_id=recipe_group.slot_id WHERE (SELECT COUNT(*) FROM crafting_recipes sibling WHERE sibling.recipe_group_id=recipe.recipe_group_id)=1 AND NOT EXISTS(SELECT 1 FROM crafting_recipe_augments augment WHERE augment.recipe_id=recipe.id)") {
            recipe_upgrades.entry(id(&link,"recipe_id")).or_default().insert(id(&link,"item_id"));
        }
        let mut reasons_by_option = BTreeMap::<i64, Vec<Value>>::new();
        for reason in rows(db,"SELECT reason.option_id,reason.item_id,reason.no_recipe_reason FROM item_option_no_recipe_reasons reason JOIN items item ON item.id=reason.item_id ORDER BY item.name,item.slug") {
            reasons_by_option.entry(id(&reason,"option_id")).or_default().push(reason);
        }
        let item_references = rows(db, "SELECT id,slug,name FROM items ORDER BY name,slug");
        let made_augments = rows(db, "SELECT * FROM crafting_recipe_augments");
        let mut result = Self {
            recipes,
            prices,
            options,
            option_sets,
            option_ids,
            option_upgrades,
            recipe_upgrades,
            reasons_by_option,
            item_reference_positions: item_references
                .iter()
                .enumerate()
                .map(|(position, item)| (id(item, "id"), position))
                .collect(),
            item_references,
            recipes_by_made_item: values_by_owner(
                &rows(db, "SELECT * FROM crafting_recipe_items"),
                "item_id",
                "recipe_id",
            ),
            recipes_by_made_augment: values_by_owner(&made_augments, "augment_id", "recipe_id"),
            augment_making_recipes: made_augments.iter().map(|link| id(link, "recipe_id")).collect(),
            systems_by_sourced_item: values_by_owner(
                &rows(db, "SELECT * FROM crafting_outputs WHERE owner_kind='item'"),
                "owner_id",
                "crafting_system_id",
            ),
            systems_by_sourced_augment: values_by_owner(
                &rows(db, "SELECT * FROM crafting_outputs WHERE owner_kind='augment'"),
                "owner_id",
                "crafting_system_id",
            ),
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
        for ((augment, item, _), price) in &self.prices {
            if *augment {
                continue;
            }
            consumers.entry(*item).or_default().push(("source price", price));
            consumers.entry(*item).or_default().push(("vendor price", price));
        }
        for (item, recipes) in &self.recipes_by_made_item {
            for recipe in recipes {
                consumers.entry(*item).or_default().push(("source recipe", &self.recipes[recipe]["cost"]));
            }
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

    fn references_to_items(&self, item_ids: &BTreeSet<i64>) -> Vec<&Value> {
        let positions = item_ids.iter().map(|item| self.item_reference_positions[item]).collect::<BTreeSet<_>>();
        positions.into_iter().map(|position| &self.item_references[position]).collect()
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

    fn assert_upgrade_items(&self, actual: &Value, expected: &[i64], address: &str) {
        for (recipe, recipe_id) in actual.as_array().unwrap().iter().zip(expected) {
            let items = self.recipe_upgrades.get(recipe_id).map_or_else(Vec::new, |ids| self.references_to_items(ids));
            assert_eq!(recipe["upgrades_items"], json!(items), "{address}: recipe {recipe_id} upgraded items");
        }
    }

    fn assert_sources(&self, value: &Value, augment: bool, address: &str) {
        let owner = id(value, "id");
        let (recipes_by_product, systems_by_product) = if augment {
            (&self.recipes_by_made_augment, &self.systems_by_sourced_augment)
        } else {
            (&self.recipes_by_made_item, &self.systems_by_sourced_item)
        };
        let mut vendors = BTreeSet::new();
        for source in value["sources"].as_array().unwrap() {
            let expected =
                self.ordered(recipes_by_product.get(&owner).into_iter().flatten().copied().filter(|recipe| {
                    source["kind"] == "crafting_system" && self.recipes[recipe]["system_id"] == source["id"]
                }));
            self.assert_recipes(&source["recipes"], &expected, address);
            let price = if source["kind"] == "vendor" {
                vendors.insert(id(source, "id"));
                self.prices[&(augment, owner, id(source, "id"))].clone()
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
        let expected_systems = systems_by_product.get(&owner).into_iter().flatten().copied().collect::<BTreeSet<_>>();
        assert_eq!(source_systems, expected_systems, "{address}: crafting sources");
        assert_eq!(
            vendors,
            self.prices
                .keys()
                .filter(|(is_augment, id, _)| (*is_augment, *id) == (augment, owner))
                .map(|(_, _, vendor)| *vendor)
                .collect(),
            "{address}: vendor sources"
        );
        if !augment {
            let mut actual = BTreeSet::new();
            for vendor in value["vendors"].as_array().unwrap() {
                actual.insert(id(vendor, "id"));
                assert_eq!(
                    vendor["price"],
                    self.prices[&(augment, owner, id(vendor, "id"))],
                    "{address}: vendor price {}",
                    vendor["slug"]
                );
            }
            assert_eq!(actual, vendors, "{address}: vendor list");
        }
    }

    fn assert_augment(&self, value: &Value, address: &str) {
        let expected = self.ordered(self.recipes_by_made_augment.get(&id(value, "id")).into_iter().flatten().copied());
        self.assert_recipes(&value["crafting"], &expected, address);
    }

    fn assert_options(&self, value: &Value, set: &str, item: Option<i64>, address: &str) {
        let actual = value.as_array().unwrap();
        let expected = self.option_sets.get(set).cloned().unwrap_or_default();
        assert_eq!(actual.len(), expected.len(), "{address}: option count");
        for (option, owner) in actual.iter().zip(expected) {
            let recipes = self.options[&owner]
                .iter()
                .copied()
                .filter(|recipe| item.is_none_or(|item| self.option_upgrades[&(owner, *recipe)].contains(&item)))
                .collect::<Vec<_>>();
            self.assert_recipes(&option["crafting"], &recipes, address);
        }
    }

    fn assert_option(&self, option: &Value, address: &str) {
        let key = (option["option_set"]["slug"].as_str().unwrap().to_owned(), id(option, "position"));
        let owner = self.option_ids[&key];
        self.assert_recipes(&option["crafting"], &self.options[&owner], address);
        assert_eq!(option_prices(option), expected_option_prices(self, owner, &[]), "{address}");
    }

    fn assert_item(&self, value: &Value, address: &str) {
        self.assert_sources(value, false, address);
        for kind in ["crafting_slots", "random_effects"] {
            for slot in value[kind].as_array().unwrap() {
                if let Some(set) = slot["option_set"]["slug"].as_str() {
                    self.assert_options(&slot["options"], set, Some(id(value, "id")), address);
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

async fn details_in_address_order(router: &axum::Router, addresses: &[String]) -> Vec<Value> {
    let mut details = Vec::with_capacity(addresses.len());
    for parallel_addresses in addresses.chunks(PARALLEL_REQUESTS) {
        let pending_details = parallel_addresses
            .iter()
            .map(|address| {
                let (router, address) = (router.clone(), address.clone());
                tokio::spawn(async move { detail(&router, &address).await })
            })
            .collect::<Vec<_>>();
        for pending_detail in pending_details {
            details.push(pending_detail.await.unwrap());
        }
    }
    details
}

async fn page_rows(router: &axum::Router, address: &str, key: &str) -> Vec<Value> {
    let separator = if address.contains('?') { '&' } else { '?' };
    let page_address = |offset: usize| format!("{address}{separator}limit=200&offset={offset}");
    let rows_of =
        |page: &Value| page[key].as_array().unwrap_or_else(|| panic!("{address}: missing {key} array: {page}")).clone();
    let first_page = detail(router, &page_address(0)).await;
    let total = first_page["total"].as_u64().unwrap() as usize;
    let mut all = rows_of(&first_page);
    assert!(!all.is_empty() || total == 0, "{address}: incomplete page");
    let later_pages = (all.len()..total).step_by(all.len().max(1)).map(page_address).collect::<Vec<_>>();
    for page in details_in_address_order(router, &later_pages).await {
        assert_eq!(page["total"], first_page["total"], "{address}: total changes between pages");
        all.extend(rows_of(&page));
    }
    assert_eq!(all.len(), total, "{address}: incomplete pages");
    all
}

#[tokio::test(flavor = "multi_thread")]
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
            stored.assert_upgrade_items(&body["recipes"], &expected, &address);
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
            for (list, is_augment) in [("items", false), ("augments", true)] {
                let actual = body[list]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| {
                        assert_eq!(
                            item["price"],
                            stored.prices[&(is_augment, id(item, "id"), id(&vendor, "id"))],
                            "{address}: {} price",
                            item["slug"]
                        );
                        id(item, "id")
                    })
                    .collect::<BTreeSet<_>>();
                assert_eq!(
                    actual,
                    stored
                        .prices
                        .keys()
                        .filter(|(augment, _, owner)| *augment == is_augment && *owner == id(&vendor, "id"))
                        .map(|(_, item, _)| *item)
                        .collect(),
                    "{address}: {list} offers"
                );
            }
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
        let augment_addresses = augments
            .iter()
            .map(|augment| format!("/v1/augments/{}", augment["slug"].as_str().unwrap()))
            .collect::<Vec<_>>();
        let augment_details = details_in_address_order(&router, &augment_addresses).await;
        assert_eq!(augment_details.len(), augments.len(), "every stored augment has its detail checked");
        for ((augment, body), address) in augments.iter().zip(&augment_details).zip(&augment_addresses) {
            stored.assert_augment(augment, "/v1/augments");
            assert_eq!(body["id"], augment["id"], "{address}: detail of another augment");
            stored.assert_augment(body, address);
            stored.assert_sources(body, true, address);
        }
        for set in rows(&db, "SELECT slug FROM socket_option_sets") {
            let slug = set["slug"].as_str().unwrap();
            let address = format!("/v1/socket-option-sets/{slug}");
            stored.assert_options(&detail(&router, &address).await["options"], slug, None, &address);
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
                        recipe["slot_id"] == slot["id"] && !stored.augment_making_recipes.contains(&id(recipe, "id"))
                    })
                    .map(|recipe| id(recipe, "id")),
            );
            stored.assert_recipes(&body["recipes"], &expected, &address);
            stored.assert_upgrade_items(&body["recipes"], &expected, &address);
            for augment in body["augments"].as_array().unwrap() {
                stored.assert_augment(augment, &address);
            }
        }
    }
}

fn expected_option_prices(stored: &StoredCosts, option: i64, selected: &[i64]) -> Value {
    let selected = selected.iter().copied().collect::<BTreeSet<_>>();
    let mut by_recipe = BTreeMap::<i64, BTreeSet<i64>>::new();
    for (recipe, items) in entries_of_owner(&stored.option_upgrades, option) {
        let selected_items = items
            .iter()
            .copied()
            .filter(|item| selected.is_empty() || selected.contains(item))
            .collect::<BTreeSet<_>>();
        if !selected_items.is_empty() {
            by_recipe.insert(recipe, selected_items);
        }
    }
    let crafting = stored
        .ordered(by_recipe.keys().copied())
        .into_iter()
        .map(|recipe| {
            let source = &stored.recipes[&recipe];
            let mut expected = json!({});
            expected["system"] = json!({"id":source["system_id"],"slug":source["system_slug"],"name":source["system"]});
            for key in ["tier", "option", "recipe_group", "consumed_outputs", "cost"] {
                expected[key] = source[key].clone();
            }
            expected["upgrades_items"] = json!(stored.references_to_items(&by_recipe[&recipe]));
            expected
        })
        .collect::<Vec<_>>();
    let reasons = stored
        .reasons_by_option
        .get(&option)
        .into_iter()
        .flatten()
        .filter(|reason| selected.is_empty() || selected.contains(&id(reason, "item_id")))
        .map(|reason| {
            let item = &stored.item_references[stored.item_reference_positions[&id(reason, "item_id")]];
            json!({"item":item,"no_recipe_reason":reason["no_recipe_reason"]})
        })
        .collect::<Vec<_>>();
    json!({"crafting":crafting,"no_recipe_reasons":reasons})
}

fn option_prices(option: &Value) -> Value {
    json!({"crafting":option["crafting"],"no_recipe_reasons":option["no_recipe_reasons"]})
}

#[tokio::test]
async fn item_option_prices_agree_on_detail_set_and_system_lists() {
    let path = authored_db_path();
    let db = Connection::open(path).unwrap();
    let stored = StoredCosts::from_db(&db);
    let router = app(AppState::open(path).unwrap());
    let mut item_details = BTreeMap::new();
    let sockets = rows(
        &db,
        "SELECT item.id AS item_id,item.slug AS item_slug,socket.sort_order,sets.slug AS set_slug,
         system.slug AS system_slug,slot.label FROM item_augment_slots socket
         JOIN items item ON item.id=socket.item_id JOIN socket_option_sets sets ON sets.id=socket.option_set_id
         JOIN augment_slot_types slot ON slot.id=socket.slot_id
         JOIN item_slot_kinds kind ON kind.item_id=socket.item_id AND kind.sort_order=socket.sort_order
         JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id=socket.slot_id
         JOIN crafting_systems system ON system.id=recipe_group.system_id
         WHERE NOT item.is_legacy AND kind.kind='crafting_slot' ORDER BY item.slug,socket.sort_order",
    );
    assert!(!sockets.is_empty());
    let mut pairs = 0;
    for socket in sockets {
        let item = id(&socket, "item_id");
        let slug = socket["item_slug"].as_str().unwrap();
        if let std::collections::btree_map::Entry::Vacant(detail_entry) = item_details.entry(item) {
            detail_entry.insert(detail(&router, &format!("/v1/items/{slug}")).await);
        }
        let set = socket["set_slug"].as_str().unwrap();
        let query = serde_urlencoded::to_string([
            ("item", slug),
            ("option_set", set),
            ("slot", socket["label"].as_str().unwrap()),
        ])
        .unwrap();
        let set_page = detail(&router, &format!("/v1/socket-option-sets/{set}?item={slug}")).await;
        let picker = page_rows(
            &router,
            &format!("/v1/crafting-systems/{}/options?{query}", socket["system_slug"].as_str().unwrap()),
            "options",
        )
        .await;
        let own_socket = item_details[&item]["crafting_slots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|slot| slot["sort_order"] == socket["sort_order"])
            .unwrap();
        let own_options = own_socket["options"].as_array().unwrap();
        let set_options = set_page["options"].as_array().unwrap();
        assert_eq!(own_options.len(), stored.option_sets[set].len(), "{slug}/{set}");
        assert_eq!(set_options.len(), own_options.len(), "{slug}/{set}");
        assert_eq!(picker.len(), own_options.len(), "{slug}/{set}");
        for (position, option) in stored.option_sets[set].iter().enumerate() {
            let expected = expected_option_prices(&stored, *option, &[item]);
            for actual in [
                &own_options[position],
                &set_options[position],
                picker.iter().find(|choice| choice["position"].as_i64() == Some(position as i64)).unwrap(),
            ] {
                assert_eq!(option_prices(actual), expected, "{slug}/{set}/{}", actual["name"]);
            }
            pairs += 1;
        }
    }
    eprintln!("item option price contract: {} items, {pairs} pairs", item_details.len());
}

#[tokio::test]
async fn itemless_option_prices_label_the_union_of_their_items() {
    let path = authored_db_path();
    let db = Connection::open(path).unwrap();
    let stored = StoredCosts::from_db(&db);
    let router = app(AppState::open(path).unwrap());
    for (set, options) in &stored.option_sets {
        let page = detail(&router, &format!("/v1/socket-option-sets/{set}")).await;
        for (actual, option) in page["options"].as_array().unwrap().iter().zip(options) {
            assert_eq!(
                option_prices(actual),
                expected_option_prices(&stored, *option, &[]),
                "{set}/{}",
                actual["name"]
            );
        }
    }
}

#[tokio::test]
async fn item_option_filter_rejects_unknown_values_without_listing_items() {
    let router = app(AppState::open(fixture_db_path()).unwrap());
    for path in [
        "/v1/random-effects",
        "/v1/crafting-systems/nearly-finished/options",
        "/v1/socket-option-sets/crafting-nearly-finished-celestial-emerald-ring",
    ] {
        let (status, _, body) = get_from_router(&router, &format!("{path}?item=%20unknown-item%20")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}: {body}");
        assert_eq!(body["error"], "unknown item \"unknown-item\"", "{path}");
    }
}

#[tokio::test]
async fn option_prices_keep_recipes_and_reasons_with_their_items() {
    let path = super::fixture_db_path_with_data_edits("item-option-prices", |root| {
        let ring_path = super::input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml");
        let ring = std::fs::read_to_string(&ring_path).unwrap();
        let other_ring = ring
            .replacen("name = \"Celestial Emerald Ring\"", "name = \"Other Emerald Ring\"", 1)
            .replacen("option = \"+8 Strength\"", "option = \"+8 Constitution\"", 1);
        assert!(ring.contains("option = \"+8 Strength\"") && other_ring.contains("option = \"+8 Constitution\""));
        std::fs::write(root.join("packs/unsourced/gear/other-emerald-ring.toml"), other_ring).unwrap();
    });
    let db = Connection::open(&path).unwrap();
    let stored = StoredCosts::from_db(&db);
    let router = app(AppState::open(&path).unwrap());
    let system = detail(&router, "/v1/crafting-systems/nearly-finished").await;
    let recipe_ids = stored.ordered(
        stored.recipes.values().filter(|recipe| recipe["system"] == "Nearly Finished").map(|recipe| id(recipe, "id")),
    );
    stored.assert_recipes(&system["recipes"], &recipe_ids, "nearly-finished");
    stored.assert_upgrade_items(&system["recipes"], &recipe_ids, "nearly-finished");
    let set = "crafting-nearly-finished-celestial-emerald-ring";
    let slugs = ["celestial-emerald-ring", "other-emerald-ring"];
    for selected in [vec![], vec![slugs[0]], vec![slugs[1]], slugs.to_vec(), vec![slugs[0], slugs[0]]] {
        let item_ids = stored
            .item_references
            .iter()
            .filter(|item| selected.contains(&item["slug"].as_str().unwrap()))
            .map(|item| id(item, "id"))
            .collect::<Vec<_>>();
        let query = serde_urlencoded::to_string(
            selected.iter().map(|slug| ("item", *slug)).chain(std::iter::once(("option_set", set))).collect::<Vec<_>>(),
        )
        .unwrap();
        let picker =
            page_rows(&router, &format!("/v1/crafting-systems/nearly-finished/options?{query}"), "options").await;
        for choice in &picker {
            let option = stored.option_ids[&(set.into(), id(choice, "position"))];
            assert_eq!(
                option_prices(choice),
                expected_option_prices(&stored, option, &item_ids),
                "{query}/{}",
                choice["name"]
            );
        }
        assert_eq!(picker.len(), stored.option_sets[set].len());
    }
    for slug in slugs {
        let body = detail(&router, &format!("/v1/items/{slug}")).await;
        let set_page = detail(&router, &format!("/v1/socket-option-sets/{set}?item={slug}")).await;
        for (index, option) in stored.option_sets[set].iter().enumerate() {
            let expected = expected_option_prices(&stored, *option, &[id(&body, "id")]);
            assert_eq!(option_prices(&body["crafting_slots"][0]["options"][index]), expected);
            assert_eq!(option_prices(&set_page["options"][index]), expected);
        }
    }
    let empty = page_rows(
        &router,
        &format!("/v1/crafting-systems/nearly-finished/options?option_set={set}&item=alarphons-staff"),
        "options",
    )
    .await;
    assert!(empty.is_empty());
}

#[tokio::test]
async fn lone_fountain_and_alchemical_recipes_price_every_carried_option() {
    let path = authored_db_path();
    let db = Connection::open(path).unwrap();
    let stored = StoredCosts::from_db(&db);
    let router = app(AppState::open(path).unwrap());
    let pairs = rows(&db,"SELECT recipe.id AS recipe_id,item.slug,socket.sort_order,choice.option_order FROM crafting_recipes recipe JOIN crafting_systems system ON system.id=recipe.system_id JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id JOIN item_augment_slots socket ON socket.slot_id=recipe_group.slot_id JOIN items item ON item.id=socket.item_id JOIN socket_options choice ON choice.set_id=socket.option_set_id WHERE system.slug IN ('fountain-of-necrotic-might','alchemical-crafting') AND (SELECT COUNT(*) FROM crafting_recipes sibling WHERE sibling.recipe_group_id=recipe.recipe_group_id)=1 ORDER BY item.slug,socket.sort_order,choice.option_order");
    assert_eq!(pairs.len(), 106);
    assert_eq!(pairs.iter().map(|pair| id(pair, "recipe_id")).collect::<BTreeSet<_>>().len(), 4);
    let mut details = BTreeMap::new();
    for pair in pairs {
        let slug = pair["slug"].as_str().unwrap();
        if let std::collections::btree_map::Entry::Vacant(detail_entry) = details.entry(slug.to_owned()) {
            detail_entry.insert(detail(&router, &format!("/v1/items/{slug}")).await);
        }
        let socket = details[slug]["crafting_slots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|socket| socket["sort_order"] == pair["sort_order"])
            .unwrap();
        let option = &socket["options"][id(&pair, "option_order") as usize];
        stored.assert_recipes(&option["crafting"], &[id(&pair, "recipe_id")], slug);
    }
}

#[tokio::test]
async fn each_awakened_artificer_item_serves_its_own_recipe_and_five_cost_lines() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let tinkers = ["Pliable Ingot", "Metallic Ingot", "Dense Ingot"];
    let magewrights = ["Glowing Ingot", "Pliable Ingot", "Dense Ingot"];
    let fabricators = ["Dense Ingot", "Metallic Ingot", "Glowing Ingot"];
    let alchemists = ["Metallic Ingot", "Glowing Ingot", "Pliable Ingot"];
    for (slug, name, effect, ingots) in [
        ("tinkers-gloves", "Tinker's Gloves", "Tinker's Finesse", tinkers),
        ("tinkers-goggles", "Tinker's Goggles", "Tinker's Finesse", tinkers),
        ("magewrights-cloak", "Magewright's Cloak", "Magewright's Expertise", magewrights),
        ("magewrights-spectacles", "Magewright's Spectacles", "Magewright's Expertise", magewrights),
        ("fabricators-bracers", "Fabricator's Bracers", "Fabricator's Ingenuity", fabricators),
        ("fabricators-gauntlets", "Fabricator's Gauntlets", "Fabricator's Ingenuity", fabricators),
        ("alchemists-pendant", "Alchemist's Pendant", "Alchemist's Lore", alchemists),
        ("alchemists-crown", "Alchemist's Crown", "Alchemist's Lore", alchemists),
    ] {
        let item = detail(&router, &format!("/v1/items/{slug}")).await;
        let socket = item["crafting_slots"]
            .as_array()
            .unwrap()
            .iter()
            .find(|slot| slot["slot_type"]["name"] == "crafting: nearly finished")
            .unwrap();
        let options = socket["options"].as_array().unwrap();
        assert_eq!(options.len(), 1, "{slug}");
        assert_eq!(options[0]["no_recipe_reasons"], json!([]), "{slug}");
        let recipes = options[0]["crafting"].as_array().unwrap();
        assert_eq!(recipes.len(), 1, "{slug}: {recipes:?}");
        assert_eq!(recipes[0]["option"], format!("{name}: {effect}"), "{slug}");
        assert_eq!(recipes[0]["upgrades_items"], json!([{"id":item["id"],"slug":slug,"name":name}]), "{slug}");
        let cost = recipes[0]["cost"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| json!([line["kind"], line["name"], line["quantity"]]))
            .collect::<Vec<_>>();
        let mut expected = vec![json!(["item", name, 1])];
        expected.extend(ingots.map(|ingot| json!(["ingredient", ingot, 1])));
        expected.push(json!(["ingredient", "Lesser Cannith Power Cell", 1]));
        assert_eq!(cost, expected, "{slug}");
    }
}

#[tokio::test]
async fn the_eclipse_itself_serves_one_recipe_for_each_choice_of_its_three_upgrades() {
    let router = app(AppState::open(authored_db_path()).unwrap());
    let item = detail(&router, "/v1/items/the-eclipse-itself").await;
    for (label, threads_of_fate, choices) in [
        ("crafting: nearly finished", 100, vec!["Purple and Orange Augment Slots"]),
        (
            "crafting: almost there",
            250,
            vec![
                "Combustion +148 and Fire Lore +22%",
                "Glaciation +148 and Ice Lore +22%",
                "Magnetism +148 and Lightning Lore +22%",
                "Corrosion +148 and Acid Lore +22%",
                "Nullification +148 and Void Lore +22%",
                "Devotion +148 and Healing Lore +22%",
                "Impulse +148 and Kinetic Lore +22%",
                "Resonance +148 and Sonic Lore +22%",
            ],
        ),
        (
            "crafting: finishing touch",
            500,
            vec![
                "Abjuration Focus +8",
                "Conjuration Focus +8",
                "Enchantment Focus +8",
                "Evocation Focus +8",
                "Illusion Focus +8",
                "Necromancy Focus +8",
                "Transmutation Focus +8",
            ],
        ),
    ] {
        let socket =
            item["crafting_slots"].as_array().unwrap().iter().find(|slot| slot["slot_type"]["name"] == label).unwrap();
        let options = socket["options"].as_array().unwrap();
        assert_eq!(options.iter().map(|option| option["name"].as_str().unwrap()).collect::<Vec<_>>(), choices);
        for option in options {
            let recipes = option["crafting"].as_array().unwrap();
            assert_eq!(recipes.len(), 1, "{label}: {}", option["name"]);
            assert_eq!(
                recipes[0]["option"],
                format!("The Eclipse Itself: {}", option["name"].as_str().unwrap()),
                "{label}"
            );
            assert!(
                recipes[0]["cost"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|line| line["name"] == "Thread of Fate" && line["quantity"] == threads_of_fate),
                "{label}: {}",
                option["name"]
            );
        }
    }
}
