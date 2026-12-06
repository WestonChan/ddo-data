use super::crafting::crafting_entries;
use super::items::matching::declare_choice_filters;
use crate::db::{
    effects_via, grouped_rows, json_row, json_rows, modifiers_for_owners, paged_query, paged_query_ordered,
    sockets_by_id, sql_integer_list, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery, ListQuery};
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
    }
    vocabularies: {
        slot => AugmentSlotTypes, "Repeat case-insensitive slot labels from /v1/augment-slot-types; omitted includes all eligible slot types.",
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
    ("position","o.option_order"),("option_set","s.name"),("slot","t.label"),
    ("bonus","(SELECT MIN(e.name) FROM socket_option_effects line JOIN effects e ON e.id=line.effect_id WHERE line.option_id=o.id)"),
    ("set","(SELECT MIN(b.name) FROM socket_option_set_bonuses line JOIN set_bonuses b ON b.id=line.set_bonus_id WHERE line.option_id=o.id)"),
    ("grants_slot","(SELECT t.label FROM socket_option_grants g JOIN augment_slot_types t ON t.id=g.slot_id WHERE g.option_id=o.id ORDER BY g.sort_order LIMIT 1)"),
];

pub(super) fn option_page(
    db: &Connection,
    query: &ListQuery,
    choices: &str,
    matches: &super::items::matching::ItemMatches,
) -> Result<crate::db::ListPage, ApiError> {
    use super::items::slot_choices::{choice_list_order, ChoiceKind};
    let mut conditions = WhereClause::default();
    conditions.add_name_search(query.q.as_deref(), "o.name");
    conditions.add_condition(&format!("o.id IN ({choices})"));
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
    let mut options = options_where(db, "o.id", &ids)?
        .into_iter()
        .map(|mut row| {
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

pub(super) fn options_for_sets(db: &Connection, ids: &[i64]) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let mut result = BTreeMap::<i64, Vec<Value>>::new();
    for mut row in options_where(db, "o.set_id", ids)? {
        let fields = row.as_object_mut().unwrap();
        let owner = fields.remove("set_id").unwrap().as_i64().unwrap();
        fields.remove("option_id");
        result.entry(owner).or_default().push(row);
    }
    Ok(result)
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
    let crafting = crafting_entries(db, &option_ids, "WITH unlinked AS MATERIALIZED (
            SELECT r.recipe_group_id,MIN(r.id) AS recipe_id
            FROM crafting_recipes r
            WHERE NOT EXISTS (SELECT 1 FROM crafting_recipe_set_options price WHERE price.recipe_id=r.id)
            GROUP BY r.recipe_group_id HAVING COUNT(*)=1
        ), priced AS (
            SELECT o.id AS owner_id,r.id AS recipe_id,r.system_id,r.sort_order
            FROM crafting_recipe_set_options price
            JOIN socket_options o ON o.id=price.option_id
            JOIN socket_option_sets s ON s.id=o.set_id
            JOIN crafting_recipes r ON r.id=price.recipe_id
            JOIN crafting_recipe_groups g ON g.id=r.recipe_group_id AND g.slot_id=s.slot_id
            WHERE o.id IN ({ids})
            UNION ALL
            SELECT o.id,r.id,r.system_id,r.sort_order
            FROM socket_options o
            JOIN socket_option_sets s ON s.id=o.set_id
            JOIN crafting_recipe_groups g ON g.slot_id=s.slot_id
            JOIN unlinked ON unlinked.recipe_group_id=g.id
            JOIN crafting_recipes r ON r.id=unlinked.recipe_id
            WHERE o.id IN ({ids}) AND NOT EXISTS (SELECT 1 FROM crafting_recipe_set_options price WHERE price.option_id=o.id)
        )
        SELECT priced.owner_id,priced.recipe_id,system.name AS system
        FROM priced JOIN crafting_systems system ON system.id=priced.system_id
        ORDER BY priced.owner_id,system.name,priced.sort_order")?;
    for option in &mut options {
        let id = option["option_id"].as_i64().unwrap();
        option["effects"] = Value::Array(effects.get(&id).cloned().unwrap_or_default());
        option["modifiers"] = Value::Array(modifiers.get(&id).cloned().unwrap_or_default());
        option["sets"] = Value::Array(sets.get(&id).cloned().unwrap_or_default());
        option["crafting"] =
            Value::Array(crafting.get(&id).into_iter().flatten().map(|entry| entry.recipe.clone()).collect());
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

#[utoipa::path(get,path="/v1/socket-option-sets/{slug}",tag="crafting",summary="Get a socket option set",
    description="Returns a socket's fixed choices and the items that carry this set.",
    params(("slug"=String,Path,description="Current socket option set slug or numeric id from the list.")),
    responses((status=200,description="The set with options and carrier items",body=super::response_schemas::SocketOptionSetResponse),
        (status=308,description="Renamed slug; follow Location to its current slug."),
        (status=404,description="No socket option set has this slug or numeric id",body=crate::error::ErrorBody)))]
async fn socket_option_set_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| {
        let mut set = json_row(db,&format!("SELECT {SET_COLUMNS} FROM socket_option_sets s JOIN augment_slot_types t ON t.id=s.slot_id WHERE s.id=?1"),[id])?;
        set["options"] = Value::Array(options_for_sets(db,&[id])?.remove(&id).unwrap_or_default());
        set["items"] = Value::Array(json_rows(db,"SELECT DISTINCT i.id,i.slug,i.name,i.minimum_level FROM item_augment_slots socket JOIN items i ON i.id=socket.item_id WHERE socket.option_set_id=?1 ORDER BY i.name,i.slug",[id])?);
        Ok(Json(set))
    }).await
}
