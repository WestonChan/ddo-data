use crate::db::{grouped_rows, json_rows, sql_integer_list};
use crate::error::ApiError;
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn kind_names() -> impl Iterator<Item = &'static str> {
    ddo_model::enums::CostLineKind::ALL.iter().map(|kind| kind.as_str())
}

pub(super) enum CraftingCostOwner {
    Recipe,
    Step,
}

pub(super) fn crafting_cost_rows(owner: CraftingCostOwner) -> String {
    let (table, owner_column, context_columns) = match owner {
        CraftingCostOwner::Recipe => ("crafting_recipe_effective_costs", "recipe_id", "cost.is_inherited AS from_step"),
        CraftingCostOwner::Step => {
            ("crafting_recipe_group_costs", "recipe_group_id", "1 AS from_step,cost.tier AS grade")
        }
    };
    format!(
        "SELECT cost.{owner_column} AS owner_id,{context_columns},cost.sort_order,{},
            COALESCE(accepted_ingredient.tier,cost.tier) AS tier,cost.quantity
         FROM (SELECT *,NULL AS currency_id FROM {table}) cost {}",
        ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
        ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str()
    )
}

pub(super) fn crafting_costs(
    db: &Connection,
    ids: &[i64],
    owner: CraftingCostOwner,
) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
    let mut costs = grouped_rows(
        db,
        ids,
        &format!(
            "SELECT * FROM ({}) WHERE owner_id IN ({{ids}}) ORDER BY owner_id,from_step,sort_order",
            crafting_cost_rows(owner)
        ),
    )?;
    for cost in costs.values_mut().flatten() {
        cost.as_object_mut().unwrap().remove("sort_order");
    }
    Ok(costs)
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

pub(super) enum CostDefinitionOwner {
    CraftingSystem(i64),
    Vendor(i64),
}

pub(super) fn attach_cost_definitions(
    db: &Connection,
    detail: &mut Value,
    owner: CostDefinitionOwner,
) -> Result<(), ApiError> {
    use ddo_model::enums::CostLineKind;
    let columns =
        CostLineKind::definition_kinds().map(|kind| format!("cost.{}", kind.column())).collect::<Vec<_>>().join(",");
    let (references, owner_id) = match owner {
        CostDefinitionOwner::CraftingSystem(id) => (
            format!(
                "SELECT {columns} FROM crafting_recipe_ingredients cost
             JOIN crafting_recipes recipe ON recipe.id=cost.recipe_id WHERE recipe.system_id=?1
             UNION SELECT {columns} FROM crafting_recipe_group_costs cost
             JOIN crafting_recipe_groups step ON step.id=cost.recipe_group_id WHERE step.system_id=?1"
            ),
            id,
        ),
        CostDefinitionOwner::Vendor(id) => (
            format!(
                "SELECT DISTINCT {columns} FROM vendor_offer_costs cost
             JOIN vendor_offers offer ON offer.id=cost.offer_id WHERE offer.vendor_id=?1"
            ),
            id,
        ),
    };
    let references = json_rows(db, &references, [owner_id])?;
    let ids_for = |kind: CostLineKind| {
        references
            .iter()
            .filter_map(|row| row[kind.column()].as_i64())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    };
    detail["item_lists"] = Value::Array(item_list_definitions(db, &ids_for(CostLineKind::ItemList))?);
    detail["item_rules"] = Value::Array(item_rule_definitions(db, &ids_for(CostLineKind::ItemRule))?);
    Ok(())
}

fn item_list_definitions(db: &Connection, ids: &[i64]) -> Result<Vec<Value>, ApiError> {
    let mut members = grouped_rows(db, ids,
        "SELECT member.list_id AS owner_id,item.id,item.slug,item.name FROM item_list_members member
         JOIN items item ON item.id=member.item_id WHERE member.list_id IN ({ids}) ORDER BY member.list_id,member.sort_order")?;
    let mut lists = json_rows(
        db,
        &format!("SELECT id,slug,name FROM item_lists WHERE id IN ({}) ORDER BY name,id", sql_integer_list(ids)),
        [],
    )?;
    for list in &mut lists {
        list["items"] = Value::Array(members.remove(&list["id"].as_i64().unwrap()).unwrap_or_default());
    }
    Ok(lists)
}

fn item_rule_definitions(db: &Connection, ids: &[i64]) -> Result<Vec<Value>, ApiError> {
    let alternatives = grouped_rows(
        db,
        ids,
        "SELECT alternative.item_rule_id AS owner_id,alternative.sort_order AS alternative_order,
                condition.fact,condition.value
         FROM item_rule_alternatives alternative
         LEFT JOIN item_rule_conditions condition ON condition.alternative_id=alternative.id
         WHERE alternative.item_rule_id IN ({ids})
         ORDER BY alternative.item_rule_id,alternative.sort_order,condition.fact,condition.sort_order",
    )?;
    let mut alternatives_by_rule = BTreeMap::new();
    for (rule_id, rows) in alternatives {
        let mut conditions_by_alternative = BTreeMap::<i64, BTreeMap<String, Vec<Value>>>::new();
        for row in rows {
            let conditions = conditions_by_alternative.entry(row["alternative_order"].as_i64().unwrap()).or_default();
            if let Some(fact) = row["fact"].as_str() {
                conditions.entry(fact.to_string()).or_default().push(row["value"].clone());
            }
        }
        alternatives_by_rule.insert(
            rule_id,
            conditions_by_alternative
                .into_values()
                .map(|conditions| {
                    let conditions = conditions
                        .into_iter()
                        .map(|(fact, values)| serde_json::json!({"fact":fact,"values":values}))
                        .collect::<Vec<_>>();
                    serde_json::json!({"conditions":conditions})
                })
                .collect::<Vec<_>>(),
        );
    }
    let selected = sql_integer_list(ids);
    let mut rules = json_rows(
        db,
        &format!(
            "SELECT rule.id,rule.slug,rule.name,rule.requirement,COALESCE(matches.item_count,0) AS item_count
         FROM item_rules rule LEFT JOIN (
            SELECT accepted.item_rule_id,COUNT(*) AS item_count FROM accepted_items accepted
            JOIN items item ON item.id=accepted.item_id
            WHERE accepted.item_rule_id IN ({selected}) AND NOT item.is_legacy GROUP BY accepted.item_rule_id
         ) matches ON matches.item_rule_id=rule.id
         WHERE rule.id IN ({selected}) ORDER BY rule.name,rule.id"
        ),
        [],
    )?;
    for rule in &mut rules {
        rule["alternatives"] =
            Value::Array(alternatives_by_rule.remove(&rule["id"].as_i64().unwrap()).unwrap_or_default());
    }
    Ok(rules)
}
