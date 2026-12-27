use super::matching::{EffectMatch, MatchEvidence};
use super::search_evidence::{matching_names, words_in, ChoiceWords, SearchTexts};
use crate::db::{json_rows, sql_integer_list, RowSearch, WhereClause};
use crate::error::ApiError;
use ddo_model::enums::{EffectOwner, SearchedKind, SlotTypeKind};
use ddo_model::search_words::{MatchRank, TypedSearch, WordStrength};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(in crate::routes::v1) enum ChoiceKind {
    Augment,
    Option,
}

impl ChoiceKind {
    fn searched_kind(self) -> SearchedKind {
        match self {
            Self::Augment => SearchedKind::Augment,
            Self::Option => SearchedKind::SocketOption,
        }
    }

    pub(in crate::routes::v1) fn search(self, labels: &[String], option_sets: &[i64]) -> RowSearch<'static> {
        let column = match self {
            Self::Augment => "a.id",
            Self::Option => "o.id",
        };
        let one_label =
            labels.first().is_some_and(|first| labels.iter().all(|label| label.eq_ignore_ascii_case(first)));
        let one_set = option_sets.first().is_some_and(|first| option_sets.iter().all(|id| id == first));
        if one_label || one_set {
            RowSearch::SlotChoice(self.searched_kind(), column)
        } else {
            RowSearch::Card(self.searched_kind(), column)
        }
    }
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
    fn picker_columns(&self) -> (String, &'static str) {
        match self.kind {
            ChoiceKind::Augment => (
                format!("JOIN augments target ON target.id={}", self.id_column),
                "target.min_level,target.name,target.slug,NULL",
            ),
            ChoiceKind::Option => (
                "JOIN socket_option_sets owner ON owner.id=choice.set_id".to_owned(),
                "choice.min_level,choice.name,owner.slug,choice.option_order",
            ),
        }
    }

    fn source_sql(&self) -> String {
        format!("FROM item_augment_slots socket {}", self.joins)
    }
}

pub(in crate::routes::v1) fn augment_socket_choices(slot_ids: &[i64]) -> String {
    AUGMENT_SOCKET_PATHS
        .iter()
        .map(|path| {
            format!(
                "SELECT {} FROM (SELECT id AS slot_id FROM augment_slot_types WHERE id IN ({})) socket {}",
                path.id_column,
                sql_integer_list(slot_ids),
                path.joins
            )
        })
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

pub(in crate::routes::v1) fn slot_ids_for_labels(db: &Connection, labels: &[String]) -> Result<Vec<i64>, ApiError> {
    let mut filter = WhereClause::default();
    filter.add_bound_list_condition("label IN (?)", labels.iter().cloned());
    Ok(json_rows(db, &format!("SELECT id FROM augment_slot_types {}", filter.to_sql()), filter.params())?
        .iter()
        .map(|row| row["id"].as_i64().unwrap())
        .collect())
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
        let ids = slot_ids_for_labels(db, labels)?;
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

#[derive(Default)]
pub(super) struct SlotTypeIds {
    by_kind: BTreeMap<SlotTypeKind, Vec<i64>>,
}

impl SlotTypeIds {
    pub(super) fn read(db: &Connection) -> Result<Self, ApiError> {
        let mut by_kind = BTreeMap::<SlotTypeKind, Vec<i64>>::new();
        let mut statement = db.prepare_cached("SELECT slot_id,kind FROM slot_type_kinds ORDER BY slot_id")?;
        for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
            let (id, kind) = row?;
            let kind = SlotTypeKind::parse(&kind).ok_or_else(|| anyhow::anyhow!("unknown slot type kind {kind:?}"))?;
            by_kind.entry(kind).or_default().push(id);
        }
        Ok(Self { by_kind })
    }

    fn sql_list(&self, kind: SlotTypeKind) -> String {
        sql_integer_list(self.by_kind.get(&kind).map_or(&[], Vec::as_slice))
    }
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

    pub(super) fn items_whose_slots_take(self, choices: &ChoiceIds, slot_types: &SlotTypeIds) -> Vec<String> {
        self.paths()
            .filter_map(|(kind, path)| {
                let ids = choices.for_kind(path.kind);
                if ids.is_empty() {
                    return None;
                }
                Some(format!(
                    "i.id IN (SELECT socket.item_id {} WHERE socket.slot_id IN ({}) AND {} IN ({}))",
                    path.source_sql(),
                    slot_types.sql_list(kind),
                    path.id_column,
                    sql_integer_list(&ids.iter().copied().collect::<Vec<_>>())
                ))
            })
            .collect()
    }
}

#[derive(Clone, Default)]
pub(in crate::routes::v1) struct ByChoiceKind<T> {
    augments: T,
    options: T,
}

impl<T> ByChoiceKind<T> {
    pub(super) fn for_kind(&self, kind: ChoiceKind) -> &T {
        match kind {
            ChoiceKind::Augment => &self.augments,
            ChoiceKind::Option => &self.options,
        }
    }

    fn for_kind_mut(&mut self, kind: ChoiceKind) -> &mut T {
        match kind {
            ChoiceKind::Augment => &mut self.augments,
            ChoiceKind::Option => &mut self.options,
        }
    }
}

pub(super) type ChoiceIds = ByChoiceKind<BTreeSet<i64>>;

impl ChoiceIds {
    fn shares_a_choice_with(&self, other: &Self) -> bool {
        !self.augments.is_disjoint(&other.augments) || !self.options.is_disjoint(&other.options)
    }
}

pub(in crate::routes::v1) type ChoiceMatches = ByChoiceKind<BTreeMap<i64, MatchEvidence>>;

impl ChoiceMatches {
    pub(in crate::routes::v1) fn condition(&self, kind: ChoiceKind, column: &str) -> String {
        format!("{column} IN ({})", sql_integer_list(&self.for_kind(kind).keys().copied().collect::<Vec<_>>()))
    }

    pub(in crate::routes::v1) fn attach(&self, kind: ChoiceKind, rows: &mut [Value], active: bool) {
        for row in rows {
            row["matched"] = if active {
                let matched = self.for_kind(kind).get(&row["id"].as_i64().unwrap()).unwrap();
                matched.as_json()
            } else {
                Value::Null
            };
        }
    }

    pub(super) fn ids(&self) -> ChoiceIds {
        ChoiceIds { augments: self.augments.keys().copied().collect(), options: self.options.keys().copied().collect() }
    }

    pub(super) fn retain_matches(&mut self, matches: &[&ChoiceIds], all: bool) {
        if matches.is_empty() {
            return;
        }
        for kind in [ChoiceKind::Augment, ChoiceKind::Option] {
            self.for_kind_mut(kind).retain(|id, _| {
                let mut membership = matches.iter().map(|entry| entry.for_kind(kind).contains(id));
                if all {
                    membership.all(|matched| matched)
                } else {
                    membership.any(|matched| matched)
                }
            });
        }
    }

    pub(super) fn in_sets(
        db: &Connection,
        sets: &BTreeMap<i64, MatchEvidence>,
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
                "SELECT choice.{column},choice.{set_column} FROM {table} choice WHERE choice.{set_column} IN ({})",
                sql_integer_list(&sets.keys().copied().collect::<Vec<_>>())
            );
            for row in db.prepare(&sql)?.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)))? {
                let (id, set) = row?;
                result.for_kind_mut(kind).entry(id).or_default().extend(&sets[&set]);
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
            for (id, effects) in effect.positions(db, owner)? {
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

enum ChoiceField {
    MinimumLevel,
    Name,
    Kind,
    Slug,
    Position,
}

const CHOICE_ORDER: &[ChoiceField] =
    &[ChoiceField::MinimumLevel, ChoiceField::Name, ChoiceField::Kind, ChoiceField::Slug, ChoiceField::Position];

pub(in crate::routes::v1) fn choice_tie_order(kind: ChoiceKind) -> String {
    let columns = CHOICE_ORDER.iter().filter_map(|field| {
        Some(match (kind, field) {
            (ChoiceKind::Augment, ChoiceField::MinimumLevel) => "a.min_level",
            (ChoiceKind::Augment, ChoiceField::Name) => "a.name",
            (ChoiceKind::Augment, ChoiceField::Slug) => "a.slug",
            (ChoiceKind::Option, ChoiceField::MinimumLevel) => "o.min_level",
            (ChoiceKind::Option, ChoiceField::Name) => "o.name",
            (ChoiceKind::Option, ChoiceField::Slug) => "s.slug",
            (ChoiceKind::Option, ChoiceField::Position) => "o.option_order",
            (_, ChoiceField::Kind) | (ChoiceKind::Augment, ChoiceField::Position) => return None,
        })
    });
    columns.map(|column| format!("({column}) IS NULL,{column}")).collect::<Vec<_>>().join(",")
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct SlotAddress {
    slot_id: i64,
    option_set_id: Option<i64>,
}

pub(super) struct WinningChoice {
    kind: SlotTypeKind,
    order: i64,
    choice: RankedChoice,
}

impl WinningChoice {
    pub(super) fn rank(&self) -> MatchRank {
        slot_rank(self.kind)
    }

    pub(super) fn owner(&self) -> (SearchedKind, i64) {
        self.choice.owner()
    }

    pub(super) fn source(&self) -> super::search_evidence::Source {
        super::search_evidence::Source::choice(self.kind, self.order, self.choice.as_json())
    }
}

fn slot_rank(kind: SlotTypeKind) -> MatchRank {
    if kind == SlotTypeKind::AugmentSocket {
        MatchRank::Augment
    } else {
        MatchRank::Choice
    }
}

pub(super) fn matching_words(
    db: &Connection,
    related: &HashMap<(SearchedKind, i64), ChoiceWords>,
    words: &[String],
    texts: &SearchTexts,
) -> Result<SearchSlots, ApiError> {
    let scope = SlotChoiceScope {
        includes_crafting_slots: true,
        includes_augment_sockets: true,
        includes_random_effects: true,
    };
    let paths = scope
        .paths()
        .map(|(kind, path)| {
            let option = path.kind == ChoiceKind::Option;
            let (details, columns) = path.picker_columns();
            format!(
                "SELECT socket.slot_id,socket.option_set_id,socket.kind,{option},{},{columns}
             FROM sockets socket {} {details} WHERE socket.kind='{}'",
                path.id_column,
                path.joins,
                kind.as_str()
            )
        })
        .collect::<Vec<_>>()
        .join(" UNION ALL ");
    let mut statement = db.prepare_cached(&format!(
        "WITH addresses AS MATERIALIZED (SELECT DISTINCT slot_id,option_set_id FROM item_augment_slots),
              sockets AS MATERIALIZED (
                  SELECT a.slot_id,a.option_set_id,k.kind FROM addresses a JOIN slot_type_kinds k USING(slot_id)
              )
         {paths} LIMIT ?1"
    ))?;
    let mut by_address = BTreeMap::<SlotAddress, AddressMatches>::new();
    let has_choices = related.values().any(|words| words.given != 0);
    let mut rows = statement.query([if has_choices { -1 } else { 0 }])?;
    while let Some(row) = rows.next()? {
        let kind = if row.get::<_, bool>(3)? { ChoiceKind::Option } else { ChoiceKind::Augment };
        let id = row.get::<_, i64>(4)?;
        let Some(&bits) = related.get(&(kind.searched_kind(), id)) else { continue };
        let address = SlotAddress { slot_id: row.get(0)?, option_set_id: row.get(1)? };
        let slot_kind = SlotTypeKind::parse(row.get_ref(2).unwrap().as_str().unwrap()).unwrap();
        let mut choice = RankedChoice::from_row(kind, row, 4)?;
        choice.words = bits;
        AddressMatches::insert(&mut by_address, address, slot_kind, choice);
    }
    by_address.retain(|_, address| address.choices.iter().any(|choice| choice.words.given != 0));
    let matches = MatchingSockets::from_addresses(db, by_address)?;
    let defaults = matches.addresses.iter().map(|a| a.word_group(0, words, texts)).collect::<Vec<_>>();
    let groups = matches.sockets.iter().map(|socket| defaults[socket.address_index]).collect();
    Ok(SearchSlots { matches, groups, constrained: HashMap::new() })
}

#[derive(Clone, Copy)]
struct WordGroup {
    first: usize,
    count: usize,
}

pub(super) struct SearchSlots {
    matches: MatchingSockets,
    groups: Vec<WordGroup>,
    constrained: HashMap<(usize, u32), WordGroup>,
}

struct PickerChoice {
    level: Option<i64>,
    name: String,
    slug: String,
    position: Option<i64>,
}

#[derive(Clone)]
struct RankedChoice {
    kind: ChoiceKind,
    id: i64,
    identity: std::rc::Rc<PickerChoice>,
    words: ChoiceWords,
}

impl RankedChoice {
    fn from_row(kind: ChoiceKind, row: &rusqlite::Row<'_>, start: usize) -> rusqlite::Result<Self> {
        let identity = PickerChoice {
            level: row.get(start + 1)?,
            name: row.get(start + 2)?,
            slug: row.get(start + 3)?,
            position: row.get(start + 4)?,
        };
        Ok(Self { kind, id: row.get(start)?, identity: identity.into(), words: ChoiceWords::default() })
    }

    fn owner(&self) -> (SearchedKind, i64) {
        (self.kind.searched_kind(), self.id)
    }

    fn group_strength(&self, words: &[String], texts: &SearchTexts) -> (usize, usize, u32) {
        let (kind, id) = self.owner();
        let card = texts.card(kind, id).expect("matching choice text");
        let mut starts = 0;
        let mut names = 0;
        for word in words_in(words, self.words.given) {
            let strength = card.choice_word_strength(word).expect("word in choice name or bonus");
            starts += usize::from(strength != WordStrength::Inside);
            names += usize::from(strength == WordStrength::Name);
        }
        (starts, names, self.words.given.reverse_bits())
    }

    fn picker_order(&self, other: &Self) -> std::cmp::Ordering {
        let (a, b) = (&self.identity, &other.identity);
        for field in CHOICE_ORDER {
            let order = match field {
                ChoiceField::MinimumLevel => (a.level.is_none(), a.level).cmp(&(b.level.is_none(), b.level)),
                ChoiceField::Name => a.name.cmp(&b.name),
                ChoiceField::Kind => self.kind.cmp(&other.kind),
                ChoiceField::Slug => a.slug.cmp(&b.slug),
                ChoiceField::Position => a.position.cmp(&b.position),
            };
            if !order.is_eq() {
                return order;
            }
        }
        std::cmp::Ordering::Equal
    }

    fn as_json(&self) -> Value {
        let identity = &self.identity;
        match self.kind {
            ChoiceKind::Augment => json!({"kind":"augment","slug":identity.slug,"name":identity.name}),
            ChoiceKind::Option => {
                json!({"kind":"option","option_set_slug":identity.slug,"position":identity.position,"name":identity.name})
            }
        }
    }
}

struct AddressMatches {
    slot_kind: SlotTypeKind,
    choice_ids: ChoiceIds,
    choices: Vec<RankedChoice>,
}

impl AddressMatches {
    fn of(slot_kind: SlotTypeKind, choice: RankedChoice) -> Self {
        let mut choice_ids = ChoiceIds::default();
        choice_ids.for_kind_mut(choice.kind).insert(choice.id);
        Self { slot_kind, choice_ids, choices: vec![choice] }
    }

    fn word_group(&self, needed: u32, words: &[String], texts: &SearchTexts) -> WordGroup {
        let eligible = self.choices.iter().filter(|choice| choice.words.given & needed == needed);
        let size = eligible.clone().map(|choice| choice.words.given.count_ones()).max().unwrap();
        let largest = eligible.filter(|choice| choice.words.given.count_ones() == size);
        let mask = largest.clone().next().unwrap().words.given;
        let selected = if largest.clone().all(|choice| choice.words.given == mask) {
            mask
        } else {
            largest.max_by_key(|choice| choice.group_strength(words, texts)).unwrap().words.given
        };
        let query = TypedSearch::from_text(&words_in(words, selected).collect::<Vec<_>>().join(" ")).unwrap();
        let (first, _) = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, choice)| choice.words.given == selected)
            .min_by_key(|(_, choice)| {
                let (kind, id) = choice.owner();
                let card = texts.card(kind, id).expect("matching choice text");
                let rank = query.rank(&card).expect("all slot words in choice");
                let identity = &choice.identity;
                let augment_order =
                    (choice.kind == ChoiceKind::Augment).then_some((&identity.name, identity.level, &identity.slug));
                (rank, augment_order)
            })
            .unwrap();
        let count = self.choices.iter().filter(|choice| choice.words.card & selected == selected).count();
        WordGroup { first, count }
    }

    fn add(&mut self, choice: RankedChoice) {
        if self.choice_ids.for_kind_mut(choice.kind).insert(choice.id) {
            self.choices.push(choice);
        }
    }

    fn insert(
        by_address: &mut BTreeMap<SlotAddress, Self>,
        address: SlotAddress,
        kind: SlotTypeKind,
        choice: RankedChoice,
    ) {
        match by_address.entry(address) {
            Entry::Occupied(mut known) => known.get_mut().add(choice),
            Entry::Vacant(unseen) => {
                unseen.insert(Self::of(kind, choice));
            }
        }
    }
}

fn matches_by_address(
    db: &Connection,
    scope: SlotChoiceScope,
    slot_types: &SlotTypeIds,
    matches: &ChoiceMatches,
) -> Result<BTreeMap<SlotAddress, AddressMatches>, ApiError> {
    let mut by_address = BTreeMap::<SlotAddress, AddressMatches>::new();
    for (slot_kind, path) in scope.paths() {
        let candidates = matches.for_kind(path.kind);
        if candidates.is_empty() {
            continue;
        }
        let (details, columns) = path.picker_columns();
        let sql = format!(
            "SELECT socket.slot_id,socket.option_set_id,{},{columns} \
             FROM (SELECT DISTINCT slot_id,option_set_id FROM item_augment_slots WHERE slot_id IN ({})) socket \
             {} {details} WHERE {} IN (SELECT value FROM json_each(?1))",
            path.id_column,
            slot_types.sql_list(slot_kind),
            path.joins,
            path.id_column,
        );
        let candidate_ids = json!(candidates.keys().collect::<Vec<_>>()).to_string();
        let mut statement = db.prepare(&sql)?;
        let mut rows = statement.query([candidate_ids])?;
        while let Some(row) = rows.next()? {
            let address = SlotAddress { slot_id: row.get(0)?, option_set_id: row.get(1)? };
            let choice = RankedChoice::from_row(path.kind, row, 2)?;
            AddressMatches::insert(&mut by_address, address, slot_kind, choice);
        }
    }
    Ok(by_address)
}

struct ItemSocket {
    item_id: i64,
    sort_order: i64,
    address_index: usize,
}

#[derive(Default)]
pub(super) struct MatchingSockets {
    addresses: Vec<AddressMatches>,
    sockets: Vec<ItemSocket>,
}

impl MatchingSockets {
    pub(super) fn read(
        db: &Connection,
        scope: SlotChoiceScope,
        slot_types: &SlotTypeIds,
        matches: &ChoiceMatches,
    ) -> Result<Self, ApiError> {
        let addresses = matches_by_address(db, scope, slot_types, matches)?;
        if addresses.is_empty() {
            return Ok(Self::default());
        }
        Self::from_addresses(db, addresses)
    }

    fn from_addresses(db: &Connection, by_address: BTreeMap<SlotAddress, AddressMatches>) -> Result<Self, ApiError> {
        let (known_addresses, mut addresses): (Vec<_>, Vec<_>) = by_address.into_iter().unzip();
        for hits in &mut addresses {
            hits.choices.sort_unstable_by(RankedChoice::picker_order);
        }
        let mut sockets = Vec::new();
        let mut statement = db.prepare_cached(
            "SELECT item_id,sort_order,slot_id,option_set_id FROM item_augment_slots WHERE ?1 ORDER BY item_id,sort_order",
        )?;
        let mut rows = statement.query([!addresses.is_empty()])?;
        while let Some(row) = rows.next()? {
            let address = SlotAddress { slot_id: row.get(2)?, option_set_id: row.get(3)? };
            if let Ok(address_index) = known_addresses.binary_search(&address) {
                sockets.push(ItemSocket { item_id: row.get(0)?, sort_order: row.get(1)?, address_index });
            }
        }
        Ok(Self { addresses, sockets })
    }

    pub(super) fn items_taking<'a>(&'a self, choices: &ChoiceIds) -> impl Iterator<Item = i64> + 'a {
        let takes_a_choice =
            self.addresses.iter().map(|address| address.choice_ids.shares_a_choice_with(choices)).collect::<Vec<_>>();
        self.sockets.iter().filter(move |socket| takes_a_choice[socket.address_index]).map(|socket| socket.item_id)
    }

    fn slots(&self, item_id: i64) -> impl Iterator<Item = (usize, &ItemSocket, &AddressMatches)> {
        let first = self.sockets.partition_point(|socket| socket.item_id < item_id);
        self.sockets
            .iter()
            .enumerate()
            .skip(first)
            .take_while(move |(_, socket)| socket.item_id == item_id)
            .map(|(index, socket)| (index, socket, &self.addresses[socket.address_index]))
    }

    fn first_matching(
        &self,
        item_id: i64,
        accepts: impl Fn(&RankedChoice) -> bool,
    ) -> Option<(usize, &AddressMatches, &RankedChoice)> {
        self.slots(item_id)
            .filter_map(|(index, _, address)| {
                let choice = address.choices.iter().find(|choice| accepts(choice))?;
                Some((index, address, choice))
            })
            .min_by(|(_, a, left), (_, b, right)| {
                slot_rank(a.slot_kind).cmp(&slot_rank(b.slot_kind)).then_with(|| left.picker_order(right))
            })
    }

    pub(super) fn first_for(&self, item_id: i64, ids: &ChoiceIds) -> Option<super::search_evidence::Source> {
        let (index, address, choice) =
            self.first_matching(item_id, |choice| ids.for_kind(choice.kind).contains(&choice.id))?;
        Some(super::search_evidence::Source::choice(
            address.slot_kind,
            self.sockets[index].sort_order,
            choice.as_json(),
        ))
    }

    pub(super) fn evidence_for(
        &self,
        item_id: i64,
        slot_kind: SlotTypeKind,
        filters: &super::matching::ItemMatches,
    ) -> Value {
        self.slots(item_id)
            .filter(|(_, _, address)| address.slot_kind == slot_kind)
            .map(|(_, socket, address)| {
                let choice = &address.choices[0];
                let (matched, names) = filters.choice_evidence(choice.kind, choice.id, &choice.identity.name);
                let mut first = choice.as_json();
                first["matched"] = matched;
                first["matching_names"] = json!(names);
                json!({"sort_order":socket.sort_order,"count":address.choices.len(),"first":first})
            })
            .collect()
    }
}

impl SearchSlots {
    pub(super) fn covering(
        &mut self,
        item_id: i64,
        needed: u32,
        words: &[String],
        texts: &SearchTexts,
    ) -> Option<WinningChoice> {
        let (index, address, _) =
            self.matches.first_matching(item_id, |choice| choice.words.given & needed == needed)?;
        let group = &mut self.groups[index];
        if address.choices[group.first].words.given & needed != needed {
            let key = (self.matches.sockets[index].address_index, needed);
            *group = *self.constrained.entry(key).or_insert_with(|| address.word_group(needed, words, texts));
        }
        Some(WinningChoice {
            kind: address.slot_kind,
            order: self.matches.sockets[index].sort_order,
            choice: address.choices[group.first].clone(),
        })
    }

    fn slots(&self, id: i64) -> impl Iterator<Item = (SlotTypeKind, i64, usize, &RankedChoice)> {
        self.matches.slots(id).map(|(index, socket, address)| {
            let group = self.groups[index];
            (address.slot_kind, socket.sort_order, group.count, &address.choices[group.first])
        })
    }

    pub(super) fn first_owners(&self, id: i64) -> impl Iterator<Item = (SearchedKind, i64)> + '_ {
        self.slots(id).map(|(_, _, _, choice)| choice.owner())
    }

    pub(super) fn first_choices(
        &self,
        ids: &[i64],
        words: &[String],
        sources: &crate::searched_text::sources::Sources,
    ) -> anyhow::Result<HashMap<(SearchedKind, i64), Value>> {
        let mut choices = HashMap::new();
        for (_, _, _, choice) in ids.iter().flat_map(|&id| self.slots(id)) {
            if let std::collections::hash_map::Entry::Vacant(entry) = choices.entry(choice.owner()) {
                let mut first = choice.as_json();
                let held = words_in(words, choice.words.given).collect::<Vec<_>>();
                first["matching_names"] =
                    json!(matching_names(&choice.identity.name, &sources.choices[entry.key()], held.iter().copied())?);
                entry.insert(json!({"words":held,"first":first}));
            }
        }
        Ok(choices)
    }

    pub(super) fn search_evidence(
        &self,
        id: i64,
        kind: SlotTypeKind,
        choices: &HashMap<(SearchedKind, i64), Value>,
    ) -> Value {
        self.slots(id)
            .filter(|(slot, ..)| *slot == kind)
            .map(|(_, sort_order, count, choice)| {
                let mut slot = choices[&choice.owner()].clone();
                slot["sort_order"] = sort_order.into();
                slot["count"] = count.into();
                slot
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::query::EffectName;
    use crate::routes::v1::items::{matching::ItemMatches, slot_collection_key};
    use ddo_model::search_words::SearchableText;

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
            let path = crate::test_support::input_file(root, "packs/shared/augments/ruby/ruby-of-acid-damage.toml");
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
            let item = crate::test_support::input_file(root, "packs/unsourced/gear/celestial-emerald-ring.toml");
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
                     UNION SELECT recipe_group_id FROM crafting_socket_mirrors WHERE mirror_id=?1)
                   AND ((SELECT COUNT(*) FROM crafting_recipes sibling
                         WHERE sibling.recipe_group_id=recipe.recipe_group_id)=1
                     OR EXISTS (SELECT 1 FROM crafting_recipe_augments made WHERE made.recipe_id=recipe.id)
                     OR EXISTS (SELECT 1 FROM crafting_recipe_upgrades upgrade
                                WHERE upgrade.recipe_id=recipe.id AND upgrade.item_id=?2))",
                )
                .unwrap()
                .query_map([slot, item], |row| row.get::<_, i64>(0))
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

    #[derive(Clone)]
    struct ChoiceDetails {
        served: Value,
        rank: (bool, Option<i64>, String, ChoiceKind, String, i64),
    }

    fn choice_details_by_id(db: &Connection, kind: ChoiceKind) -> BTreeMap<i64, ChoiceDetails> {
        let sql = match kind {
            ChoiceKind::Augment => "SELECT id,min_level,name,slug,0 FROM augments",
            ChoiceKind::Option => {
                "SELECT choice.id,choice.min_level,choice.name,owner.slug,choice.option_order
                 FROM socket_options choice JOIN socket_option_sets owner ON owner.id=choice.set_id"
            }
        };
        db.prepare(sql)
            .unwrap()
            .query_map([], |row| {
                let (level, name): (Option<i64>, String) = (row.get(1)?, row.get(2)?);
                let (slug, position): (String, i64) = (row.get(3)?, row.get(4)?);
                let served = match kind {
                    ChoiceKind::Augment => json!({"kind":"augment","slug":slug,"name":name}),
                    ChoiceKind::Option => {
                        json!({"kind":"option","option_set_slug":slug,"position":position,"name":name})
                    }
                };
                let rank = (level.is_none(), level, name, kind, slug, position);
                Ok((row.get(0)?, ChoiceDetails { served, rank }))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    type ChoicesBySlot = BTreeMap<(i64, SlotTypeKind), BTreeMap<i64, BTreeSet<(ChoiceKind, i64)>>>;

    fn every_choice_by_slot(db: &Connection) -> ChoicesBySlot {
        let every_kind = SlotChoiceScope {
            includes_crafting_slots: true,
            includes_augment_sockets: true,
            includes_random_effects: true,
        };
        let mut choices = ChoicesBySlot::new();
        for (slot_kind, path) in every_kind.paths() {
            let sql = format!(
                "SELECT socket.item_id,socket.sort_order,{} FROM item_slot_kinds classified
                 JOIN item_augment_slots socket USING(item_id,sort_order) {} WHERE classified.kind=?1",
                path.id_column, path.joins
            );
            let mut statement = db.prepare(&sql).unwrap();
            let mut rows = statement.query([slot_kind.as_str()]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                let slots = choices.entry((row.get(0).unwrap(), slot_kind)).or_default();
                slots.entry(row.get(1).unwrap()).or_default().insert((path.kind, row.get(2).unwrap()));
            }
        }
        choices
    }

    fn matching_line_positions(db: &Connection, bonus: &str) -> BTreeMap<i64, Vec<usize>> {
        let mut statement = db
            .prepare(
                "SELECT line.item_id,(effect.name=?1 OR tier_group.name IS ?1 OR EXISTS (
                     SELECT 1 FROM owner_bonuses granted JOIN effects target
                       ON target.id IN (granted.stat_id,granted.group_effect_id)
                     WHERE granted.owner_kind='item' AND granted.owner_id=line.item_id
                       AND granted.effect_link_order=line.sort_order AND target.name=?1))
                 FROM item_effects line JOIN effects effect ON effect.id=line.effect_id
                 LEFT JOIN effect_tier_groups tier_group ON tier_group.id=effect.tier_group_id
                 ORDER BY line.item_id,line.sort_order",
            )
            .unwrap();
        let mut lines = BTreeMap::<i64, Vec<bool>>::new();
        let mut rows = statement.query([bonus]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            lines.entry(row.get(0).unwrap()).or_default().push(row.get(1).unwrap());
        }
        lines
            .into_iter()
            .map(|(item, matches)| {
                (item, matches.iter().enumerate().filter(|(_, matches)| **matches).map(|(index, _)| index).collect())
            })
            .collect()
    }

    fn set_slugs_by_member(db: &Connection, set_condition: &str, name: &str) -> BTreeMap<i64, BTreeSet<String>> {
        let sql = format!(
            "SELECT member.item_id,joined.slug FROM set_bonus_items member
             JOIN set_bonuses joined ON joined.id=member.set_id WHERE {set_condition}"
        );
        let mut statement = db.prepare(&sql).unwrap();
        let mut rows = statement.query([name]).unwrap();
        let mut slugs = BTreeMap::<i64, BTreeSet<String>>::new();
        while let Some(row) = rows.next().unwrap() {
            slugs.entry(row.get(0).unwrap()).or_default().insert(row.get(1).unwrap());
        }
        slugs
    }

    const NAMED_SET: &str = "joined.name=?1";
    const SET_WITH_A_TIER_GRANTING: &str = "joined.id IN (
        SELECT tier.set_id FROM set_bonus_tiers tier JOIN owner_bonuses granted
          ON granted.owner_kind='set_bonus_tier' AND granted.owner_id=tier.id
        JOIN effects target ON target.id=granted.stat_id WHERE target.name=?1)";

    #[tokio::test]
    async fn search_counts_each_matching_choice_once_and_explains_with_a_compatible_choice() {
        let fixture = crate::query_plans::ServedFixture::build();
        assert_search_choices(
            &fixture,
            &["e", "constitution", "amplification", "accuracy", "wisdom", "cold spell"],
            &[("include_legacy", "true"), ("limit", "10000")],
        )
        .await;
    }

    #[tokio::test]
    async fn authored_search_choices_agree_with_the_picker_on_each_timed_page() {
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let authored = crate::query_plans::ServedFixture::from_data(&data);
        let (competition, slots) = assert_search_choices(
            &authored,
            &[
                "constitution",
                "ring wisdom",
                "fortification",
                "29",
                "e",
                "temple of elemental evil",
                "a b c d e f g h i j k l m n o p q r s t",
                "zzz",
                "wisdom fortification",
                "deathblock",
                "globe wisdom",
            ],
            &[("limit", "200")],
        )
        .await;
        assert!(competition.set_over_choice);
        assert!(competition.crafting_over_augment);
        assert!(competition.partial_choice);
        let (_, cold) = assert_search_choices(&authored, &["cold"], &[("limit", "10000")]).await;
        let router = authored.router();
        let mut pickers = PickerLists::new(&authored.db);
        assert!(!slots.is_empty() && !cold.is_empty());
        for PickerCheck { id, kind, slot, counted } in slots.into_iter().chain(cold) {
            let (first, offered) = pickers.offered(&router, id, kind, &slot).await;
            assert_eq!(&counted, offered, "{id} {slot}");
            assert_eq!(&picker_key(&slot["first"]), first, "{id} {slot}");
        }
    }

    #[derive(Default)]
    struct CompetingRelations {
        set_over_choice: bool,
        crafting_over_augment: bool,
        partial_choice: bool,
    }

    type PickerKey = (String, Option<i64>);

    fn picker_key(choice: &Value) -> PickerKey {
        if let Some(slug) = choice["slug"].as_str() {
            (slug.to_owned(), None)
        } else {
            let slug = choice["option_set_slug"].as_str().or_else(|| choice["option_set"]["slug"].as_str()).unwrap();
            (slug.to_owned(), Some(choice["position"].as_i64().unwrap()))
        }
    }

    struct PickerCheck {
        id: i64,
        kind: SlotTypeKind,
        slot: Value,
        counted: BTreeSet<PickerKey>,
    }

    struct PickerLists {
        slots: HashMap<(i64, i64), Value>,
        lists: HashMap<String, (PickerKey, BTreeSet<PickerKey>)>,
    }

    impl PickerLists {
        fn new(db: &Connection) -> Self {
            let rows = json_rows(
                db,
                "SELECT a.item_id,a.sort_order,i.slug AS item,s.label,c.slug AS system,o.slug AS option_set
                FROM item_augment_slots a JOIN augment_slot_types s ON s.id=a.slot_id
                JOIN items i ON i.id=a.item_id
                JOIN slot_type_kinds k ON k.slot_id=a.slot_id
                LEFT JOIN crafting_systems c ON c.id=k.crafting_system_id
                LEFT JOIN socket_option_sets o ON o.id=a.option_set_id",
                [],
            )
            .unwrap();
            let slots = rows
                .into_iter()
                .map(|row| ((row["item_id"].as_i64().unwrap(), row["sort_order"].as_i64().unwrap()), row))
                .collect();
            Self { slots, lists: HashMap::new() }
        }

        async fn offered(
            &mut self,
            router: &axum::Router,
            id: i64,
            kind: SlotTypeKind,
            slot: &Value,
        ) -> &(PickerKey, BTreeSet<PickerKey>) {
            let address = &self.slots[&(id, slot["sort_order"].as_i64().unwrap())];
            let q = slot["words"]
                .as_array()
                .unwrap()
                .iter()
                .map(|word| word.as_str().unwrap())
                .collect::<Vec<_>>()
                .join(" ");
            let base =
                address["system"].as_str().map_or_else(|| "/v1".to_owned(), |s| format!("/v1/crafting-systems/{s}"));
            let mut params = vec![("limit", "10000"), ("q", q.as_str())];
            if kind != SlotTypeKind::RandomEffect {
                params.push(("slot", address["label"].as_str().unwrap()));
            }
            let (route, key) = if let Some(set) = address["option_set"].as_str() {
                params.push(("option_set", set));
                params.push(("item", address["item"].as_str().unwrap()));
                if kind == SlotTypeKind::RandomEffect {
                    ("random-effects", "random_effects")
                } else {
                    ("options", "options")
                }
            } else {
                ("augments", "augments")
            };
            let path = format!("{base}/{route}?{}", serde_urlencoded::to_string(&params).unwrap());
            match self.lists.entry(path) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let page = crate::request_paths::json_response(router, entry.key()).await.unwrap();
                    let rows = page[key].as_array().unwrap();
                    assert_eq!(page["total"], rows.len(), "{}", entry.key());
                    let identities = rows.iter().map(picker_key).collect::<BTreeSet<_>>();
                    assert_eq!(identities.len(), rows.len(), "{}", entry.key());
                    entry.insert((picker_key(&rows[0]), identities))
                }
            }
        }
    }

    fn choice_group_order(text: &str, words: &[String]) -> (std::cmp::Reverse<usize>, Vec<u8>, Vec<usize>) {
        let mut fields = text.split('\t');
        let name = fields.next().unwrap();
        let gives = fields.next().unwrap();
        let mut strengths = Vec::new();
        let mut indices = Vec::new();
        for (index, word) in words.iter().enumerate() {
            let starts = |field: &str| {
                field.split_whitespace().any(|token| {
                    token.starts_with(word) || token.strip_prefix('+').is_some_and(|s| s.starts_with(word))
                })
            };
            let strength = if starts(name) {
                0
            } else if starts(gives) {
                1
            } else if name.contains(word) || gives.contains(word) {
                2
            } else {
                continue;
            };
            strengths.push(strength);
            indices.push(index);
        }
        strengths.sort_by(|a, b| b.cmp(a));
        (std::cmp::Reverse(indices.len()), strengths, indices)
    }

    fn expected_choice_names<'a>(query: &TypedSearch, printed: &str, fragments: &'a [String]) -> Vec<&'a str> {
        let held = |text: &str| query.word_bits(&SearchableText::of_name(text).as_stored());
        let missing = ((1u32 << query.distinct_words().len()) - 1) & !held(printed);
        if missing == 0 {
            return Vec::new();
        }
        let mut best = HashMap::from([(0, Vec::new())]);
        for (index, fragment) in fragments.iter().enumerate() {
            let words = held(fragment) & missing;
            if words == 0 {
                continue;
            }
            for (covered, mut selection) in best.clone() {
                let combined = covered | words;
                if combined == covered {
                    continue;
                }
                selection.push((std::cmp::Reverse(words.count_ones()), words.trailing_zeros(), index));
                selection.sort_unstable();
                if best.get(&combined).is_none_or(|known| (selection.len(), &selection) < (known.len(), known)) {
                    best.insert(combined, selection);
                }
            }
        }
        best[&missing].iter().map(|&(_, _, index)| fragments[index].as_str()).collect()
    }

    async fn assert_search_choices(
        fixture: &crate::query_plans::ServedFixture,
        texts: &[&str],
        parameters: &[(&str, &str)],
    ) -> (CompetingRelations, Vec<PickerCheck>) {
        let (db, router) = (&fixture.db, fixture.router());
        let paths = every_choice_by_slot(db);
        let mut checks = Vec::new();
        let details = BTreeMap::from(
            [ChoiceKind::Augment, ChoiceKind::Option].map(|kind| (kind, choice_details_by_id(db, kind))),
        );
        let mut fragments = BTreeMap::new();
        for kind in [SearchedKind::Augment, SearchedKind::SocketOption] {
            let mut stmt = db.prepare("SELECT owner_id,text FROM search_sources WHERE owner_kind=?1").unwrap();
            let mut rows = stmt.query([kind.table_name()]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                let names: Vec<String> = serde_json::from_str(row.get_ref(1).unwrap().as_str().unwrap()).unwrap();
                fragments.insert((kind.table_name(), row.get::<_, i64>(0).unwrap()), names);
            }
        }
        let mut sets_by_item = BTreeMap::<i64, Vec<(i64, String)>>::new();
        let mut members = db.prepare("SELECT item_id,set_id,s.slug FROM set_bonus_items m JOIN set_bonuses s ON s.id=m.set_id JOIN items i ON i.id=m.item_id ORDER BY item_id,(s.name<>i.set_bonus),s.name").unwrap();
        let mut rows = members.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            sets_by_item.entry(row.get(0).unwrap()).or_default().push((row.get(1).unwrap(), row.get(2).unwrap()));
        }
        let mut explained = false;
        let mut competition = CompetingRelations::default();
        for &typed in texts {
            let search = ddo_model::search_words::TypedSearch::from_text(typed).unwrap();
            let all = (1u32 << search.distinct_words().len()) - 1;
            let mut missing = HashMap::new();
            let mut retained = SearchTexts::default();
            let mut orders = HashMap::new();
            let mut cards = HashMap::new();
            let mut related = super::super::RelatedMatches::default();
            for owner in [SearchedKind::Item, SearchedKind::Set, SearchedKind::Augment, SearchedKind::SocketOption] {
                let mut stmt = db.prepare("SELECT owner_id,text FROM search_texts WHERE owner_kind=?1").unwrap();
                let mut rows = stmt.query([owner.table_name()]).unwrap();
                while let Some(row) = rows.next().unwrap() {
                    let id: i64 = row.get(0).unwrap();
                    let text = row.get_ref(1).unwrap().as_str().unwrap();
                    if owner == SearchedKind::Item {
                        let needed = all & !search.word_bits(text);
                        if needed != 0 {
                            missing.insert(id, needed);
                        }
                    } else {
                        let mask = search.given_word_bits(text);
                        if owner != SearchedKind::Set {
                            let kind =
                                if owner == SearchedKind::Augment { ChoiceKind::Augment } else { ChoiceKind::Option };
                            let card = search.word_bits(text);
                            cards.insert((kind, id), (card, text.to_owned()));
                            related.choices.insert((owner, id), ChoiceWords { given: mask, card });
                        } else if mask != 0 {
                            related.sets.insert(id, mask);
                        }
                        if mask != 0 {
                            retained.retain(owner, id, text);
                            orders.insert((owner, id), choice_group_order(text, search.distinct_words()));
                        }
                    }
                }
            }
            let mut ranked = BTreeMap::new();
            super::super::ItemSearch::rank_relations(db, &search, retained, missing.clone(), &related, &mut ranked)
                .unwrap();
            let rank_by_item = ranked
                .into_iter()
                .flat_map(|(rank, ids)| ids.into_iter().map(move |id| (id, rank)))
                .collect::<HashMap<_, _>>();

            let path = crate::query_plans::item_list_path(&[&[("q", typed)][..], parameters].concat());
            let page = crate::request_paths::json_response(&router, &path).await.unwrap();
            for item in page["items"].as_array().unwrap() {
                let id = item["id"].as_i64().unwrap();
                let matched = &item["matched"];
                let needed = missing.get(&id).copied().unwrap_or_default();
                let set = sets_by_item
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .find(|(set, _)| related.sets.get(set).copied().unwrap_or_default() & needed == needed);
                let mut eligible = Vec::new();
                let mut slots = BTreeMap::new();
                for kind in SlotTypeKind::ALL {
                    for (&order, allowed) in paths.get(&(id, kind)).into_iter().flatten() {
                        let mut choices = Vec::new();
                        for key in allowed {
                            let owner = match key.0 {
                                ChoiceKind::Augment => SearchedKind::Augment,
                                ChoiceKind::Option => SearchedKind::SocketOption,
                            };
                            let mask = related.choices[&(owner, key.1)].given;
                            if mask == 0 {
                                continue;
                            }
                            let choice = &details[&key.0][&key.1];
                            choices.push((choice, mask, owner, key.1));
                            if needed & mask != 0 && mask & needed != needed {
                                competition.partial_choice = true;
                            }
                            if needed != 0 && mask & needed == needed {
                                eligible.push((kind == SlotTypeKind::AugmentSocket, &choice.rank, order, kind));
                            }
                        }
                        slots.entry(kind).or_insert_with(Vec::new).push((order, choices, allowed));
                    }
                }
                let chosen = eligible.iter().min_by_key(|(augment, rank, order, _)| (*augment, *rank, *order));
                let mut winner = None;
                for kind in SlotTypeKind::ALL {
                    let mut expected = Vec::new();
                    for (order, mut choices, allowed) in slots.remove(&kind).unwrap_or_default() {
                        let explains = set.is_none() && chosen.is_some_and(|entry| entry.2 == order);
                        if explains {
                            choices.retain(|c| c.1 & needed == needed);
                        }
                        if let Some(best) = choices.iter().map(|c| &orders[&(c.2, c.3)]).min() {
                            let words = best.2.iter().map(|&i| search.distinct_words()[i].as_str()).collect::<Vec<_>>();
                            assert!(!words.is_empty());
                            choices.retain(|c| orders[&(c.2, c.3)].2 == best.2);
                            let slot = &matched["search"][slot_collection_key(kind)][expected.len()];
                            let query = ddo_model::search_words::TypedSearch::from_text(&words.join(" ")).unwrap();
                            let &(first, mask, owner, choice_id) = choices
                                .iter()
                                .min_by_key(|(choice, _, _, id)| {
                                    let (null, level, name, kind, slug, position) = &choice.rank;
                                    let card = SearchableText::from_stored(&cards[&(*kind, *id)].1).unwrap();
                                    let rank = query.rank(&card).unwrap();
                                    let by_level = (*kind == ChoiceKind::Option).then_some((null, level));
                                    (rank, by_level, name, level, slug, position)
                                })
                                .unwrap();
                            let counted = allowed
                                .iter()
                                .filter(|key| cards[key].0 & mask == mask)
                                .map(|(kind, id)| picker_key(&details[kind][id].served))
                                .collect::<BTreeSet<_>>();
                            let count = counted.len();
                            assert_eq!(slot["count"], count, "{typed} {id} {order}");
                            checks.push(PickerCheck { id, kind, slot: slot.clone(), counted });
                            if explains {
                                winner = Some(&first.served);
                            }
                            let mut served = first.served.clone();
                            served["matching_names"] = json!(expected_choice_names(
                                &query,
                                served["name"].as_str().unwrap(),
                                &fragments[&(owner.table_name(), choice_id)],
                            ));
                            expected.push(json!({"sort_order":order,"words":words,"count":count,"first":served}));
                        }
                    }
                    assert_eq!(matched["search"][slot_collection_key(kind)], json!(expected), "{typed} {id}");
                }
                if needed != 0 {
                    let (rank, source) = if let Some((_, slug)) = set {
                        competition.set_over_choice |= !eligible.is_empty();
                        (MatchRank::Set, json!({"kind":"set","slug":slug}))
                    } else {
                        let has_augment = eligible.iter().any(|entry| entry.0);
                        let &(augment, _, order, kind) = chosen.unwrap();
                        let choice = winner.unwrap();
                        competition.crafting_over_augment |= has_augment && kind == SlotTypeKind::CraftingSlot;
                        explained = true;
                        (
                            if augment { MatchRank::Augment } else { MatchRank::Choice },
                            json!({"kind":"choice","slot":kind.as_str(),"sort_order":order,"choice":choice}),
                        )
                    };
                    assert_eq!(rank_by_item[&id], rank, "{typed} {id}");
                    for (index, word) in search.distinct_words().iter().enumerate() {
                        if needed & (1 << index) != 0 {
                            let reason = matched["reasons"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .find(|r| r["words"].as_array().unwrap().iter().any(|w| w == word))
                                .unwrap();
                            assert_eq!(reason["source"], source, "{typed} {id} {word}");
                        }
                    }
                } else {
                    assert!(!rank_by_item.contains_key(&id));
                }
            }
        }
        assert!(explained);
        (competition, checks)
    }

    #[tokio::test]
    async fn each_kind_matches_the_list_and_counts_distinct_choices_for_every_fixture_item() {
        let fixture = crate::query_plans::ServedFixture::build();
        let (db, router) = (&fixture.db, fixture.router());
        let slot_choices = every_choice_by_slot(db);
        let details = [ChoiceKind::Augment, ChoiceKind::Option].map(|kind| (kind, choice_details_by_id(db, kind)));
        let details = BTreeMap::from(details);
        let all = crate::db::json_rows(db, "SELECT id,slug FROM items ORDER BY id", []).unwrap();
        let mut counted_several = false;
        let mut listed_sources = BTreeSet::new();
        for crafting in [false, true] {
            for color in [false, true] {
                for random in [false, true] {
                    let scope = SlotChoiceScope {
                        includes_crafting_slots: crafting,
                        includes_augment_sockets: color,
                        includes_random_effects: random,
                    };
                    for (key, name, tiers) in [
                        ("bonus", "Constitution", false),
                        ("bonus", "Healing Amplification", false),
                        ("bonus", "Accuracy", false),
                        ("bonus", "Freedom of Movement", false),
                        ("set", "Fabricator's Ingenuity", false),
                        ("set", "Perfect Silence", false),
                        ("set", "Eminence of Winter", false),
                        ("bonus", "Sneak Attack Dice", true),
                        ("bonus", "Melee Threat Generation", true),
                    ] {
                        let query = serde_urlencoded::to_string([
                            (key, name.to_string()),
                            ("include_set_bonuses", tiers.to_string()),
                            ("include_crafting", crafting.to_string()),
                            ("include_color_augments", color.to_string()),
                            ("include_random_effects", random.to_string()),
                            ("include_legacy", "true".to_string()),
                            ("limit", "10000".to_string()),
                        ])
                        .unwrap();
                        let page =
                            crate::request_paths::json_response(&router, &format!("/v1/items?{query}")).await.unwrap();
                        let listed = page["items"].as_array().unwrap();
                        assert_eq!(page["total"], listed.len(), "{query}");
                        let listed =
                            listed.iter().map(|row| (row["id"].as_i64().unwrap(), row)).collect::<BTreeMap<_, _>>();
                        let (bonuses, sets) = match key {
                            "bonus" => (vec![EffectName(name.to_string())], Vec::new()),
                            _ => (Vec::new(), vec![name.to_string()]),
                        };
                        let matching_choices = ItemMatches::resolve(db, &bonuses, &sets, tiers, scope, false, false)
                            .unwrap()
                            .choices_for_rows();
                        let positions =
                            if key == "bonus" { matching_line_positions(db, name) } else { BTreeMap::new() };
                        let chosen_sets =
                            if key == "set" { set_slugs_by_member(db, NAMED_SET, name) } else { BTreeMap::new() };
                        let tier_sets = if tiers {
                            set_slugs_by_member(db, SET_WITH_A_TIER_GRANTING, name)
                        } else {
                            BTreeMap::new()
                        };
                        for item in &all {
                            let id = item["id"].as_i64().unwrap();
                            let effects = positions.get(&id).cloned().unwrap_or_default();
                            let sets = chosen_sets.get(&id).cloned().unwrap_or_default();
                            let tiers = tier_sets.get(&id).cloned().unwrap_or_default();
                            let mut expected = json!({});
                            for (slot_kind, enabled) in [
                                (SlotTypeKind::AugmentSocket, color),
                                (SlotTypeKind::CraftingSlot, crafting),
                                (SlotTypeKind::RandomEffect, random),
                            ] {
                                let slots = slot_choices.get(&(id, slot_kind)).filter(|_| enabled);
                                let matched_slots = slots.into_iter().flatten().filter_map(|(sort_order, choices)| {
                                    let matched = choices
                                        .iter()
                                        .filter(|(kind, id)| matching_choices.for_kind(*kind).contains_key(id))
                                        .collect::<Vec<_>>();
                                    let first = matched.iter().min_by_key(|(kind, id)| &details[kind][id].rank)?;
                                    let mut served = details[&first.0][&first.1].served.clone();
                                    let printed = ddo_model::search_words::SearchableText::of_name(
                                        served["name"].as_str().unwrap(),
                                    );
                                    let query = ddo_model::search_words::TypedSearch::from_text(name).unwrap();
                                    let hidden =
                                        query.distinct_words().iter().any(|word| printed.ranked_word(word).is_none());
                                    served["matching_names"] =
                                        json!(hidden.then_some(name).into_iter().collect::<Vec<_>>());
                                    served["matched"] = matching_choices.for_kind(first.0)[&first.1].as_json();
                                    counted_several |= matched.len() > 1;
                                    Some(json!({"sort_order":sort_order,"count":matched.len(),"first":served}))
                                });
                                expected[slot_collection_key(slot_kind)] = matched_slots.collect();
                            }
                            let has_slot =
                                expected.as_object().unwrap().values().any(|slots| slots != &Value::Array(Vec::new()));
                            let is_expected = has_slot || !effects.is_empty() || !sets.is_empty() || !tiers.is_empty();
                            let context = format!("{}: {query}", item["slug"]);
                            assert_eq!(listed.contains_key(&id), is_expected, "{context}");
                            let Some(row) = listed.get(&id) else { continue };
                            let evidence = &row["matched"];
                            let slugs = |collection: &str, key: &str| {
                                let rows = evidence[collection].as_array().unwrap().iter();
                                rows.map(|set| set[key].as_str().unwrap().to_string()).collect::<BTreeSet<_>>()
                            };
                            assert_eq!(evidence["effects"], json!(effects), "{context}");
                            assert_eq!(slugs("sets", "slug"), sets, "{context}");
                            assert_eq!(slugs("set_tiers", "set_slug"), tiers, "{context}");
                            for (collection, slots) in expected.as_object().unwrap() {
                                assert_eq!(&evidence[collection], slots, "{collection} of {context}");
                            }
                            assert_eq!(evidence["reasons"].as_array().unwrap().len(), 1, "{context}");
                            let reason = &evidence["reasons"][0];
                            assert_eq!(reason["filters"], json!([{"filter":key,"value":name}]), "{context}");
                            assert_eq!(reason["words"], json!([]));
                            let source = &reason["source"];
                            if let Some(position) = effects.first() {
                                assert_eq!(source, &json!({"kind":"effect","position":position}), "{context}");
                            } else if !sets.is_empty() || !tiers.is_empty() {
                                let slug = source["slug"].as_str().unwrap();
                                assert!(sets.contains(slug) || tiers.contains(slug), "{context}");
                            } else {
                                assert_eq!(source["kind"], "choice");
                                let crafting =
                                    expected["crafting_slots"] != json!([]) || expected["random_effects"] != json!([]);
                                assert_eq!(source["slot"] == "augment_socket", !crafting);
                            }
                            for source in super::super::matching::FILTER_COLLECTIONS {
                                if !evidence[source].as_array().unwrap().is_empty() {
                                    listed_sources.insert(source);
                                }
                            }
                        }
                    }
                }
            }
        }
        assert!(counted_several, "no fixture slot takes several matching choices");
        assert_eq!(listed_sources.len(), 6, "a source no fixture item matches through: {listed_sources:?}");
    }

    #[tokio::test]
    async fn the_first_choice_has_the_lowest_level_before_the_earliest_name() {
        let fixture = crate::query_plans::ServedFixture::build();
        let router = fixture.router();
        let path = "/v1/items?slug=gravekeepers-docent&bonus=Healing%20Amplification&include_crafting=true";
        for (heroic_level, first) in [
            (Some(8), "melancholic-converter-heroic"),
            (Some(35), "melancholic-converter-legendary"),
            (None, "melancholic-converter-legendary"),
        ] {
            let edit = "UPDATE augments SET min_level=?1 WHERE slug='melancholic-converter-heroic'";
            assert_eq!(fixture.db.execute(edit, [heroic_level]).unwrap(), 1);
            let page = crate::request_paths::json_response(&router, path).await.unwrap();
            let slot = &page["items"][0]["matched"]["crafting_slots"][0];
            assert_eq!(slot["first"]["slug"], first, "heroic level {heroic_level:?}: {page}");
        }
    }
}
