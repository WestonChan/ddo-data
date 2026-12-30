use super::slot_choices::{ChoiceIds, ChoiceKind, ChoiceMatches, MatchingSockets, SlotChoiceScope, SlotTypeIds};
use crate::db::{reference_row_columns, sql_integer_list, EntityReference, WhereClause};
use crate::effect_names::resolve_effect_name;
use crate::error::ApiError;
use ddo_model::enums::{EffectOwner, EntityKind, SlotTypeKind};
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
            fn resolved_matches(&self, db: &rusqlite::Connection) -> Result<crate::routes::v1::items::matching::ItemListMatches, crate::error::ApiError> {
                let filters = crate::routes::v1::items::matching::ItemMatches::resolve(
                    db, &self.bonus, &self.set, self.include_set_bonuses == Some(true),
                    crate::routes::v1::items::slot_choices::SlotChoiceScope {
                        includes_crafting_slots: self.include_crafting == Some(true),
                        includes_augment_sockets: self.include_color_augments == Some(true),
                        includes_random_effects: self.include_random_effects == Some(true),
                    },
                    self.bonus_match.as_deref() == Some("all"),
                    self.set_match.as_deref() == Some("all"),
                )?;
                crate::routes::v1::items::matching::ItemListMatches::read(db, filters)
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

    fn line_condition(&self, owner: EffectOwner) -> String {
        let (_, owner_column) = owner.table();
        let lines_granting = |granted: String| {
            format!(
                "(line.{owner_column},line.sort_order) IN (SELECT ob.owner_id,ob.effect_link_order FROM owner_bonuses ob \
                 WHERE ob.owner_kind='{}' AND {granted})",
                owner.as_str()
            )
        };
        let mut alternatives = Vec::new();
        if !self.family_ids.is_empty() {
            alternatives.push(format!("line.effect_id IN ({})", sql_integer_list(&self.family_ids)));
        }
        if let Some(stat_id) = self.stat_id {
            let type_condition =
                self.type_id.map_or(String::new(), |type_id| format!(" AND ob.bonus_type_id={type_id}"));
            alternatives.push(lines_granting(format!("ob.stat_id={stat_id}{type_condition}")));
        }
        if let Some(group_id) = self.group_id {
            alternatives.push(lines_granting(format!("ob.group_effect_id={group_id}")));
        }
        alternatives.join(" OR ")
    }

    pub(super) fn positions(
        &self,
        db: &Connection,
        owner: EffectOwner,
    ) -> Result<BTreeMap<i64, BTreeSet<i64>>, ApiError> {
        let (table, column) = owner.table();
        let sql = format!("SELECT line.{column}, (SELECT COUNT(*) FROM {table} prior WHERE prior.{column}=line.{column} AND prior.sort_order<line.sort_order) FROM {table} line WHERE {}", self.line_condition(owner));
        let mut result = BTreeMap::<i64, BTreeSet<i64>>::new();
        for row in db.prepare(&sql)?.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
            let (owner, position) = row?;
            result.entry(owner).or_default().insert(position);
        }
        Ok(result)
    }
}

#[derive(Clone, Default)]
pub(in crate::routes::v1) struct MatchEvidence {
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
    value: String,
    set_ids: BTreeSet<i64>,
    choices: ChoiceIds,
}

impl FilterMatch {
    fn of(value: &str, sets: &BTreeMap<i64, MatchEvidence>, choices: &ChoiceMatches) -> Self {
        Self { value: value.to_owned(), set_ids: sets.keys().copied().collect(), choices: choices.ids() }
    }

    fn item_condition(&self, scope: SlotChoiceScope, slot_types: &SlotTypeIds) -> String {
        let mut conditions = scope.items_whose_slots_take(&self.choices, slot_types);
        conditions.push(format!(
            "i.id IN (SELECT member.item_id FROM set_bonus_items member WHERE member.set_id IN ({}))",
            sql_integer_list(&self.set_ids.iter().copied().collect::<Vec<_>>())
        ));
        format!("({})", conditions.join(" OR "))
    }
}

struct BonusMatch {
    tiers: BTreeMap<(i64, i64), BTreeSet<i64>>,
    effect: EffectMatch,
    reached: FilterMatch,
}

pub(in crate::routes::v1) struct ItemMatches {
    bonuses: Vec<BonusMatch>,
    bonus_all: bool,
    sets: Vec<FilterMatch>,
    set_all: bool,
    scope: SlotChoiceScope,
    choices: ChoiceMatches,
    set_evidence: BTreeMap<i64, MatchEvidence>,
}

fn hidden_names<'a>(text: &str, values: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut names = Vec::new();
    for value in values {
        if !names.contains(&value) && super::search_evidence::hidden_filter(text, value) {
            names.push(value);
        }
    }
    names
}

impl ItemMatches {
    pub(super) fn choice_evidence(&self, kind: ChoiceKind, id: i64, text: &str) -> (Value, Vec<&str>) {
        let values = self
            .bonuses
            .iter()
            .map(|bonus| &bonus.reached)
            .chain(&self.sets)
            .filter(|matched| matched.choices.for_kind(kind).contains(&id))
            .map(|matched| matched.value.as_str());
        (self.choices.for_kind(kind)[&id].as_json(), hidden_names(text, values))
    }

    pub(in crate::routes::v1) fn choices_for_rows(&self) -> ChoiceMatches {
        let mut choices = self.choices.clone();
        let chosen_by_bonus = self.bonuses.iter().map(|bonus| &bonus.reached.choices).collect::<Vec<_>>();
        let chosen_by_set = self.sets.iter().map(|set| &set.choices).collect::<Vec<_>>();
        choices.retain_matches(&chosen_by_bonus, self.bonus_all);
        choices.retain_matches(&chosen_by_set, self.set_all);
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
        let mut result = Self {
            bonuses: Vec::new(),
            bonus_all,
            sets: Vec::new(),
            set_all,
            scope,
            choices: ChoiceMatches::default(),
            set_evidence: BTreeMap::new(),
        };
        let columns = reference_row_columns(EntityKind::Set, "s");
        for name in sets {
            let (id, set) = db.query_row(
                &format!("SELECT s.id AS set_id,{columns} FROM set_bonuses s WHERE s.name=?1"),
                [name],
                |row| Ok((row.get("set_id")?, EntityReference::from_row(row)?)),
            )?;
            let sets =
                BTreeMap::from([(id, MatchEvidence { sets: BTreeMap::from([(id, set)]), ..MatchEvidence::default() })]);
            let choices = ChoiceMatches::in_sets(db, &sets, scope)?;
            result.add_evidence(&sets, &choices);
            result.sets.push(FilterMatch::of(name, &sets, &choices));
        }
        for name in bonuses {
            let effect = EffectMatch::resolve(db, &name.0)?;
            let tiers =
                if include_set_bonuses { effect.positions(db, EffectOwner::SetBonusTier)? } else { BTreeMap::new() };
            let mut sets = BTreeMap::<i64, MatchEvidence>::new();
            if !tiers.is_empty() {
                let ids = sql_integer_list(&tiers.keys().copied().collect::<Vec<_>>());
                let sql = format!("SELECT t.set_id,{columns},t.id AS tier_id,t.equipped_count FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id WHERE t.id IN ({ids})");
                for row in db.prepare(&sql)?.query_map([], |row| {
                    Ok((
                        row.get::<_, i64>("set_id")?,
                        EntityReference::from_row(row)?,
                        row.get::<_, i64>("tier_id")?,
                        row.get::<_, i64>("equipped_count")?,
                    ))
                })? {
                    let (set_id, set, id, tier) = row?;
                    sets.entry(set_id)
                        .or_default()
                        .tiers
                        .insert((set_id, tier), TierEvidence { set, tier, effects: tiers[&id].clone() });
                }
            }
            let mut choices = ChoiceMatches::in_sets(db, &sets, scope)?;
            if scope.is_enabled() {
                choices.add_effects(db, &effect, scope)?;
            }
            result.add_evidence(&sets, &choices);
            let tiers = sets
                .values()
                .flat_map(|evidence| evidence.tiers.iter().map(|(&key, tier)| (key, tier.effects.clone())))
                .collect();
            result.bonuses.push(BonusMatch { tiers, effect, reached: FilterMatch::of(&name.0, &sets, &choices) });
        }
        Ok(result)
    }

    fn add_evidence(&mut self, sets: &BTreeMap<i64, MatchEvidence>, choices: &ChoiceMatches) {
        self.choices.extend(choices);
        for (&id, evidence) in sets {
            self.set_evidence.entry(id).or_default().extend(evidence);
        }
    }

    pub(in crate::routes::v1) fn active(&self) -> bool {
        !self.bonuses.is_empty() || !self.sets.is_empty()
    }
}

pub(super) struct ItemListMatches {
    filters: ItemMatches,
    slot_types: SlotTypeIds,
    sockets: MatchingSockets,
    set_ids_by_member: BTreeMap<i64, BTreeSet<i64>>,
    effects_by_item: BTreeMap<i64, Vec<BTreeSet<i64>>>,
    item_ids_matching_bonuses: BTreeSet<i64>,
}

impl ItemListMatches {
    pub(super) fn read(db: &Connection, filters: ItemMatches) -> Result<Self, ApiError> {
        let slot_types = if filters.active() && filters.scope.is_enabled() {
            SlotTypeIds::read(db)?
        } else {
            SlotTypeIds::default()
        };
        let sockets = MatchingSockets::read(db, filters.scope, &slot_types, &filters.choices)?;
        let set_ids_by_member = set_ids_by_member(db, filters.set_evidence.keys())?;
        let mut effects_by_item = BTreeMap::new();
        let mut item_ids_matching_bonuses = BTreeSet::new();
        for (index, bonus) in filters.bonuses.iter().enumerate() {
            let mut item_ids = sockets.items_taking(&bonus.reached.choices).collect::<BTreeSet<_>>();
            let members = set_ids_by_member.iter();
            let members = members.filter(|(_, set_ids)| !set_ids.is_disjoint(&bonus.reached.set_ids));
            item_ids.extend(members.map(|(&item_id, _)| item_id));
            for (item_id, positions) in bonus.effect.positions(db, EffectOwner::Item)? {
                item_ids.insert(item_id);
                effects_by_item.entry(item_id).or_insert_with(|| vec![BTreeSet::new(); filters.bonuses.len()])[index] =
                    positions;
            }
            if index > 0 && filters.bonus_all {
                item_ids_matching_bonuses.retain(|item_id| item_ids.contains(item_id));
            } else {
                item_ids_matching_bonuses.append(&mut item_ids);
            }
        }
        Ok(Self { filters, slot_types, sockets, set_ids_by_member, effects_by_item, item_ids_matching_bonuses })
    }

    pub(super) fn add_conditions(&self, where_clause: &mut WhereClause) {
        if !self.filters.bonuses.is_empty() {
            where_clause.add_bound_condition(
                "+i.id IN (SELECT value FROM json_each(?))",
                json!(self.item_ids_matching_bonuses).to_string(),
            );
        }
        if !self.filters.sets.is_empty() {
            let sets = self.filters.sets.iter();
            let conditions = sets.map(|set| set.item_condition(self.filters.scope, &self.slot_types));
            let conjunction = if self.filters.set_all { " AND " } else { " OR " };
            where_clause.add_condition(&format!("({})", conditions.collect::<Vec<_>>().join(conjunction)));
        }
    }

    pub(super) fn active(&self) -> bool {
        self.filters.active()
    }

    pub(super) fn tier_sets(&self, ids: &[i64]) -> BTreeSet<i64> {
        ids.iter()
            .filter_map(|id| self.set_ids_by_member.get(id))
            .flatten()
            .filter(|id| !self.filters.set_evidence[id].tiers.is_empty())
            .copied()
            .collect()
    }

    pub(super) fn effect_names(&self, id: i64, sources: &crate::searched_text::sources::Sources) -> Value {
        let mut rows = Vec::new();
        let hidden = |text: &str, matches: &dyn Fn(usize, &BonusMatch) -> bool| {
            let values = self
                .filters
                .bonuses
                .iter()
                .enumerate()
                .filter(|(index, bonus)| matches(*index, bonus))
                .map(|(_, bonus)| bonus.reached.value.as_str());
            hidden_names(text, values)
        };
        if let Some(positions) = self.effects_by_item.get(&id) {
            for position in positions.iter().flatten().collect::<BTreeSet<_>>() {
                let path = format!("/effects/{position}");
                let (_, text, _) = sources.items[&id].iter().find(|(p, _, _)| *p == path).unwrap();
                let names = hidden(text, &|index, _| positions[index].contains(position));
                rows.push(json!({"kind":"effect","position":position,"matching_names":names}));
            }
        }
        for set_id in self.set_ids_by_member.get(&id).into_iter().flatten() {
            for (&key, tier) in &self.filters.set_evidence[set_id].tiers {
                for position in &tier.effects {
                    let (_, _, fragments) = sources.sets[set_id]
                        .iter()
                        .find(|(n, i, _)| *n == tier.tier && *i == *position as usize)
                        .unwrap();
                    let names = hidden(fragments.last().unwrap(), &|_, bonus| {
                        bonus.tiers.get(&key).is_some_and(|effects| effects.contains(position))
                    });
                    rows.push(json!({"kind":"set_tier","set_slug":tier.set.slug,"tier":tier.tier,"position":position,"matching_names":names}));
                }
            }
        }
        Value::Array(rows)
    }

    pub(super) fn add_reasons(
        &self,
        item_id: i64,
        item: &Value,
        lines: &crate::searched_text::sources::ItemLines,
        reasons: &mut super::search_evidence::Reasons,
    ) {
        let bonuses = self.filters.bonuses.iter().enumerate().map(|(index, bonus)| {
            let position = self.effects_by_item.get(&item_id).and_then(|effects| effects[index].first()).copied();
            ("bonus", &bonus.reached, position)
        });
        let sets = self.filters.sets.iter().map(|set| ("set", set, None));
        for (filter, matched, position) in bonuses.chain(sets) {
            let source = if let Some(position) = position {
                let path = format!("/effects/{position}");
                let (_, text, _) =
                    lines.iter().find(|(key, _, _)| *key == path).expect("matched effect must have a source");
                Some(super::search_evidence::Source::effect(text, position as usize))
            } else if let Some(set) = item["sets"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|set| matched.set_ids.contains(&set["id"].as_i64().unwrap()))
            {
                Some(super::search_evidence::Source::set(set))
            } else {
                self.sockets.first_for(item_id, &matched.choices)
            };
            if let Some(source) = source {
                reasons.add_filter(source, filter, &matched.value);
            }
        }
    }

    pub(super) fn evidence(&self, item_id: i64) -> Value {
        let mut evidence = MatchEvidence {
            effects: self.effects_by_item.get(&item_id).into_iter().flatten().flatten().copied().collect(),
            ..MatchEvidence::default()
        };
        for set_id in self.set_ids_by_member.get(&item_id).into_iter().flatten() {
            evidence.extend(&self.filters.set_evidence[set_id]);
        }
        let mut matched = evidence.as_json();
        for kind in SlotTypeKind::ALL {
            matched[super::slot_collection_key(kind)] = self.sockets.evidence_for(item_id, kind, &self.filters);
        }
        matched
    }
}

fn set_ids_by_member<'a>(
    db: &Connection,
    set_ids: impl Iterator<Item = &'a i64>,
) -> Result<BTreeMap<i64, BTreeSet<i64>>, ApiError> {
    let mut set_ids_by_member = BTreeMap::<i64, BTreeSet<i64>>::new();
    let set_ids = set_ids.collect::<Vec<_>>();
    if !set_ids.is_empty() {
        let mut statement = db.prepare_cached(
            "SELECT item_id,set_id FROM set_bonus_items WHERE set_id IN (SELECT value FROM json_each(?1))",
        )?;
        let mut rows = statement.query([json!(set_ids).to_string()])?;
        while let Some(row) = rows.next()? {
            set_ids_by_member.entry(row.get(0)?).or_default().insert(row.get(1)?);
        }
    }
    Ok(set_ids_by_member)
}

#[cfg(test)]
pub(super) const FILTER_COLLECTIONS: [&str; 6] =
    ["effects", "sets", "set_tiers", "augment_sockets", "crafting_slots", "random_effects"];

#[cfg(test)]
mod tests {
    use crate::query_plans::{every_switch_combination, item_list_path, ServedFixture};
    use crate::request_paths::json_response;
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};

    type SourcesByItem = BTreeMap<String, BTreeSet<String>>;

    async fn matched_sources(
        router: &axum::Router,
        parameters: &[(&str, &str)],
        individual: &BTreeMap<(&str, &str), BTreeSet<String>>,
    ) -> SourcesByItem {
        let path = item_list_path(&[parameters, &[("include_legacy", "true"), ("limit", "10000")]].concat());
        let page = json_response(router, &path).await.unwrap();
        let rows = page["items"].as_array().unwrap();
        assert_eq!(page["total"], rows.len(), "{path}");
        let sources_of = |row: &Value| {
            let slug = row["slug"].as_str().unwrap();
            let contributors = row["matched"]["reasons"]
                .as_array()
                .unwrap()
                .iter()
                .flat_map(|reason| reason["filters"].as_array().unwrap())
                .map(|filter| (filter["filter"].as_str().unwrap(), filter["value"].as_str().unwrap()))
                .collect::<Vec<_>>();
            let expected = parameters
                .iter()
                .copied()
                .filter(|pair| {
                    matches!(pair.0, "bonus" | "set") && individual.get(pair).is_none_or(|items| items.contains(slug))
                })
                .collect::<BTreeSet<_>>();
            assert_eq!(contributors.len(), expected.len(), "{path} {slug}");
            assert_eq!(contributors.into_iter().collect::<BTreeSet<_>>(), expected, "{path} {slug}");
            super::FILTER_COLLECTIONS
                .into_iter()
                .filter(|key| !row["matched"][*key].as_array().unwrap().is_empty())
                .map(str::to_owned)
                .collect()
        };
        rows.iter().map(|row| (row["slug"].as_str().unwrap().to_string(), sources_of(row))).collect()
    }

    fn combined(matches: &[SourcesByItem], match_mode: &str) -> BTreeSet<String> {
        let items = matches.iter().map(|sources| sources.keys().cloned().collect::<BTreeSet<_>>());
        let combined = items.reduce(|a, b| if match_mode == "all" { &a & &b } else { &a | &b });
        combined.unwrap()
    }

    #[tokio::test]
    async fn any_lists_the_union_and_all_the_intersection_of_what_each_filter_lists_alone() {
        let fixture = ServedFixture::build();
        let router = fixture.router();
        let mut has_matched_through_different_sources = false;
        let mut has_listed_nothing = false;
        for switches in every_switch_combination() {
            for (bonuses, sets) in [
                (["Healing Amplification", "Acid Absorption"], ["Fabricator's Ingenuity", "Eminence of Winter"]),
                (["Melee Threat Generation", "Constitution"], ["Eminence of Winter", "Perfect Silence"]),
            ] {
                let mut listed_by_group = BTreeMap::new();
                let mut individual = BTreeMap::new();
                for (key, match_key, names) in [("bonus", "bonus_match", bonuses), ("set", "set_match", sets)] {
                    let mut alone = Vec::new();
                    for name in names {
                        let parameters = [&[(key, name)], switches.as_slice()].concat();
                        let items = matched_sources(&router, &parameters, &individual).await;
                        individual.insert((key, name), items.keys().cloned().collect());
                        alone.push(items);
                    }
                    for mode in ["any", "all"] {
                        let filters = [(key, names[0]), (key, names[1]), (match_key, mode)];
                        let parameters = [&filters, switches.as_slice()].concat();
                        let listed = matched_sources(&router, &parameters, &individual).await;
                        let listed = listed.into_keys().collect::<BTreeSet<_>>();
                        assert_eq!(listed, combined(&alone, mode), "{parameters:?}");
                        has_listed_nothing |= listed.is_empty();
                        has_matched_through_different_sources |=
                            mode == "all" && listed.iter().any(|item| alone[0][item].is_disjoint(&alone[1][item]));
                        listed_by_group.insert((key, mode), listed);
                    }
                }
                for bonus_mode in ["any", "all"] {
                    for set_mode in ["any", "all"] {
                        let filters = [
                            ("bonus", bonuses[0]),
                            ("bonus", bonuses[1]),
                            ("bonus_match", bonus_mode),
                            ("set", sets[0]),
                            ("set", sets[1]),
                            ("set_match", set_mode),
                        ];
                        let parameters = [&filters, switches.as_slice()].concat();
                        let listed = matched_sources(&router, &parameters, &individual).await;
                        let expected = &listed_by_group[&("bonus", bonus_mode)] & &listed_by_group[&("set", set_mode)];
                        assert_eq!(listed.into_keys().collect::<BTreeSet<_>>(), expected, "{parameters:?}");
                    }
                }
            }
        }
        assert!(has_matched_through_different_sources, "no item meets two filters through different sources");
        assert!(has_listed_nothing, "every combination lists an item");
    }

    async fn listed_slugs(router: &axum::Router, parameters: &[(&str, &str)]) -> Vec<String> {
        let page = json_response(router, &item_list_path(parameters)).await.unwrap();
        page["items"].as_array().unwrap().iter().map(|row| row["slug"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn a_bonus_filter_keeps_the_order_of_items_that_sort_equal() {
        let fixture = ServedFixture::build();
        let router = fixture.router();
        let level = [("min_level", "4")];
        let category = [("category", "Jewelry"), ("category", "Clothing")];
        let slot = [("slot", "Ring"), ("slot", "Hands"), ("slot", "Feet")];
        for filters in [&[][..], &level, &category, &slot, &[&level[..], &category, &slot].concat()] {
            for sort in ["slot", "-category", "item_type"] {
                let unfiltered = [filters, &[("sort", sort), ("limit", "10000")]].concat();
                let every_slug = listed_slugs(&router, &unfiltered).await;
                for bonus in ["Freedom of Movement", "Spell Focus Mastery", "Potency"] {
                    let parameters = [&unfiltered[..], &[("bonus", bonus)]].concat();
                    let matched = listed_slugs(&router, &parameters).await;
                    let expected = every_slug.iter().filter(|slug| matched.contains(slug)).collect::<Vec<_>>();
                    assert_eq!(matched.iter().collect::<Vec<_>>(), expected, "{parameters:?}");
                }
            }
        }
    }
}
