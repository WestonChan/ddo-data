use super::slot_choices::{any_of, ChoiceMatches, SlotChoiceScope};
use crate::db::sql_integer_list;
use crate::effect_names::resolve_effect_name;
use crate::error::ApiError;
use crate::routes::v1::response_schemas::EntityReference;
use ddo_model::enums::EffectOwner;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

macro_rules! declare_match_filters {
    ($visibility:vis struct $name:ident { $($fields:tt)* }
     vocabularies: { $($vocabularies:tt)* }
     matchable: [$($matchable:literal),*]
     single_value_match: [$($single:literal),*]) => {
        crate::query::declare_query_parameters! {
            $visibility struct $name {
                #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
                pub bonus: Vec<crate::query::EffectName>,
                pub bonus_match: Option<String>,
                #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
                pub set: Vec<String>,
                pub set_match: Option<String>,
                pub include_set_bonuses: Option<bool>,
                pub include_crafting: Option<bool>,
                pub include_color_augments: Option<bool>,
                pub include_random_effects: Option<bool>,
                $($fields)*
            }
            vocabularies: {
                set => Sets, "Repeat set names from /v1/sets to match member items and enabled socket choices; omitted applies no filter.",
                $($vocabularies)*
            }
            matchable: ["bonus","set",$($matchable),*]
            single_value_match: [$($single),*]
        }
        impl $name {
            fn resolved_matches(&self, db: &rusqlite::Connection) -> Result<crate::routes::v1::items::matching::ItemMatches, crate::error::ApiError> {
                crate::routes::v1::items::matching::ItemMatches::resolve(
                    db, &self.bonus, &self.set, self.include_set_bonuses == Some(true),
                    crate::routes::v1::items::slot_choices::SlotChoiceScope {
                        includes_crafting_slots: self.include_crafting == Some(true),
                        includes_augment_sockets: self.include_color_augments == Some(true),
                        includes_random_effects: self.include_random_effects == Some(true),
                    },
                    self.bonus_match.as_deref() == Some("all"),
                    self.set_match.as_deref() == Some("all"),
                )
            }
        }
    };
}
pub(super) use declare_match_filters;

macro_rules! declare_choice_filters {
    ($visibility:vis struct $name:ident { $($fields:tt)* } vocabularies: { $($vocabularies:tt)* }) => {
        crate::query::declare_query_parameters! {
            $visibility struct $name {
                #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
                pub bonus: Vec<crate::query::EffectName>,
                pub bonus_match: Option<String>,
                #[serde(default, deserialize_with = "crate::query::repeated_key_values")]
                pub set: Vec<String>,
                pub set_match: Option<String>,
                pub include_set_bonuses: Option<bool>,
                $($fields)*
            }
            vocabularies: {
                set => Sets, "Repeat set names from /v1/sets to match sets granted by a choice; omitted applies no filter.",
                $($vocabularies)*
            }
            parameters: {
                include_set_bonuses => "Use true to match bonuses through tiers of sets granted by a choice; omitted is false.",
            }
            matchable: ["bonus", "set"]
        }
        impl $name {
            pub(in crate::routes::v1) fn resolved_matches(&self, db: &rusqlite::Connection, kind: ddo_model::enums::SlotTypeKind) -> Result<crate::routes::v1::items::matching::ItemMatches, crate::error::ApiError> {
                crate::routes::v1::items::matching::ItemMatches::resolve(db, &self.bonus, &self.set,
                    self.include_set_bonuses == Some(true), crate::routes::v1::items::slot_choices::SlotChoiceScope::for_kind(kind),
                    self.bonus_match.as_deref() == Some("all"), self.set_match.as_deref() == Some("all"))
            }
        }
    };
}
pub(in crate::routes::v1) use declare_choice_filters;

pub(super) struct MatchSourceParameters;

impl utoipa::IntoParams for MatchSourceParameters {
    fn into_params(
        _: impl Fn() -> Option<utoipa::openapi::path::ParameterIn>,
    ) -> Vec<utoipa::openapi::path::Parameter> {
        [
            (
                "include_set_bonuses",
                "Use true to match bonuses through the tiers of item sets and sets granted by enabled socket choices.",
            ),
            ("include_crafting", "Use true to match bonuses and sets through crafting slot choices; omitted is false."),
            (
                "include_random_effects",
                "Use true to match bonuses and sets through effects rolled when an item drops; omitted is false.",
            ),
            (
                "include_color_augments",
                "Use true to match bonuses and sets through colored, Sun and Moon augment sockets; omitted is false.",
            ),
        ]
        .into_iter()
        .map(|(name, description)| crate::query::query_parameter::<bool>(name, description))
        .collect()
    }
}

pub(super) struct EffectMatch {
    stat_id: Option<i64>,
    group_id: Option<i64>,
    type_id: Option<i64>,
    family_ids: Vec<i64>,
}

impl EffectMatch {
    fn resolve(db: &Connection, name: &str) -> Result<Self, ApiError> {
        let unknown_bonus = || ApiError::BadRequest(format!("unknown bonus {name:?}"));
        let whole_effect = resolve_effect_name(db, name)?;
        let mut statement = db.prepare_cached(
            "SELECT e.id FROM effects e JOIN effect_tier_groups tg ON tg.id = e.tier_group_id WHERE tg.name = ?1",
        )?;
        let tier_group_effect_ids =
            statement.query_map([name], |row| row.get::<_, i64>(0))?.collect::<Result<Vec<_>, _>>()?;
        let (resolved, type_name, family_ids) = if whole_effect.is_some() || !tier_group_effect_ids.is_empty() {
            let mut family_ids = tier_group_effect_ids;
            if let Some(effect) = &whole_effect {
                family_ids.push(effect.effect_id);
            }
            family_ids.sort_unstable();
            family_ids.dedup();
            (whole_effect, None, family_ids)
        } else {
            let (stat_name, type_name) = name.split_once(':').ok_or_else(unknown_bonus)?;
            (resolve_effect_name(db, stat_name)?, Some(type_name), Vec::new())
        };
        let (stat_id, group_id) = match &resolved {
            Some(effect) => db.query_row(
                "SELECT CASE WHEN is_stat THEN id END, CASE WHEN is_group THEN id END FROM effects WHERE id = ?1",
                [effect.effect_id],
                |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, Option<i64>>(1)?)),
            )?,
            None => (None, None),
        };
        let type_id = match type_name {
            Some(type_name) => {
                if stat_id.is_none() {
                    return Err(unknown_bonus());
                }
                Some(
                db.query_row("SELECT id FROM bonus_types WHERE name = ?1 UNION SELECT bonus_type_id FROM bonus_type_aliases WHERE name = ?1", [type_name], |row| row.get::<_, i64>(0))
                    .optional()?
                    .ok_or_else(unknown_bonus)?,
            )
            }
            None => None,
        };
        Ok(Self { stat_id, group_id, type_id, family_ids })
    }

    fn predicate(&self, link: &str, owner: EffectOwner) -> String {
        let owner_kind = owner.as_str();
        let (_, owner_column) = owner.table();
        let mut alternatives = Vec::new();
        if !self.family_ids.is_empty() {
            alternatives.push(format!(
                "{link}.effect_id IN ({})",
                self.family_ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(",")
            ));
        }
        if let Some(stat_id) = self.stat_id {
            let type_condition =
                self.type_id.map_or(String::new(), |type_id| format!(" AND ob.bonus_type_id = {type_id}"));
            alternatives.push(format!("EXISTS (SELECT 1 FROM owner_bonuses ob WHERE ob.owner_kind = '{owner_kind}' AND ob.owner_id = {link}.{owner_column} AND ob.effect_link_order = {link}.sort_order AND ob.stat_id = {stat_id}{type_condition})"));
        }
        if let Some(group_id) = self.group_id {
            alternatives.push(format!("EXISTS (SELECT 1 FROM owner_bonuses ob WHERE ob.owner_kind = '{owner_kind}' AND ob.owner_id = {link}.{owner_column} AND ob.effect_link_order = {link}.sort_order AND ob.group_effect_id = {group_id})"));
        }
        format!("({})", alternatives.join(" OR "))
    }

    pub(super) fn positions(
        &self,
        db: &Connection,
        owner: EffectOwner,
        ids: Option<&[i64]>,
    ) -> Result<BTreeMap<i64, BTreeSet<i64>>, ApiError> {
        let (table, column) = owner.table();
        let restriction = ids.map_or(String::new(), |ids| format!(" AND line.{column} IN ({})", sql_integer_list(ids)));
        let sql = format!("SELECT line.{column}, (SELECT COUNT(*) FROM {table} prior WHERE prior.{column}=line.{column} AND prior.sort_order<line.sort_order) FROM {table} line WHERE {}{restriction}", self.predicate("line", owner));
        let mut result = BTreeMap::<i64, BTreeSet<i64>>::new();
        for row in db.prepare(&sql)?.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
            let (owner, position) = row?;
            result.entry(owner).or_default().insert(position);
        }
        Ok(result)
    }
}

#[derive(Clone, Default)]
pub(super) struct MatchEvidence {
    pub(super) effects: BTreeSet<i64>,
    sets: BTreeMap<i64, EntityReference>,
    tiers: BTreeMap<(i64, i64), TierEvidence>,
}

#[derive(Clone)]
struct TierEvidence {
    set: EntityReference,
    tier: i64,
    effects: BTreeSet<i64>,
}

impl MatchEvidence {
    pub(super) fn extend(&mut self, other: &Self) {
        self.effects.extend(&other.effects);
        self.sets.extend(other.sets.iter().map(|(&id, set)| (id, set.clone())));
        for (&key, tier) in &other.tiers {
            self.tiers.entry(key).or_insert_with(|| tier.clone()).effects.extend(&tier.effects);
        }
    }

    pub(super) fn as_json(&self) -> Value {
        let mut sets = self.sets.values().collect::<Vec<_>>();
        sets.sort_by_key(|set| (&set.name, &set.slug));
        let mut tiers = self.tiers.values().collect::<Vec<_>>();
        tiers.sort_by_key(|tier| (&tier.set.name, &tier.set.slug, tier.tier));
        let tiers = tiers
            .into_iter()
            .map(|tier| json!({"set_slug":tier.set.slug,"tier":tier.tier,"effects":tier.effects}))
            .collect::<Vec<_>>();
        json!({"effects":self.effects,"sets":sets,"set_tiers":tiers})
    }
}

struct FilterMatch {
    effect: Option<EffectMatch>,
    sets: BTreeMap<i64, MatchEvidence>,
    choices: ChoiceMatches,
}

impl FilterMatch {
    fn condition(&self, scope: SlotChoiceScope) -> String {
        let mut conditions = scope.items_whose_slots_take(&self.choices);
        if let Some(effect) = &self.effect {
            conditions.push(format!(
                "EXISTS (SELECT 1 FROM item_effects ie WHERE ie.item_id=i.id AND {})",
                effect.predicate("ie", EffectOwner::Item)
            ));
        }
        if !self.sets.is_empty() {
            conditions.push(format!(
                "i.id IN (SELECT member.item_id FROM set_bonus_items member WHERE member.set_id IN ({}))",
                sql_integer_list(&self.sets.keys().copied().collect::<Vec<_>>())
            ));
        }
        if conditions.is_empty() {
            "0".into()
        } else {
            any_of(&conditions)
        }
    }
}

pub(in crate::routes::v1) struct ItemMatches {
    bonus: Vec<FilterMatch>,
    bonus_all: bool,
    set_all: bool,
    sets: Vec<FilterMatch>,
    pub(super) scope: SlotChoiceScope,
    pub(super) choices: ChoiceMatches,
}

impl ItemMatches {
    pub(in crate::routes::v1) fn choices_for_rows(&self) -> ChoiceMatches {
        let mut choices = self.choices.clone();
        for (evidence, all) in [(&self.bonus, self.bonus_all), (&self.sets, self.set_all)] {
            choices.retain_matches(&evidence.iter().map(|entry| &entry.choices).collect::<Vec<_>>(), all);
        }
        choices
    }

    pub(in crate::routes::v1) fn resolve(
        db: &Connection,
        bonuses: &[crate::query::EffectName],
        sets: &[String],
        include_set_bonuses: bool,
        scope: SlotChoiceScope,
        bonus_all: bool,
        set_all: bool,
    ) -> Result<Self, ApiError> {
        let mut result =
            Self { bonus: Vec::new(), bonus_all, set_all, sets: Vec::new(), scope, choices: ChoiceMatches::default() };
        for name in sets {
            let set = db.query_row("SELECT id,slug,name FROM set_bonuses WHERE name=?1", [name], |row| {
                Ok(EntityReference { id: row.get(0)?, slug: row.get(1)?, name: row.get(2)? })
            })?;
            let sets = BTreeMap::from([(
                set.id,
                MatchEvidence { sets: BTreeMap::from([(set.id, set)]), ..MatchEvidence::default() },
            )]);
            let choices = ChoiceMatches::in_sets(db, &sets, scope)?;
            result.choices.extend(&choices);
            result.sets.push(FilterMatch { effect: None, sets, choices });
        }
        for name in bonuses {
            let effect = EffectMatch::resolve(db, &name.0)?;
            let tiers = if include_set_bonuses {
                effect.positions(db, EffectOwner::SetBonusTier, None)?
            } else {
                BTreeMap::new()
            };
            let mut sets = BTreeMap::<i64, MatchEvidence>::new();
            if !tiers.is_empty() {
                let ids = sql_integer_list(&tiers.keys().copied().collect::<Vec<_>>());
                let sql = format!("SELECT s.id,s.slug,s.name,t.id,t.equipped_count FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id WHERE t.id IN ({ids})");
                for row in db.prepare(&sql)?.query_map([], |row| {
                    Ok((
                        EntityReference { id: row.get(0)?, slug: row.get(1)?, name: row.get(2)? },
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })? {
                    let (set, id, tier) = row?;
                    sets.entry(set.id)
                        .or_default()
                        .tiers
                        .insert((set.id, tier), TierEvidence { set, tier, effects: tiers[&id].clone() });
                }
            }
            let mut choices = ChoiceMatches::in_sets(db, &sets, scope)?;
            if scope.is_enabled() {
                choices.add_effects(db, &effect, scope)?;
            }
            result.choices.extend(&choices);
            result.bonus.push(FilterMatch { effect: Some(effect), sets, choices });
        }
        Ok(result)
    }

    pub(super) fn conditions(&self) -> Vec<String> {
        [(&self.bonus, self.bonus_all), (&self.sets, self.set_all)]
            .into_iter()
            .filter(|(evidence, _)| !evidence.is_empty())
            .map(|(evidence, all)| {
                format!(
                    "({})",
                    evidence.iter().map(|entry| entry.condition(self.scope)).collect::<Vec<_>>().join(if all {
                        " AND "
                    } else {
                        " OR "
                    })
                )
            })
            .collect()
    }

    pub(in crate::routes::v1) fn active(&self) -> bool {
        !self.bonus.is_empty() || !self.sets.is_empty()
    }

    pub(super) fn attach(&self, db: &Connection, rows: &mut [Value]) -> Result<(), ApiError> {
        for row in rows.iter_mut() {
            row["matched"] = Value::Null;
        }
        if !self.active() || rows.is_empty() {
            return Ok(());
        }
        let ids = rows.iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
        let mut evidence = BTreeMap::<i64, MatchEvidence>::new();
        for entry in &self.bonus {
            for (owner, positions) in entry.effect.as_ref().unwrap().positions(db, EffectOwner::Item, Some(&ids))? {
                evidence.entry(owner).or_default().effects.extend(positions);
            }
        }
        let mut sets = BTreeMap::<i64, MatchEvidence>::new();
        for entry in self.bonus.iter().chain(&self.sets) {
            for (&id, matched) in &entry.sets {
                sets.entry(id).or_default().extend(matched);
            }
        }
        if !sets.is_empty() {
            let sql = format!(
                "SELECT item_id,set_id FROM set_bonus_items WHERE item_id IN ({}) AND set_id IN ({})",
                sql_integer_list(&ids),
                sql_integer_list(&sets.keys().copied().collect::<Vec<_>>())
            );
            for row in db.prepare(&sql)?.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
                let (item, set) = row?;
                evidence.entry(item).or_default().extend(&sets[&set]);
            }
        }
        let mut sockets = self.scope.matched_choices(db, &ids, &self.choices)?;
        for row in rows {
            let id = row["id"].as_i64().unwrap();
            let mut slots = sockets.remove(&id).unwrap_or_default();
            let mut matched = evidence.remove(&id).unwrap_or_default().as_json();
            for kind in ddo_model::enums::SlotTypeKind::ALL {
                matched[super::slot_collection_key(kind)] = Value::Array(slots.remove(&kind).unwrap_or_default());
            }
            row["matched"] = matched;
        }
        Ok(())
    }
}
