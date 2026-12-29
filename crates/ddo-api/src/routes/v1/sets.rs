use super::vocabularies::VocabularySource;
use super::ValueVocabulary;
use crate::db::reference_columns;
use crate::db::{
    attach_rows, convert_to_booleans, effects_via, grouped_rows, json_rows, modifiers_for_owners, notes_for_owners,
    paged_rows_with_filter, sql_integer_list, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery, EntityFilter};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EntityKind;
use ddo_model::enums::{ModifierSource, SearchedKind};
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
    VocabularySource::new("name", &["name"], "SELECT id,name FROM set_bonuses")
        .searched_by_card(SearchedKind::Set)
        .served_by("/v1/sets", "sets")
}

static FILIGREE_SELECT: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        "SELECT f.id, f.name, f.description, f.icon, f.menu, {}
    FROM filigrees f LEFT JOIN set_bonuses s ON s.id = f.set_id",
        reference_columns(EntityKind::Set, "s", "set")
    )
});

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
        .without_menu()
        .served_by("/v1/sets", "sets")
        .for_entities(EntityKind::Set)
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
                ValueVocabulary::Sets.search(),
                ValueVocabulary::Sets.default_order(),
                SETS_SORT_FIELDS,
                where_clause,
            )?;
            if full_view {
                let ids = page.rows.iter().map(|set| set["id"].as_i64().unwrap()).collect::<Vec<_>>();
                let mut records = set_records(db, &ids)?;
                for (id, set) in ids.into_iter().zip(&mut page.rows) {
                    *set = records.remove(&id).ok_or(ApiError::NotFound)?;
                }
            } else {
                for set in &mut page.rows {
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
    state.read_db(move |db| crate::db::detail(db, id, set_records).map(Json)).await
}

pub(crate) fn set_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    let mut sets = crate::db::Records::new();
    for mut set in json_rows(
        db,
        &format!("SELECT id,name,icon,is_filigree_set FROM set_bonuses WHERE id IN ({})", sql_integer_list(ids)),
        [],
    )? {
        convert_to_booleans(&mut set, &["is_filigree_set"]);
        sets.insert(set["id"].as_i64().unwrap(), set);
    }
    attach_rows(&mut sets, "notes", notes_for_owners(db, "set_bonuses", ids)?);
    let mut tiers = grouped_rows(
        db,
        ids,
        "SELECT set_id AS owner_id,id,equipped_count
         FROM set_bonus_tiers WHERE set_id IN ({ids}) ORDER BY set_id,equipped_count",
    )?;
    let tier_ids = tiers.values().flatten().map(|tier| tier["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let mut effects = effects_via(
        db,
        "set_bonus_tier_effects",
        "tier_id",
        &format!("j.tier_id IN ({})", sql_integer_list(&tier_ids)),
        [],
    )?;
    let mut modifiers = modifiers_for_owners(db, "set_bonus_tier", &tier_ids)?;
    for tier in tiers.values_mut().flatten() {
        let id = tier.as_object_mut().unwrap().remove("id").unwrap().as_i64().unwrap();
        tier["effects"] = Value::Array(effects.remove(&id).unwrap_or_default());
        tier["modifiers"] = Value::Array(modifiers.remove(&id).unwrap_or_default());
    }
    attach_rows(&mut sets, "tiers", tiers);
    attach_rows(
        &mut sets,
        "items",
        grouped_rows(
            db,
            ids,
            "SELECT sbi.set_id AS owner_id,i.id,i.name,es.name AS slot,i.minimum_level
         FROM set_bonus_items sbi JOIN items i ON i.id=sbi.item_id
         JOIN equipment_slots es ON es.id=i.slot_id WHERE sbi.set_id IN ({ids}) ORDER BY sbi.set_id,i.name",
        )?,
    );
    attach_rows(&mut sets,"augments",grouped_rows(db,ids,
        "SELECT sba.set_id AS owner_id,a.id,a.name,a.min_level FROM set_bonus_augments sba JOIN augments a ON a.id=sba.augment_id
         WHERE sba.set_id IN ({ids}) ORDER BY sba.set_id,a.name,a.id")?);
    let mut filigrees = json_rows(
        db,
        &format!("{} WHERE f.set_id IN ({}) ORDER BY f.name", *FILIGREE_SELECT, sql_integer_list(ids)),
        [],
    )?;
    crate::db::attach_modifiers(db, "filigree", &mut filigrees)?;
    let mut pieces = std::collections::BTreeMap::<i64, Vec<Value>>::new();
    for piece in filigrees {
        pieces.entry(piece["set"]["id"].as_i64().unwrap()).or_default().push(piece);
    }
    attach_rows(&mut sets, "filigrees", pieces);
    Ok(sets)
}

pub(crate) static FILIGREES: std::sync::LazyLock<crate::db::CardList> =
    std::sync::LazyLock::new(|| crate::db::CardList {
        kind: SearchedKind::Filigree,
        select_sql: &FILIGREE_SELECT,
        modifiers: Some(ModifierSource::Filigree),
    });

const FILIGREES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("menu", "listed.menu"),
    ("set", "listed.\"set.name\""),
    ("set_name", "listed.\"set.name\""),
    ("description", "description"),
    ("icon", "icon"),
    ("set_id", "listed.\"set.id\""),
    ("set_slug", "listed.\"set.slug\""),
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
    FILIGREES.page(state, query, "listed.name", FILIGREES_SORT_FIELDS).await
}

pub(crate) static GEMS: crate::db::CardList = crate::db::CardList {
    kind: SearchedKind::SentientGem,
    select_sql: "SELECT id, name, icon, description FROM sentient_gems",
    modifiers: None,
};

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
    GEMS.page(state, query, "listed.name", SENTIENT_GEMS_SORT_FIELDS).await
}
