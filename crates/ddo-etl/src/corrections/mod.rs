mod fields;
mod missing_target;
pub(crate) use fields::CorrectionFieldType;

pub use fields::{can_answer_amount, correctable_fields, CorrectableField, FieldShape};

use crate::map::is_iso_date;
use anyhow::{bail, ensure, Context, Result};
use ddo_model::enums::CorrectionKind;
use rusqlite::types::Value as SqlValue;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

pub const NULL_SPELLING: &str = "null";

#[derive(Debug, Clone, PartialEq)]
pub enum CorrectionValue {
    Integer(i64),
    Integers(Vec<i64>),
    Texts(Vec<String>),
    StatSets(Vec<Vec<String>>),
    Float(f64),
    Text(String),
    Bonus(BonusAddition),
    Tier(TierAddition),
    Effect(EffectAddition),
    Damage(DamageRow),
    EffectBonus(crate::tree::EffectBonus),
    Null,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BonusAddition {
    pub stat: String,
    pub bonus_type: String,
    pub value: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TierAddition {
    pub equipped_count: i64,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectAddition {
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub value: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageRow {
    pub trigger: String,
    pub damage_type: String,
    pub dice_number: i64,
    pub dice_sides: i64,
    pub dice_bonus: i64,
    pub amount_from: i64,
    pub scale: f64,
    pub sort_order: i64,
}

impl CorrectionValue {
    pub fn from_json(encoded: &str) -> Result<Self> {
        let value: serde_json::Value = serde_json::from_str(encoded)?;
        Ok(match value {
            serde_json::Value::Null => CorrectionValue::Null,
            serde_json::Value::Bool(flag) => CorrectionValue::Integer(i64::from(flag)),
            serde_json::Value::Number(number) => number
                .as_i64()
                .map_or_else(|| CorrectionValue::Float(number.as_f64().unwrap_or_default()), CorrectionValue::Integer),
            serde_json::Value::String(text) => CorrectionValue::Text(text),
            serde_json::Value::Object(fields) => {
                let object = serde_json::Value::Object(fields);
                if object.get("target").is_some() {
                    CorrectionValue::EffectBonus(serde_json::from_value(object)?)
                } else if object.get("stat").is_some() {
                    CorrectionValue::Bonus(serde_json::from_value(object)?)
                } else if object.get("equipped_count").is_some() {
                    CorrectionValue::Tier(serde_json::from_value(object)?)
                } else if object.get("trigger").is_some() {
                    CorrectionValue::Damage(serde_json::from_value(object)?)
                } else {
                    CorrectionValue::Effect(serde_json::from_value(object)?)
                }
            }
            serde_json::Value::Array(values) => {
                if values.iter().all(serde_json::Value::is_array) && !values.is_empty() {
                    Self::StatSets(
                        serde_json::from_value(serde_json::Value::Array(values))
                            .context("correction stat sets must contain only stat names")?,
                    )
                } else if values.iter().all(serde_json::Value::is_string) && !values.is_empty() {
                    Self::Texts(serde_json::from_value(serde_json::Value::Array(values))?)
                } else {
                    Self::Integers(
                        serde_json::from_value(serde_json::Value::Array(values))
                            .context("correction list must contain only integers or only text")?,
                    )
                }
            }
        })
    }

    pub(crate) fn ordered(mut self) -> Self {
        match &mut self {
            Self::Texts(names) => names.sort(),
            Self::StatSets(sets) => {
                for stats in sets.iter_mut() {
                    stats.sort();
                }
                sets.sort();
            }
            _ => {}
        }
        self
    }

    pub fn to_json(&self) -> String {
        match self {
            Self::Integer(number) => number.to_string(),
            Self::Integers(numbers) => serde_json::to_string(numbers).expect("integer list serializes"),
            Self::Texts(strings) => serde_json::to_string(strings).expect("text list serializes"),
            Self::StatSets(lines) => serde_json::to_string(lines).expect("stat sets serialize"),
            Self::Float(number) => serde_json::Value::from(*number).to_string(),
            Self::Text(text) => serde_json::Value::from(text.as_str()).to_string(),
            Self::Bonus(bonus) => format!(
                "{{\"bonus_type\":{},\"stat\":{},\"value\":{}}}",
                serde_json::Value::from(bonus.bonus_type.as_str()),
                serde_json::Value::from(bonus.stat.as_str()),
                bonus.value
            ),
            Self::Tier(tier) => format!(
                "{{\"description\":{},\"equipped_count\":{}}}",
                serde_json::Value::from(tier.description.as_str()),
                tier.equipped_count
            ),
            Self::Effect(effect) => {
                let mut fields = serde_json::json!({"description": effect.description, "name": effect.name});
                if let Some(amount) = effect.value {
                    fields["value"] = serde_json::json!(amount);
                }
                fields.to_string()
            }
            Self::Damage(damage) => serde_json::to_value(damage).expect("damage row serializes").to_string(),
            Self::EffectBonus(bonus) => serde_json::to_value(bonus).expect("effect bonus serializes").to_string(),
            Self::Null => NULL_SPELLING.to_string(),
        }
    }

    pub fn to_sql(&self) -> SqlValue {
        match self {
            Self::Integer(number) => SqlValue::Integer(*number),
            Self::Float(number) => SqlValue::Real(*number),
            Self::Text(text) => SqlValue::Text(text.clone()),
            Self::Bonus(_)
            | Self::Tier(_)
            | Self::Effect(_)
            | Self::Damage(_)
            | Self::EffectBonus(_)
            | Self::Integers(_)
            | Self::StatSets(_)
            | Self::Texts(_) => SqlValue::Text(self.to_json()),
            Self::Null => SqlValue::Null,
        }
    }

    pub fn from_sql(sql_value: SqlValue) -> Self {
        match sql_value {
            SqlValue::Integer(number) => Self::Integer(number),
            SqlValue::Real(number) => Self::Float(number),
            SqlValue::Text(text) => Self::Text(text),
            SqlValue::Blob(bytes) => Self::Text(String::from_utf8_lossy(&bytes).into_owned()),
            SqlValue::Null => Self::Null,
        }
    }

    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_bonus_type_name(&self) -> Option<&str> {
        match self {
            Self::Text(bonus_type_name) => Some(bonus_type_name),
            Self::Null => Some(NULL_SPELLING),
            _ => None,
        }
    }

    pub fn added_effect_name(&self) -> Option<&str> {
        match self {
            Self::Text(effect_name) => Some(effect_name),
            Self::Effect(effect) => Some(&effect.name),
            _ => None,
        }
    }

    pub fn added_effect_description(&self) -> Option<&str> {
        match self {
            Self::Effect(effect) => Some(&effect.description),
            _ => None,
        }
    }

    pub fn added_effect_value(&self) -> Option<i64> {
        match self {
            Self::Effect(effect) => effect.value,
            _ => None,
        }
    }

    fn fits(&self, field: &CorrectableField) -> bool {
        match (self, field.shape) {
            (Self::Null, _) => field.is_nullable,
            (Self::Integers(_), FieldShape::IntegerList) | (Self::Texts(_), FieldShape::TextList) => true,
            (Self::Integers(numbers), FieldShape::TextList) => numbers.is_empty(),
            (Self::Integer(_), FieldShape::Integer | FieldShape::EffectBonusConstant | FieldShape::BonusDedupe) => true,
            (Self::Float(number), FieldShape::StatScale) => number.is_finite() && *number > 0.0,
            (Self::Text(rounding), FieldShape::StatRounding) => matches!(rounding.as_str(), "down" | "up" | "nearest"),
            (Self::Damage(damage), FieldShape::DamageAddition | FieldShape::DamageRemoval) => {
                !damage.trigger.trim().is_empty()
                    && !damage.damage_type.trim().is_empty()
                    && damage.dice_number > 0
                    && damage.dice_sides > 0
                    && (0..=2).contains(&damage.amount_from)
                    && damage.scale.is_finite()
                    && damage.scale > 0.0
                    && damage.sort_order >= 0
            }
            (Self::Integer(flag), FieldShape::Flag) => matches!(flag, 0 | 1),
            (
                Self::Text(_),
                FieldShape::Text
                | FieldShape::NamedReference { .. }
                | FieldShape::SetName
                | FieldShape::RowName
                | FieldShape::BonusTypeName
                | FieldShape::EffectBonusType
                | FieldShape::EffectReplacement,
            ) => true,
            _ => false,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct CorrectionWithoutTarget {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub qualifier: String,
    pub field: String,
}

pub fn corrections_recording_missing_targets(db: &Connection) -> Result<Vec<CorrectionWithoutTarget>> {
    let mut statement = db.prepare("SELECT id,kind,name,qualifier,field,from_value FROM corrections ORDER BY id")?;
    let rows = statement.query_map([], |row| {
        Ok((
            CorrectionWithoutTarget {
                id: row.get(0)?,
                kind: row.get(1)?,
                name: row.get(2)?,
                qualifier: row.get(3)?,
                field: row.get(4)?,
            },
            row.get::<_, String>(5)?,
        ))
    })?;
    let mut missing = Vec::new();
    for row in rows {
        let (correction, upstream) = row?;
        if !CorrectionValue::from_json(&upstream)?.has_matching_target() {
            missing.push(correction);
        }
    }
    Ok(missing)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Correction {
    pub answered_amounts: Vec<crate::AmountIdentity>,
    pub kind: CorrectionKind,
    pub name: String,
    pub field: String,
    pub from: CorrectionValue,
    pub to: CorrectionValue,
    pub family: Option<String>,
    pub socket: Option<String>,
    pub option: Option<String>,
    pub selection: Option<String>,
    pub stance: Option<String>,
    pub dc: Option<String>,
    pub effect: Option<String>,
    pub stat: Option<String>,
    pub bonus_type: Option<String>,
    pub bonus_value: Option<i64>,
    pub equipped_count: Option<i64>,
    pub reason: String,
    pub source: crate::AnnotationSource,
    pub read: String,
    pub file_name: String,
}

impl Correction {
    pub(crate) fn is_line_merge(&self) -> bool {
        matches!(&self.from, CorrectionValue::StatSets(lines) if lines.len() > 1)
    }

    pub fn upstream_line_stats(&self) -> Result<Vec<std::collections::BTreeSet<String>>> {
        let CorrectionValue::StatSets(lines) = &self.from else {
            bail!("a lines correction needs a list of upstream stat sets");
        };
        let mut combined = std::collections::BTreeSet::new();
        let mut partitions = Vec::new();
        ensure!(!lines.is_empty(), "a lines correction needs nonempty upstream stat sets");
        for line in lines {
            ensure!(!line.is_empty(), "an upstream line has an empty stat set");
            let mut partition = std::collections::BTreeSet::new();
            for name in line {
                ensure!(ddo_model::stats::Stat::by_name(name).is_some(), "unknown upstream stat {name:?}");
                ensure!(
                    partition.insert(name.clone()) && combined.insert(name.clone()),
                    "duplicate upstream stat {name:?}"
                );
            }
            partitions.push(partition);
        }
        let qualifier = ddo_model::stats::STATS
            .iter()
            .filter(|stat| combined.contains(stat.name))
            .map(|stat| stat.name)
            .collect::<Vec<_>>()
            .join(", ");
        ensure!(
            self.stat.as_deref() == Some(qualifier.as_str()),
            "a lines qualifier must name its upstream stat union in canonical order: {qualifier:?}"
        );
        Ok(partitions)
    }

    pub(crate) fn line_partition_stats(
        &self,
        groupings: &crate::groupings::Groupings,
    ) -> Result<Vec<(String, std::collections::BTreeSet<String>)>> {
        self.validate_values(self.correctable_field()?)?;
        let lines = match &self.to {
            CorrectionValue::Texts(lines) => lines.as_slice(),
            CorrectionValue::Text(line) => std::slice::from_ref(line),
            _ => bail!("a lines correction needs its corrected line names"),
        };
        let bonus_type = self.bonus_type.as_deref().context("a lines correction needs a named type")?;
        let value_line = |name: &str| {
            ensure!(
                groupings.effect_named(name).is_some_and(|effect| effect.accepts_value_at_type(bonus_type)),
                "{}: line {name:?} cannot take one value at {bonus_type}",
                self.label()
            );
            Ok(())
        };
        if self.is_line_merge() {
            let grouping = self.to.as_text().context("a merge needs one target line")?;
            ensure!(
                groupings.effect_named(grouping).is_some_and(|effect| {
                    effect.has_constants_at_type(bonus_type) || effect.accepts_link_values_at_type(bonus_type)
                }),
                "{}: merge target {grouping:?} cannot take link values or constants at {bonus_type}",
                self.label()
            );
        }
        let expected = self.upstream_line_stats()?.into_iter().flatten().collect::<std::collections::BTreeSet<_>>();
        let mut combined = std::collections::BTreeSet::new();
        let mut partitions = Vec::new();
        for line in lines {
            let stats = groupings.expanded_stat_names(line)?;
            if matches!(self.to, CorrectionValue::Texts(_)) && ddo_model::stats::Stat::by_name(line).is_none() {
                value_line(line)?;
            }
            ensure!(
                !stats.is_empty() && stats.is_disjoint(&combined),
                "{}: split or merged lines have empty or overlapping stats",
                self.label()
            );
            combined.extend(stats.iter().cloned());
            partitions.push((line.clone(), stats));
        }
        ensure!(
            expected.len() >= 2 && combined == expected,
            "{}: split or merged lines have different stats from the upstream union",
            self.label()
        );
        Ok(partitions)
    }

    pub fn correctable_field(&self) -> Result<&'static CorrectableField> {
        ensure!(
            self.kind != CorrectionKind::ItemBonus
                || self.field != "lines"
                || !(matches!(self.to, CorrectionValue::Texts(_))
                    || matches!(&self.from, CorrectionValue::StatSets(lines) if lines.len() == 1)),
            "item_bonus lines are unsupported because item buffs do not apply split corrections before inserting links"
        );

        let fields = if self.selection.is_some() && self.stance.is_none() && self.dc.is_none() {
            crate::tree::selection_correctable_fields()
        } else {
            correctable_fields(self.kind)
        };
        fields.iter().find(|field| field.name == self.field).with_context(|| {
            let allowed_fields: Vec<&str> = fields.iter().map(|field| field.name).collect();
            if self.kind == CorrectionKind::Quest && crate::delta::is_ours_only_column("quests", &self.field) {
                format!(
                    "field {:?} is a wiki fact kept in the quest's data file, not one of Maetrim's; correct it there. A quest correction takes {}",
                    self.field,
                    allowed_fields.join(", ")
                )
            } else {
                format!(
                    "field {:?} cannot be corrected on a {}; the allowed fields are {}",
                    self.field,
                    self.kind.as_str(),
                    allowed_fields.join(", ")
                )
            }
        })
    }

    pub fn upstream_names(&self) -> Vec<&str> {
        match &self.from {
            CorrectionValue::Texts(spellings) if self.field == "name" && self.kind != CorrectionKind::SocketOption => {
                spellings.iter().map(String::as_str).collect()
            }
            _ => vec![self.name.as_str()],
        }
    }

    pub(crate) fn citation(&self) -> String {
        format!("correction file {}: {}", self.file_name, self.label())
    }

    pub fn label(&self) -> String {
        let qualifier = self.qualifier();
        if qualifier.is_empty() {
            format!("{} {:?}.{}", self.kind.as_str(), self.name, self.field)
        } else {
            format!("{} {:?} [{qualifier}].{}", self.kind.as_str(), self.name, self.field)
        }
    }

    pub(crate) fn targets_effect_bonus(&self) -> bool {
        self.correctable_field().is_ok_and(|field| {
            matches!(
                field.shape,
                FieldShape::EffectBonusConstant | FieldShape::EffectBonusType | FieldShape::EffectBonusRemoval
            ) || (self.kind == CorrectionKind::Effect
                && matches!(field.shape, FieldShape::StatScale | FieldShape::StatRounding))
        })
    }

    pub fn qualifier(&self) -> String {
        if self.kind == CorrectionKind::ItemEffect && self.field == "effect" {
            return self.effect.clone().unwrap_or_default();
        }
        let mut qualifier_parts: Vec<String> = Vec::new();
        if let Some(socket) = &self.socket {
            qualifier_parts.push(format!("socket {socket:?}"));
        }
        if let Some(option) = &self.option {
            qualifier_parts.push(format!("option {option:?}"));
        }
        if let Some(selection) = &self.selection {
            qualifier_parts.push(format!("selection {selection:?}"));
        }
        if let Some(stance) = &self.stance {
            qualifier_parts.push(format!("stance {stance:?}"));
        }
        if let Some(dc) = &self.dc {
            qualifier_parts.push(format!("dc {dc:?}"));
        }
        if let Some(family) = &self.family {
            qualifier_parts.push(format!("family {family:?}"));
        }
        if let Some(effect) = &self.effect {
            qualifier_parts.push(format!("effect {effect:?}"));
        }
        if let Some(equipped_count) = self.equipped_count {
            qualifier_parts.push(format!("equipped_count {equipped_count}"));
        }
        if self.targets_effect_bonus() {
            if let Some(stat) = &self.stat {
                qualifier_parts.push(format!("stat {stat:?}"));
            }
        } else if let (Some(stat), Some(bonus_type)) = (&self.stat, &self.bonus_type) {
            match self.bonus_value {
                Some(bonus_value) => qualifier_parts.push(format!("{stat} / {bonus_type} / {bonus_value}")),
                None => qualifier_parts.push(format!("{stat} / {bonus_type}")),
            }
        }
        match &self.to {
            CorrectionValue::Bonus(bonus) => qualifier_parts.push(format!("{} / {}", bonus.stat, bonus.bonus_type)),
            CorrectionValue::Text(added_socket_label)
                if self.kind == CorrectionKind::ItemSocket && self.field == "add" =>
            {
                qualifier_parts.push(added_socket_label.clone())
            }
            added_effect if self.kind == CorrectionKind::ItemEffect && self.field == "add" => {
                if let Some(added_effect_name) = added_effect.added_effect_name() {
                    qualifier_parts.push(added_effect_name.to_string())
                }
            }
            _ => {}
        }
        qualifier_parts.join(", ")
    }

    pub fn bonus_key(&self) -> Option<(&str, &str)> {
        match (&self.stat, &self.bonus_type, &self.to) {
            (Some(stat), Some(bonus_type), _) => Some((stat, bonus_type)),
            (_, _, CorrectionValue::Bonus(bonus)) => Some((&bonus.stat, &bonus.bonus_type)),
            _ => None,
        }
    }

    pub(crate) fn target_table_name(&self) -> &'static str {
        if self.kind == CorrectionKind::SocketOption
            || (self.kind == CorrectionKind::Item && self.targets_socket_option())
        {
            "socket_options"
        } else if self.dc.is_some() {
            "dcs"
        } else if self.stance.is_some() {
            "stances"
        } else if self.selection.is_some() {
            "enhancement_selections"
        } else {
            self.kind.table_name()
        }
    }

    pub(crate) fn targets_socket_option(&self) -> bool {
        matches!(self.kind, CorrectionKind::SocketOptionBonus | CorrectionKind::SocketOption)
            || (self.kind != CorrectionKind::ItemSocket && (self.socket.is_some() || self.option.is_some()))
    }

    fn validate_qualifier_keys(&self, field: &CorrectableField) -> Result<()> {
        let names_option = self.targets_socket_option();
        let removes_socket = self.kind == CorrectionKind::ItemSocket && field.name == "remove";
        let relabels_socket = self.kind == CorrectionKind::ItemSocket && field.name == "label";
        ensure!(
            !names_option
                || matches!(self.kind, CorrectionKind::SocketOptionBonus | CorrectionKind::SocketOption)
                || (self.kind == CorrectionKind::Item && field.name == "description"),
            "socket and option qualify only socket_option_bonus or item description corrections"
        );
        ensure!(
            self.socket.is_some() == (removes_socket || (names_option && self.kind == CorrectionKind::Item))
                && self.option.is_some() == (names_option || relabels_socket),
            "a set option correction requires only an option qualifier; a legacy item option needs socket and option"
        );
        ensure!(
            self.socket.as_ref().is_none_or(|name| !name.trim().is_empty())
                && self.option.as_ref().is_none_or(|name| !name.trim().is_empty()),
            "socket-option corrections need a nonblank socket label and option name"
        );
        ensure!(
            self.selection.is_none() || self.kind == CorrectionKind::Enhancement,
            "selection names an enhancement selection row"
        );
        ensure!(
            self.stance.is_none()
                || (matches!(self.kind, CorrectionKind::Spell | CorrectionKind::Feat | CorrectionKind::Enhancement)
                    && self.field == "icon"),
            "stance names an ability's icon row"
        );
        ensure!(
            self.selection.as_ref().is_none_or(|name| !name.trim().is_empty())
                && self.stance.as_ref().is_none_or(|name| !name.trim().is_empty())
                && self.dc.as_ref().is_none_or(|name| !name.trim().is_empty()),
            "nested icon corrections need a nonblank row name"
        );
        ensure!(
            self.dc.is_none()
                || (self.kind == CorrectionKind::Enhancement && self.field == "icon" && self.stance.is_none()),
            "dc names an enhancement or selection icon row"
        );
        if self.effect.is_some()
            != (self.kind == CorrectionKind::ItemEffect
                && matches!(field.name, "value" | "value2" | "bonus_type" | "remove" | "effect"))
        {
            bail!("effect names only an item_effect value, value2, bonus_type, remove or effect correction, which requires effect");
        }
        if self.family.is_some() && !matches!(self.kind, CorrectionKind::Augment | CorrectionKind::AugmentBonus) {
            bail!("family narrows only an augment or augment_bonus correction, not a {}", self.kind.as_str());
        }
        let names_a_bonus = self.stat.is_some() || self.bonus_type.is_some() || self.bonus_value.is_some();
        let needs_a_bonus = self.kind.corrects_a_bonus() && field.shape != FieldShape::BonusAddition;
        let needs_a_tier = matches!(self.kind, CorrectionKind::SetTier | CorrectionKind::SetTierBonus);
        if needs_a_tier != self.equipped_count.is_some() {
            bail!("a set_tier or set_tier_bonus correction requires equipped_count, and other kinds forbid it");
        }
        if self.equipped_count.is_some_and(|count| count < 1) {
            bail!("equipped_count must be positive");
        }
        if needs_a_bonus && (self.stat.is_none() || self.bonus_type.is_none()) {
            bail!("a {} {} correction names the bonus with stat and bonus_type", self.kind.as_str(), field.name);
        }
        if field.shape == FieldShape::BonusDedupe && self.bonus_value.is_none() {
            bail!("an augment_bonus dedupe correction needs bonus_value to identify the duplicate amount");
        }
        if self.targets_effect_bonus() {
            if self.stat.as_ref().is_none_or(|name| name.trim().is_empty())
                || self.bonus_type.is_some()
                || self.bonus_value.is_some()
            {
                bail!("an effect {} correction names exactly one stat", field.name);
            }
        } else if names_a_bonus && !needs_a_bonus {
            bail!("stat, bonus_type and bonus_value require a bonus correction; an add names them in to");
        }
        if field.shape == FieldShape::BonusTypeName
            && self.kind != CorrectionKind::ItemEffect
            && self.from.has_matching_target()
            && self.bonus_type.as_deref() != self.from.as_bonus_type_name()
        {
            bail!("from must be the bonus_type the correction names, his current type or \"null\"");
        }
        Ok(())
    }

    pub(crate) fn validate_answer(&self, entry: &crate::AmountIdentity) -> Result<()> {
        ensure!(can_answer_amount(self.kind, &self.field), "{} cannot answer amounts", self.label());
        entry.validate_fields()?;
        ensure!(!entry.effect.trim().is_empty() && !entry.amount.trim().is_empty(), "incomplete answered amount");
        ensure!(entry.count != Some(0), "zero count for answered amount");
        if self.kind == CorrectionKind::Effect {
            ensure!(!entry.owner.trim().is_empty(), "an effect's answered amount requires an owner");
        }
        Ok(())
    }

    pub(crate) fn validate_values(&self, field: &CorrectableField) -> Result<()> {
        match field.shape {
            FieldShape::EffectReplacement => {
                ensure!(
                    self.from.as_text().is_some_and(|name| !name.trim().is_empty()),
                    "an effect replacement names his effect"
                );
                ensure!(
                    self.to.as_text() == self.effect.as_deref()
                        && self.effect.as_ref().is_some_and(|name| !name.trim().is_empty()),
                    "an effect replacement qualifier names the destination effect"
                );
            }
            FieldShape::BonusAlias => {
                ensure!(
                    self.from == CorrectionValue::Null
                        || self.from.as_text().is_some_and(|name| !name.trim().is_empty()),
                    "an alias correction starts from null, an alias name, or a missing bonus"
                );
                ensure!(
                    self.to == CorrectionValue::Null || self.to.as_text().is_some_and(|name| !name.trim().is_empty()),
                    "an alias correction names the chosen alias or null for the canonical name"
                );
            }
            FieldShape::BonusLines if !self.from.has_matching_target() => {
                ensure!(
                    self.to.as_text().is_some_and(|name| !name.trim().is_empty())
                        || matches!(&self.to, CorrectionValue::Texts(lines) if lines.len() >= 2),
                    "a missing lines target records its missing bonus or its previous corrected lines"
                );
            }
            FieldShape::BonusLines => {
                let upstream = self.upstream_line_stats()?;
                ensure!(match &self.to {
                    CorrectionValue::Texts(lines) => upstream.len() == 1 && lines.len() >= 2 && lines.iter().all(|name| !name.trim().is_empty()) && lines.iter().collect::<std::collections::BTreeSet<_>>().len() == lines.len(),
                    CorrectionValue::Text(name) => upstream.len() >= 2 && !name.trim().is_empty(),
                    _ => false,
                }, "one upstream line splits into at least two named lines; multiple upstream lines merge into one named line");
            }
            FieldShape::Removal => {
                ensure!(
                    self.to == CorrectionValue::Integer(1)
                        && (self.from == CorrectionValue::Integer(0)
                            || (self.kind == CorrectionKind::ItemSocket && !self.from.has_matching_target())),
                    "a remove takes from = 0 (his files still carry the row) and to = 1; a missing socket records no such bonus"
                );
            }
            FieldShape::BonusAddition => {
                let CorrectionValue::Bonus(bonus) = &self.to else {
                    bail!("an add takes to = {{ stat = \"...\", bonus_type = \"...\", value = N }}");
                };
                ensure!(
                    self.from == CorrectionValue::Null
                        || matches!(&self.from, CorrectionValue::Bonus(upstream) if upstream.stat == bonus.stat && upstream.bonus_type == bonus.bonus_type),
                    "an add starts from null or an existing bonus with the same stat and type"
                );
                if bonus.bonus_type == NULL_SPELLING || bonus.bonus_type.trim().is_empty() {
                    bail!("an added bonus must have a named bonus type; bonus_type cannot be null or empty");
                }
            }
            FieldShape::BonusRemoval => {
                if !matches!(
                    (&self.from, &self.to),
                    (CorrectionValue::Integer(_), CorrectionValue::Null)
                        | (CorrectionValue::Null, CorrectionValue::Integer(1))
                ) {
                    bail!("a bonus remove takes its current integer value to \"null\", or a missing value from \"null\" to 1");
                }
            }
            FieldShape::EffectBonusRemoval => {
                ensure!(self.to == CorrectionValue::Null, "an effect member removal takes to = \"null\"");
                match &self.from {
                    CorrectionValue::Integer(_) => {}
                    value if !value.has_matching_target() => {}
                    CorrectionValue::EffectBonus(bonus) => {
                        ensure!(
                            Some(&bonus.target) == self.stat.as_ref(),
                            "the removed bonus row must name the qualifier's stat"
                        );
                        ensure!(
                            (0..=2).contains(&bonus.amount_from)
                                && (bonus.amount_from == 0) == bonus.constant.is_some()
                                && bonus.scale.is_finite()
                                && bonus.scale > 0.0
                                && matches!(bonus.rounding.as_str(), "down" | "up" | "nearest")
                                && (bonus.amount_from != 0 || (bonus.scale == 1.0 && bonus.rounding == "down"))
                                && bonus
                                    .bonus_type
                                    .as_deref()
                                    .is_none_or(|name| ddo_model::enums::BonusType::parse(name).is_some()),
                            "an effect member removal needs a valid bonus row"
                        );
                    }
                    _ => bail!("an effect member removal takes his constant amount or bonus row"),
                }
            }
            FieldShape::BonusDedupe => {
                if (&self.from, &self.to) != (&CorrectionValue::Integer(2), &CorrectionValue::Integer(1)) {
                    bail!("a duplicate bonus correction reduces exactly two matching links to one");
                }
            }
            FieldShape::TierAddition => {
                let (CorrectionValue::Null, CorrectionValue::Tier(tier)) = (&self.from, &self.to) else {
                    bail!("a tier add takes from = \"null\" and to = {{ equipped_count = N, description = \"...\" }}");
                };
                if Some(tier.equipped_count) != self.equipped_count || tier.description.trim().is_empty() {
                    bail!("a tier add must use its equipped_count qualifier and a nonempty description");
                }
            }
            FieldShape::BonusTypeName | FieldShape::EffectBonusType => {
                if !matches!(
                    (&self.from, &self.to),
                    (CorrectionValue::Null | CorrectionValue::Text(_), CorrectionValue::Text(_))
                ) {
                    bail!("a bonus_type takes from = his current type or \"null\", and to = a bonus type's name");
                }
            }
            FieldShape::SocketRelabel => {
                ensure!(
                    matches!((&self.from, &self.to), (CorrectionValue::Text(_), CorrectionValue::Text(_)))
                        && (self.from != self.to || !self.from.has_matching_target()),
                    "a label correction must change the socket label: {}",
                    self.qualifier()
                );
            }
            FieldShape::SocketAddition => {
                if !matches!((&self.from, &self.to), (CorrectionValue::Null, CorrectionValue::Text(_))) {
                    bail!("an add takes from = \"null\" and to = the socket label to add");
                }
            }
            FieldShape::RowName if matches!(self.from, CorrectionValue::Texts(_)) => {
                let (CorrectionValue::Texts(spellings), CorrectionValue::Text(merged_name)) = (&self.from, &self.to)
                else {
                    bail!("a merge takes from = the list of his spellings and to = the name they merge into");
                };
                ensure!(
                    self.kind == CorrectionKind::SocketLabel,
                    "only a socket_label rename merges rows, so only it lists several spellings in from"
                );
                ensure!(
                    spellings.len() >= 2
                        && spellings.iter().all(|spelling| !spelling.trim().is_empty())
                        && spellings.iter().collect::<std::collections::HashSet<_>>().len() == spellings.len()
                        && !spellings.contains(merged_name),
                    "a merge lists at least two distinct spellings, none of them its to"
                );
            }
            FieldShape::EffectAddition => {
                if !matches!(
                    (&self.from, &self.to),
                    (CorrectionValue::Null, CorrectionValue::Text(_) | CorrectionValue::Effect(_))
                ) {
                    bail!(
                        "an add takes from = \"null\" and to = the name of the effect to add, or {{ name = \"...\", description = \"...\" }}"
                    );
                }
            }
            FieldShape::DamageAddition => {
                if !matches!((&self.from, &self.to), (CorrectionValue::Null, CorrectionValue::Damage(_))) {
                    bail!("damage add takes from = \"null\" and to = a damage row");
                }
                if !self.to.fits(field) {
                    bail!("damage row needs positive dice and scale, an amount slot 0–2, and a nonnegative order");
                }
            }
            FieldShape::DamageRemoval => {
                if !matches!((&self.from, &self.to), (CorrectionValue::Damage(_), CorrectionValue::Null)) {
                    bail!("damage remove takes from = the existing damage row and to = \"null\"");
                }
                if !self.from.fits(field) {
                    bail!("damage row needs positive dice and scale, an amount slot 0–2, and a nonnegative order");
                }
            }
            _ => {
                for (value_role, value) in [("from", &self.from), ("to", &self.to)] {
                    if !(value.fits(field) || value_role == "from" && matches!(value, CorrectionValue::Null)) {
                        bail!(
                            "{value_role} = {} does not fit {}: {}",
                            value.to_json(),
                            field.name,
                            expected_value_text(field)
                        );
                    }
                }
            }
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        let field = self.correctable_field()?;
        self.validate_qualifier_keys(field)?;
        self.validate_values(field)?;
        if self.from == self.to && self.from.has_matching_target() {
            bail!("to equals from ({}); a correction must change the value", self.to.to_json());
        }
        if self.reason.trim().is_empty() {
            bail!("reason is empty; say why his value is wrong");
        }
        if !self.source.is_in_game()
            && self.kind == CorrectionKind::Effect
            && self.field == "name"
            && !self.source.page_url().is_some_and(|url| url.starts_with("https://"))
        {
            bail!(
                "an effect rename must cite the wiki page that shows the new name; source {:?} is not one",
                self.source
            );
        }
        let internal_template_source = self.source.page_url() == Some("internal:effect-name-and-description")
            && self.kind == CorrectionKind::Effect
            && matches!(self.field.as_str(), "verbose_name_template" | "description_template");
        let upstream_icon_folder =
            self.field == "icon" && self.source.page_url().is_some_and(|url| url.starts_with("Output/DataFiles/"));
        if !self.source.is_in_game()
            && !internal_template_source
            && !upstream_icon_folder
            && (!self.source.page_url().is_some_and(|url| url.starts_with("https://"))
                || self.source.page_url() == Some("https://"))
        {
            bail!(
                "source {:?} must be a supporting https:// URL or an internal effect-template consistency check",
                self.source
            );
        }
        if !is_iso_date(&self.read) {
            bail!("read {:?} must be the ISO date the source was read, YYYY-MM-DD", self.read);
        }
        Ok(())
    }
}

fn expected_value_text(field: &CorrectableField) -> String {
    let non_null_text = match field.shape {
        FieldShape::IntegerList => "an integer list",
        FieldShape::TextList => "a text list",
        FieldShape::Integer | FieldShape::EffectBonusConstant => "an integer",
        FieldShape::StatScale => "a positive finite number",
        FieldShape::StatRounding => "down, up or nearest",
        FieldShape::Flag => "0 or 1",
        FieldShape::Text => "a string",
        FieldShape::NamedReference { .. }
        | FieldShape::SetName
        | FieldShape::BonusTypeName
        | FieldShape::EffectBonusType
        | FieldShape::EffectReplacement => "the name of the row it refers to",
        FieldShape::RowName => "the row's name",
        FieldShape::Removal => "0 for from and 1 for to",
        FieldShape::BonusAddition => "a { stat, bonus_type, value } table",
        FieldShape::BonusRemoval => "the current integer value for from and \"null\" for to",
        FieldShape::EffectBonusRemoval => "his constant amount or bonus row for from and \"null\" for to",
        FieldShape::BonusDedupe => "2 for from and 1 for to",
        FieldShape::BonusLines => "upstream stat sets and the corrected line names",
        FieldShape::BonusAlias => "an alias name or null for the canonical name",
        FieldShape::TierAddition => "a { equipped_count, description } table",
        FieldShape::EffectAddition => "an effect name or a { name, description } table",
        FieldShape::DamageAddition | FieldShape::DamageRemoval => "a damage row",
        FieldShape::SocketAddition | FieldShape::SocketRelabel => "a socket label",
    };
    if field.is_nullable {
        format!("{non_null_text}, or \"null\"")
    } else {
        format!("{non_null_text}; it cannot be null")
    }
}

pub(crate) const UNFIT_CORRECTIONS: &str = "corrections that do not fit";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Corrections {
    pub entries: Vec<Correction>,
}

impl Corrections {
    pub fn from_data(root: &Path) -> Result<Self> {
        let mut db = Connection::open_in_memory()?;
        crate::tree::build_from_data(root, &mut db)?;
        Self::from_database(&db)
    }

    pub(crate) fn read_recorded(db: &Connection, mut visit: impl FnMut(i64, Correction) -> Result<()>) -> Result<()> {
        let mut statement = db.prepare(
            "SELECT kind, name, field, from_value, to_value, qualifier, reason, source, read, in_game, id, answered_amounts
             FROM corrections ORDER BY id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                crate::AnnotationSource::from_columns(row.get(7)?, row.get(9)?)?,
                row.get::<_, String>(8)?,
                row.get::<_, i64>(10)?,
                row.get::<_, String>(11)?,
            ))
        })?;
        for row in rows {
            let (kind, name, field, from_value, to_value, qualifier, reason, source, read, id, answered_amounts) = row?;
            let mut correction = Correction {
                answered_amounts: serde_json::from_str(&answered_amounts)?,
                kind: CorrectionKind::parse(&kind).with_context(|| format!("unknown correction kind {kind:?}"))?,
                name,
                field,
                from: CorrectionValue::from_json(&from_value)?,
                to: CorrectionValue::from_json(&to_value)?,
                family: None,
                socket: None,
                option: None,
                selection: None,
                stance: None,
                dc: None,
                effect: None,
                stat: None,
                bonus_type: None,
                bonus_value: None,
                equipped_count: None,
                reason,
                source,
                read,
                file_name: String::new(),
            };
            set_correction_qualifiers(&mut correction, &qualifier)?;
            ensure!(correction.qualifier() == qualifier, "{} has unparsed qualifier {qualifier:?}", correction.label());
            visit(id, correction)?;
        }
        Ok(())
    }

    pub fn from_database(db: &Connection) -> Result<Self> {
        let mut entries = Vec::new();
        let mut file_paths = None;
        Self::read_recorded(db, |id, mut correction| {
            if file_paths.is_none() {
                file_paths = Some(crate::tree::DataFilePaths::from_database(db)?);
            }
            correction.file_name = file_paths
                .as_ref()
                .expect("correction file paths loaded")
                .path(crate::tree::AppliedCorrection::TABLE, id)?
                .display()
                .to_string();
            correction.validate()?;
            entries.push(correction);
            Ok(())
        })?;
        let original_set_names = entries
            .iter()
            .filter(|entry| entry.kind == CorrectionKind::SetBonus && entry.field == "name")
            .filter_map(|entry| Some((entry.to.as_text()?.to_string(), entry.from.as_text()?.to_string())))
            .collect::<HashMap<_, _>>();
        for entry in &mut entries {
            if entry.kind == CorrectionKind::Item && entry.field == "set_bonus" {
                if let Some(current_name) = entry.to.as_text() {
                    if let Some(original_name) = original_set_names.get(current_name) {
                        entry.to = CorrectionValue::Text(original_name.clone());
                    }
                }
            }
        }
        Ok(Self { entries })
    }
}

pub(crate) fn correction_qualifier_parts(mut qualifier: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    while !qualifier.is_empty() {
        if !["socket ", "option ", "selection ", "dc ", "stance ", "family ", "effect ", "equipped_count ", "stat "]
            .iter()
            .any(|prefix| qualifier.starts_with(prefix))
        {
            parts.push(qualifier);
            break;
        }
        let mut quoted = false;
        let mut escaped = false;
        let separator = qualifier.char_indices().find_map(|(index, character)| {
            if escaped {
                escaped = false;
            } else if character == '\\' && quoted {
                escaped = true;
            } else if character == '"' {
                quoted = !quoted;
            } else if character == ',' && !quoted && qualifier[index..].starts_with(", ") {
                return Some(index);
            }
            None
        });
        match separator {
            Some(index) => {
                parts.push(&qualifier[..index]);
                qualifier = &qualifier[index + 2..];
            }
            None => {
                parts.push(qualifier);
                break;
            }
        }
    }
    parts
}

pub(crate) fn set_correction_qualifiers(correction: &mut Correction, qualifier: &str) -> Result<()> {
    if correction.kind == CorrectionKind::ItemEffect && correction.field == "effect" {
        ensure!(!qualifier.trim().is_empty(), "an effect replacement requires its destination name");
        correction.effect = Some(qualifier.to_string());
        return Ok(());
    }
    for part in correction_qualifier_parts(qualifier) {
        if let Some(socket) = part.strip_prefix("socket ") {
            correction.socket = Some(serde_json::from_str(socket)?);
        } else if let Some(option) = part.strip_prefix("option ") {
            correction.option = Some(serde_json::from_str(option)?);
        } else if let Some(selection) = part.strip_prefix("selection ") {
            correction.selection = Some(serde_json::from_str(selection)?);
        } else if let Some(dc) = part.strip_prefix("dc ") {
            correction.dc = Some(serde_json::from_str(dc)?);
        } else if let Some(stance) = part.strip_prefix("stance ") {
            correction.stance = Some(serde_json::from_str(stance)?);
        } else if let Some(family) = part.strip_prefix("family ") {
            correction.family = Some(serde_json::from_str(family)?);
        } else if let Some(effect) = part.strip_prefix("effect ") {
            correction.effect = Some(serde_json::from_str(effect)?);
        } else if let Some(count) = part.strip_prefix("equipped_count ") {
            correction.equipped_count = Some(count.parse()?);
        } else if let Some(stat) = part.strip_prefix("stat ") {
            correction.stat = Some(serde_json::from_str(stat)?);
        } else if correction.kind.corrects_a_bonus() && !matches!(correction.to, CorrectionValue::Bonus(_)) {
            let names = part.split(" / ").collect::<Vec<_>>();
            ensure!((2..=3).contains(&names.len()), "{} has invalid bonus qualifier {part:?}", correction.label());
            correction.stat = Some(names[0].to_string());
            correction.bonus_type = Some(names[1].to_string());
            if let Some(amount) = names.get(2) {
                correction.bonus_value = Some(amount.parse()?);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{CorrectionValue, Corrections, DamageRow};

    fn fixture_correction(kind: ddo_model::enums::CorrectionKind, field: &str) -> super::Correction {
        super::Correction {
            answered_amounts: Vec::new(),
            kind,
            name: "Fixture owner".into(),
            field: field.into(),
            from: CorrectionValue::Text("upgrade: tier 2".into()),
            to: CorrectionValue::Text("upgrade: tier 3".into()),
            family: None,
            socket: None,
            option: None,
            selection: None,
            stance: None,
            dc: None,
            effect: None,
            stat: None,
            bonus_type: None,
            bonus_value: None,
            equipped_count: None,
            reason: "Fixture correction.".into(),
            source: crate::AnnotationSource::InGame,
            read: "2026-11-11".into(),
            file_name: "fixture.toml".into(),
        }
    }

    #[test]
    fn a_socket_relabel_qualifier_contains_only_the_option_and_parses_back() {
        let mut correction = fixture_correction(ddo_model::enums::CorrectionKind::ItemSocket, "label");
        correction.option = Some("Epic Nimbleness".into());
        let qualifier = correction.qualifier();
        assert_eq!(qualifier, r#"option "Epic Nimbleness""#);
        correction.option = None;
        super::set_correction_qualifiers(&mut correction, &qualifier).unwrap();
        assert_eq!(correction.option.as_deref(), Some("Epic Nimbleness"));
        assert!(correction.socket.is_none());
        correction.validate().unwrap();
        correction.to = correction.from.clone();
        assert!(correction.validate().is_err());
        correction.from = CorrectionValue::missing_target();
        correction.to = correction.from.clone();
        correction.validate().unwrap();
    }

    #[test]
    fn recorded_missing_targets_validate_for_each_recording_shape_and_live_equal_values_do_not() {
        use ddo_model::enums::CorrectionKind;
        let missing = CorrectionValue::missing_target();
        let mut failures = Vec::new();
        for (case, kind, field, qualifier, from, to, accepted) in [
            (
                "lines split",
                CorrectionKind::ItemBonus,
                "lines",
                "Doublestrike, Doubleshot / Profane",
                missing.clone(),
                missing.clone(),
                true,
            ),
            (
                "lines merge",
                CorrectionKind::ItemBonus,
                "lines",
                "Search, Spot / Competence",
                missing.clone(),
                missing.clone(),
                true,
            ),
            (
                "alias absent",
                CorrectionKind::ItemBonus,
                "alias",
                "Strength / Enhancement / 3",
                missing.clone(),
                missing.clone(),
                true,
            ),
            (
                "alias retained",
                CorrectionKind::ItemBonus,
                "alias",
                "Strength / Enhancement / 3",
                missing.clone(),
                CorrectionValue::Text("Fixture Strength".into()),
                true,
            ),
            (
                "bonus type absent",
                CorrectionKind::ItemBonus,
                "bonus_type",
                "Strength / Enhancement / 3",
                missing.clone(),
                missing.clone(),
                true,
            ),
            (
                "relabel",
                CorrectionKind::ItemSocket,
                "label",
                r#"option "Epic Nimbleness""#,
                missing.clone(),
                missing.clone(),
                true,
            ),
            (
                "effect replacement",
                CorrectionKind::ItemEffect,
                "effect",
                "Riposte V",
                missing.clone(),
                CorrectionValue::Text("Riposte V".into()),
                true,
            ),
            (
                "effect-stat removal",
                CorrectionKind::Effect,
                "remove",
                r#"stat "Strength""#,
                missing.clone(),
                CorrectionValue::Null,
                true,
            ),
            (
                "socket removal",
                CorrectionKind::ItemSocket,
                "remove",
                r#"socket "blue""#,
                missing.clone(),
                CorrectionValue::Integer(1),
                true,
            ),
            (
                "equal alias",
                CorrectionKind::ItemBonus,
                "alias",
                "Strength / Enhancement / 3",
                CorrectionValue::Text("X".into()),
                CorrectionValue::Text("X".into()),
                false,
            ),
            (
                "equal null alias",
                CorrectionKind::ItemBonus,
                "alias",
                "Strength / Enhancement / 3",
                CorrectionValue::Null,
                CorrectionValue::Null,
                false,
            ),
            (
                "equal value",
                CorrectionKind::ItemBonus,
                "value",
                "Strength / Enhancement / 3",
                CorrectionValue::Integer(3),
                CorrectionValue::Integer(3),
                false,
            ),
        ] {
            let mut correction = fixture_correction(kind, field);
            correction.from = from;
            correction.to = to;
            super::set_correction_qualifiers(&mut correction, qualifier).unwrap();
            match correction.validate() {
                Ok(()) if !accepted => failures.push(format!("{case}: accepted live equal values")),
                Err(error) if accepted => failures.push(format!("{case}: {error:#}")),
                Err(error) if !error.to_string().contains("to equals from") => {
                    failures.push(format!("{case}: wrong error: {error:#}"))
                }
                _ => {}
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn committed_data_restores_all_current_corrections() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let corrections = Corrections::from_data(&root).unwrap();
        assert!(
            !corrections.entries.iter().any(|correction| {
                correction.kind == ddo_model::enums::CorrectionKind::Enhancement
                    && correction.name == "Reaper's Constitution I"
                    && correction.field == "cost_per_rank"
            }),
            "Maetrim's dfd96c44 gives Reaper's Constitution I cost 1, so its cost correction is resolved and gone"
        );
        let tree: toml::Value = toml::from_str(
            &std::fs::read_to_string(crate::input_paths::input_file(
                &root,
                "characters/enhancements/grim-barricade/tree.toml",
            ))
            .unwrap(),
        )
        .unwrap();
        let constitution = tree["enhancement"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"].as_str() == Some("Reaper's Constitution I"))
            .unwrap();
        assert_eq!(constitution["cost_per_rank"].as_array().unwrap(), &[toml::Value::Integer(1)]);
        let luck = tree["enhancement"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"].as_str() == Some("Reaper's Luck"))
            .unwrap();
        assert_eq!(luck["cost_per_rank"].as_array().unwrap(), &[toml::Value::Integer(1)]);
        let citation = luck["citation"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["field"].as_str() == Some("cost_per_rank"))
            .unwrap();
        assert_eq!(citation["in_game"].as_bool(), Some(true));
        assert_eq!(citation["read"].as_str(), Some("2026-10-18"));
        assert_eq!(
            citation["note"].as_str(),
            Some("The game shows cost 1; ddowiki's Reaper_enhancements page says 2.")
        );

        for (name, amount) in [("Legendary Sceptre of the Oozing Hunger", 25), ("Sceptre of the Oozing Hunger", 12)] {
            let sceptre = corrections
                .entries
                .iter()
                .find(|entry| {
                    entry.kind == ddo_model::enums::CorrectionKind::ItemBonus
                        && entry.name == name
                        && entry.field == "bonus_type"
                        && entry.stat.as_deref() == Some("Acid Spell Critical Damage")
                        && entry.bonus_value == Some(amount)
                })
                .unwrap();
            assert_eq!(sceptre.to.as_text(), Some("Enhancement"));
        }
    }

    #[test]
    fn damage_correction_json_uses_sorted_field_names() {
        let damage = DamageRow {
            trigger: "On Hit".to_string(),
            damage_type: "Acid".to_string(),
            dice_number: 1,
            dice_sides: 7,
            dice_bonus: 1,
            amount_from: 0,
            scale: 1.0,
            sort_order: 0,
        };
        assert!(CorrectionValue::Damage(damage).to_json().starts_with("{\"amount_from\":0,"));
    }
}
