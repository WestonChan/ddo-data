use crate::enums::CostLineKind;
use std::sync::LazyLock;

pub static REFERENCE_VIOLATIONS: LazyLock<String> = LazyLock::new(|| {
    let missing_references = CostLineKind::ALL
        .iter()
        .map(|kind| {
            format!(
                "WHEN cost.{} IS NOT NULL AND accepted_{}.id IS NULL THEN 'missing {} ' || cost.{}",
                kind.column(),
                kind.as_str(),
                kind.as_str(),
                kind.column()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "SELECT source.kind || ' source', source.id,
                'missing ' || CASE WHEN source.item_id IS NOT NULL THEN 'item ' || source.item_id ELSE 'augment ' || source.augment_id END
         FROM sources source
         LEFT JOIN items item ON item.id = source.item_id
         LEFT JOIN augments augment ON augment.id = source.augment_id
         WHERE item.id IS NULL AND augment.id IS NULL
         UNION ALL
         SELECT vendor.name || ': ' || item.name, cost.offer_id,
                CASE {missing_references} END AS missing_reference
         FROM vendor_offer_costs cost JOIN vendor_offers offer ON offer.id = cost.offer_id
         JOIN vendors vendor ON vendor.id = offer.vendor_id JOIN items item ON item.id = offer.item_id
         {} WHERE missing_reference IS NOT NULL",
        crate::schema::COST_LINE_REFERENCE_JOINS.as_str()
    )
});
