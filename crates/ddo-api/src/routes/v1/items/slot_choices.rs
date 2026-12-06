use super::matching::EffectMatch;
use crate::db::{json_rows, sql_integer_list, WhereClause};
use crate::error::ApiError;
use crate::routes::v1::response_schemas::MatchedChoiceSet;
use ddo_model::enums::{EffectOwner, SlotTypeKind};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::routes::v1) enum ChoiceKind {
    Augment,
    Option,
}

struct SlotChoicePath {
    kind: ChoiceKind,
    joins: &'static str,
    id_column: &'static str,
}

const FITTING_AUGMENT: SlotChoicePath = SlotChoicePath {
    kind: ChoiceKind::Augment,
    joins: "JOIN augment_slots fits ON fits.slot_id = socket.slot_id",
    id_column: "fits.augment_id",
};

const OWN_OPTION: SlotChoicePath = SlotChoicePath {
    kind: ChoiceKind::Option,
    joins: "JOIN socket_options choice ON choice.set_id = socket.option_set_id",
    id_column: "choice.id",
};

const AUGMENT_SOCKET_PATHS: &[SlotChoicePath] = &[FITTING_AUGMENT];
const CRAFTING_SLOT_PATHS: &[SlotChoicePath] = &[
    FITTING_AUGMENT,
    SlotChoicePath {
        kind: ChoiceKind::Augment,
        joins: "JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id = socket.slot_id \
                JOIN crafting_recipes recipe ON recipe.recipe_group_id = recipe_group.id \
                JOIN crafting_recipe_augments yielded ON yielded.recipe_id = recipe.id",
        id_column: "yielded.augment_id",
    },
    OWN_OPTION,
];
const RANDOM_EFFECT_PATHS: &[SlotChoicePath] = &[OWN_OPTION];

impl SlotChoicePath {
    fn source_sql(&self) -> String {
        format!("FROM item_augment_slots socket {}", self.joins)
    }
}

pub(in crate::routes::v1) fn augment_socket_choices(slot_id: i64) -> String {
    AUGMENT_SOCKET_PATHS
        .iter()
        .map(|path| format!("SELECT {} FROM (SELECT {slot_id} AS slot_id) socket {}", path.id_column, path.joins))
        .collect::<Vec<_>>()
        .join(" UNION ")
}

pub(in crate::routes::v1) fn crafting_slot_choices(
    db: &Connection,
    system: i64,
    kind: ChoiceKind,
    labels: &[String],
    option_sets: &[i64],
) -> Result<String, ApiError> {
    slot_type_choices(db, SlotTypeKind::CraftingSlot, Some(system), kind, labels, option_sets)
}

pub(in crate::routes::v1) fn random_effect_choices(
    db: &Connection,
    labels: &[String],
    option_sets: &[i64],
) -> Result<String, ApiError> {
    slot_type_choices(db, SlotTypeKind::RandomEffect, None, ChoiceKind::Option, labels, option_sets)
}

fn slot_type_choices(
    db: &Connection,
    slot_kind: SlotTypeKind,
    system: Option<i64>,
    kind: ChoiceKind,
    labels: &[String],
    option_sets: &[i64],
) -> Result<String, ApiError> {
    let mut conditions = vec![format!("k.kind='{}'", slot_kind.as_str())];
    if let Some(system) = system {
        conditions.push(format!("k.crafting_system_id={system}"));
    }
    if !labels.is_empty() {
        let mut filter = WhereClause::default();
        filter.add_bound_list_condition("label IN (?)", labels.iter().cloned());
        let ids = json_rows(db, &format!("SELECT id FROM augment_slot_types {}", filter.to_sql()), filter.params())?
            .iter()
            .map(|row| row["id"].as_i64().unwrap())
            .collect::<Vec<_>>();
        conditions.push(format!("k.slot_id IN ({})", sql_integer_list(&ids)));
    }
    if !option_sets.is_empty() {
        conditions.push(format!("s.id IN ({})", sql_integer_list(option_sets)));
    }
    let source = format!("(SELECT k.slot_id,s.id AS option_set_id FROM slot_type_kinds k LEFT JOIN socket_option_sets s ON s.slot_id=k.slot_id WHERE {}) socket", conditions.join(" AND "));
    Ok(SlotChoiceScope::for_kind(slot_kind)
        .paths()
        .filter(|(_, path)| path.kind == kind)
        .map(|(_, path)| format!("SELECT {} FROM {source} {}", path.id_column, path.joins))
        .collect::<Vec<_>>()
        .join(" UNION "))
}

#[derive(Clone, Copy)]
pub(in crate::routes::v1) struct SlotChoiceScope {
    pub(super) includes_crafting_slots: bool,
    pub(super) includes_augment_sockets: bool,
    pub(super) includes_random_effects: bool,
}

impl SlotChoiceScope {
    pub(in crate::routes::v1) fn for_kind(kind: SlotTypeKind) -> Self {
        Self {
            includes_crafting_slots: kind == SlotTypeKind::CraftingSlot,
            includes_augment_sockets: kind == SlotTypeKind::AugmentSocket,
            includes_random_effects: kind == SlotTypeKind::RandomEffect,
        }
    }

    fn paths(self) -> impl Iterator<Item = (SlotTypeKind, &'static SlotChoicePath)> {
        SlotTypeKind::ALL.into_iter().flat_map(move |kind| {
            let (enabled, paths) = match kind {
                SlotTypeKind::AugmentSocket => (self.includes_augment_sockets, AUGMENT_SOCKET_PATHS),
                SlotTypeKind::CraftingSlot => (self.includes_crafting_slots, CRAFTING_SLOT_PATHS),
                SlotTypeKind::RandomEffect => (self.includes_random_effects, RANDOM_EFFECT_PATHS),
            };
            paths.iter().filter(move |_| enabled).map(move |path| (kind, path))
        })
    }

    fn takes(self, kind: ChoiceKind) -> bool {
        self.paths().any(|(_, path)| path.kind == kind)
    }

    pub(super) fn is_enabled(self) -> bool {
        self.paths().next().is_some()
    }

    pub(super) fn items_whose_slots_take(self, matches: &ChoiceMatches) -> Vec<String> {
        self.paths()
            .filter_map(|(kind, path)| {
                let ids = matches.for_kind(path.kind).keys().copied().collect::<Vec<_>>();
                if ids.is_empty() {
                    return None;
                }
                Some(format!(
                    "i.id IN (SELECT slot_kind.item_id FROM item_slot_kinds slot_kind WHERE slot_kind.kind='{}' \
                     AND (slot_kind.item_id,slot_kind.sort_order) IN \
                     (SELECT socket.item_id,socket.sort_order {} WHERE {} IN ({})))",
                    kind.as_str(),
                    path.source_sql(),
                    path.id_column,
                    sql_integer_list(&ids)
                ))
            })
            .collect()
    }

    pub(super) fn matched_choices(
        self,
        db: &Connection,
        ids: &[i64],
        matches: &ChoiceMatches,
    ) -> Result<BTreeMap<i64, BTreeMap<SlotTypeKind, Vec<Value>>>, ApiError> {
        let choices = matching_choices(db, ids, self, matches)?;
        let mut groups = BTreeMap::<(i64, SlotTypeKind, i64), Vec<Value>>::new();
        for choice in choices {
            groups.entry((choice.item, choice.slot_kind, choice.sort_order)).or_default().push(choice.first());
        }
        let mut result = BTreeMap::<i64, BTreeMap<SlotTypeKind, Vec<Value>>>::new();
        for ((item, kind, sort_order), choices) in groups {
            result
                .entry(item)
                .or_default()
                .entry(kind)
                .or_default()
                .push(json!({"sort_order":sort_order,"count":choices.len(),"first":choices[0]}));
        }
        Ok(result)
    }
}

#[derive(Clone, Default)]
struct ChoiceMatch {
    effects: BTreeSet<i64>,
    set: Option<MatchedChoiceSet>,
}

impl ChoiceMatch {
    fn extend(&mut self, other: &Self) {
        self.effects.extend(&other.effects);
        if let Some(set) = &other.set {
            if self.set.as_ref().is_none_or(|existing| set.slug < existing.slug) {
                self.set = Some(set.clone());
            }
        }
    }
}

#[derive(Clone, Default)]
pub(in crate::routes::v1) struct ChoiceMatches {
    augments: BTreeMap<i64, ChoiceMatch>,
    options: BTreeMap<i64, ChoiceMatch>,
}

impl ChoiceMatches {
    pub(in crate::routes::v1) fn condition(&self, kind: ChoiceKind, column: &str) -> String {
        format!("{column} IN ({})", sql_integer_list(&self.for_kind(kind).keys().copied().collect::<Vec<_>>()))
    }

    pub(in crate::routes::v1) fn attach(&self, kind: ChoiceKind, rows: &mut [Value], active: bool) {
        for row in rows {
            row["matched"] = if active {
                let matched = self.for_kind(kind).get(&row["id"].as_i64().unwrap()).unwrap();
                json!({"effects":matched.effects,"set":matched.set})
            } else {
                Value::Null
            };
        }
    }

    pub(super) fn retain_matches(&mut self, matches: &[&Self], all: bool) {
        if matches.is_empty() {
            return;
        }
        for kind in [ChoiceKind::Augment, ChoiceKind::Option] {
            self.for_kind_mut(kind).retain(|id, _| {
                let mut membership = matches.iter().map(|entry| entry.for_kind(kind).contains_key(id));
                if all {
                    membership.all(|matched| matched)
                } else {
                    membership.any(|matched| matched)
                }
            });
        }
    }

    fn for_kind(&self, kind: ChoiceKind) -> &BTreeMap<i64, ChoiceMatch> {
        match kind {
            ChoiceKind::Augment => &self.augments,
            ChoiceKind::Option => &self.options,
        }
    }
    fn for_kind_mut(&mut self, kind: ChoiceKind) -> &mut BTreeMap<i64, ChoiceMatch> {
        match kind {
            ChoiceKind::Augment => &mut self.augments,
            ChoiceKind::Option => &mut self.options,
        }
    }
    pub(super) fn in_sets(
        db: &Connection,
        sets: &BTreeMap<i64, String>,
        scope: SlotChoiceScope,
    ) -> Result<Self, ApiError> {
        let mut result = Self::default();
        if sets.is_empty() {
            return Ok(result);
        }
        for kind in [ChoiceKind::Augment, ChoiceKind::Option] {
            if !scope.takes(kind) {
                continue;
            }
            let (table, column, set_column) = match kind {
                ChoiceKind::Augment => ("set_bonus_augments", "augment_id", "set_id"),
                ChoiceKind::Option => ("socket_option_set_bonuses", "option_id", "set_bonus_id"),
            };
            let sql = format!(
                "SELECT choice.{column},matched_set.slug,matched_set.name FROM {table} choice JOIN set_bonuses matched_set ON matched_set.id=choice.{set_column} WHERE choice.{set_column} IN ({})",
                sql_integer_list(&sets.keys().copied().collect::<Vec<_>>())
            );
            for row in db.prepare(&sql)?.query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, MatchedChoiceSet { slug: row.get(1)?, name: row.get(2)? }))
            })? {
                let (id, set) = row?;
                result
                    .for_kind_mut(kind)
                    .entry(id)
                    .or_default()
                    .extend(&ChoiceMatch { effects: BTreeSet::new(), set: Some(set) });
            }
        }
        Ok(result)
    }
    pub(super) fn add_effects(
        &mut self,
        db: &Connection,
        effect: &EffectMatch,
        scope: SlotChoiceScope,
    ) -> Result<(), ApiError> {
        for (kind, owner) in
            [(ChoiceKind::Augment, EffectOwner::Augment), (ChoiceKind::Option, EffectOwner::SocketOption)]
        {
            if !scope.takes(kind) {
                continue;
            }
            for (id, effects) in effect.positions(db, owner, None)? {
                self.for_kind_mut(kind).entry(id).or_default().effects.extend(effects);
            }
        }
        Ok(())
    }
    pub(super) fn extend(&mut self, other: &Self) {
        for kind in [ChoiceKind::Augment, ChoiceKind::Option] {
            for (&id, flags) in other.for_kind(kind) {
                self.for_kind_mut(kind).entry(id).or_default().extend(flags);
            }
        }
    }
}

const CHOICE_ORDER: &[&str] = &["min_level", "name", "kind", "slug", "option_set_slug", "position"];

pub(in crate::routes::v1) fn choice_list_order(
    query: &crate::query::ListQuery,
    kind: ChoiceKind,
    fields: &[(&str, &str)],
    default: &str,
) -> Result<String, ApiError> {
    let mut order = crate::query::sort_order(&query.sort, fields, default)?;
    for field in CHOICE_ORDER {
        let column = match (kind, *field) {
            (ChoiceKind::Augment, "min_level") => "a.min_level",
            (ChoiceKind::Augment, "name") => "a.name",
            (ChoiceKind::Augment, "slug") => "a.slug",
            (ChoiceKind::Option, "min_level") => "o.min_level",
            (ChoiceKind::Option, "name") => "o.name",
            (ChoiceKind::Option, "option_set_slug") => "s.slug",
            (ChoiceKind::Option, "position") => "o.option_order",
            _ => continue,
        };
        order.push_str(&format!(",({column}) IS NULL,{column}"));
    }
    Ok(order)
}

struct ChoiceRow {
    item: i64,
    sort_order: i64,
    slot_kind: SlotTypeKind,
    identity: Value,
    matched: ChoiceMatch,
}

impl ChoiceRow {
    fn first(&self) -> Value {
        let mut first = self.identity.clone();
        first.as_object_mut().unwrap().remove("min_level");
        first["set_slug"] = json!(self.matched.set.as_ref().map(|set| &set.slug));
        first["set_name"] = json!(self.matched.set.as_ref().map(|set| &set.name));
        first
    }
}

fn matching_choices(
    db: &Connection,
    ids: &[i64],
    scope: SlotChoiceScope,
    matches: &ChoiceMatches,
) -> Result<Vec<ChoiceRow>, ApiError> {
    let mut choices = BTreeMap::<(i64, i64, ChoiceKind, i64), ChoiceRow>::new();
    for (slot_kind, path) in scope.paths() {
        let candidates = matches.for_kind(path.kind);
        if candidates.is_empty() {
            continue;
        }
        let (metadata, columns) = match path.kind {
            ChoiceKind::Augment => (
                format!("JOIN augments target ON target.id={}", path.id_column),
                "target.min_level,target.name,target.slug,NULL,NULL",
            ),
            ChoiceKind::Option => (
                format!(
                    "JOIN socket_options target ON target.id={} JOIN socket_option_sets owner ON owner.id=target.set_id",
                    path.id_column
                ),
                "target.min_level,target.name,NULL,owner.slug,target.option_order",
            ),
        };
        let sql = format!(
            "SELECT socket.item_id,socket.sort_order,{}, {columns} {} {metadata} \
             WHERE (socket.item_id,socket.sort_order) IN \
                 (SELECT slot_kind.item_id,slot_kind.sort_order FROM item_slot_kinds slot_kind WHERE slot_kind.kind='{}') \
             AND socket.item_id IN ({}) AND {} IN ({})",
            path.id_column,
            path.source_sql(),
            slot_kind.as_str(),
            sql_integer_list(ids),
            path.id_column,
            sql_integer_list(&candidates.keys().copied().collect::<Vec<_>>())
        );
        for row in db.prepare(&sql)?.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
            ))
        })? {
            let (item, sort_order, id, level, name, slug, owner, position) = row?;
            choices.entry((item, sort_order, path.kind, id)).or_insert_with(|| ChoiceRow {
                item,
                sort_order,
                slot_kind,
                matched: candidates[&id].clone(),
                identity: match path.kind {
                    ChoiceKind::Augment => json!({"kind":"augment","slug":slug,"name":name,"min_level":level}),
                    ChoiceKind::Option => json!({"kind":"option","option_set_slug":owner,"position":position,"name":name,"min_level":level}),
                },
            });
        }
    }
    let mut choices = choices.into_values().collect::<Vec<_>>();
    choices.sort_by(|a, b| {
        (a.item, a.sort_order)
            .cmp(&(b.item, b.sort_order))
            .then_with(|| crate::query::compare_ordered_fields(&a.identity, &b.identity, CHOICE_ORDER))
    });
    Ok(choices)
}

pub(super) fn any_of(conditions: &[String]) -> String {
    format!("({})", conditions.join(" OR "))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::EffectName;
    use crate::routes::v1::items::{matching::ItemMatches, slot_collection_key};

    fn fixture_db() -> Connection {
        let mut db = Connection::open_in_memory().unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::tree::build_from_data(&data, &mut db).unwrap();
        db
    }

    fn fixture_with_data_edits(edit: impl FnOnce(&std::path::Path)) -> Connection {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path();
        ddo_etl::tree::export_database(&fixture_db(), root).unwrap();
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../ddo-etl/tests/fixtures/data");
        ddo_etl::icons::copy_data_icons(&fixture, &root.join("icons")).unwrap();
        ddo_etl::icons::place_enhancement_icons_beside_trees(root).unwrap();
        std::fs::remove_dir_all(root.join("icons/enhancements")).unwrap();
        edit(root);
        let mut db = Connection::open_in_memory().unwrap();
        ddo_etl::tree::build_from_data(root, &mut db).unwrap();
        db
    }

    fn fixture_with_a_foreign_option_grant() -> Connection {
        let db = fixture_db();
        db.execute_batch(
            "INSERT INTO socket_option_grants(option_id,sort_order,slot_id)
             SELECT choice.id,0,slot.id FROM socket_options choice
             JOIN socket_option_sets owner ON owner.id=choice.set_id
             CROSS JOIN augment_slot_types slot
             WHERE owner.slug='crafting-nearly-finished-celestial-emerald-ring'
               AND choice.name='+8 Constitution' AND slot.slug='green';",
        )
        .unwrap();
        assert_eq!(db.changes(), 1);
        db
    }

    #[test]
    fn reachable_slots_do_not_follow_another_items_option() {
        let db = fixture_with_a_foreign_option_grant();
        let count: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM item_reachable_slot_types reachable
             JOIN items item ON item.id=reachable.item_id
             JOIN augment_slot_types slot ON slot.id=reachable.slot_id
             WHERE item.slug='bazmorath-the-curator-of-decay' AND slot.slug='green'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "Baz'Morath cannot gain Green from Celestial Emerald Ring's option");
    }

    #[test]
    fn rolled_slots_do_not_follow_fitting_augment_grants() {
        let db = fixture_with_data_edits(|root| {
            let path = root.join("packs/shared/augments/ruby/ruby-of-acid-damage.toml");
            let original = std::fs::read_to_string(&path).unwrap();
            std::fs::write(
                path,
                format!("grants_augment = \"Sun\"\n{original}\n[[slot]]\nslot = \"crafting: variant\"\n"),
            )
            .unwrap();
        });
        assert_reachable_slots_agree(&db);
    }

    #[test]
    fn augment_sockets_do_not_follow_option_grants() {
        let db = fixture_with_data_edits(|root| {
            let item = root.join("packs/unsourced/gear/celestial-emerald-ring.toml");
            let original = std::fs::read_to_string(&item).unwrap();
            assert_eq!(original.matches("slot = \"blue\"").count(), 1);
            std::fs::write(item, original.replace("slot = \"blue\"", "slot = \"blue\"\nset = \"Reach Probe\""))
                .unwrap();
            let folder = root.join("packs/unsourced/sockets/blue");
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(
                folder.join("reach-probe.toml"),
                "label='blue'\nname='Reach Probe'\n[[option]]\nname='Adds Sun'\n[[option.grant]]\nslot='sun'\n",
            )
            .unwrap();
        });
        assert_reachable_slots_agree(&db);
    }

    #[test]
    fn reachable_slot_types_agree_with_choice_paths_for_every_fixture_item() {
        assert_reachable_slots_agree(&fixture_with_a_foreign_option_grant());
    }

    #[test]
    fn reachable_slot_types_agree_with_choice_paths_for_every_authored_item() {
        let mut db = Connection::open_in_memory().unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        ddo_etl::tree::build_from_data(&data, &mut db).unwrap();
        assert_reachable_slots_agree(&db);
    }

    fn assert_reachable_slots_agree(db: &Connection) {
        let scope = SlotChoiceScope {
            includes_crafting_slots: true,
            includes_augment_sockets: true,
            includes_random_effects: true,
        };
        let initial = db
            .prepare(
                "SELECT socket.item_id,socket.slot_id,socket.option_set_id
             FROM item_augment_slots socket JOIN items item ON item.id=socket.item_id
             WHERE NOT item.is_legacy",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, Option<i64>>(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let mut pending = std::collections::VecDeque::from(initial);
        let mut visited = BTreeSet::new();
        while let Some((item, slot, option_set)) = pending.pop_front() {
            if !visited.insert((item, slot, option_set)) {
                continue;
            }
            let kind: String =
                db.query_row("SELECT kind FROM slot_type_kinds WHERE slot_id=?1", [slot], |row| row.get(0)).unwrap();
            let mut granted = BTreeSet::<i64>::new();
            for (_, path) in scope.paths().filter(|(path_kind, _)| path_kind.as_str() == kind) {
                let (table, column) = match path.kind {
                    ChoiceKind::Augment => ("augment_socket_grants", "augment_id"),
                    ChoiceKind::Option => ("socket_option_grants", "option_id"),
                };
                let sql = format!(
                    "SELECT grant.slot_id FROM (SELECT ?1 AS slot_id,?2 AS option_set_id) socket {} \
                     JOIN {table} grant ON grant.{column}={}",
                    path.joins, path.id_column,
                );
                granted.extend(
                    db.prepare(&sql)
                        .unwrap()
                        .query_map(rusqlite::params![slot, option_set], |row| row.get::<_, i64>(0))
                        .unwrap()
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .unwrap(),
                );
            }
            granted.extend(
                db.prepare(
                    "SELECT recipe.grants_slot_id FROM crafting_recipes recipe
                 WHERE recipe.grants_slot_id IS NOT NULL AND recipe.recipe_group_id IN (
                     SELECT id FROM crafting_recipe_groups WHERE slot_id=?1
                     UNION SELECT recipe_group_id FROM crafting_socket_mirrors WHERE mirror_id=?1)",
                )
                .unwrap()
                .query_map([slot], |row| row.get::<_, i64>(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap(),
            );
            pending.extend(granted.into_iter().map(|next| (item, next, None)));
        }
        let expected = visited.into_iter().map(|(item, slot, _)| (item, slot)).collect::<BTreeSet<_>>();
        let actual = db
            .prepare("SELECT item_id,slot_id FROM item_reachable_slot_types")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<BTreeSet<_>>>()
            .unwrap();
        let names = |pairs: BTreeSet<(i64, i64)>| {
            pairs.into_iter().map(|(item,slot)| {
            db.query_row("SELECT item.slug,slot.slug FROM items item CROSS JOIN augment_slot_types slot WHERE item.id=?1 AND slot.id=?2", [item,slot], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?))).unwrap()
        }).collect::<BTreeSet<_>>()
        };
        assert!(
            actual == expected,
            "model reach must equal the module's transitive choice paths; unexpected: {:?}; missing: {:?}",
            names(actual.difference(&expected).copied().collect()),
            names(expected.difference(&actual).copied().collect())
        );
    }

    #[test]
    fn each_kind_matches_the_list_and_counts_distinct_choices_for_every_fixture_item() {
        let db = fixture_db();
        let all = crate::db::json_rows(&db, "SELECT id,slug FROM items ORDER BY id", []).unwrap();
        let ids = all.iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
        for crafting in [false, true] {
            for color in [false, true] {
                for random in [false, true] {
                    let scope = SlotChoiceScope {
                        includes_crafting_slots: crafting,
                        includes_augment_sockets: color,
                        includes_random_effects: random,
                    };
                    for (bonus, set, tiers) in [
                        (Some("Constitution"), None, false),
                        (Some("Healing Amplification"), None, false),
                        (Some("Accuracy"), None, false),
                        (None, Some("Fabricator's Ingenuity"), false),
                        (None, Some("Perfect Silence"), false),
                        (Some("Sneak Attack Dice"), None, true),
                    ] {
                        let bonuses = bonus.into_iter().map(|name| EffectName(name.to_string())).collect::<Vec<_>>();
                        let sets = set.into_iter().map(str::to_string).collect::<Vec<_>>();
                        let matches = ItemMatches::resolve(&db, &bonuses, &sets, tiers, scope, false, false).unwrap();
                        let sql = format!("SELECT i.id FROM items i WHERE {}", matches.conditions().join(" AND "));
                        let listed = db
                            .prepare(&sql)
                            .unwrap()
                            .query_map([], |row| row.get::<_, i64>(0))
                            .unwrap()
                            .collect::<Result<BTreeSet<_>, _>>()
                            .unwrap();
                        let choices = matching_choices(&db, &ids, scope, &matches.choices).unwrap();
                        let mut rows = all.clone();
                        matches.attach(&db, &mut rows).unwrap();
                        for row in rows {
                            let id = row["id"].as_i64().unwrap();
                            let evidence = &row["matched"];
                            let any = evidence
                                .as_object()
                                .unwrap()
                                .values()
                                .any(|value| !value.as_array().unwrap().is_empty());
                            assert_eq!(listed.contains(&id),any,"{}: bonus={bonus:?},set={set:?},crafting={crafting},color={color},random={random}: {evidence}",row["slug"]);
                            for (kind, enabled) in [
                                (SlotTypeKind::AugmentSocket, color),
                                (SlotTypeKind::CraftingSlot, crafting),
                                (SlotTypeKind::RandomEffect, random),
                            ] {
                                let slots = evidence[slot_collection_key(kind)].as_array().unwrap();
                                assert!(enabled || slots.is_empty(), "disabled {}", kind.as_str());
                                let mut expected = BTreeMap::<i64, Vec<&ChoiceRow>>::new();
                                for choice in
                                    choices.iter().filter(|choice| choice.item == id && choice.slot_kind == kind)
                                {
                                    expected.entry(choice.sort_order).or_default().push(choice);
                                }
                                assert_eq!(slots.len(), expected.len());
                                for slot in slots {
                                    let choices = &expected[&slot["sort_order"].as_i64().unwrap()];
                                    let distinct = choices
                                        .iter()
                                        .map(|choice| choice.first().to_string())
                                        .collect::<BTreeSet<_>>();
                                    assert_eq!(slot["count"], distinct.len());
                                    assert_eq!(slot["first"], choices[0].first());
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
