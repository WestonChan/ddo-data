use crate::db::grouped_rows;
use crate::error::ApiError;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::BTreeMap;

pub(super) enum CraftingCostOwner {
    Recipe,
    Step,
}

pub(super) fn crafting_costs(
    db: &Connection,
    ids: &[i64],
    owner: CraftingCostOwner,
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let (table, owner_column, context_columns, order_columns) = match owner {
        CraftingCostOwner::Recipe => {
            ("crafting_recipe_effective_costs", "recipe_id", "cost.from_step", "cost.from_step,cost.sort_order")
        }
        CraftingCostOwner::Step => {
            ("crafting_step_costs", "step_id", "1 AS from_step,cost.tier AS grade", "cost.sort_order")
        }
    };
    grouped_rows(
        db,
        ids,
        &format!(
            "SELECT cost.{owner_column} AS owner_id,{context_columns},{},
                COALESCE(accepted_ingredient.tier,cost.tier) AS tier,cost.quantity
         FROM (SELECT *,NULL AS currency_id FROM {table}) cost {}
         WHERE cost.{owner_column} IN ({{ids}})
         ORDER BY cost.{owner_column},{order_columns}",
            ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
            ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str()
        ),
    )
}

pub(super) fn vendor_prices(db: &Connection, item_ids: &[i64]) -> Result<BTreeMap<(i64, i64), Vec<Value>>, ApiError> {
    let rows = grouped_rows(
        db,
        item_ids,
        &format!(
            "SELECT offer.item_id AS owner_id,offer.vendor_id,{},cost.quantity
         FROM vendor_offers offer JOIN vendor_offer_costs cost ON cost.offer_id=offer.id {}
         WHERE offer.item_id IN ({{ids}})
         ORDER BY offer.item_id,offer.vendor_id,cost.sort_order",
            ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
            ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str()
        ),
    )?;
    let mut prices = BTreeMap::<(i64, i64), Vec<Value>>::new();
    for (item_id, lines) in rows {
        for mut line in lines {
            let vendor_id = line.as_object_mut().unwrap().remove("vendor_id").unwrap().as_i64().unwrap();
            prices.entry((item_id, vendor_id)).or_default().push(line);
        }
    }
    Ok(prices)
}
