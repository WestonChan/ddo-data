use super::vocabularies::VocabularySource;
use crate::db::{
    convert_to_booleans, effects_via, json_row, json_rows, modifiers_for, notes_for_owners, paged_rows,
    paged_rows_with_filter, paged_table_json, TableListSource, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery, EntityFilter};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(sets))
        .routes(routes!(set_detail))
        .routes(routes!(filigrees))
        .routes(routes!(sentient_gems))
}

const SET_LIST_SELECT: &str = "SELECT s.id, s.name, s.icon, s.is_filigree_set,
    (SELECT COUNT(*) FROM set_bonus_items i WHERE i.set_id = s.id) AS item_count,
    (SELECT COUNT(*) FROM set_bonus_augments a WHERE a.set_id = s.id) AS augment_count,
    (SELECT COUNT(*) FROM set_bonus_tiers t WHERE t.set_id = s.id) AS tier_count
    FROM set_bonuses s";

pub(super) fn sets_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["name"], "SELECT name FROM set_bonuses").served_by("/v1/sets", "sets")
}

const FILIGREE_SELECT: &str =
    "SELECT f.id, f.name, f.description, f.icon, f.menu, f.set_id, s.slug AS set_slug, s.name AS set_name
    FROM filigrees f LEFT JOIN set_bonuses s ON s.id = f.set_id";

const SETS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("item_count", "listed.item_count"),
    ("augment_count", "listed.augment_count"),
    ("tier_count", "listed.tier_count"),
    ("icon", "icon"),
    ("is_filigree_set", "is_filigree_set"),
];

declare_query_parameters! {
    pub(super) struct SetFilters {
        #[serde(default)]
        pub slug: EntityFilter<true>,
        pub view: Option<String>,
    }
    vocabularies: {
        slug => SetSlugs, "Repeat current or redirected slugs or numeric ids from /v1/sets to match any; unknown values are ignored and omitted applies no filter.",
        view => RecordViews, "Use `summary` (default) for compact rows or `full` for detail records; full pages cap at 50 rows."; example = "full",
    }
}

pub(super) fn set_slugs_vocabulary() -> VocabularySource {
    VocabularySource::new("slug", &["slug"], "SELECT slug FROM set_bonuses")
        .served_by("/v1/sets", "sets")
        .for_entities(ddo_model::enums::EntityKind::Set)
}

declare_list_parameters!(SetsParameters, SETS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/sets",
    tag = "sets",
    summary = "List sets",
    description = "Lists gear and filigree sets as summaries with counts or full detail records.",
    params(
        SetsParameters, SetFilters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `sets` page", body = crate::routes::v1::response_schemas::SetsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn sets(
    State(state): State<AppState>,
    ApiQuery(mut query, filters): ApiQuery<SetFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let full_view = filters.view.as_deref() == Some("full");
            if full_view {
                query.limit = Some(query.limit.unwrap_or(50).min(50));
            }
            let mut where_clause = WhereClause::default();
            if filters.slug.is_present() {
                where_clause.add_bound_list_condition("listed.id IN (?)", filters.slug.ids().iter().copied());
            }
            let mut page = paged_rows_with_filter(
                db,
                SET_LIST_SELECT,
                &query,
                "listed.name",
                "listed.name",
                SETS_SORT_FIELDS,
                where_clause,
            )?;
            for set in &mut page.rows {
                if full_view {
                    let id = set["id"].as_i64().ok_or_else(|| anyhow::anyhow!("listed set has no numeric id"))?;
                    *set = set_record(db, id)?;
                } else {
                    convert_to_booleans(set, &["is_filigree_set"]);
                }
            }
            Ok(Json(page.into_json("sets")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/sets/{slug}",
    tag = "sets",
    summary = "Get a set",
    description = "Returns a set with tier effects, members, augments and filigrees.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The set with its child collections", body = crate::routes::v1::response_schemas::SetsDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No set has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn set_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| Ok(Json(set_record(db, id)?))).await
}

fn set_record(db: &rusqlite::Connection, id: i64) -> Result<Value, ApiError> {
    let mut set = json_row(db, "SELECT id, name, icon, is_filigree_set FROM set_bonuses WHERE id = ?1", [id])?;
    set["notes"] = Value::Array(notes_for_owners(db, "set_bonuses", &[id])?.remove(&id).unwrap_or_default());
    convert_to_booleans(&mut set, &["is_filigree_set"]);
    let mut tiers = json_rows(
        db,
        "SELECT id, equipped_count FROM set_bonus_tiers WHERE set_id = ?1 ORDER BY equipped_count",
        [id],
    )?;
    let mut effects_by_tier = effects_via(
        db,
        "set_bonus_tier_effects",
        "tier_id",
        "j.tier_id IN (SELECT id FROM set_bonus_tiers WHERE set_id = ?1)",
        [id],
    )?;
    for tier in &mut tiers {
        let tier_id = tier["id"].as_i64().unwrap_or(0);
        tier["effects"] = Value::Array(effects_by_tier.remove(&tier_id).unwrap_or_default());
        tier["modifiers"] = Value::Array(modifiers_for(db, "set_bonus_tier", tier_id)?);
        tier.as_object_mut().expect("set tier").remove("id");
    }
    set["tiers"] = Value::Array(tiers);
    set["items"] = Value::Array(json_rows(
        db,
        "SELECT i.id, i.name, es.name AS slot, i.minimum_level
           FROM set_bonus_items sbi JOIN items i ON i.id = sbi.item_id
           JOIN equipment_slots es ON es.id = i.slot_id WHERE sbi.set_id = ?1 ORDER BY i.name",
        [id],
    )?);
    set["augments"] = Value::Array(json_rows(
        db,
        "SELECT a.id, a.name, a.min_level FROM set_bonus_augments sba JOIN augments a ON a.id = sba.augment_id
          WHERE sba.set_id = ?1 ORDER BY a.name, a.id",
        [id],
    )?);
    set["filigrees"] = Value::Array(filigrees_matching_set(db, Some(id))?);
    Ok(set)
}

fn filigrees_matching_set(db: &rusqlite::Connection, set_id: Option<i64>) -> Result<Vec<Value>, ApiError> {
    let sql = format!("{FILIGREE_SELECT} WHERE (?1 IS NULL OR f.set_id = ?1) ORDER BY f.name");
    let mut filigrees = json_rows(db, &sql, [set_id])?;
    for filigree in &mut filigrees {
        let filigree_id = filigree["id"].as_i64().unwrap_or(0);
        filigree["modifiers"] = Value::Array(modifiers_for(db, "filigree", filigree_id)?);
    }
    Ok(filigrees)
}

const FILIGREES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("menu", "listed.menu"),
    ("set_name", "listed.set_name"),
    ("description", "description"),
    ("icon", "icon"),
    ("set_id", "set_id"),
    ("set_slug", "set_slug"),
];

declare_list_parameters!(FiligreesParameters, FILIGREES_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/filigrees",
    tag = "sets",
    summary = "List filigrees",
    description = "Lists filigrees with their sets and modifiers.",
    params(
        FiligreesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `filigrees` page", body = crate::routes::v1::response_schemas::FiligreesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn filigrees(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let mut page =
                paged_rows(db, FILIGREE_SELECT, &query, "listed.name", "listed.name", FILIGREES_SORT_FIELDS)?;
            for filigree in &mut page.rows {
                let filigree_id = filigree["id"].as_i64().unwrap_or(0);
                filigree["modifiers"] = Value::Array(modifiers_for(db, "filigree", filigree_id)?);
            }
            Ok(Json(page.into_json("filigrees")))
        })
        .await
}

const SENTIENT_GEMS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("description", "description"),
    ("icon", "icon"),
];

declare_list_parameters!(SentientGemsParameters, SENTIENT_GEMS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/sentient-gems",
    tag = "sets",
    summary = "List sentient gems",
    description = "Lists sentient gems with icons and descriptions.",
    params(
        SentientGemsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `sentient_gems` page", body = crate::routes::v1::response_schemas::SentientGemsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn sentient_gems(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT id, name, icon, description FROM sentient_gems",
            rows_key: "sentient_gems",
            name_column: "listed.name",
            default_order: "listed.name",
            sortable_fields: SENTIENT_GEMS_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}
