use super::cost_lines::{attach_cost_definitions, vendor_prices, CostDefinitionOwner};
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
use rusqlite::Connection;
use serde_json::Value;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

pub(super) fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(vendors))
        .routes(routes!(vendor_detail))
        .routes(routes!(events))
        .routes(routes!(event_detail))
}

fn vendor_select() -> String {
    let pack = reference_columns(EntityKind::AdventurePack, "p", "pack");
    let quest = reference_columns(EntityKind::Quest, "q", "quest");
    let event = reference_columns(EntityKind::Event, "e", "event");
    format!(
        "SELECT v.id,v.name,v.location,{pack},{quest},{event},v.wiki_url,
        (SELECT COUNT(*) FROM vendor_offers WHERE vendor_id=v.id AND owner_kind='item') AS item_count,
        (SELECT COUNT(*) FROM vendor_offers WHERE vendor_id=v.id AND owner_kind='augment') AS augment_count
        FROM vendors v LEFT JOIN quests q ON q.id=v.quest_id LEFT JOIN events e ON e.id=v.event_id
        LEFT JOIN adventure_packs p ON p.id=COALESCE(v.pack_id,q.pack_id)"
    )
}

const EVENT_SELECT: &str = "SELECT e.id,e.name,e.wiki_url,
        COALESCE(rewards.item_count,0) AS item_count, COALESCE(rewards.augment_count,0) AS augment_count
        FROM events e LEFT JOIN (
            SELECT event_id, COUNT(DISTINCT item_id) AS item_count, COUNT(DISTINCT augment_id) AS augment_count
            FROM source_places WHERE event_id IS NOT NULL GROUP BY event_id
        ) rewards ON rewards.event_id=e.id";

const VENDORS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("pack", "listed.\"pack.name\""),
    ("location", "listed.location"),
    ("quest", r#"listed."quest.name""#),
    ("event", r#"listed."event.name""#),
    ("item_count", "listed.item_count"),
    ("augment_count", "listed.augment_count"),
    ("wiki_url", "wiki_url"),
];

declare_list_parameters!(VendorsParameters, VENDORS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/vendors",
    tag = "sources",
    summary = "List vendors",
    description = "Lists vendors and the numbers of items and augments each offers.",
    params(
        VendorsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `vendors` page", body = crate::routes::v1::response_schemas::VendorsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn vendors(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let select_sql = &vendor_select();
            let page = paged_rows(
                db,
                select_sql,
                &query,
                RowSearch::Card(SearchedKind::Vendor, "listed.id"),
                "listed.name",
                VENDORS_SORT_FIELDS,
            )?;

            Ok(Json(page.into_json("vendors")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/vendors/{slug}",
    tag = "sources",
    summary = "Get a vendor",
    description = "Returns a vendor and its offered items and augments with structured prices and the item lists and rules those prices use.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")),
    responses(
        (status = 200, description = "The vendor with the items it offers", body = crate::routes::v1::response_schemas::VendorsDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No vendor has this slug or numeric id", body = crate::error::ErrorBody)
    )
)]
async fn vendor_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, vendor_records).map(Json)).await
}

pub(crate) fn vendor_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut vendor = json_row(db, &format!("{} WHERE v.id = ?1", vendor_select()), [id])?;
        attach_loot(db, &mut vendor, EntityKind::Vendor, id)?;
        attach_cost_definitions(db, &mut vendor, CostDefinitionOwner::Vendor(id))?;
        Ok(vendor)
    })
}

const EVENTS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("item_count", "listed.item_count"),
    ("augment_count", "listed.augment_count"),
    ("wiki_url", "wiki_url"),
];

declare_list_parameters!(EventsParameters, EVENTS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/events",
    tag = "sources",
    summary = "List events",
    description = "Lists events and the numbers of items and augments each rewards.",
    params(
        EventsParameters,
    ),
    responses((status = 200, description = "`total`, `limit`, `offset` and the `events` page", body = crate::routes::v1::response_schemas::EventsPageResponse),
        (status = 400, description = "Invalid sort field or malformed query parameter", body = crate::error::ErrorBody))
)]
async fn events(State(state): State<AppState>, ApiQuery(query, _): ApiQuery) -> Result<Json<Value>, ApiError> {
    state
        .read_db(move |db| {
            let select_sql = EVENT_SELECT;
            let page = paged_rows(
                db,
                select_sql,
                &query,
                RowSearch::Card(SearchedKind::Event, "listed.id"),
                "listed.name",
                EVENTS_SORT_FIELDS,
            )?;

            Ok(Json(page.into_json("events")))
        })
        .await
}

#[utoipa::path(
    get,
    path = "/v1/events/{slug}",
    tag = "sources",
    summary = "Get an event",
    description = "Returns an event with its rewards and vendor offers.",
    params(("slug" = String, Path, description = "Current entity slug or numeric id from the corresponding list.")),
    responses(
        (status = 200, description = "The event with the items it rewards", body = crate::routes::v1::response_schemas::EventsDetailResponse),
        (status = 308, description = "Renamed slug; follow Location to its current slug."), (status = 404, description = "No event has this slug or numeric id", body = crate::error::ErrorBody)
    )
)]
async fn event_detail(State(state): State<AppState>, EntityPath(id): EntityPath) -> Result<Json<Value>, ApiError> {
    state.read_db(move |db| crate::db::detail(db, id, event_records).map(Json)).await
}

pub(crate) fn event_records(db: &rusqlite::Connection, ids: &[i64]) -> Result<crate::db::Records, ApiError> {
    crate::db::records_by_id(ids, |id| {
        let mut event = json_row(db, &format!("{EVENT_SELECT} WHERE e.id = ?1"), [id])?;
        attach_loot(db, &mut event, EntityKind::Event, id)?;
        Ok(event)
    })
}

pub(super) fn attach_loot(db: &Connection, detail: &mut Value, place: EntityKind, id: i64) -> Result<(), ApiError> {
    let vendor = reference_columns(EntityKind::Vendor, "v", "vendor");
    let quest_columns = format!(",loot.chest,loot.loot_type,{vendor}");
    let event_columns = format!(",{vendor}");
    let (extra, from, filter, order) = match place {
        EntityKind::Vendor => ("", "sources loot", "loot.vendor_id", ""),
        EntityKind::Quest | EntityKind::Event => {
            let extra = if place == EntityKind::Quest { &quest_columns } else { &event_columns };
            let filter = if place == EntityKind::Quest { "loot.quest_id" } else { "loot.event_id" };
            let order = if place == EntityKind::Quest { ",loot.loot_type,v.name" } else { ",v.name" };
            (extra.as_str(), "source_places loot LEFT JOIN vendors v ON v.id=loot.vendor_id", filter, order)
        }
        _ => unreachable!(),
    };
    for (kind, list, columns, slot) in [
        (
            "item",
            "items",
            "product.minimum_level,es.name AS slot",
            "LEFT JOIN equipment_slots es ON es.id=product.slot_id",
        ),
        ("augment", "augments", "product.family,product.min_level", ""),
    ] {
        let mut rows = json_rows(
            db,
            &format!(
                "SELECT product.id, product.name, loot.is_rare, {columns}{extra}
            FROM {from} JOIN {list} product ON product.id=loot.{kind}_id {slot}
            WHERE {filter}=?1 ORDER BY product.name,product.id{order}"
            ),
            [id],
        )?;
        let ids = rows
            .iter()
            .filter(|row| place == EntityKind::Vendor || !row["vendor"].is_null())
            .map(|row| row["id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        let prices = vendor_prices(db, kind, &ids)?;
        for row in &mut rows {
            convert_to_booleans(row, &["is_rare"]);
            let vendor_id = if place == EntityKind::Vendor { Some(id) } else { row["vendor"]["id"].as_i64() };
            row["price"] = Value::Array(
                vendor_id
                    .and_then(|vendor_id| prices.get(&(row["id"].as_i64().unwrap(), vendor_id)))
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        detail[list] = Value::Array(rows);
    }
    Ok(())
}
