use crate::db::paged_rows;
use crate::db::reference_columns;
use crate::db::RowSearch;
use crate::db::{convert_to_booleans, json_row, json_rows};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EntityKind;
use ddo_model::enums::SearchedKind;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(races)).routes(routes!(race_detail))
}

const RACE_COLUMNS: &str = "id, name, short_name, description, starting_world, build_points, iconic_class, is_construct, no_past_life, skill_points";
const RACE_FLAG_COLUMNS: &[&str] = &["is_construct", "no_past_life"];

const RACES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("starting_world", "listed.starting_world"),
    ("build_points", "listed.build_points"),
    ("skill_points", "listed.skill_points"),
    ("description", "description"),
    ("iconic_class", "iconic_class"),
    ("is_construct", "is_construct"),
    ("no_past_life", "no_past_life"),
    ("short_name", "short_name"),
];

declare_list_parameters!(RacesParameters, RACES_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/races",
    tag = "races",
    summary = "List races",
    description = "Lists playable races with starting traits and build costs.",
    params(
        RacesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `races` page", body = crate::routes::v1::response_schemas::RacesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn races(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let select_sql = format!("SELECT {RACE_COLUMNS} FROM races");
            let mut page = paged_rows(
                db,
                &select_sql,
                &query,
                RowSearch::Card(SearchedKind::Race, "listed.id"),
                "listed.name",
                RACES_SORT_FIELDS,
            )?;
            for row in &mut page.rows {
                convert_to_booleans(row, RACE_FLAG_COLUMNS);
            }
            Ok(Json(page.into_json("races")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/races/{slug}",
    tag = "races",
    summary = "Get a race",
    description = "Returns a race with ability modifiers, granted feats and racial feats.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The race with its child collections", body = crate::routes::v1::response_schemas::RacesDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No race has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn race_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, race_records).map(Json)).await
}

pub(crate) fn race_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut race = json_row(db, &format!("SELECT {RACE_COLUMNS} FROM races WHERE id = ?1"), [id])?;
        convert_to_booleans(&mut race, RACE_FLAG_COLUMNS);
        race["ability_modifiers"] = Value::Array(json_rows(
                db,
                &format!("SELECT {}, m.modifier FROM race_ability_modifiers m JOIN effects s ON s.id = m.stat_id WHERE m.race_id = ?1 ORDER BY m.sort_order",reference_columns(EntityKind::Effect,"s","stat")),
                [id],
            )?);
        race["granted_feats"] = Value::Array(json_rows(
                db,
                "SELECT g.feat_name AS name, g.feat_id AS id, f.slug FROM race_granted_feats g LEFT JOIN feats f ON f.id = g.feat_id WHERE g.race_id = ?1 ORDER BY g.sort_order",
                [id],
            )?);
        race["feats"] = Value::Array(json_rows(
                db,
                "SELECT id, name, description, icon, acquire, max_times_acquire FROM feats WHERE source_kind = 'race' AND source_id = ?1 ORDER BY name, slug",
                [id],
            )?);
        race["feat_slots"] = Value::Array(json_rows(
            db,
            "SELECT level, feat_type, update_list FROM race_feat_slots WHERE race_id = ?1 ORDER BY level",
            [id],
        )?);
        race["auto_buy_skills"] = Value::Array(
            json_rows(db, "SELECT skill FROM race_auto_buy_skills WHERE race_id = ?1 ORDER BY skill", [id])?
                .into_iter()
                .map(|row| row["skill"].clone())
                .collect(),
        );
        Ok(race)
    })
}
