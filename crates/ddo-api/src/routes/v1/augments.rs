use super::crafting::crafting_recipes_yielding_many;
use super::items::matching::{declare_choice_filters, ItemMatches};
use super::items::slot_choices::{augment_socket_choices, choice_tie_order, slot_ids_for_labels, ChoiceKind};
use super::quests::{adventure_packs_dropping_via_many, quests_dropping_via_many, sources_via_many};
use super::vocabularies::VocabularySource;
use crate::db::{
    attach_rows, convert_to_booleans, effects_via, grouped_rows, json_rows, modifiers_for_owners, notes_for_owners,
    reference_row_columns, sockets_by_id, sql_integer_list, NamedRows, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery, EntityFilter, ListQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::{EntityKind, SlotTypeKind};
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(augments)).routes(routes!(augment_detail))
}

declare_choice_filters! {
    pub(super) struct AugmentFilters {
        #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
        pub slot: Vec<String>,
        #[serde(default)]
        pub crafting_system: EntityFilter,
        pub family: Option<String>,
        pub max_level: Option<i64>,
    }
    vocabularies: {
        crafting_system => CraftingSystems, "Repeat current or redirected slugs or numeric ids from /v1/crafting-systems to match augments yielded by any; omitted includes all.",
        slot => AugmentSlotTypes, "Repeat case-insensitive slot labels from /v1/augment-slot-types; matches augments fitting any named slot. Omitted includes all augments.",
        family => AugmentFamilies, "Exact family as served on augment rows; omitted includes every family.",
    }

}

pub(super) fn augment_families_vocabulary() -> VocabularySource {
    VocabularySource::new("family", &["family"], "SELECT DISTINCT family FROM augments")
}

const AUGMENT_FLAG_COLUMNS: &[&str] = &["choose_level", "dual_values", "enter_value", "suppress_set_bonus"];

pub(super) fn attach_augment_collections(db: &rusqlite::Connection, augments: &mut [Value]) -> Result<(), ApiError> {
    let ids = augments.iter().filter_map(|augment| augment["id"].as_i64()).collect::<Vec<_>>();
    let mut effects =
        effects_via(db, "augment_effects", "augment_id", &format!("j.augment_id IN ({})", sql_integer_list(&ids)), [])?;
    let set = reference_row_columns(EntityKind::Set, "s");
    let mut sets_by_augment = grouped_rows(
        db,
        &ids,
        &format!(
            "SELECT link.augment_id AS owner_id, {set}
         FROM set_bonus_augments link JOIN set_bonuses s ON s.id = link.set_id
         WHERE link.augment_id IN ({{ids}}) ORDER BY link.augment_id, s.name"
        ),
    )?;
    let slot = reference_row_columns(EntityKind::AugmentSlotType, "t");
    let mut slots = grouped_rows(
        db,
        &ids,
        &format!(
            "SELECT link.augment_id AS owner_id,{slot}
        FROM augment_slots link JOIN augment_slot_types t ON t.id=link.slot_id
        WHERE link.augment_id IN ({{ids}}) ORDER BY link.augment_id,t.label"
        ),
    )?;
    let mut crafting = crafting_recipes_yielding_many(db, &ids)?;
    let mut grants = grouped_rows(db,&ids,"SELECT augment_id AS owner_id,slot_id FROM augment_socket_grants WHERE augment_id IN ({ids}) ORDER BY augment_id,sort_order")?;
    let sockets = sockets_by_id(db)?;
    for augment in augments {
        let id = augment["id"].as_i64().unwrap();
        convert_to_booleans(augment, AUGMENT_FLAG_COLUMNS);
        augment["effects"] = Value::Array(effects.remove(&id).unwrap_or_default());
        augment["sets"] = Value::Array(sets_by_augment.remove(&id).unwrap_or_default());
        augment["slots"] = Value::Array(slots.remove(&id).unwrap_or_default());
        augment["crafting"] = Value::Array(crafting.remove(&id).unwrap_or_default());
        augment["grants_sockets"] = Value::Array(
            grants
                .remove(&id)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|grant| sockets.get(&grant["slot_id"].as_i64().unwrap()).cloned())
                .collect(),
        );
    }
    Ok(())
}

pub(super) fn augments_fitting_socket(db: &rusqlite::Connection, slot_id: i64) -> Result<Vec<Value>, ApiError> {
    let choices = augment_socket_choices(&[slot_id]);
    let mut augments = json_rows(
        db,
        &format!(
            "SELECT {AUGMENT_COLUMNS} FROM augments a WHERE a.id IN ({choices}) ORDER BY a.name,a.min_level,a.slug"
        ),
        [],
    )?;
    attach_augment_collections(db, &mut augments)?;
    Ok(augments)
}

const AUGMENT_COLUMNS: &str =
    "a.id, a.name, a.family, a.description, a.effect_description, a.min_level, a.icon, a.choose_level, a.levels,
                       a.level_values, a.level_values2, a.dual_values, a.enter_value, a.suppress_set_bonus,
                       a.adds_augment, a.grants_augment, a.weapon_class";

pub(super) const AUGMENTS_SORT_FIELDS: &[(&str, &str)] =
    &[("name", "a.name"), ("slug", "a.slug"), ("id", "a.id"), ("min_level", "a.min_level"), ("family", "a.family"),
    ("adds_augment", "adds_augment"),
    ("choose_level", "choose_level"),
    ("description", "description"),
    ("dual_values", "dual_values"),
    ("effect_description", "effect_description"),
    ("enter_value", "enter_value"),
    ("grants_augment", "grants_augment"),
    ("icon", "icon"),
    ("level_values", "level_values"),
    ("level_values2", "level_values2"),
    ("levels", "levels"),
    ("suppress_set_bonus", "suppress_set_bonus"),
    ("weapon_class", "weapon_class"),
    ("slot", "(SELECT MIN(t.label) FROM augment_slots s JOIN augment_slot_types t ON t.id = s.slot_id WHERE s.augment_id = a.id)"),
    ("max_level", "a.min_level"),
    ("set", "(SELECT MIN(s.name) FROM set_bonus_augments link JOIN set_bonuses s ON s.id=link.set_id WHERE link.augment_id=a.id)"),
    ("bonus", "(SELECT MIN(e.name) FROM augment_effects line JOIN effects e ON e.id=line.effect_id WHERE line.augment_id=a.id)"),
    ("crafting_system", "(SELECT MIN(system.name) FROM crafting_recipe_augments link JOIN crafting_recipes recipe ON recipe.id=link.recipe_id JOIN crafting_systems system ON system.id=recipe.system_id WHERE link.augment_id=a.id)"),
];

declare_list_parameters!(AugmentsParameters, AUGMENTS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/augments",
    tag = "augments",
    summary = "List augments",
    description = "Lists augments with sockets, rendered effects, the sets they count toward and crafting recipes.",
    params(
        AugmentsParameters,
        AugmentFilters,
        ("max_level" = Option<i64>, Query, description = "Only augments usable at this character level or lower; augments with no minimum level always pass"),
    ),
    responses(
        (status = 200, description = "`total`, `limit`, `offset` and the `augments` page", body = crate::routes::v1::response_schemas::AugmentsPageResponse),
        (status = 400, description = "Unknown filter value with accepted values, or an unknown or malformed query parameter", body = crate::error::ErrorBody)
    )
)]
async fn augments(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<AugmentFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;

            let mut where_clause = WhereClause::default();
            if !filters.slot.is_empty() {
                let slots = slot_ids_for_labels(db, &filters.slot)?;
                where_clause.add_condition(&format!("a.id IN ({})", augment_socket_choices(&slots)));
            }
            if !filters.crafting_system.ids().is_empty() {
                where_clause.add_bound_list_condition("EXISTS (SELECT 1 FROM crafting_recipe_augments link JOIN crafting_recipes recipe ON recipe.id=link.recipe_id WHERE link.augment_id=a.id AND recipe.system_id IN (?))", filters.crafting_system.ids().iter().copied());
            }
            if let Some(family) = &filters.family {
                where_clause.add_bound_condition("a.family = ?", family.clone());
            }
            if let Some(max_level) = filters.max_level {
                where_clause.add_bound_condition("(a.min_level IS NULL OR a.min_level <= ?)", max_level);
            }
            let matches = filters.resolved_matches(db, SlotTypeKind::AugmentSocket)?;
            Ok(Json(augment_page(db, &query, where_clause, &filters.slot, &matches)?))
        })
        .await
}

pub(super) fn augment_page(
    db: &rusqlite::Connection,
    query: &ListQuery,
    mut conditions: WhereClause,
    slots: &[String],
    matches: &ItemMatches,
) -> Result<Value, ApiError> {
    let row_matches = matches.choices_for_rows();
    if matches.active() {
        conditions.add_condition(&row_matches.condition(ChoiceKind::Augment, "a.id"));
    }
    let list = NamedRows {
        columns: AUGMENT_COLUMNS,
        tables: "augments a",
        search: ChoiceKind::Augment.search(slots, &[]),
        default_order: "a.name,a.min_level,a.slug",
        sortable_fields: AUGMENTS_SORT_FIELDS,
        tie_order: Some(&choice_tie_order(ChoiceKind::Augment)),
    };
    let mut page = list.page(db, query, conditions)?;
    attach_augment_collections(db, &mut page.rows)?;
    row_matches.attach(ChoiceKind::Augment, &mut page.rows, matches.active());
    Ok(page.into_json("augments"))
}

#[utoipa::path(
    get,
    path = "/v1/augments/{slug}",
    tag = "augments",
    summary = "Get an augment",
    description = "Returns an augment with its effects, the sets it counts toward, crafting recipes, modifiers and drop sources.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The augment with its child collections", body = crate::routes::v1::response_schemas::AugmentsDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No augment has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn augment_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, augment_records).map(Json)).await
}

pub(crate) fn augment_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    let mut augments = json_rows(
        db,
        &format!("SELECT {AUGMENT_COLUMNS} FROM augments a WHERE a.id IN ({})", sql_integer_list(ids)),
        [],
    )?;
    attach_augment_collections(db, &mut augments)?;
    let mut records = augments.into_iter().map(|augment| (augment["id"].as_i64().unwrap(), augment)).collect();
    attach_rows(&mut records, "notes", notes_for_owners(db, "augments", ids)?);
    attach_rows(&mut records, "quests", quests_dropping_via_many(db, "augment_id", ids)?);
    attach_rows(&mut records, "adventure_packs", adventure_packs_dropping_via_many(db, "augment_id", ids)?);
    attach_rows(&mut records, "sources", sources_via_many(db, "augment_id", ids)?);
    attach_rows(&mut records, "modifiers", modifiers_for_owners(db, "augment", ids)?);
    Ok(records)
}
