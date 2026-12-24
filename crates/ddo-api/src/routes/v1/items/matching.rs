use super::slot_choices::{any_of, ChoiceMatches, SlotChoiceScope, SlotTypeIds};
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
    fn condition(&self, scope: SlotChoiceScope, slot_types: &SlotTypeIds) -> String {
        let mut conditions = scope.items_whose_slots_take(&self.choices, slot_types);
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
    scope: SlotChoiceScope,
    choices: ChoiceMatches,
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

    pub(in crate::routes::v1) fn active(&self) -> bool {
        !self.bonus.is_empty() || !self.sets.is_empty()
    }
}

pub(super) struct ItemListMatches {
    filters: ItemMatches,
    slot_types: SlotTypeIds,
}

impl ItemListMatches {
    pub(super) fn read(db: &Connection, filters: ItemMatches) -> Result<Self, ApiError> {
        let slot_types = if filters.active() && filters.scope.is_enabled() {
            SlotTypeIds::read(db)?
        } else {
            SlotTypeIds::default()
        };
        Ok(Self { filters, slot_types })
    }

    pub(super) fn conditions(&self) -> Vec<String> {
        [(&self.filters.bonus, self.filters.bonus_all), (&self.filters.sets, self.filters.set_all)]
            .into_iter()
            .filter(|(evidence, _)| !evidence.is_empty())
            .map(|(evidence, all)| {
                format!(
                    "({})",
                    evidence
                        .iter()
                        .map(|entry| entry.condition(self.filters.scope, &self.slot_types))
                        .collect::<Vec<_>>()
                        .join(if all { " AND " } else { " OR " })
                )
            })
            .collect()
    }

    pub(super) fn attach(&self, db: &Connection, rows: &mut [Value]) -> Result<(), ApiError> {
        for row in rows.iter_mut() {
            row["matched"] = Value::Null;
        }
        if !self.filters.active() || rows.is_empty() {
            return Ok(());
        }
        let ids = rows.iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
        let mut evidence = BTreeMap::<i64, MatchEvidence>::new();
        for entry in &self.filters.bonus {
            for (owner, positions) in entry.effect.as_ref().unwrap().positions(db, EffectOwner::Item, Some(&ids))? {
                evidence.entry(owner).or_default().effects.extend(positions);
            }
        }
        let mut sets = BTreeMap::<i64, MatchEvidence>::new();
        for entry in self.filters.bonus.iter().chain(&self.filters.sets) {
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
        let mut sockets = self.filters.scope.matched_choices(db, &ids, &self.filters.choices, &self.slot_types)?;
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

#[cfg(test)]
mod tests {
    use crate::query_plans::{every_switch_combination, item_list_path, ServedFixture};
    use crate::request_paths::json_response;
    use serde_json::Value;
    use std::collections::{BTreeMap, BTreeSet};

    type SourcesByItem = BTreeMap<String, BTreeSet<String>>;

    async fn matched_sources(router: &axum::Router, parameters: &[(&str, &str)]) -> SourcesByItem {
        let path = item_list_path(&[parameters, &[("include_legacy", "true"), ("limit", "10000")]].concat());
        let page = json_response(router, &path).await.unwrap();
        let rows = page["items"].as_array().unwrap();
        assert_eq!(page["total"], rows.len(), "{path}");
        let sources_of = |row: &Value| {
            let evidence = row["matched"].as_object().unwrap().iter();
            let sources = evidence.filter(|(_, matches)| !matches.as_array().unwrap().is_empty());
            sources.map(|(source, _)| source.clone()).collect()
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
                for (key, match_key, names) in [("bonus", "bonus_match", bonuses), ("set", "set_match", sets)] {
                    let mut alone = Vec::new();
                    for name in names {
                        let parameters = [&[(key, name)], switches.as_slice()].concat();
                        alone.push(matched_sources(&router, &parameters).await);
                    }
                    for mode in ["any", "all"] {
                        let filters = [(key, names[0]), (key, names[1]), (match_key, mode)];
                        let parameters = [&filters, switches.as_slice()].concat();
                        let listed = matched_sources(&router, &parameters).await;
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
                        let listed = matched_sources(&router, &parameters).await;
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
