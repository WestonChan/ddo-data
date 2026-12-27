use crate::db::paged_rows;
use crate::db::RowSearch;
use crate::db::{
    attach_ability_children, attach_requirements, attach_rows, convert_to_booleans, group_by_owner, grouped_rows,
    json_rows, records_by_row_id, row_ids, sql_integer_list,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::{AbilityOwner, SearchedKind};
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(enhancement_trees)).routes(routes!(enhancement_tree_detail))
}

const ENHANCEMENT_TREE_COLUMNS: &str = "t.id, t.name, t.version, t.kind, t.is_legacy, t.icon, t.background,
                            (SELECT COUNT(*) FROM enhancements e WHERE e.tree_id = t.id) AS enhancement_count";

const ENHANCEMENT_TREES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("kind", "listed.kind"),
    ("version", "listed.version"),
    ("enhancement_count", "listed.enhancement_count"),
    ("background", "background"),
    ("icon", "icon"),
    ("is_legacy", "is_legacy"),
];

declare_list_parameters!(EnhancementTreesParameters, ENHANCEMENT_TREES_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/enhancement-trees",
    tag = "enhancements",
    summary = "List enhancement trees",
    description = "Lists enhancement trees with kind, version and enhancement count.",
    params(
        EnhancementTreesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `enhancement_trees` page", body = crate::routes::v1::response_schemas::EnhancementTreesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn enhancement_trees(
    State(state): State<AppState>,
    ApiQuery(query, _): ApiQuery,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let select_sql = format!("SELECT {ENHANCEMENT_TREE_COLUMNS} FROM enhancement_trees t");
            let mut page = paged_rows(
                db,
                &select_sql,
                &query,
                RowSearch::Card(SearchedKind::EnhancementTree, "listed.id"),
                "listed.kind, name",
                ENHANCEMENT_TREES_SORT_FIELDS,
            )?;
            attach_tree_requirements(db, &mut page.rows)?;
            Ok(Json(page.into_json("enhancement_trees")))
        })
        .await
}

fn attach_tree_requirements(db: &rusqlite::Connection, trees: &mut [Value]) -> Result<(), ApiError> {
    for tree in &mut *trees {
        convert_to_booleans(tree, &["is_legacy"]);
    }
    attach_requirements(db, "enhancement_tree", trees, "requirements")
}

#[utoipa::path(
    get,
    path = "/v1/enhancement-trees/{slug}",
    tag = "enhancements",
    summary = "Get an enhancement tree",
    description = "Returns a tree with its enhancements, selections and requirements.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The tree with its child collections", body = crate::routes::v1::response_schemas::EnhancementTreesDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No tree has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn enhancement_tree_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, enhancement_tree_records).map(Json)).await
}

pub(crate) fn enhancement_tree_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    let ids_sql = sql_integer_list(ids);
    let mut trees = json_rows(
        db,
        &format!("SELECT {ENHANCEMENT_TREE_COLUMNS} FROM enhancement_trees t WHERE t.id IN ({ids_sql})"),
        [],
    )?;
    attach_tree_requirements(db, &mut trees)?;
    let mut trees = records_by_row_id(trees);
    let mut enhancements = json_rows(db, &format!(
        "SELECT tree_id AS owner_id, id, internal_name, name, description, icon, x, y, cost_per_rank, ranks, min_spent, is_tier5, is_clickie, arrows,
                cooldown_seconds, duration_seconds
         FROM enhancements WHERE tree_id IN ({ids_sql}) ORDER BY tree_id, y, x, id"), [])?;
    attach_ability_children(db, AbilityOwner::Enhancement, &mut enhancements)?;
    let enhancement_ids = row_ids(&enhancements);
    let mut exclusions = grouped_rows(db, &enhancement_ids,
        "SELECT enhancement_id AS owner_id, internal_name FROM enhancement_selector_exclusions WHERE enhancement_id IN ({ids})")?;
    let mut selections = json_rows(db, &format!(
        "SELECT enhancement_id AS owner_id, id, name, description, icon, cost_per_rank, ranks, min_spent, is_clickie, cooldown_seconds, duration_seconds
         FROM enhancement_selections WHERE enhancement_id IN ({}) ORDER BY enhancement_id, sort_order", sql_integer_list(&enhancement_ids)), [])?;
    attach_ability_children(db, AbilityOwner::EnhancementSelection, &mut selections)?;
    for selection in &mut selections {
        convert_to_booleans(selection, &["is_clickie"]);
    }
    let mut selections = group_by_owner(selections)?;
    for (id, enhancement) in enhancement_ids.into_iter().zip(&mut enhancements) {
        convert_to_booleans(enhancement, &["is_tier5", "is_clickie"]);
        enhancement["exclusions"] = Value::Array(
            exclusions.remove(&id).unwrap_or_default().into_iter().map(|mut row| row["internal_name"].take()).collect(),
        );
        enhancement["selections"] = Value::Array(selections.remove(&id).unwrap_or_default());
    }
    attach_rows(&mut trees, "enhancements", group_by_owner(enhancements)?);
    Ok(trees)
}
