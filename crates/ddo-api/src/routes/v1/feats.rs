use super::vocabularies::VocabularySource;
use crate::db::coalesced_reference_columns;
use crate::db::RowSearch;
use crate::db::{
    attach_ability_children, attach_requirements, attach_rows, convert_to_booleans, feat_bonuses, group_by_owner,
    grouped_rows, json_rows, notes_for_owners, records_by_row_id, row_ids, sql_integer_list, NamedRows, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EntityKind;
use ddo_model::enums::SearchedKind;
use ddo_model::enums::{AbilityOwner, FeatSource};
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

fn feat_columns() -> String {
    let source = coalesced_reference_columns((EntityKind::Class, "c"), (EntityKind::Race, "r"), "source");
    format!("f.id, f.name, f.source_kind, {source},
                       f.description, f.icon, f.acquire, f.max_times_acquire, f.sphere, f.auto_acquire_ignores_requirements")
}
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
    ("source_slug", "\"source.slug\""),
    ("source_name", "\"source.name\""),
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
                columns: &feat_columns(),
                tables: FEAT_TABLES,
                search: RowSearch::Card(SearchedKind::Feat, "f.id"),
                default_order: "f.name, f.source_kind, f.slug",
                sortable_fields: FEATS_SORT_FIELDS,
                tie_order: None,
            };
            let mut page = list.page(db, &query, where_clause)?;
            attach_feat_groups(db, &mut page.rows)?;
            Ok(Json(page.into_json("feats")))
        })
        .await
}

fn attach_feat_groups(db: &rusqlite::Connection, feats: &mut [Value]) -> Result<(), ApiError> {
    let ids = row_ids(feats);
    let mut groups = grouped_rows(
        db,
        &ids,
        "SELECT feat_id AS owner_id, group_name FROM feat_groups WHERE feat_id IN ({ids}) ORDER BY feat_id, rowid",
    )?;
    for (id, feat) in ids.into_iter().zip(feats) {
        convert_to_booleans(feat, &["auto_acquire_ignores_requirements"]);
        feat["groups"] = Value::Array(
            groups.remove(&id).unwrap_or_default().into_iter().map(|mut row| row["group_name"].take()).collect(),
        );
    }
    Ok(())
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
    let ids_sql = sql_integer_list(ids);
    let mut feats =
        json_rows(db, &format!("SELECT {} FROM {FEAT_TABLES} WHERE f.id IN ({ids_sql})", feat_columns()), [])?;
    attach_feat_groups(db, &mut feats)?;
    attach_ability_children(db, AbilityOwner::Feat, &mut feats)?;
    attach_requirements(db, "feat_auto_acquire", &mut feats, "auto_acquire_requirements")?;
    let mut feats = records_by_row_id(feats);
    let mut groups = json_rows(db, &format!("SELECT feat_id AS owner_id, id, groups FROM feat_conditional_groups WHERE feat_id IN ({ids_sql}) ORDER BY feat_id, id"), [])?;
    attach_requirements(db, "feat_conditional_group", &mut groups, "requirements")?;
    for group in &mut groups {
        group.as_object_mut().unwrap().remove("id");
    }
    attach_rows(&mut feats, "conditional_groups", group_by_owner(groups)?);
    let sub_items = grouped_rows(db, ids, "SELECT feat_id AS owner_id, name, icon, description FROM feat_sub_items WHERE feat_id IN ({ids}) ORDER BY feat_id, sort_order")?;
    attach_rows(&mut feats, "sub_items", sub_items);
    attach_rows(&mut feats, "notes", notes_for_owners(db, "feats", ids)?);
    attach_rows(&mut feats, "bonuses", feat_bonuses(db, ids)?);
    Ok(feats)
}
