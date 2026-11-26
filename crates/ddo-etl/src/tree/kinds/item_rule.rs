use anyhow::{ensure, Context, Result};
use ddo_model::enums::ItemFact;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemRuleFile in "item_rules" {
        keys { id: i64, slug: &str }
        fields {
            name: String => name,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            requirement: Option<String> => requirement,
        }
        attached {
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            alternative: Vec<ItemRuleAlternative>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            citation: Vec<crate::tree::Citation>,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemRuleAlternative {
    pub conditions: BTreeMap<ItemFact, Vec<String>>,
}

impl JsonSchema for ItemRuleAlternative {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ItemRuleAlternative".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let properties = ItemFact::ALL
            .iter()
            .map(|fact| {
                (
                    fact.as_str(),
                    serde_json::json!({"type":"array", "items":{"type":"string"}, "minItems":1, "uniqueItems":true}),
                )
            })
            .collect::<BTreeMap<_, _>>();
        schemars::json_schema!({"type":"object", "properties":properties, "additionalProperties":false})
    }
}

database_record! {
    pub(crate) struct ItemRuleAlternativePosition in "item_rule_alternatives" {
        keys { id: Option<i64>, item_rule_id: i64 }
        fields { sort_order: i64 => sort_order }
    }
}

database_record! {
    pub(crate) struct ItemRuleCondition in "item_rule_conditions" {
        keys { alternative_id: i64, sort_order: i64 }
        fields {
            fact: ItemFact => fact [enum_text],
            value: String => value,
        }
    }
}

impl ItemRuleFile {
    pub(in crate::tree) fn write_rule(
        &self,
        db: &Connection,
        path: &Path,
        ids: &mut crate::tree::ids::StableIds,
    ) -> Result<i64> {
        let identity = crate::tree::slug(&self.name);
        let id = ids.issue("item_rules", &identity, path)?;
        self.insert(db, id, &identity)?;
        ItemRuleAlternative::insert_alternatives(db, id, &self.alternative)?;
        Ok(id)
    }

    pub(in crate::tree) fn all_from_rows(
        db: &Connection,
        annotations: &crate::tree::annotations::EntityAnnotations,
    ) -> Result<BTreeMap<i64, Self>> {
        let mut query = db.prepare(&format!("SELECT {} FROM item_rules ORDER BY id", Self::select_columns()))?;
        let mut rules = query
            .query_map([], |row| {
                let id = row.get::<_, i64>("id")?;
                let mut rule = Self::from_row(row)?;
                rule.attach_annotations(annotations, id);
                Ok((id, rule))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        for (id, alternatives) in ItemRuleAlternative::by_rule(db)? {
            rules.get_mut(&id).context("item rule alternative has no rule")?.alternative = alternatives;
        }
        Ok(rules)
    }
}

impl ItemRuleAlternative {
    pub(crate) fn insert_alternatives(db: &Connection, rule_id: i64, alternatives: &[Self]) -> Result<()> {
        for (alternative_order, alternative) in alternatives.iter().enumerate() {
            let alternative_id =
                ItemRuleAlternativePosition { sort_order: alternative_order as i64 }.insert(db, None, rule_id)?.row_id;
            for (fact, values) in &alternative.conditions {
                ensure!(!values.is_empty(), "item rule condition {} needs at least one value", fact.as_str());
                for (position, value) in values.iter().enumerate() {
                    ItemRuleCondition { fact: *fact, value: value.clone() }.insert(
                        db,
                        alternative_id,
                        position as i64,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn by_rule(db: &Connection) -> Result<BTreeMap<i64, Vec<Self>>> {
        let mut alternatives = BTreeMap::<i64, BTreeMap<i64, Self>>::new();
        let mut query = db.prepare(&format!(
            "SELECT {} FROM item_rule_alternatives ORDER BY item_rule_id,sort_order",
            ItemRuleAlternativePosition::select_columns(),
        ))?;
        for row in query.query_map([], |row| {
            Ok((row.get::<_, i64>("item_rule_id")?, ItemRuleAlternativePosition::from_row(row)?.sort_order))
        })? {
            let (id, order) = row?;
            alternatives.entry(id).or_default().insert(order, Self { conditions: BTreeMap::new() });
        }
        let mut query = db.prepare(&format!(
            "SELECT alternative.item_rule_id,alternative.sort_order AS alternative_order,condition.*
             FROM (SELECT {} FROM item_rule_conditions) condition
             JOIN item_rule_alternatives alternative ON alternative.id=condition.alternative_id
             ORDER BY alternative.item_rule_id,alternative.sort_order,condition.fact,condition.sort_order",
            ItemRuleCondition::select_columns(),
        ))?;
        for row in query.query_map([], |row| {
            Ok((
                row.get::<_, i64>("item_rule_id")?,
                row.get::<_, i64>("alternative_order")?,
                ItemRuleCondition::from_row(row)?,
            ))
        })? {
            let (id, order, condition) = row?;
            let alternative = alternatives
                .get_mut(&id)
                .and_then(|rows| rows.get_mut(&order))
                .context("item rule condition has no alternative")?;
            alternative.conditions.entry(condition.fact).or_default().push(condition.value);
        }
        Ok(alternatives.into_iter().map(|(id, rows)| (id, rows.into_values().collect())).collect())
    }
}
