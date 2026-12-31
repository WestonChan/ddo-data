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
    format!(
        "SELECT v.id, v.name, v.location, {pack}, v.wiki_url,
        (SELECT COUNT(*) FROM sources vi WHERE vi.kind = 'vendor' AND vi.vendor_id = v.id) AS item_count
   FROM vendors v LEFT JOIN adventure_packs p ON p.id = v.pack_id"
    )
}

const EVENT_SELECT: &str = "SELECT e.id, e.name, e.wiki_url,
        (SELECT COUNT(*) FROM sources ei WHERE ei.kind = 'event' AND ei.event_id = e.id) AS item_count
   FROM events e";

const VENDORS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("pack", "listed.\"pack.name\""),
    ("location", "listed.location"),
    ("item_count", "listed.item_count"),
    ("wiki_url", "wiki_url"),
];

declare_list_parameters!(VendorsParameters, VENDORS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/vendors",
    tag = "sources",
    summary = "List vendors",
    description = "Lists vendors and the number of items each offers.",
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
    description = "Returns a vendor and its offered items with structured prices and the item lists and rules those prices use.",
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
        let mut items = offered_items(
            db,
            "SELECT i.id, i.name, vi.is_rare, i.minimum_level, es.name AS slot
                   FROM sources vi JOIN items i ON i.id = vi.item_id LEFT JOIN equipment_slots es ON es.id = i.slot_id
                  WHERE vi.kind = 'vendor' AND vi.vendor_id = ?1 ORDER BY i.name, i.id",
            id,
        )?;
        let item_ids: Vec<i64> = items.iter().filter_map(|item| item["id"].as_i64()).collect();
        let mut prices = vendor_prices(db, "item", &item_ids)?;
        for item in &mut items {
            item["price"] = Value::Array(prices.remove(&(item["id"].as_i64().unwrap(), id)).unwrap_or_default());
        }
        vendor["items"] = Value::Array(items);
        attach_cost_definitions(db, &mut vendor, CostDefinitionOwner::Vendor(id))?;
        Ok(vendor)
    })
}

const EVENTS_SORT_FIELDS: &[(&str, &str)] = &[
    ("name", "listed.name"),
    ("slug", "listed.name"),
    ("id", "listed.id"),
    ("item_count", "listed.item_count"),
    ("wiki_url", "wiki_url"),
];

declare_list_parameters!(EventsParameters, EVENTS_SORT_FIELDS, "");

#[utoipa::path(
    get,
    path = "/v1/events",
    tag = "sources",
    summary = "List events",
    description = "Lists events and the number of items each rewards.",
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
    description = "Returns an event with its page and rewarded items.",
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
        event["items"] = Value::Array(offered_items(
            db,
            "SELECT i.id, i.name, ei.is_rare, i.minimum_level, es.name AS slot
                   FROM sources ei JOIN items i ON i.id = ei.item_id LEFT JOIN equipment_slots es ON es.id = i.slot_id
                  WHERE ei.kind = 'event' AND ei.event_id = ?1 ORDER BY i.name, i.id",
            id,
        )?);
        Ok(event)
    })
}

fn offered_items(db: &Connection, sql: &str, source_id: i64) -> Result<Vec<Value>, ApiError> {
    let mut items = json_rows(db, sql, [source_id])?;
    for item in &mut items {
        convert_to_booleans(item, &["is_rare"]);
    }
    Ok(items)
}
