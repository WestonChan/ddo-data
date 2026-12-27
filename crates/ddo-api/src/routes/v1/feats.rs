use super::vocabularies::VocabularySource;
use crate::db::RowSearch;
use crate::db::{
    attack_for, bonuses_via, convert_to_booleans, dcs_for, json_row, json_rows, modifiers_for, notes_for_owners,
    requirements_for, stances_for, NamedRows, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::FeatSource;
use ddo_model::enums::SearchedKind;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(feats)).routes(routes!(feat_detail))
}

declare_query_parameters! {
    pub(super) struct FeatFilters {
        pub source: Option<String>,
        pub group: Option<String>,
        pub acquire: Option<String>,
    }
    vocabularies: {
        source => FeatSources, "Keep standard, class or race feats; omitted includes every source.",
        group => FeatGroups, "Exact group name listed on feats; omitted includes every group.",
        acquire => FeatAcquisitions, "How a feat is acquired, using values listed on feats such as Train or Automatic; omitted includes every rule.",
    }
}

pub(super) fn feat_sources_vocabulary() -> VocabularySource {
    VocabularySource::of_names(FeatSource::ALL.iter().map(|source| source.as_str()))
}

pub(super) fn feat_groups_vocabulary() -> VocabularySource {
    VocabularySource::new("group_name", &["group_name"], "SELECT DISTINCT group_name FROM feat_groups")
}

pub(super) fn feat_acquisitions_vocabulary() -> VocabularySource {
    VocabularySource::new("acquire", &["acquire"], "SELECT DISTINCT acquire FROM feats")
}

const FEAT_COLUMNS: &str = "f.id, f.name, f.source_kind, f.source_id,
                       COALESCE(c.slug, r.slug) AS source_slug,
                       COALESCE(c.name, r.name) AS source_name,
                       f.description, f.icon, f.acquire, f.max_times_acquire, f.sphere, f.auto_acquire_ignores_requirements";
const FEAT_TABLES: &str = "feats f LEFT JOIN classes c ON f.source_kind = 'class' AND c.id = f.source_id LEFT JOIN races r ON f.source_kind = 'race' AND r.id = f.source_id";

const FEATS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "f.name"),
    ("slug", "f.name"),
    ("id", "f.id"),
    ("source_kind", "f.source_kind"),
    ("acquire", "f.acquire"),
    ("sphere", "f.sphere"),
    ("auto_acquire_ignores_requirements", "f.auto_acquire_ignores_requirements"),
    ("description", "f.description"),
    ("icon", "f.icon"),
    ("max_times_acquire", "f.max_times_acquire"),
    ("source_id", "f.source_id"),
    ("source_slug", "source_slug"),
    ("source_name", "source_name"),
    ("source", "f.source_kind"),
    ("group", "(SELECT MIN(fg.group_name) FROM feat_groups fg WHERE fg.feat_id = f.id)"),
];

declare_list_parameters!(FeatsParameters, FEATS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/feats",
    tag = "feats",
    summary = "List feats",
    description = "Lists feats with sources, acquisition rules and groups.",
    params(
        FeatsParameters,
        FeatFilters,
    ),
    responses(
        (status = 200, description = "`total`, `limit`, `offset` and the `feats` page", body = crate::routes::v1::response_schemas::FeatsPageResponse),
        (status = 400, description = "Unknown filter value with accepted values, or an unknown or malformed query parameter", body = crate::error::ErrorBody)
    )
)]
async fn feats(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<FeatFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let mut where_clause = WhereClause::default();
            if let Some(source) = &filters.source {
                where_clause.add_bound_condition("f.source_kind = ?", source.clone());
            }
            if let Some(group) = &filters.group {
                where_clause.add_bound_condition(
                    "EXISTS (SELECT 1 FROM feat_groups fg WHERE fg.feat_id = f.id AND fg.group_name = ?)",
                    group.clone(),
                );
            }
            if let Some(acquire) = &filters.acquire {
                where_clause.add_bound_condition("f.acquire = ?", acquire.clone());
            }
            let list = NamedRows {
                columns: FEAT_COLUMNS,
                tables: FEAT_TABLES,
                search: RowSearch::Card(SearchedKind::Feat, "f.id"),
                default_order: "f.name, f.source_kind, f.slug",
                sortable_fields: FEATS_SORT_FIELDS,
                tie_order: None,
            };
            let mut page = list.page(db, &query, where_clause)?;
            for feat in &mut page.rows {
                convert_to_booleans(feat, &["auto_acquire_ignores_requirements"]);
                let feat_id = feat["id"].as_i64().unwrap_or(0);
                feat["groups"] = Value::Array(feat_group_names(db, feat_id)?);
            }
            Ok(Json(page.into_json("feats")))
        })
        .await
}

fn feat_group_names(db: &rusqlite::Connection, feat_id: i64) -> Result<Vec<Value>, ApiError> {
    Ok(json_rows(db, "SELECT group_name FROM feat_groups WHERE feat_id = ?1 ORDER BY rowid", [feat_id])?
        .into_iter()
        .map(|row| row["group_name"].clone())
        .collect())
}

#[utoipa::path(
    get,
    path = "/v1/feats/{slug}",
    tag = "feats",
    summary = "Get a feat",
    description = "Returns a feat with requirements, bonuses, attacks and modifiers.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The feat with its child collections", body = crate::routes::v1::response_schemas::FeatsDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No feat has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn feat_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, feat_records).map(Json)).await
}

pub(crate) fn feat_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut feat = json_row(db, &format!("SELECT {FEAT_COLUMNS} FROM {FEAT_TABLES} WHERE f.id = ?1"), [id])?;
        feat["notes"] = Value::Array(notes_for_owners(db, "feats", &[id])?.remove(&id).unwrap_or_default());
        convert_to_booleans(&mut feat, &["auto_acquire_ignores_requirements"]);
        feat["groups"] = Value::Array(feat_group_names(db, id)?);
        feat["requirements"] = Value::Array(requirements_for(db, "feat", id)?);
        feat["auto_acquire_requirements"] = Value::Array(requirements_for(db, "feat_auto_acquire", id)?);
        let mut conditional_groups =
            json_rows(db, "SELECT id, groups FROM feat_conditional_groups WHERE feat_id = ?1", [id])?;
        for conditional_group in &mut conditional_groups {
            let conditional_group_id = conditional_group["id"].as_i64().unwrap_or(0);
            conditional_group["requirements"] =
                Value::Array(requirements_for(db, "feat_conditional_group", conditional_group_id)?);
            conditional_group.as_object_mut().expect("conditional group").remove("id");
        }
        feat["conditional_groups"] = Value::Array(conditional_groups);
        feat["sub_items"] = Value::Array(json_rows(
            db,
            "SELECT name, icon, description FROM feat_sub_items WHERE feat_id = ?1 ORDER BY sort_order",
            [id],
        )?);
        feat["stances"] = Value::Array(stances_for(db, "feat", id)?);
        feat["dcs"] = Value::Array(dcs_for(db, "feat", id)?);
        feat["attack"] = attack_for(db, "feat", id)?;
        feat["this_attack_modifiers"] = Value::Array(modifiers_for(db, "feat_this_attack", id)?);
        feat["follow_on_modifiers"] = Value::Array(modifiers_for(db, "feat_follow_on", id)?);
        feat["bonuses"] = Value::Array(bonuses_via(db, "feat_effects", "feat_id", id)?);
        feat["modifiers"] = Value::Array(modifiers_for(db, "feat", id)?);
        Ok(feat)
    })
}
