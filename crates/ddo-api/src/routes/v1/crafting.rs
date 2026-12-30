use super::cost_lines::{attach_cost_definitions, crafting_cost_rows, crafting_costs, CostDefinitionOwner};
use super::items::matching::declare_choice_filters;
use super::items::slot_choices::{crafting_slot_choices, ChoiceKind};
use super::socket_option_sets::OptionFilters;
use super::vocabularies::VocabularySource;
use super::ValueVocabulary;
use crate::db::{
    attach_rows, convert_to_booleans, effects_via_with_link_order, grouped_rows, json_rows, modifiers_for_owners,
    paged_rows_with_filter, reference_columns, reference_row_columns, sockets_by_id, sql_integer_list, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::{EntityKind, SearchedKind, SlotTypeKind};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(crafting_systems))
        .routes(routes!(crafting_system_detail))
        .routes(routes!(crafting_options))
        .routes(routes!(crafting_augments))
}

declare_choice_filters! {
    struct CraftingAugmentFilters {
        #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
        pub slot: Vec<String>,
    }
    vocabularies: {
        slot => AugmentSlotTypes, "Repeat case-insensitive slot labels from /v1/augment-slot-types; omitted includes all this system’s slot types.",
    }
}

declare_list_parameters!(CraftingOptionsParameters, super::socket_option_sets::OPTIONS_SORT_FIELDS, "");
declare_list_parameters!(CraftingAugmentsParameters, super::augments::AUGMENTS_SORT_FIELDS, "");

#[utoipa::path(get, path="/v1/crafting-systems/{slug}/options", tag="crafting", summary="List a crafting system's options",
    description="Lists options from this system's crafting slots, with match evidence and item-labelled recipes and reasons.",
    params(("slug"=String,Path,description="Current crafting system slug; redirected slugs and numeric ids redirect to its current address."), CraftingOptionsParameters, OptionFilters),
    responses((status=200,description="The paged options with match evidence",body=super::response_schemas::OptionsPageResponse),
        (status=400,description="Unknown query key or filter value; item errors omit the accepted-value list",body=crate::error::ErrorBody),
        (status=308,description="Current system slug with the nested path and query preserved"),
        (status=404,description="No crafting system has this slug or id",body=crate::error::ErrorBody)))]
async fn crafting_options(
    State(state): State<AppState>,
    EntityPath(system): EntityPath,
    ApiQuery(query, filters): ApiQuery<OptionFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let choices =
                crafting_slot_choices(db, system, ChoiceKind::Option, &filters.slot, filters.option_set.ids())?;
            let matches = filters.resolved_matches(db, SlotTypeKind::CraftingSlot)?;
            Ok(Json(
                super::socket_option_sets::option_page(db, &query, &choices, &filters, &matches)?.into_json("options"),
            ))
        })
        .await
}

#[utoipa::path(get, path="/v1/crafting-systems/{slug}/augments", tag="crafting", summary="List a crafting system's augments",
    description="Lists augments that fit this system's crafting slots, including mirror slots, or are made by their recipe groups, with match evidence.",
    params(("slug"=String,Path,description="Current crafting system slug; redirected slugs and numeric ids redirect to its current address."), CraftingAugmentsParameters, CraftingAugmentFilters),
    responses((status=200,description="The paged augments with match evidence",body=super::response_schemas::AugmentsPageResponse),
        (status=400,description="Unknown query key or filter value with accepted values",body=crate::error::ErrorBody),
        (status=308,description="Current system slug with the nested path and query preserved"),
        (status=404,description="No crafting system has this slug or id",body=crate::error::ErrorBody)))]
async fn crafting_augments(
    State(state): State<AppState>,
    EntityPath(system): EntityPath,
    ApiQuery(query, filters): ApiQuery<CraftingAugmentFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let choices = crafting_slot_choices(db, system, ChoiceKind::Augment, &filters.slot, &[])?;
            let matches = filters.resolved_matches(db, SlotTypeKind::CraftingSlot)?;
            let mut conditions = WhereClause::default();
            conditions.add_condition(&format!("a.id IN ({choices})"));
            Ok(Json(super::augments::augment_page(db, &query, conditions, &filters.slot, &matches)?))
        })
        .await
}

static INGREDIENT_USES: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!("WITH ingredient_uses(ingredient_id,system_id) AS ({})", ddo_model::schema::CRAFTING_INGREDIENT_USES)
});

pub(super) fn crafting_systems_vocabulary() -> VocabularySource {
    VocabularySource::new(
        "slug",
        &["name"],
        format!("SELECT s.id, s.slug, s.name, s.page, {}, facts.has_items, facts.has_item_input, facts.has_item_output, facts.can_apply_to_any_item,
                (SELECT station.name || COALESCE(', ' || station.place,'')
                 FROM crafting_system_stations link JOIN crafting_stations station ON station.id=link.station_id
                 WHERE link.system_id=s.id ORDER BY link.sort_order LIMIT 1) AS npc
             FROM crafting_systems s JOIN crafting_system_item_facts facts ON facts.crafting_system_id = s.id
             LEFT JOIN adventure_packs p ON p.id = s.pack_id",reference_columns(EntityKind::AdventurePack,"p","pack")),
    )
    .with_counted_listing(
        |vocabulary| {
            format!(
                "{vocabulary}.*, slot_orders.slot_order, COALESCE(ingredients.ingredient_count, 0) AS ingredient_count,
             COALESCE(recipes.recipe_count, 0) AS recipe_count,
             COALESCE(reached_items.item_count, 0) AS item_count"
            )
        },
        |vocabulary| {
            format!(
                "JOIN crafting_system_slot_orders slot_orders ON slot_orders.system_id = {vocabulary}.id
                 LEFT JOIN (
                    {} SELECT system_id, COUNT(*) AS ingredient_count FROM ingredient_uses GROUP BY system_id
                 ) ingredients ON ingredients.system_id = {vocabulary}.id
                 LEFT JOIN (SELECT system_id, COUNT(*) AS recipe_count FROM crafting_recipes GROUP BY system_id) recipes
                    ON recipes.system_id = {vocabulary}.id
                 LEFT JOIN (
                    SELECT reach.crafting_system_id, COUNT(*) AS item_count
                    FROM crafting_system_items reach JOIN items i ON i.id = reach.item_id
                    WHERE NOT i.is_legacy GROUP BY reach.crafting_system_id
                 ) reached_items ON reached_items.crafting_system_id = {vocabulary}.id",
                INGREDIENT_USES.as_str()
            )
        },
    )
    .searched_by_card(SearchedKind::CraftingSystem).served_by("/v1/crafting-systems", "crafting_systems")
    .for_entities(ddo_model::enums::EntityKind::CraftingSystem)
}

fn attach_augment_families(db: &Connection, systems: &mut [Value]) -> Result<(), ApiError> {
    let ids = systems.iter().filter_map(|system| system["id"].as_i64()).collect::<Vec<_>>();
    let mut families = grouped_rows(db, &ids, "SELECT system_id AS owner_id,family FROM crafting_system_families WHERE system_id IN ({ids}) ORDER BY system_id,family")?;
    for system in systems {
        system["families"] = Value::Array(
            families
                .remove(&system["id"].as_i64().unwrap())
                .unwrap_or_default()
                .into_iter()
                .map(|row| row["family"].clone())
                .collect(),
        );
    }
    Ok(())
}

fn unlocks_for(db: &Connection, parent: &str, ids: &[i64]) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    grouped_rows(db, ids, &format!("SELECT u.{parent} AS owner_id,u.kind,u.value,u.text,
        {quest}, {patron}, {pack}, {item}, {ingredient}, {feat} FROM crafting_unlocks u
        LEFT JOIN quests q ON q.id=u.quest_id LEFT JOIN patrons p ON p.id=u.patron_id LEFT JOIN adventure_packs pack ON pack.id=u.pack_id
        LEFT JOIN items i ON i.id=u.item_id LEFT JOIN crafting_ingredients ingredient ON ingredient.id=u.crafting_ingredient_id LEFT JOIN feats f ON f.id=u.feat_id
        WHERE u.{parent} IN ({{ids}}) ORDER BY u.{parent},u.sort_order",
    quest=reference_columns(EntityKind::Quest,"q","quest"),
    patron=reference_columns(EntityKind::Patron,"p","patron"),
    pack=reference_columns(EntityKind::AdventurePack,"pack","pack"),
    item=reference_columns(EntityKind::Item,"i","item"),
    ingredient=reference_columns(EntityKind::CraftingIngredient,"ingredient","crafting_ingredient"),
    feat=reference_columns(EntityKind::Feat,"f","feat")))
}

pub(super) fn recipe_groups_by_id(db: &Connection, ids: &[i64]) -> Result<BTreeMap<i64, Value>, ApiError> {
    let sockets = sockets_by_id(db)?;
    let mut effects = effects_via_with_link_order(
        db,
        "crafting_recipe_group_effects",
        "recipe_group_id",
        &format!("j.recipe_group_id IN ({})", sql_integer_list(ids)),
        [],
    )?;
    let scopes = json_rows(db, &format!("SELECT e.recipe_group_id,e.sort_order,s.name AS equipment_slot FROM crafting_recipe_group_effects e LEFT JOIN equipment_slots s ON s.id=e.equipment_slot_id WHERE e.recipe_group_id IN ({})", sql_integer_list(ids)), [])?
        .into_iter().map(|row| ((row["recipe_group_id"].as_i64().unwrap(),row["sort_order"].as_i64().unwrap()),row["equipment_slot"].clone())).collect::<BTreeMap<_,_>>();
    let mut modifiers = modifiers_for_owners(db, "crafting_recipe_group", ids)?;
    let mut recipe_groups = BTreeMap::new();
    for mut recipe_group in json_rows(
        db,
        &format!(
            "SELECT id,name,slot_id,is_random,consumed_outputs FROM crafting_recipe_groups WHERE id IN ({}) ORDER BY sort_order",
            sql_integer_list(ids)
        ),
        [],
    )? {
        let id = recipe_group["id"].as_i64().unwrap();
        recipe_group["socket"] = recipe_group["slot_id"].as_i64().and_then(|slot| sockets.get(&slot)).cloned().unwrap_or(Value::Null);
        convert_to_booleans(&mut recipe_group, &["is_random"]);
        recipe_group["effects"] = Value::Array(
            effects
                .remove(&id)
                .unwrap_or_default()
                .into_iter()
                .map(|(order, mut line)| {
                    line["equipment_slot"] = scopes.get(&(id, order)).cloned().unwrap_or(Value::Null);
                    line
                })
                .collect(),
        );
        recipe_group["modifiers"] = Value::Array(modifiers.remove(&id).unwrap_or_default());
        for key in ["id", "slot_id"] {
            recipe_group.as_object_mut().unwrap().remove(key);
        }
        recipe_groups.insert(id, recipe_group);
    }
    Ok(recipe_groups)
}

pub(super) fn recipes_by_id(db: &Connection, ids: &[i64]) -> Result<BTreeMap<i64, Value>, ApiError> {
    let sockets = sockets_by_id(db)?;
    let mut costs = crafting_costs(db, ids)?;
    let item = reference_row_columns(EntityKind::Item, "item");
    let mut items = grouped_rows(db, ids, &format!("SELECT link.recipe_id AS owner_id,{item} FROM crafting_recipe_items link JOIN items item ON item.id=link.item_id WHERE link.recipe_id IN ({{ids}}) ORDER BY link.recipe_id,link.sort_order"))?;
    let mut augments = grouped_rows(db, ids, "SELECT link.recipe_id AS owner_id,a.id,a.slug,a.name,a.min_level FROM crafting_recipe_augments link JOIN augments a ON a.id=link.augment_id WHERE link.recipe_id IN ({ids}) ORDER BY link.recipe_id,link.sort_order")?;
    let option_set = reference_columns(EntityKind::SocketOptionSet, "s", "set");
    let mut options = grouped_rows(
        db,
        ids,
        &format!(
            "SELECT DISTINCT link.recipe_id AS owner_id,{option_set},o.name
        FROM crafting_recipe_item_upgrades link JOIN socket_options o ON o.id=link.option_id
        JOIN socket_option_sets s ON s.id=o.set_id WHERE link.recipe_id IN ({{ids}})
        ORDER BY link.recipe_id,s.slug,o.option_order"
        ),
    )?;
    let mut upgrades = grouped_rows(db,ids,&format!("SELECT DISTINCT upgrade.recipe_id AS owner_id,{item} FROM crafting_recipe_item_upgrades upgrade JOIN items item ON item.id=upgrade.item_id WHERE upgrade.recipe_id IN ({{ids}}) ORDER BY upgrade.recipe_id,item.name,item.slug"))?;
    let mut unlocks = unlocks_for(db, "recipe_id", ids)?;
    let mut recipes = BTreeMap::new();
    let slot = reference_columns(EntityKind::AugmentSlotType, "t", "slot");
    let grants_slot = reference_columns(EntityKind::AugmentSlotType, "g", "grants_slot");
    let yields = reference_columns(EntityKind::CraftingIngredient, "ingredient", "yields_ingredient");
    for mut recipe in json_rows(db, &format!("SELECT r.id,r.grants_slot_id,r.tier,r.option,r.note,recipe_group.name AS recipe_group,recipe_group.consumed_outputs,{slot},{grants_slot},
        {yields}
        FROM crafting_recipes r LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.id=r.recipe_group_id LEFT JOIN augment_slot_types t ON t.id=recipe_group.slot_id
        LEFT JOIN augment_slot_types g ON g.id=r.grants_slot_id LEFT JOIN crafting_ingredients ingredient ON ingredient.id=r.yields_ingredient_id WHERE r.id IN ({}) ORDER BY r.sort_order",sql_integer_list(ids)),[])? {
        let id = recipe["id"].as_i64().unwrap();
        recipe["cost"] = Value::Array(costs.remove(&id).unwrap_or_default());
        recipe["augments"] = Value::Array(augments.remove(&id).unwrap_or_default());
        recipe["items"] = Value::Array(items.remove(&id).unwrap_or_default());
        recipe["set_options"] = Value::Array(options.remove(&id).unwrap_or_default());
        recipe["upgrades_items"] = Value::Array(upgrades.remove(&id).unwrap_or_default());
        recipe["unlocks"] = Value::Array(unlocks.remove(&id).unwrap_or_default());
        recipe["grants_sockets"] = Value::Array(recipe.as_object_mut().unwrap().remove("grants_slot_id").unwrap().as_i64().and_then(|slot| sockets.get(&slot)).cloned().into_iter().collect());
        recipe.as_object_mut().unwrap().remove("id");
        recipes.insert(id,recipe);
    }
    Ok(recipes)
}

pub(super) struct CraftingRecipe {
    pub(super) system_id: i64,
    pub(super) recipe: Value,
}

pub(super) fn crafting_entries(
    db: &Connection,
    ids: &[i64],
    links: &str,
) -> Result<BTreeMap<i64, Vec<CraftingRecipe>>, ApiError> {
    let rows = grouped_rows(
        db,
        ids,
        &format!(
            "WITH links AS ({links}), costs AS (SELECT * FROM ({}) WHERE owner_id IN (SELECT recipe_id FROM links))
         SELECT link.owner_id,r.id AS recipe_id,r.system_id,{},
                r.option,r.tier,recipe_group.name AS recipe_group,recipe_group.consumed_outputs,
                cost.kind AS cost_kind,cost.name AS cost_name,cost.id AS cost_id,cost.slug AS cost_slug,
                cost.quantity AS cost_quantity,cost.tier AS cost_tier
         FROM links link JOIN crafting_recipes r ON r.id=link.recipe_id
         JOIN crafting_systems system ON system.id=r.system_id LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.id=r.recipe_group_id
         LEFT JOIN costs cost ON cost.owner_id=r.id
         ORDER BY link.owner_id,system.name,r.sort_order,r.id,cost.is_inherited,cost.sort_order",
            crafting_cost_rows(),reference_columns(EntityKind::CraftingSystem,"system","system")
        ),
    )?;
    let mut entries = BTreeMap::new();
    for (owner, rows) in rows {
        let mut recipes = Vec::<CraftingRecipe>::new();
        let mut positions = BTreeMap::new();
        for row in rows {
            let recipe_id = row["recipe_id"].as_i64().unwrap();
            let position = *positions.entry(recipe_id).or_insert_with(|| {
                let position = recipes.len();
                recipes.push(CraftingRecipe {
                    system_id: row["system_id"].as_i64().unwrap(),
                    recipe: serde_json::json!({
                        "system":row["system"],"tier":row["tier"],"option":row["option"],"recipe_group":row["recipe_group"],
                        "consumed_outputs":row["consumed_outputs"],"cost":[]
                    }),
                });
                position
            });
            if !row["cost_kind"].is_null() {
                recipes[position].recipe["cost"].as_array_mut().unwrap().push(serde_json::json!({
                    "kind":row["cost_kind"],"name":row["cost_name"],"id":row["cost_id"],"slug":row["cost_slug"],
                    "quantity":row["cost_quantity"],"tier":row["cost_tier"]
                }));
            }
        }
        entries.insert(owner, recipes);
    }
    Ok(entries)
}

pub(super) fn source_recipes(
    db: &Connection,
    ids: &[i64],
    owner_column: &str,
) -> Result<BTreeMap<i64, Vec<CraftingRecipe>>, ApiError> {
    let table = match owner_column {
        "item_id" => "crafting_recipe_items",
        "augment_id" => "crafting_recipe_augments",
        _ => unreachable!("only items and augments have crafting sources"),
    };
    crafting_entries(
        db,
        ids,
        &format!("SELECT {owner_column} AS owner_id,recipe_id FROM {table} WHERE {owner_column} IN ({{ids}})"),
    )
}

pub(super) fn crafting_recipes_yielding_many(
    db: &Connection,
    ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    Ok(source_recipes(db, ids, "augment_id")?
        .into_iter()
        .map(|(owner, entries)| (owner, entries.into_iter().map(|entry| entry.recipe).collect()))
        .collect())
}

const CRAFTING_SYSTEMS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("pack", "listed.\"pack.name\""),
    ("slot_order", "listed.slot_order"),
    ("ingredient_count", "listed.ingredient_count"),
    ("recipe_count", "listed.recipe_count"),
    ("item_count", "listed.item_count"),
    ("has_items", "listed.has_items"),
    ("has_item_input", "listed.has_item_input"),
    ("has_item_output", "listed.has_item_output"),
    ("can_apply_to_any_item", "listed.can_apply_to_any_item"),
    ("npc", "npc"),
    ("page", "page"),
];

declare_list_parameters!(CraftingSystemsParameters, CRAFTING_SYSTEMS_SORT_FIELDS, "");

declare_query_parameters! {
    struct CraftingSystemFilters {
        has_items: Option<bool>,
    }
}

#[utoipa::path(
    get,
    path = "/v1/crafting-systems",
    tag = "crafting",
    summary = "List crafting systems",
    description = "Lists crafting systems with their ingredient, recipe and non-legacy item counts.",
    params(
        CraftingSystemsParameters,
        CraftingSystemFilters,
        ("has_items" = Option<bool>, Query, description = "Whether the system makes or upgrades at least one non-legacy named item; omitted includes every system."),
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `crafting_systems` page", body = crate::routes::v1::response_schemas::CraftingSystemsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn crafting_systems(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<CraftingSystemFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let mut where_clause = WhereClause::default();
            if let Some(has_items) = filters.has_items {
                where_clause.add_bound_condition("listed.has_items = ?", has_items);
            }
            let mut page = paged_rows_with_filter(
                db,
                ValueVocabulary::CraftingSystems.select_sql(),
                &query,
                ValueVocabulary::CraftingSystems.search(),
                ValueVocabulary::CraftingSystems.default_order(),
                CRAFTING_SYSTEMS_SORT_FIELDS,
                where_clause,
            )?;
            attach_augment_families(db, &mut page.rows)?;
            for row in &mut page.rows {
                convert_to_booleans(row, &["has_items", "has_item_input", "has_item_output", "can_apply_to_any_item"]);
            }
            Ok(Json(page.into_json("crafting_systems")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/crafting-systems/{slug}",
    tag = "crafting",
    summary = "Get a crafting system",
    description = "Returns crafting stations, unlocks, recipe groups and recipe costs, with definitions of the item lists and rules they accept.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")),
    responses(
        (status = 200, description = "The system with its ingredients and recipes", body = crate::routes::v1::response_schemas::CraftingSystemsDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No crafting system has this slug or numeric id", body = crate::error::ErrorBody)
    )
)]
async fn crafting_system_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let mut crafting_system = crate::db::detail(db, id, crafting_system_records)?;
            attach_cost_definitions(db, &mut crafting_system, CostDefinitionOwner::CraftingSystem(id))?;
            Ok(Json(crafting_system))
        })
        .await
}

pub(crate) fn crafting_system_records(db: &Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    let mut systems = json_rows(
        db,
        &format!(
            "SELECT * FROM ({}) listed WHERE listed.id IN ({})",
            ValueVocabulary::CraftingSystems.select_sql(),
            sql_integer_list(ids)
        ),
        [],
    )?;
    attach_augment_families(db, &mut systems)?;
    let mut records = BTreeMap::new();
    for mut system in systems {
        convert_to_booleans(&mut system, &["has_items", "has_item_input", "has_item_output", "can_apply_to_any_item"]);
        records.insert(system["id"].as_i64().unwrap(), system);
    }
    attach_rows(&mut records,"ingredients",grouped_rows(db,ids,&format!("{} SELECT DISTINCT u.system_id AS owner_id,i.id,i.name,i.tier,i.bind,i.source
        FROM ingredient_uses u JOIN crafting_ingredients i ON i.id=u.ingredient_id WHERE u.system_id IN ({{ids}}) ORDER BY u.system_id,i.name",INGREDIENT_USES.as_str()))?);
    for (key, table, load) in [
        (
            "recipes",
            "crafting_recipes",
            recipes_by_id as fn(&Connection, &[i64]) -> Result<crate::db::Records, ApiError>,
        ),
        ("recipe_groups", "crafting_recipe_groups", recipe_groups_by_id),
    ] {
        let mut children=grouped_rows(db,ids,&format!("SELECT system_id AS owner_id,id FROM {table} WHERE system_id IN ({{ids}}) ORDER BY system_id,sort_order"))?;
        let child_ids = children.values().flatten().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
        let mut details = load(db, &child_ids)?;
        for child in children.values_mut().flatten() {
            *child = details.remove(&child["id"].as_i64().unwrap()).ok_or(ApiError::NotFound)?;
        }
        attach_rows(&mut records, key, children);
    }
    attach_rows(&mut records, "unlocks", unlocks_for(db, "system_id", ids)?);
    let quest = reference_columns(EntityKind::Quest, "q", "quest");
    let mut stations=grouped_rows(db,ids,&format!("SELECT link.system_id AS owner_id,s.id,s.slug,s.name,s.variant,s.kind,s.place,{quest},link.note FROM crafting_system_stations link JOIN crafting_stations s ON s.id=link.station_id LEFT JOIN quests q ON q.id=s.quest_id WHERE link.system_id IN ({{ids}}) ORDER BY link.system_id,link.sort_order"))?;
    let station_ids = stations.values().flatten().map(|station| station["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let station_unlocks = unlocks_for(db, "station_id", &station_ids)?;
    for station in stations.values_mut().flatten() {
        station["unlocks"] =
            Value::Array(station_unlocks.get(&station["id"].as_i64().unwrap()).cloned().unwrap_or_default());
    }
    attach_rows(&mut records, "stations", stations);
    Ok(records)
}
