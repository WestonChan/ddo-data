use super::crafting::crafting_entries;
use super::items::matching::declare_choice_filters;
use crate::db::{
    effects_via, grouped_rows, json_row, json_rows, modifiers_for_owners, paged_query, paged_query_ordered,
    sockets_by_id, sql_integer_list, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiFilterQuery, ApiQuery, ListQuery};
use crate::state::AppState;
use axum::{extract::State, Json};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;
use utoipa_axum::{router::OpenApiRouter, routes};

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(socket_option_sets)).routes(routes!(socket_option_set_detail))
}

declare_choice_filters! {
    pub(super) struct OptionFilters {
        #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
        pub slot: Vec<String>,
        #[serde(default)]
        pub option_set: crate::query::EntityFilter,
        #[serde(default)]
        pub item: crate::query::EntityFilter,
    }
    vocabularies: {
        slot => AugmentSlotTypes, "Repeat case-insensitive slot labels from /v1/augment-slot-types; omitted includes all eligible slot types.",
        item => ItemSlugs, "Repeat item slugs from /v1/items to show their options, recipes and reasons; omitted labels recipes and reasons for every carrier.",
        option_set => SocketOptionSets, "Repeat current or redirected slugs or ids from /v1/socket-option-sets; omitted includes every eligible set.",
    }
}

pub(super) fn socket_option_sets_vocabulary() -> super::vocabularies::VocabularySource {
    super::vocabularies::VocabularySource::new(
        "slug",
        &["name", "variant", "slug"],
        "SELECT id,slug,name,variant FROM socket_option_sets",
    )
    .served_by("/v1/socket-option-sets", "socket_option_sets")
    .for_entities(ddo_model::enums::EntityKind::SocketOptionSet)
}

pub(super) const OPTIONS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name","o.name"),("description","o.description"),("min_level","o.min_level"),("icon","o.icon"),
    ("item","(SELECT MIN(i.name) FROM item_augment_slots socket JOIN items i ON i.id=socket.item_id WHERE socket.option_set_id=o.set_id)"),
    ("position","o.option_order"),("option_set","s.name"),("slot","t.label"),
    ("bonus","(SELECT MIN(e.name) FROM socket_option_effects line JOIN effects e ON e.id=line.effect_id WHERE line.option_id=o.id)"),
    ("set","(SELECT MIN(b.name) FROM socket_option_set_bonuses line JOIN set_bonuses b ON b.id=line.set_bonus_id WHERE line.option_id=o.id)"),
    ("grants_slot","(SELECT t.label FROM socket_option_grants g JOIN augment_slot_types t ON t.id=g.slot_id WHERE g.option_id=o.id ORDER BY g.sort_order LIMIT 1)"),
];

pub(super) fn option_page(
    db: &Connection,
    query: &ListQuery,
    choices: &str,
    item_ids: &[i64],
    matches: &super::items::matching::ItemMatches,
) -> Result<crate::db::ListPage, ApiError> {
    use super::items::slot_choices::{choice_list_order, ChoiceKind};
    let mut conditions = WhereClause::default();
    conditions.add_name_search(query.q.as_deref(), "o.name");
    conditions.add_condition(&format!("o.id IN ({choices})"));
    if !item_ids.is_empty() {
        conditions.add_condition(&format!(
            "o.set_id IN (SELECT option_set_id FROM item_augment_slots WHERE item_id IN ({}))",
            sql_integer_list(item_ids)
        ));
    }
    let row_matches = matches.choices_for_rows();
    if matches.active() {
        conditions.add_condition(&row_matches.condition(ChoiceKind::Option, "o.id"));
    }
    let order = choice_list_order(
        query,
        ChoiceKind::Option,
        OPTIONS_SORT_FIELDS,
        "o.min_level IS NULL,o.min_level,o.name,s.slug,o.option_order",
    )?;
    let mut page = paged_query_ordered(
        db,
        "o.id,o.option_order AS position,s.slug AS option_set_slug,s.name AS option_set_name,t.label AS slot",
        "socket_options o JOIN socket_option_sets s ON s.id=o.set_id JOIN augment_slot_types t ON t.id=s.slot_id",
        query,
        &order,
        &conditions,
    )?;
    let ids = page.rows.iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let prices = OptionPrices::from_db(db, &ids)?;
    let mut options = options_where(db, "o.id", &ids)?
        .into_iter()
        .map(|mut row| {
            prices.attach(&mut row, item_ids);
            let fields = row.as_object_mut().unwrap();
            fields.remove("set_id");
            (fields.remove("option_id").unwrap().as_i64().unwrap(), row)
        })
        .collect::<BTreeMap<_, _>>();
    row_matches.attach(ChoiceKind::Option, &mut page.rows, matches.active());
    for row in &mut page.rows {
        let fields = row.as_object_mut().unwrap();
        let id = fields.remove("id").unwrap().as_i64().unwrap();
        let slug = fields.remove("option_set_slug").unwrap();
        let name = fields.remove("option_set_name").unwrap();
        fields.insert("option_set".into(), serde_json::json!({"slug":slug,"name":name}));
        fields.extend(options.remove(&id).unwrap().as_object().unwrap().clone());
    }
    Ok(page)
}

pub(super) struct SetOptions {
    sets: BTreeMap<i64, Vec<Value>>,
    prices: OptionPrices,
}

impl SetOptions {
    pub(super) fn for_set(&self, set: i64, item_ids: &[i64]) -> Vec<Value> {
        self.sets
            .get(&set)
            .into_iter()
            .flatten()
            .cloned()
            .map(|mut option| {
                self.prices.attach(&mut option, item_ids);
                option.as_object_mut().unwrap().remove("option_id");
                option
            })
            .collect()
    }
}

pub(super) fn options_for_sets(db: &Connection, ids: &[i64]) -> Result<SetOptions, ApiError> {
    let mut sets = BTreeMap::<i64, Vec<Value>>::new();
    let options = options_where(db, "o.set_id", ids)?;
    let option_ids = options.iter().map(|option| option["option_id"].as_i64().unwrap()).collect::<Vec<_>>();
    let prices = OptionPrices::from_db(db, &option_ids)?;
    for mut row in options {
        let owner = row.as_object_mut().unwrap().remove("set_id").unwrap().as_i64().unwrap();
        sets.entry(owner).or_default().push(row);
    }
    Ok(SetOptions { sets, prices })
}

struct OptionPrices {
    upgrades: BTreeMap<i64, Vec<Value>>,
    recipes: BTreeMap<i64, Value>,
    reasons: BTreeMap<i64, Vec<Value>>,
}

impl OptionPrices {
    fn from_db(db: &Connection, option_ids: &[i64]) -> Result<Self, ApiError> {
        let upgrades = grouped_rows(db,option_ids,"SELECT DISTINCT upgrade.option_id AS owner_id,upgrade.recipe_id,item.id,item.slug,item.name FROM crafting_recipe_item_upgrades upgrade JOIN items item ON item.id=upgrade.item_id JOIN crafting_recipes recipe ON recipe.id=upgrade.recipe_id JOIN crafting_systems system ON system.id=recipe.system_id WHERE upgrade.option_id IN ({ids}) ORDER BY upgrade.option_id,system.name,recipe.sort_order,recipe.id,item.name,item.slug")?;
        let recipe_ids = upgrades
            .values()
            .flatten()
            .map(|upgrade| upgrade["recipe_id"].as_i64().unwrap())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let recipes = crafting_entries(
            db,
            &recipe_ids,
            "SELECT id AS owner_id,id AS recipe_id FROM crafting_recipes WHERE id IN ({ids})",
        )?
        .into_iter()
        .map(|(id, mut entries)| (id, entries.remove(0).recipe))
        .collect();
        let reasons = grouped_rows(db,option_ids,"SELECT DISTINCT reason.option_id AS owner_id,item.id,item.slug,item.name,reason.no_recipe_reason FROM item_option_no_recipe_reasons reason JOIN items item ON item.id=reason.item_id WHERE reason.option_id IN ({ids}) ORDER BY reason.option_id,item.name,item.slug")?;
        Ok(Self { upgrades, recipes, reasons })
    }

    fn attach(&self, option: &mut Value, item_ids: &[i64]) {
        let id = option["option_id"].as_i64().unwrap();
        let selected = |row: &&Value| item_ids.is_empty() || item_ids.contains(&row["id"].as_i64().unwrap());
        let reference = |row: &Value| serde_json::json!({"id":row["id"],"slug":row["slug"],"name":row["name"]});
        let mut crafting = Vec::<Value>::new();
        let mut positions = BTreeMap::new();
        for upgrade in self.upgrades.get(&id).into_iter().flatten().filter(selected) {
            let recipe_id = upgrade["recipe_id"].as_i64().unwrap();
            let position = *positions.entry(recipe_id).or_insert_with(|| {
                let position = crafting.len();
                let mut recipe = self.recipes[&recipe_id].clone();
                recipe["upgrades_items"] = Value::Array(Vec::new());
                crafting.push(recipe);
                position
            });
            crafting[position]["upgrades_items"].as_array_mut().unwrap().push(reference(upgrade));
        }
        option["crafting"] = Value::Array(crafting);
        option["no_recipe_reasons"] = Value::Array(self.reasons.get(&id).into_iter().flatten().filter(selected).map(|reason|serde_json::json!({"item":reference(reason),"no_recipe_reason":reason["no_recipe_reason"]})).collect());
    }
}

fn options_where(db: &Connection, selector: &str, ids: &[i64]) -> Result<Vec<Value>, ApiError> {
    let mut options=json_rows(db,&format!("SELECT o.set_id,o.id AS option_id,o.name,o.description,o.min_level,o.icon,
        (SELECT t.label FROM socket_option_grants g JOIN augment_slot_types t ON t.id=g.slot_id WHERE g.option_id=o.id ORDER BY g.sort_order LIMIT 1) AS grants_slot
        FROM socket_options o WHERE {selector} IN ({}) ORDER BY o.set_id,o.option_order",sql_integer_list(ids)),[])?;
    let option_ids = options.iter().filter_map(|option| option["option_id"].as_i64()).collect::<Vec<_>>();
    let effects = effects_via(
        db,
        "socket_option_effects",
        "option_id",
        &format!("j.option_id IN ({})", sql_integer_list(&option_ids)),
        [],
    )?;
    let modifiers = modifiers_for_owners(db, "socket_option", &option_ids)?;
    let sets = grouped_rows(db,&option_ids,"SELECT link.option_id AS owner_id,s.id,s.slug,s.name FROM socket_option_set_bonuses link JOIN set_bonuses s ON s.id=link.set_bonus_id WHERE link.option_id IN ({ids}) ORDER BY link.option_id,s.name")?;
    let grants = grouped_rows(db,&option_ids,"SELECT option_id AS owner_id,slot_id FROM socket_option_grants WHERE option_id IN ({ids}) ORDER BY option_id,sort_order")?;
    let sockets = sockets_by_id(db)?;
    for option in &mut options {
        let id = option["option_id"].as_i64().unwrap();
        option["effects"] = Value::Array(effects.get(&id).cloned().unwrap_or_default());
        option["modifiers"] = Value::Array(modifiers.get(&id).cloned().unwrap_or_default());
        option["sets"] = Value::Array(sets.get(&id).cloned().unwrap_or_default());
        option["grants_sockets"] = Value::Array(
            grants
                .get(&id)
                .into_iter()
                .flatten()
                .filter_map(|grant| sockets.get(&grant["slot_id"].as_i64().unwrap()).cloned())
                .collect(),
        );
    }
    Ok(options)
}

declare_query_parameters! {
    struct SocketOptionSetFilters {
        pub slot: Option<String>,
    }
    vocabularies: {
        slot => AugmentSlotTypes, "Case-insensitive socket label from /v1/augment-slot-types; omitted includes every label.",
    }
}

const SET_COLUMNS: &str = "s.id,s.slug,s.name,s.variant,t.label AS label";
const SET_SORT_FIELDS: &[(&str, &str)] = &[
    ("id", "s.id"),
    ("slug", "s.slug"),
    ("name", "s.name"),
    ("variant", "s.variant"),
    ("label", "t.label"),
    ("slot", "t.label"),
];
declare_list_parameters!(SocketOptionSetsParameters, SET_SORT_FIELDS, "");

#[utoipa::path(get,path="/v1/socket-option-sets",tag="crafting",summary="List socket option sets",
    description="Lists fixed choice sets owned by socket labels.",params(SocketOptionSetsParameters, SocketOptionSetFilters),
    responses((status=200,description="The paged socket option sets",body=super::response_schemas::SocketOptionSetsResponse),
        (status=400,description="Unknown filter value with accepted values, or an unknown or malformed query parameter",body=crate::error::ErrorBody)))]
async fn socket_option_sets(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<SocketOptionSetFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;

            let mut conditions = WhereClause::default();
            conditions.add_name_search(query.q.as_deref(), "s.name");
            if let Some(label) = filters.slot {
                conditions.add_bound_condition("t.label=?", label);
            }
            Ok(Json(
                paged_query(
                    db,
                    SET_COLUMNS,
                    "socket_option_sets s JOIN augment_slot_types t ON t.id=s.slot_id",
                    &query,
                    "s.name,s.variant,s.slug",
                    SET_SORT_FIELDS,
                    &conditions,
                )?
                .into_json("socket_option_sets"),
            ))
        })
        .await
}

declare_query_parameters! {
    struct SocketOptionSetDetailFilters {
        #[serde(default)]
        pub item: crate::query::EntityFilter,
    }
    vocabularies: {
        item => ItemSlugs, "Repeat item slugs from /v1/items to show their recipes and reasons; omitted labels recipes and reasons for every carrier.",
    }
}

#[utoipa::path(get,path="/v1/socket-option-sets/{slug}",tag="crafting",summary="Get a socket option set",
    description="Returns a socket's fixed choices, item-labelled recipes and reasons, and the items that carry this set.",
    params(("slug"=String,Path,description="Current socket option set slug or numeric id from the list."),SocketOptionSetDetailFilters),
    responses((status=200,description="The set with options and carrier items",body=super::response_schemas::SocketOptionSetResponse),
        (status=400,description="Unknown item or query parameter",body=crate::error::ErrorBody),
        (status=308,description="Renamed slug; follow Location to its current slug."),
        (status=404,description="No socket option set has this slug or numeric id",body=crate::error::ErrorBody)))]
async fn socket_option_set_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
    ApiFilterQuery(filters): ApiFilterQuery<SocketOptionSetDetailFilters>,
) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| {
        let filters = filters.validated(db)?;
        let mut set = json_row(db,&format!("SELECT {SET_COLUMNS} FROM socket_option_sets s JOIN augment_slot_types t ON t.id=s.slot_id WHERE s.id=?1"),[id])?;
        set["options"] = Value::Array(options_for_sets(db,&[id])?.for_set(id,filters.item.ids()));
        set["items"] = Value::Array(json_rows(db,"SELECT DISTINCT i.id,i.slug,i.name,i.minimum_level FROM item_augment_slots socket JOIN items i ON i.id=socket.item_id WHERE socket.option_set_id=?1 ORDER BY i.name,i.slug",[id])?);
        Ok(Json(set))
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_sort_keys_scan_no_table_for_each_option() {
        let mut db = Connection::open_in_memory().unwrap();
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(&fixtures, &mut db).unwrap();
        let violations = OPTIONS_SORT_FIELDS
            .iter()
            .flat_map(|(key, value)| {
                let sql = format!(
                    "SELECT o.id FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id
                     JOIN augment_slot_types t ON t.id=s.slot_id ORDER BY {value}"
                );
                crate::query_plans::QueryPlan::of(&db, &sql, [])
                    .correlated_scans()
                    .into_iter()
                    .map(move |scan| format!("{key}: {scan}"))
            })
            .collect::<Vec<_>>();
        assert!(violations.is_empty(), "{}", violations.join("\n"));
    }
}
