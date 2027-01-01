use super::quest_series::{quest_chains_including, sagas_including};
use super::vocabularies::VocabularySource;
use super::ValueVocabulary;
use crate::db::reference_columns;
use crate::db::{
    convert_to_booleans, grouped_rows, json_row, json_rows, paged_rows_with_filter, paged_table_json, RowSearch,
    TableListSource, WhereClause,
};
use crate::entity_slugs::EntityPath;
use crate::error::ApiError;
use crate::query::{declare_list_parameters, declare_query_parameters, ApiQuery};
use crate::state::AppState;
use axum::extract::State;
use axum::Json;
use ddo_model::enums::EntityKind;
use ddo_model::enums::{LootType, SearchedKind, SourceKind};
use serde_json::Value;
use std::collections::BTreeMap;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(adventure_packs))
        .routes(routes!(adventure_pack_detail))
        .routes(routes!(patrons))
        .routes(routes!(quests))
        .routes(routes!(quest_detail))
}

fn quest_select() -> String {
    let pack = reference_columns(EntityKind::AdventurePack, "p", "pack");
    let patron = reference_columns(EntityKind::Patron, "pt", "patron");
    format!(
        "SELECT q.id, q.name, {pack}, {patron}, q.level, q.epic_level, q.favor, q.is_raid,
        q.epic_name, q.difficulties, q.is_challenge, q.max_level, q.is_free_to_play,
        q.legendary_level, q.zone, q.bestowed_by, q.flagging
   FROM quests q LEFT JOIN adventure_packs p ON p.id = q.pack_id LEFT JOIN patrons pt ON pt.id = q.patron_id"
    )
}
const QUEST_FLAG_COLUMNS: &[&str] = &["is_raid", "is_challenge", "is_free_to_play"];

const ADVENTURE_PACKS_SELECT: &str = "SELECT id, name, is_free_to_play, [update], released FROM adventure_packs";

pub(super) fn adventure_packs_vocabulary() -> VocabularySource {
    VocabularySource::new("name", &["name"], "SELECT id,name FROM adventure_packs")
        .searched_by_card(SearchedKind::AdventurePack)
        .served_by("/v1/adventure-packs", "adventure_packs")
}

const ADVENTURE_PACKS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("is_free_to_play", "is_free_to_play"),
    ("update", "listed.[update]"),
    ("released", "listed.released"),
];

declare_list_parameters!(AdventurePacksParameters, ADVENTURE_PACKS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/adventure-packs",
    tag = "quests",
    summary = "List adventure packs",
    description = "Lists adventure packs with release updates, dates and free-to-play status.",
    params(
        AdventurePacksParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `adventure_packs` page", body = crate::routes::v1::response_schemas::AdventurePacksPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn adventure_packs(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: ADVENTURE_PACKS_SELECT,
            rows_key: "adventure_packs",
            search: ValueVocabulary::AdventurePacks.search(),
            default_order: ValueVocabulary::AdventurePacks.default_order(),
            sortable_fields: ADVENTURE_PACKS_SORT_FIELDS,
            flag_columns: &["is_free_to_play"],
        },
    )
    .await
}

#[utoipa::path(
    get,
    path = "/v1/adventure-packs/{slug}",
    tag = "quests",
    summary = "Get an adventure pack",
    description = "Returns an adventure pack with its quests, challenges and loot.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")),
    responses(
        (status = 200, description = "The adventure pack with the items and augments any of its quests drops", body = crate::routes::v1::response_schemas::AdventurePacksDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No adventure pack has this slug or numeric id", body = crate::error::ErrorBody)
    )
)]
async fn adventure_pack_detail(
    State(state): State<AppState>,
    EntityPath(id): EntityPath,
) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, adventure_pack_records).map(Json)).await
}

pub(crate) fn adventure_pack_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut pack = json_row(db, &format!("{ADVENTURE_PACKS_SELECT} WHERE id = ?1"), [id])?;
        convert_to_booleans(&mut pack, &["is_free_to_play"]);
        pack["items"] = Value::Array(loot_rows(
            db,
            "SELECT i.id, i.name, loot.loot_type, loot.is_rare, loot.chest, i.minimum_level, es.name AS slot
                   FROM sources loot JOIN items i ON i.id = loot.item_id
                   LEFT JOIN equipment_slots es ON es.id = i.slot_id
                  WHERE loot.kind = 'adventure_pack' AND loot.pack_id = ?1 ORDER BY i.name, i.id, loot.loot_type",
            id,
        )?);
        pack["augments"] = Value::Array(loot_rows(
            db,
            "SELECT a.id, a.name, loot.loot_type, loot.is_rare, loot.chest, a.family, a.min_level
                   FROM sources loot JOIN augments a ON a.id = loot.augment_id
                  WHERE loot.kind = 'adventure_pack' AND loot.pack_id = ?1 ORDER BY a.name, a.id, loot.loot_type",
            id,
        )?);
        Ok(pack)
    })
}

const PATRONS_SORT_FIELDS: &[(&str, &str)] = &[("name", "listed.name"), ("slug", "listed.name"), ("id", "listed.id")];

declare_list_parameters!(PatronsParameters, PATRONS_SORT_FIELDS, "", crate::query::NAME_SEARCH);

#[utoipa::path(
    get,
    path = "/v1/patrons",
    tag = "quests",
    summary = "List patrons",
    description = "Lists patrons that award favor for quests.",
    params(
        PatronsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `patrons` page", body = crate::routes::v1::response_schemas::PatronsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn patrons(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    paged_table_json(
        state,
        query,
        TableListSource {
            select_sql: "SELECT id, name FROM patrons",
            rows_key: "patrons",
            search: RowSearch::Name("listed.name"),
            default_order: "listed.name",
            sortable_fields: PATRONS_SORT_FIELDS,
            flag_columns: &[],
        },
    )
    .await
}

pub(super) fn quests_vocabulary() -> VocabularySource {
    VocabularySource::new("slug", &["name"], "SELECT id,name,slug,is_raid FROM quests")
        .searched_by_card(SearchedKind::Quest)
        .served_by("/v1/quests", "quests")
        .for_entities(EntityKind::Quest)
}

const QUESTS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("level", "listed.level"),
    ("epic_level", "listed.epic_level"),
    ("legendary_level", "listed.legendary_level"),
    ("favor", "listed.favor"),
    ("pack", "listed.\"pack.name\""),
    ("patron", "listed.\"patron.name\""),
    ("bestowed_by", "bestowed_by"),
    ("epic_name", "epic_name"),
    ("flagging", "flagging"),
    ("is_challenge", "is_challenge"),
    ("is_free_to_play", "is_free_to_play"),
    ("is_raid", "is_raid"),
    ("max_level", "max_level"),
    ("zone", "zone"),
];

declare_list_parameters!(QuestsParameters, QUESTS_SORT_FIELDS, "");

declare_query_parameters! {
    struct QuestFilters {
        is_raid: Option<bool>,
    }
}

#[utoipa::path(
    get,
    path = "/v1/quests",
    tag = "quests",
    summary = "List quests",
    description = "Lists quests with level, pack, patron and wiki facts.",
    params(
        QuestsParameters,
        QuestFilters,
        ("is_raid" = Option<bool>, Query, description = "Set to true for raids or false for other quests, or omit to list every quest."),
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `quests` page", body = crate::routes::v1::response_schemas::QuestsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn quests(
    State(state): State<AppState>,
    ApiQuery(query, filters): ApiQuery<QuestFilters>,
) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let filters = filters.validated(db)?;
            let mut where_clause = WhereClause::default();
            if let Some(is_raid) = filters.is_raid {
                where_clause.add_bound_condition("listed.is_raid = ?", is_raid);
            }
            let mut page = paged_rows_with_filter(
                db,
                &quest_select(),
                &query,
                ValueVocabulary::Quests.search(),
                ValueVocabulary::Quests.default_order(),
                QUESTS_SORT_FIELDS,
                where_clause,
            )?;
            for row in &mut page.rows {
                convert_to_booleans(row, QUEST_FLAG_COLUMNS);
            }
            Ok(Json(page.into_json("quests")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/quests/{slug}",
    tag = "quests",
    summary = "Get a quest",
    description = "Returns a quest with difficulties, loot, rewards and wiki facts.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")),
    responses(
        (status = 200, description = "The quest with the items and augments it drops", body = crate::routes::v1::response_schemas::QuestsDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No quest has this slug or numeric id", body = crate::error::ErrorBody)
    )
)]
async fn quest_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, quest_records).map(Json)).await
}

pub(crate) fn quest_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut quest = json_row(db, &format!("{} WHERE q.id = ?1", quest_select()), [id])?;
        convert_to_booleans(&mut quest, QUEST_FLAG_COLUMNS);
        quest["items"] = Value::Array(loot_rows(
            db,
            "SELECT i.id, i.name, loot.loot_type, loot.is_rare, loot.chest, i.minimum_level, es.name AS slot
                   FROM sources loot JOIN items i ON i.id = loot.item_id
                   LEFT JOIN equipment_slots es ON es.id = i.slot_id
                  WHERE loot.quest_id = ?1 ORDER BY i.name, i.id, loot.loot_type",
            id,
        )?);
        quest["quest_chains"] = Value::Array(quest_chains_including(db, id)?);
        quest["sagas"] = Value::Array(sagas_including(db, id)?);
        quest["augments"] = Value::Array(loot_rows(
            db,
            "SELECT a.id, a.name, loot.loot_type, loot.is_rare, loot.chest, a.family, a.min_level
                   FROM sources loot JOIN augments a ON a.id = loot.augment_id
                  WHERE loot.quest_id = ?1 ORDER BY a.name, a.id, loot.loot_type",
            id,
        )?);
        Ok(quest)
    })
}

fn loot_rows(db: &rusqlite::Connection, sql: &str, source_id: i64) -> Result<Vec<Value>, ApiError> {
    let mut loot_rows = json_rows(db, sql, [source_id])?;
    for loot_row in &mut loot_rows {
        convert_to_booleans(loot_row, &["is_rare"]);
    }
    Ok(loot_rows)
}

pub(super) fn quests_dropping_via_many(
    db: &rusqlite::Connection,
    loot_id_column: &str,
    loot_ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let pack = reference_columns(EntityKind::AdventurePack, "ap", "pack");
    let patron = reference_columns(EntityKind::Patron, "pt", "patron");
    let mut quests = grouped_rows(
        db,
        loot_ids,
        &format!(
            "SELECT loot.{loot_id_column} AS owner_id, q.id, q.slug, q.name, q.level, q.epic_level, q.is_raid,
                q.difficulties, q.is_free_to_play, {pack}, {patron},
                loot.loot_type, loot.is_rare, loot.chest
           FROM sources loot JOIN quests q ON q.id = loot.quest_id
           LEFT JOIN adventure_packs ap ON ap.id = q.pack_id LEFT JOIN patrons pt ON pt.id = q.patron_id
          WHERE loot.kind = 'quest' AND loot.{loot_id_column} IN ({{ids}}) ORDER BY owner_id, q.name, loot.loot_type"
        ),
    )?;
    for rows in quests.values_mut() {
        for quest in rows {
            convert_to_booleans(quest, &["is_raid", "is_free_to_play", "is_rare"]);
        }
    }
    Ok(quests)
}

pub(super) fn adventure_packs_dropping_via_many(
    db: &rusqlite::Connection,
    loot_id_column: &str,
    loot_ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let mut adventure_packs = grouped_rows(
        db,
        loot_ids,
        &format!(
            "SELECT loot.{loot_id_column} AS owner_id, p.id, p.slug, p.name, loot.loot_type, loot.is_rare, loot.chest
           FROM sources loot JOIN adventure_packs p ON p.id = loot.pack_id
          WHERE loot.kind = 'adventure_pack' AND loot.{loot_id_column} IN ({{ids}})
          ORDER BY owner_id, p.name, loot.loot_type, loot.is_rare, loot.chest"
        ),
    )?;
    for rows in adventure_packs.values_mut() {
        for adventure_pack in rows {
            convert_to_booleans(adventure_pack, &["is_rare"]);
            if let Some(pack_name) = adventure_pack["name"].as_str() {
                adventure_pack["wiki_url"] = Value::String(wiki_page_url(pack_name));
            }
        }
    }
    Ok(adventure_packs)
}

fn loot_label(source: &Value) -> Option<&'static str> {
    let kind = SourceKind::ALL.iter().find(|kind| source["kind"] == kind.as_str())?;
    match kind {
        SourceKind::Quest if source["loot_type"] == LootType::Raid.as_str() => Some("Raid"),
        SourceKind::Quest if source["loot_type"] == LootType::Reward.as_str() => Some("End reward"),
        SourceKind::Quest | SourceKind::Starter => None,
        SourceKind::QuestChain => Some("Chain end reward"),
        SourceKind::Saga => Some("Saga reward"),
        SourceKind::AdventurePack => Some("Anywhere in the pack"),
        SourceKind::Challenge => Some("Challenge rewards"),
        SourceKind::CraftingSystem => Some("Crafted at"),
        SourceKind::Vendor => Some("Sold by"),
        SourceKind::Event => Some("Event reward"),
    }
}

pub(super) fn sources_via_many(
    db: &rusqlite::Connection,
    loot_id_column: &str,
    loot_ids: &[i64],
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let mut sources = grouped_rows(
        db,
        loot_ids,
        &format!(
            "SELECT loot.{loot_id_column} AS owner_id, loot.kind,
                COALESCE(q.id, c.id, s.id, p.id, cs.id, v.id, e.id) AS id,
                COALESCE(q.slug, c.slug, s.slug, p.slug, cs.slug, v.slug, e.slug) AS slug,
                COALESCE(q.name, c.name, s.name, p.name, cs.name, v.name, e.name,
                         'Starter gear at level ' || loot.character_level) AS name,
                loot.loot_type, loot.chest, loot.is_rare, loot.tier, loot.character_level,
                CASE WHEN loot.item_id IS NOT NULL THEN loot.no_recipe_reason END AS no_recipe_reason,
                COALESCE(c.wiki_url, s.wiki_url, cs.page, v.wiki_url, e.wiki_url) AS wiki_url
           FROM sources loot LEFT JOIN quests q ON q.id = loot.quest_id
           LEFT JOIN quest_chains c ON c.id = loot.chain_id LEFT JOIN sagas s ON s.id = loot.saga_id
           LEFT JOIN adventure_packs p ON p.id = loot.pack_id
           LEFT JOIN crafting_systems cs ON cs.id = loot.crafting_system_id
           LEFT JOIN vendors v ON v.id = loot.vendor_id LEFT JOIN events e ON e.id = loot.event_id
          WHERE loot.{loot_id_column} IN ({{ids}})
          ORDER BY owner_id,
                   CASE loot.kind WHEN 'quest' THEN 1 WHEN 'quest_chain' THEN 2 WHEN 'saga' THEN 3
                                  WHEN 'adventure_pack' THEN 4 WHEN 'challenge' THEN 5
                                  WHEN 'crafting_system' THEN 6 WHEN 'vendor' THEN 7 WHEN 'event' THEN 8
                                  ELSE 9 END,
                   name, loot.loot_type,
                   CASE loot.tier WHEN 'heroic' THEN 1 WHEN 'epic' THEN 2 WHEN 'legendary' THEN 3 ELSE 4 END"
        ),
    )?;
    let recipes = super::crafting::source_recipes(db, loot_ids, loot_id_column)?;
    let mut prices =
        super::cost_lines::vendor_prices(db, if loot_id_column == "item_id" { "item" } else { "augment" }, loot_ids)?;
    for (owner_id, rows) in &mut sources {
        for source in rows {
            source["loot_label"] = Value::from(loot_label(source));
            source["recipes"] = Value::Array(if source["kind"] == "crafting_system" {
                recipes
                    .get(owner_id)
                    .into_iter()
                    .flatten()
                    .filter(|entry| Some(entry.system_id) == source["id"].as_i64())
                    .map(|entry| entry.recipe.clone())
                    .collect()
            } else {
                Vec::new()
            });
            if !source["recipes"].as_array().unwrap().is_empty() {
                source["no_recipe_reason"] = Value::Null;
            }
            source["price"] = Value::Array(if source["kind"] == "vendor" {
                prices.remove(&(*owner_id, source["id"].as_i64().unwrap())).unwrap_or_default()
            } else {
                Vec::new()
            });
            convert_to_booleans(source, &["is_rare"]);
            if source["wiki_url"].is_null() && source["kind"] != "starter" {
                if let Some(source_name) = source["name"].as_str() {
                    source["wiki_url"] = Value::String(wiki_page_url(source_name));
                }
            }
        }
    }
    Ok(sources)
}

pub(super) fn wiki_page_url(page_name: &str) -> String {
    let encoded_page_name: String = page_name
        .replace(' ', "_")
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect();
    format!("https://ddowiki.com/page/{encoded_page_name}")
}
