use super::matching::EffectMatch;
use crate::db::sql_integer_list;
use crate::error::ApiError;
use crate::routes::v1::response_schemas::MatchedChoiceSet;
use ddo_model::enums::EffectOwner;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum ChoiceKind {
    Augment,
    Option,
}

struct SocketChoicePath {
    kind: ChoiceKind,
    joins: &'static str,
    id_column: &'static str,
    is_fitting_augment: bool,
}

const SOCKET_CHOICE_PATHS: [SocketChoicePath; 4] = [
    SocketChoicePath {
        kind: ChoiceKind::Augment,
        joins: "JOIN augment_slot_types socket_type ON socket_type.id = socket.slot_id \
                JOIN augment_slots fits ON fits.slot_id = socket.slot_id",
        id_column: "fits.augment_id",
        is_fitting_augment: true,
    },
    SocketChoicePath {
        kind: ChoiceKind::Augment,
        joins: "JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id = socket.slot_id \
                JOIN crafting_recipes recipe ON recipe.recipe_group_id = recipe_group.id \
                JOIN crafting_recipe_augments yielded ON yielded.recipe_id = recipe.id",
        id_column: "yielded.augment_id",
        is_fitting_augment: false,
    },
    SocketChoicePath {
        kind: ChoiceKind::Option,
        joins: "JOIN socket_options choice ON choice.set_id = socket.option_set_id",
        id_column: "choice.id",
        is_fitting_augment: false,
    },
    SocketChoicePath {
        kind: ChoiceKind::Option,
        joins: "JOIN crafting_recipe_groups recipe_group ON recipe_group.slot_id = socket.slot_id \
                JOIN crafting_recipes recipe ON recipe.recipe_group_id = recipe_group.id \
                JOIN crafting_recipe_set_options yielded ON yielded.recipe_id = recipe.id",
        id_column: "yielded.option_id",
        is_fitting_augment: false,
    },
];

#[derive(Clone, Copy)]
pub(super) struct SocketChoiceScope {
    pub(super) includes_crafted_sockets: bool,
    pub(super) includes_color_sockets: bool,
}

impl SocketChoiceScope {
    fn family_condition(self, path: &SocketChoicePath) -> Option<&'static str> {
        if path.is_fitting_augment {
            match (self.includes_crafted_sockets, self.includes_color_sockets) {
                (true, true) => Some("1"),
                (true, false) => Some("socket_type.family <> 'standard'"),
                (false, true) => Some("socket_type.family = 'standard'"),
                (false, false) => None,
            }
        } else {
            self.includes_crafted_sockets.then_some("1")
        }
    }

    pub(super) fn items_whose_sockets_take(self, matches: &ChoiceMatches) -> Vec<String> {
        SOCKET_CHOICE_PATHS
            .iter()
            .filter_map(|path| {
                let family = self.family_condition(path)?;
                let ids = matches.for_kind(path.kind).keys().copied().collect::<Vec<_>>();
                if ids.is_empty() {
                    return None;
                }
                Some(format!(
                    "i.id IN (SELECT socket.item_id FROM item_augment_slots socket {} WHERE {family} AND {} IN ({}))",
                    path.joins,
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
    ) -> Result<BTreeMap<i64, Vec<Value>>, ApiError> {
        let choices = read_choices(db, ids, None, self, matches, true, None)?;
        let mut groups = BTreeMap::<(i64, i64), Vec<Value>>::new();
        for choice in choices {
            groups.entry((choice.item, choice.socket)).or_default().push(choice.first());
        }
        let mut result = BTreeMap::<i64, Vec<Value>>::new();
        for ((item, sort_order), choices) in groups {
            result
                .entry(item)
                .or_default()
                .push(json!({"sort_order":sort_order,"count":choices.len(),"first":choices[0]}));
        }
        Ok(result)
    }
}

#[derive(Clone, Default)]
pub(super) struct ChoiceMatch {
    pub(super) effects: BTreeSet<i64>,
    pub(super) set: Option<MatchedChoiceSet>,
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

#[derive(Default)]
pub(super) struct ChoiceMatches {
    augments: BTreeMap<i64, ChoiceMatch>,
    options: BTreeMap<i64, ChoiceMatch>,
}

impl ChoiceMatches {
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
        scope: SocketChoiceScope,
    ) -> Result<Self, ApiError> {
        let mut result = Self::default();
        if sets.is_empty() {
            return Ok(result);
        }
        for kind in [ChoiceKind::Augment, ChoiceKind::Option] {
            if !(scope.includes_crafted_sockets || (kind == ChoiceKind::Augment && scope.includes_color_sockets)) {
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
        scope: SocketChoiceScope,
    ) -> Result<(), ApiError> {
        for (kind, owner) in
            [(ChoiceKind::Augment, EffectOwner::Augment), (ChoiceKind::Option, EffectOwner::SocketOption)]
        {
            if kind == ChoiceKind::Option && !scope.includes_crafted_sockets {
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

pub(super) const CHOICE_ORDER: &[&str] = &["min_level", "name", "kind", "slug", "option_set_slug", "position"];

pub(super) struct ChoiceRow {
    item: i64,
    socket: i64,
    kind: ChoiceKind,
    id: i64,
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

fn read_choices(
    db: &Connection,
    ids: &[i64],
    socket_order: Option<i64>,
    scope: SocketChoiceScope,
    matches: &ChoiceMatches,
    only_matching: bool,
    search: Option<&str>,
) -> Result<Vec<ChoiceRow>, ApiError> {
    let mut choices = BTreeMap::<(i64, i64, ChoiceKind, i64), ChoiceRow>::new();
    let search = search
        .map(str::trim)
        .filter(|search| !search.is_empty())
        .map(|search| format!("%{}%", crate::db::like_escaped_text(search)));
    for path in &SOCKET_CHOICE_PATHS {
        let family = scope.family_condition(path).unwrap_or("0");
        let candidates = matches.for_kind(path.kind);
        if only_matching && (family == "0" || candidates.is_empty()) {
            continue;
        }
        let (metadata, columns) = match path.kind {
            ChoiceKind::Augment => (
                format!("JOIN augments target ON target.id={}", path.id_column),
                "target.min_level,target.name,target.slug,NULL,NULL",
            ),
            ChoiceKind::Option => (
                format!("JOIN socket_options target ON target.id={} JOIN socket_option_sets owner ON owner.id=target.set_id", path.id_column),
                "target.min_level,target.name,NULL,owner.slug,target.option_order",
            ),
        };
        let socket_condition = socket_order.map_or(String::new(), |order| format!(" AND socket.sort_order={order}"));
        let match_condition = if only_matching {
            format!(
                " AND {family} AND {} IN ({})",
                path.id_column,
                sql_integer_list(&candidates.keys().copied().collect::<Vec<_>>())
            )
        } else {
            String::new()
        };
        let search_condition = if search.is_some() { " AND target.name LIKE ?1 ESCAPE '\\'" } else { "" };
        let sql = format!("SELECT socket.item_id,socket.sort_order,{}, {columns}, ({family}) FROM item_augment_slots socket {} {metadata} WHERE socket.item_id IN ({}){socket_condition}{match_condition}{search_condition}",path.id_column,path.joins,sql_integer_list(ids));
        for row in db.prepare(&sql)?.query_map(rusqlite::params_from_iter(search.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, bool>(8)?,
            ))
        })? {
            let (item, socket, id, level, name, slug, owner, position, enabled) = row?;
            let flags = if enabled { candidates.get(&id).cloned().unwrap_or_default() } else { ChoiceMatch::default() };
            let choice = choices.entry((item, socket, path.kind, id)).or_insert_with(|| ChoiceRow {
                item,
                socket,
                id,
                kind: path.kind,
                matched: ChoiceMatch::default(),
                identity: match path.kind {
                    ChoiceKind::Augment => json!({"kind":"augment","slug":slug,"name":name,"min_level":level}),
                    ChoiceKind::Option => json!({"kind":"option","option_set_slug":owner,"position":position,"name":name,"min_level":level}),
                },
            });
            choice.matched.extend(&flags);
        }
    }
    let mut choices = choices.into_values().collect::<Vec<_>>();
    choices.sort_by(|a, b| {
        (a.item, a.socket)
            .cmp(&(b.item, b.socket))
            .then_with(|| crate::query::compare_fixed_order(&a.identity, &b.identity, CHOICE_ORDER))
    });
    Ok(choices)
}

pub(super) fn any_of(conditions: &[String]) -> String {
    format!("({})", conditions.join(" OR "))
}

pub(super) fn choices_of(
    db: &Connection,
    item: i64,
    socket: i64,
    query: &crate::query::ListQuery,
    matches: &super::matching::ItemMatches,
) -> Result<Value, ApiError> {
    let exists: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM item_augment_slots WHERE item_id=?1 AND sort_order=?2)",
        (item, socket),
        |row| row.get(0),
    )?;
    if !exists {
        return Err(ApiError::NotFound);
    }
    let choices = read_choices(db, &[item], Some(socket), matches.scope, &matches.choices, false, query.q.as_deref())?;
    let total = choices.len();
    let limit = query.limit.unwrap_or(100).clamp(1, 10000);
    let offset = query.offset.unwrap_or(0).max(0);
    let choices = choices.into_iter().skip(offset as usize).take(limit as usize).collect::<Vec<_>>();
    let augment_ids =
        choices.iter().filter(|choice| choice.kind == ChoiceKind::Augment).map(|choice| choice.id).collect::<Vec<_>>();
    let option_ids =
        choices.iter().filter(|choice| choice.kind == ChoiceKind::Option).map(|choice| choice.id).collect::<Vec<_>>();
    let mut augments = super::super::augments::augments_by_ids(db, &augment_ids)?
        .into_iter()
        .map(|row| (row["id"].as_i64().unwrap(), row))
        .collect::<BTreeMap<_, _>>();
    let mut options = super::super::socket_option_sets::options_by_id(db, &option_ids)?;
    let mut rows = Vec::new();
    for choice in choices {
        let mut row = match choice.kind {
            ChoiceKind::Augment => augments.remove(&choice.id),
            ChoiceKind::Option => options.remove(&choice.id),
        }
        .ok_or_else(|| ApiError::Internal(anyhow::anyhow!("socket choice {} has no record", choice.id)))?;
        let fields = row.as_object_mut().unwrap();
        fields.remove("id");
        fields.extend(choice.identity.as_object().unwrap().clone());
        fields.insert("matched_effects".into(), json!(choice.matched.effects));
        fields.insert("matched_set".into(), json!(choice.matched.set));
        rows.push(row);
    }
    Ok(json!({"choices":rows,"total":total,"limit":limit,"offset":offset}))
}
