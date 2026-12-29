use super::vocabularies::VocabularySource;
use super::ValueVocabulary;
use crate::db::paged_rows;
use crate::db::reference_columns;
use crate::db::{convert_to_booleans, json_row, json_rows};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EntityKind;
use ddo_model::enums::SearchedKind;
use serde_json::{Map, Value};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(classes)).routes(routes!(class_detail))
}

fn class_columns() -> String {
    format!("classes.id, classes.name, {},
                             classes.not_heroic, classes.description, classes.small_icon, classes.large_icon,
                             classes.skill_points, classes.hit_points, classes.alignments, classes.fortitude, classes.reflex,
                             classes.will, classes.bab, classes.spell_points_per_level, classes.casting_stats, classes.class_specific_feat_types",reference_columns(EntityKind::Class,"base","base_class"))
}
const CLASS_TABLES: &str = "classes LEFT JOIN classes base ON base.id = classes.base_class_id";

pub(super) fn classes_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["name"], "SELECT id,name FROM classes")
        .searched_by_card(SearchedKind::Class)
        .served_by("/v1/classes", "classes")
}

const CLASSES_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("base_class", "listed.\"base_class.name\""),
    ("skill_points", "listed.skill_points"),
    ("hit_points", "listed.hit_points"),
    ("base_class_id", "listed.\"base_class.id\""),
    ("base_class_slug", "listed.\"base_class.slug\""),
    ("description", "description"),
    ("fortitude", "fortitude"),
    ("large_icon", "large_icon"),
    ("not_heroic", "not_heroic"),
    ("reflex", "reflex"),
    ("small_icon", "small_icon"),
    ("will", "will"),
];

declare_list_parameters!(ClassesParameters, CLASSES_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/classes",
    tag = "classes",
    summary = "List classes",
    description = "Lists classes with base class, saves and hit points.",
    params(
        ClassesParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `classes` page", body = crate::routes::v1::response_schemas::ClassesPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn classes(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let select_sql = format!("SELECT {} FROM {CLASS_TABLES}", class_columns());
            let mut page = paged_rows(
                db,
                &select_sql,
                &query,
                ValueVocabulary::Classes.search(),
                ValueVocabulary::Classes.default_order(),
                CLASSES_SORT_FIELDS,
            )?;
            for row in &mut page.rows {
                convert_to_booleans(row, &["not_heroic"]);
            }
            Ok(Json(page.into_json("classes")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/classes/{slug}",
    tag = "classes",
    summary = "Get a class",
    description = "Returns a class with progression, feat slots and spell lists.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")), responses((status = 200, description = "The class with its child collections", body = crate::routes::v1::response_schemas::ClassesDetailResponse), (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No class has this slug or numeric id", body = crate::error::ErrorBody))
)]
async fn class_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, class_records).map(Json)).await
}

pub(crate) fn class_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut class =
            json_row(db, &format!("SELECT {} FROM {CLASS_TABLES} WHERE classes.id = ?1", class_columns()), [id])?;
        convert_to_booleans(&mut class, &["not_heroic"]);
        let skills_in = |skill_table: &str| -> Result<Vec<Value>, ApiError> {
            Ok(json_rows(db, &format!("SELECT skill FROM {skill_table} WHERE class_id = ?1 ORDER BY skill"), [id])?
                .into_iter()
                .map(|row| row["skill"].clone())
                .collect())
        };
        class["class_skills"] = Value::Array(skills_in("class_skills")?);
        class["auto_buy_skills"] = Value::Array(skills_in("class_auto_buy_skills")?);

        let mut spell_slots_by_class_level: Map<String, Value> = Map::new();
        for row in json_rows(db, "SELECT class_level, spell_level, slots FROM class_spell_slots WHERE class_id = ?1 ORDER BY class_level, spell_level", [id])? {
                let class_level = row["class_level"].as_i64().unwrap_or(0).to_string();
                let slots_at_level = spell_slots_by_class_level.entry(class_level).or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(slot_counts) = slots_at_level {
                    slot_counts.push(row["slots"].clone());
                }
            }
        class["spell_slots"] = Value::Object(spell_slots_by_class_level);
        class["spells"] = Value::Array(json_rows(
                db,
                "SELECT class_spells.spell_name AS name, class_spells.spell_level, class_spells.cost, class_spells.max_caster_level, class_spells.spell_id AS id, spells.slug FROM class_spells LEFT JOIN spells ON spells.id = class_spells.spell_id WHERE class_id = ?1 ORDER BY spell_level, spell_name",
                [id],
            )?);
        let mut feat_slots = json_rows(db, "SELECT level, feat_type, auto_populate, singular, update_list FROM class_feat_slots WHERE class_id = ?1 ORDER BY level, sort_order", [id])?;
        for feat_slot in &mut feat_slots {
            convert_to_booleans(feat_slot, &["auto_populate", "singular"]);
        }
        class["feat_slots"] = Value::Array(feat_slots);
        class["automatic_feats"] = Value::Array(json_rows(
                db,
                "SELECT level, feat_name AS name, feat_id AS id, feats.slug FROM class_auto_feats LEFT JOIN feats ON feats.id = class_auto_feats.feat_id WHERE class_id = ?1 ORDER BY level, feat_name",
                [id],
            )?);
        class["feats"] = Value::Array(json_rows(
                db,
                "SELECT id, name, description, icon, acquire, max_times_acquire FROM feats WHERE source_kind = 'class' AND source_id = ?1 ORDER BY name, description, slug",
                [id],
            )?);
        Ok(class)
    })
}
