use anyhow::{ensure, Result};
use rusqlite::{params, Connection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VendorPrice {
    #[schemars(extend("x-reference-kind" = "vendor_currencies|crafting_ingredients"))]
    pub ingredient: String,
    pub quantity: i64,
}

pub(crate) fn prices_by_offer(db: &Connection) -> Result<BTreeMap<i64, Vec<VendorPrice>>> {
    let mut select = db.prepare("SELECT cost.offer_id, COALESCE(currency.name, ingredient.name), cost.quantity
        FROM vendor_offer_costs cost
        LEFT JOIN vendor_currencies currency ON cost.ingredient_kind = 'vendor_currency' AND currency.id = cost.ingredient_id
        LEFT JOIN crafting_ingredients ingredient ON cost.ingredient_kind = 'crafting_ingredient' AND ingredient.id = cost.ingredient_id
        ORDER BY cost.offer_id, cost.sort_order")?;
    let mut prices = BTreeMap::<i64, Vec<VendorPrice>>::new();
    for row in select.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, VendorPrice { ingredient: row.get(1)?, quantity: row.get(2)? }))
    })? {
        let (offer, price) = row?;
        prices.entry(offer).or_default().push(price);
    }
    Ok(prices)
}

fn ingredient_matches(db: &Connection, name: &str) -> Result<Vec<(String, i64)>> {
    let mut select = db.prepare(
        "SELECT 'vendor_currency', id FROM vendor_currencies WHERE name = ?1
        UNION ALL SELECT 'crafting_ingredient', id FROM crafting_ingredients WHERE name = ?1",
    )?;
    let matches = select.query_map([name], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(matches)
}

pub(crate) const OFFER_COST_COLUMNS: [&str; 5] =
    ["offer_id", "ingredient_kind", "ingredient_id", "quantity", "sort_order"];

pub(crate) fn insert_prices(db: &Connection, offer_id: i64, prices: &[VendorPrice]) -> Result<()> {
    let (vendor, item): (String, String) = db.query_row("SELECT vendor.name, item.name FROM vendor_offers offer
        JOIN vendors vendor ON vendor.id = offer.vendor_id JOIN items item ON item.id = offer.item_id WHERE offer.id = ?1", [offer_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    for (position, price) in prices.iter().enumerate() {
        let matches = ingredient_matches(db, &price.ingredient)?;
        ensure!(
            matches.len() == 1,
            "vendor {vendor:?}, item {item:?}: price ingredient {:?} matches {} currencies or crafting ingredients",
            price.ingredient,
            matches.len()
        );
        ensure!(price.quantity > 0, "vendor {vendor:?}, item {item:?}: price quantity must be positive");
        db.prepare_cached(&format!(
            "INSERT INTO vendor_offer_costs ({}) VALUES (?1, ?2, ?3, ?4, ?5)",
            OFFER_COST_COLUMNS.join(", ")
        ))?
        .execute(params![offer_id, matches[0].0, matches[0].1, price.quantity, position as i64])?;
    }
    Ok(())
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
        let offer = db.query_row("SELECT offer.id FROM vendor_offers offer JOIN items item ON item.id = offer.item_id WHERE item.name = 'Ethereal Great Crossbow'", [], |row| row.get(0)).unwrap();
        (db, offer)
    }

    #[test]
    fn price_rows_preserve_order_and_the_largest_positive_quantity() {
        let (db, offer) = fixture_offers();
        assert!(!prices_by_offer(&db).unwrap().contains_key(&offer));
        let price = vec![
            VendorPrice { ingredient: "Silver Ingot".into(), quantity: i64::MAX },
            VendorPrice { ingredient: "Arcane Ingot".into(), quantity: 1 },
        ];
        insert_prices(&db, offer, &price).unwrap();
        assert_eq!(prices_by_offer(&db).unwrap()[&offer], price);
    }

    #[test]
    fn invalid_prices_name_the_vendor_and_item() {
        let (db, offer) = fixture_offers();
        for price in [
            VendorPrice { ingredient: "Planar Shard".into(), quantity: 0 },
            VendorPrice { ingredient: "Planar Shard".into(), quantity: -1 },
            VendorPrice { ingredient: "Unknown Ingredient".into(), quantity: 1 },
        ] {
            let error = insert_prices(&db, offer, &[price]).unwrap_err().to_string();
            assert!(error.contains("Morten Edgewright") && error.contains("Ethereal Great Crossbow"), "{error}");
        }
        assert!(!prices_by_offer(&db).unwrap().contains_key(&offer));
    }
}
