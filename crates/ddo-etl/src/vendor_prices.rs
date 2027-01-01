use crate::problems::{record_problem, reject_problems};
use anyhow::{Context, Result};
use ddo_model::enums::CostLineKind;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::LazyLock;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorPrice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-reference-kind" = "vendor_currencies|crafting_ingredients"))]
    pub ingredient: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-reference-kind" = "items"))]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-reference-kind" = "item_lists"))]
    pub item_list: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-reference-kind" = "item_rules"))]
    pub item_rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    pub quantity: i64,
}

pub(crate) fn prices_by_offer(db: &Connection) -> Result<BTreeMap<i64, Vec<VendorPrice>>> {
    let mut query = db.prepare(&format!(
        "SELECT cost.offer_id, {},cost.quantity,COALESCE(accepted_ingredient.variant,accepted_item.variant) AS variant
         FROM vendor_offer_costs cost {} ORDER BY cost.offer_id,cost.sort_order",
        ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
        ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str()
    ))?;
    let mut prices = BTreeMap::<i64, Vec<VendorPrice>>::new();
    for row in query.query_map([], |row| {
        Ok((
            row.get::<_, i64>("offer_id")?,
            row.get::<_, String>("kind")?,
            row.get::<_, String>("name")?,
            row.get::<_, Option<String>>("variant")?,
            row.get::<_, i64>("quantity")?,
        ))
    })? {
        let (offer_id, kind, name, variant, quantity) = row?;
        let mut price = VendorPrice { variant, quantity, ..VendorPrice::default() };
        match CostLineKind::parse(&kind).context("price has an unknown reference kind")? {
            CostLineKind::Ingredient | CostLineKind::VendorCurrency => price.ingredient = Some(name),
            CostLineKind::Item => price.item = Some(name),
            CostLineKind::ItemList => price.item_list = Some(name),
            CostLineKind::ItemRule => price.item_rule = Some(name),
        }
        prices.entry(offer_id).or_default().push(price);
    }
    Ok(prices)
}

pub(crate) static OFFER_COST_COLUMNS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    std::iter::once("offer_id")
        .chain(CostLineKind::ALL.iter().map(|kind| kind.column()))
        .chain(["quantity", "sort_order"])
        .collect()
});

pub(crate) fn insert_prices(db: &Connection, offer_id: i64, prices: &[VendorPrice]) -> Result<()> {
    copy_prices(db, offer_id, prices, false)
}

pub(crate) fn copy_prices(db: &Connection, offer_id: i64, prices: &[VendorPrice], omit_missing: bool) -> Result<()> {
    let (vendor, kind, owner): (String, String, String) = db.query_row(
        "SELECT vendor.name,offer.owner_kind,COALESCE(item.name,augment.name) FROM vendor_offers offer
         JOIN vendors vendor ON vendor.id = offer.vendor_id
         LEFT JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id
         LEFT JOIN augments augment ON offer.owner_kind='augment' AND augment.id=offer.owner_id WHERE offer.id=?1",
        [offer_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    let placeholders = std::iter::repeat_n("?", OFFER_COST_COLUMNS.len()).collect::<Vec<_>>().join(",");
    let mut insert = db.prepare_cached(&format!(
        "INSERT INTO vendor_offer_costs ({}) VALUES ({placeholders})",
        OFFER_COST_COLUMNS.join(",")
    ))?;
    let mut problems = Vec::new();
    let mut position = 0_i64;
    for price in prices {
        let reference = crate::tree::cost_reference(
            db,
            crate::tree::CostLineNames {
                ingredient: price.ingredient.as_deref(),
                item: price.item.as_deref(),
                item_list: price.item_list.as_deref(),
                item_rule: price.item_rule.as_deref(),
                variant: price.variant.as_deref(),
            },
            true,
        )
        .with_context(|| format!("vendor {vendor:?}, {kind} {owner:?}"));
        if omit_missing && reference.is_err() {
            continue;
        }
        let Some(reference) = record_problem(&mut problems, reference) else { continue };
        if price.quantity <= 0 {
            problems.push(format!("vendor {vendor:?}, {kind} {owner:?}: price quantity must be positive"));
            continue;
        }
        let values = std::iter::once(rusqlite::types::Value::Integer(offer_id))
            .chain(CostLineKind::ALL.iter().map(|kind| reference.id_for(*kind).into()))
            .chain([price.quantity.into(), position.into()]);
        position += 1;
        insert
            .execute(rusqlite::params_from_iter(values))
            .with_context(|| format!("vendor {vendor:?}, {kind} {owner:?}"))?;
    }
    reject_problems("prices that do not fit", &problems)
}

#[cfg(test)]
mod tests {
    use super::{insert_prices, prices_by_offer, VendorPrice};
    use rusqlite::Connection;
    use std::path::Path;

    fn fixture_offers() -> (Connection, i64) {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let mut db = Connection::open_in_memory().unwrap();
        crate::tree::build_from_data(&fixtures.join("data"), &mut db).unwrap();
        let offer = db.query_row("SELECT offer.id FROM vendor_offers offer JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id WHERE item.name = 'Ethereal Great Crossbow'", [], |row| row.get(0)).unwrap();
        db.execute("DELETE FROM vendor_offer_costs WHERE offer_id=?1", [offer]).unwrap();
        (db, offer)
    }

    #[test]
    fn price_rows_preserve_order_and_the_largest_positive_quantity() {
        let (db, offer) = fixture_offers();
        assert!(!prices_by_offer(&db).unwrap().contains_key(&offer));
        let price = vec![
            VendorPrice { ingredient: Some("Silver Ingot".into()), quantity: i64::MAX, ..VendorPrice::default() },
            VendorPrice { ingredient: Some("Arcane Ingot".into()), quantity: 1, ..VendorPrice::default() },
            VendorPrice { ingredient: Some("Test Upgrade Token".into()), quantity: 3, ..VendorPrice::default() },
            VendorPrice { item: Some("Acrobat's Ring".into()), quantity: 1, ..VendorPrice::default() },
            VendorPrice { item_list: Some("Fixture Trade Items".into()), quantity: 2, ..VendorPrice::default() },
            VendorPrice { item_rule: Some("Fixture Attuned Weapons".into()), quantity: 1, ..VendorPrice::default() },
        ];
        insert_prices(&db, offer, &price).unwrap();
        assert_eq!(prices_by_offer(&db).unwrap()[&offer], price);
    }

    #[test]
    fn invalid_prices_name_the_vendor_and_item() {
        let (db, offer) = fixture_offers();
        for price in [
            VendorPrice { ingredient: Some("Planar Shard".into()), quantity: 0, ..VendorPrice::default() },
            VendorPrice { ingredient: Some("Planar Shard".into()), quantity: -1, ..VendorPrice::default() },
            VendorPrice { ingredient: Some("Unknown Ingredient".into()), quantity: 1, ..VendorPrice::default() },
        ] {
            let error = insert_prices(&db, offer, &[price]).unwrap_err().to_string();
            assert!(error.contains("Morten Edgewright") && error.contains("Ethereal Great Crossbow"), "{error}");
        }
        assert!(!prices_by_offer(&db).unwrap().contains_key(&offer));
    }
}
