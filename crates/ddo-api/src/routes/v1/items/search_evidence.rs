use super::{
    matching::ItemListMatches,
    records,
    slot_choices::{self, SearchSlots, WinningChoice},
    slot_collection_key,
};
use crate::{error::ApiError, searched_text::sources::Sources};
use anyhow::{ensure, Context};
use ddo_model::enums::{SearchedKind, SlotTypeKind};
use ddo_model::search_words::{MatchRank, SearchableText, Section, TypedSearch};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct SearchTexts {
    buffer: String,
    offsets: HashMap<(SearchedKind, i64), Range<usize>>,
}

impl SearchTexts {
    pub(crate) fn retain(&mut self, kind: SearchedKind, id: i64, stored: &str) {
        let start = self.buffer.len();
        self.buffer.push_str(stored);
        self.offsets.insert((kind, id), start..self.buffer.len());
    }

    pub(super) fn card(&self, kind: SearchedKind, id: i64) -> Option<SearchableText<'_>> {
        SearchableText::from_stored(&self.buffer[self.offsets.get(&(kind, id))?.clone()])
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct ChoiceWords {
    pub(crate) given: u32,
    pub(crate) card: u32,
}

#[derive(Default)]
pub(crate) struct RelatedMatches {
    pub(crate) sets: HashMap<i64, u32>,
    pub(crate) choices: HashMap<(SearchedKind, i64), ChoiceWords>,
}

enum WinningRelation {
    Set(i64),
    Choice(WinningChoice),
}

impl WinningRelation {
    fn rank(&self) -> MatchRank {
        match self {
            Self::Set(_) => MatchRank::Set,
            Self::Choice(choice) => choice.rank(),
        }
    }

    fn owner(&self) -> (SearchedKind, i64) {
        match self {
            Self::Set(id) => (SearchedKind::Set, *id),
            Self::Choice(choice) => choice.owner(),
        }
    }

    fn source(&self, item: &Value) -> Source {
        match self {
            Self::Set(id) => Source::set(
                item["sets"].as_array().unwrap().iter().find(|set| set["id"] == *id).expect("winning member set"),
            ),
            Self::Choice(choice) => choice.source(),
        }
    }
}

pub(crate) struct ItemSearch<'a> {
    typed: &'a TypedSearch,
    texts: SearchTexts,
    winners: HashMap<i64, WinningRelation>,
    sets: HashMap<i64, u32>,
    slots: SearchSlots,
}

fn fewest_lines(masks: &[u32], needed: u32, solutions: &mut HashMap<u32, Vec<usize>>) -> Vec<usize> {
    if needed == 0 {
        return Vec::new();
    }
    if let Some(solution) = solutions.get(&needed) {
        return solution.clone();
    }
    if let Some(index) = masks.iter().position(|mask| mask & needed == needed) {
        return vec![index];
    }
    let first = 1 << needed.trailing_zeros();
    let best = masks
        .iter()
        .enumerate()
        .filter(|(_, mask)| *mask & first != 0)
        .map(|(index, mask)| {
            let mut selected = fewest_lines(masks, needed & !mask, solutions);
            selected.push(index);
            selected.sort_unstable();
            selected
        })
        .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
        .unwrap();
    solutions.insert(needed, best.clone());
    best
}

impl<'a> ItemSearch<'a> {
    pub(crate) fn rank_relations(
        db: &Connection,
        typed: &'a TypedSearch,
        texts: SearchTexts,
        missing: HashMap<i64, u32>,
        related: &RelatedMatches,
        ranked: &mut BTreeMap<MatchRank, Vec<i64>>,
    ) -> Result<Self, ApiError> {
        let sets = &related.sets;
        let mut statement = db.prepare_cached(&format!(
            "SELECT m.item_id,m.set_id FROM json_each(?1) selected
            CROSS JOIN set_bonuses s ON s.id=selected.value
            CROSS JOIN set_bonus_items m ON m.set_id=s.id
            CROSS JOIN items i ON i.id=m.item_id
            ORDER BY {}",
            super::MEMBER_SET_ORDER
        ))?;
        let mut rows = statement.query([serde_json::to_string(&sets.keys().collect::<Vec<_>>()).unwrap()])?;
        let mut winners = HashMap::new();
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            let set = row.get(1)?;
            if let (Some(&needed), Some(&bits)) = (missing.get(&id), sets.get(&set)) {
                if bits & needed == needed {
                    winners.entry(id).or_insert(WinningRelation::Set(set));
                }
            }
        }
        let mut slots = slot_choices::matching_words(db, &related.choices, typed.distinct_words(), &texts)?;
        for (id, needed) in missing {
            if let std::collections::hash_map::Entry::Vacant(entry) = winners.entry(id) {
                if let Some(choice) = slots.covering(id, needed, typed.distinct_words(), &texts) {
                    entry.insert(WinningRelation::Choice(choice));
                }
            }
        }
        for (&id, winner) in &winners {
            ranked.entry(winner.rank()).or_default().push(id);
        }
        Ok(Self { typed, texts, winners, sets: sets.clone(), slots })
    }

    fn page(
        &self,
        db: &Connection,
        ids: &[i64],
        items: &crate::db::Records,
        mut set_ids: BTreeSet<i64>,
    ) -> Result<Page, ApiError> {
        for item in items.values() {
            for set in item["sets"].as_array().unwrap() {
                let id = set["id"].as_i64().unwrap();
                if self.sets.contains_key(&id) {
                    set_ids.insert(id);
                }
            }
        }
        let mut augments = BTreeSet::new();
        let mut options = BTreeSet::new();
        let first = ids.iter().flat_map(|id| self.slots.first_owners(*id));
        for owner in first.chain(ids.iter().filter_map(|id| self.winners.get(id)).map(WinningRelation::owner)) {
            match owner {
                (SearchedKind::Augment, id) => {
                    augments.insert(id);
                }
                (SearchedKind::SocketOption, id) => {
                    options.insert(id);
                }
                _ => {}
            }
        }
        let sources = Sources::read(db, ids, set_ids, augments, options)?;
        let mut page = Page::from_sources(sources);
        page.choices = self.slots.first_choices(ids, self.typed.distinct_words(), &page.sources)?;
        let mut matches = BTreeMap::new();
        for (&id, tiers) in &page.sources.sets {
            if !self.sets.contains_key(&id) {
                continue;
            }
            let card = self.texts.card(SearchedKind::Set, id).context("missing set search text")?;
            let mut hits = BTreeMap::<i64, BTreeMap<usize, Vec<String>>>::new();

            if tiers.len() != card.lines(Section::Gives).count() {
                return Err(anyhow::anyhow!("wrong tier line count for set {id}").into());
            }
            let mut names = Vec::new();
            for ((tier, position, fragments), line) in tiers.iter().zip(card.lines(Section::Gives)) {
                let present = self.typed.word_bits(line);
                if present != 0 {
                    let display = fragments.last().context("missing tier effect text")?;
                    let words = words_in(self.typed.distinct_words(), present);
                    hits.entry(*tier).or_default().insert(*position, matching_names(display, fragments, words)?);
                    names.extend(fragments.iter().cloned());
                }
            }
            page.sources.choices.insert((SearchedKind::Set, id), names);
            matches.insert(id, hits);
        }
        page.tiers = matches;
        Ok(page)
    }

    fn evidence(&self, id: i64, item: &Value, page: &Page, reasons: &mut Reasons) -> anyhow::Result<Value> {
        let words = self.typed.distinct_words();
        let related =
            self.winners.get(&id).map(|winner| (winner.source(item), page.sources.choices[&winner.owner()].as_slice()));
        let mut sets = Vec::new();
        let mut tiers = Vec::new();
        let mut tier_names = Vec::new();
        for set in item["sets"].as_array().unwrap() {
            let set_id = set["id"].as_i64().unwrap();
            if self.sets.contains_key(&set_id) {
                sets.push(set);
            }
        }
        sets.sort_by(|left, right| crate::query::compare_ordered_fields(left, right, &["name", "slug"]));
        let sets = sets
            .into_iter()
            .map(|set| {
                if let Some(hits) = page.tiers.get(&set["id"].as_i64().unwrap()) {
                    for (tier, effects) in hits {
                        tiers.push(json!({"set_slug":set["slug"],"tier":tier,"effects":effects.keys().collect::<Vec<_>>()}));
                        for (position,names) in effects {
                            tier_names.push(json!({"kind":"set_tier","set_slug":set["slug"],"tier":tier,"position":position,"matching_names":names}));
                        }
                    }
                }
                json!({"id":set["id"],"name":set["name"],"slug":set["slug"]})
            })
            .collect::<Vec<_>>();
        let mut effects = BTreeMap::new();
        let mut fields = Vec::new();
        let mut winners = Vec::new();
        let mut remaining = (1u32 << words.len()) - 1;
        if let Some(card) = self.texts.card(SearchedKind::Item, id) {
            let mut origins = page.sources.items[&id].iter();
            let hits = words.iter().map(|word| card.ranked_word(word).map(|hit| hit.strength)).collect::<Vec<_>>();
            let mut candidates = Vec::new();
            let mut masks = Vec::new();
            let mut covered = 0;
            let mut in_name = 0;
            for (index, hit) in hits.iter().enumerate() {
                if *hit == Some(ddo_model::search_words::WordStrength::Name) {
                    in_name |= 1 << index;
                }
            }
            if in_name != 0 {
                fields.push("/name".to_owned());
                winners.push((in_name, Source::field("/name", item["name"].as_str().unwrap()), &[][..]));
                remaining &= !in_name;
            }
            for section in Section::ALL {
                for line in card.lines(section) {
                    let (path, text, names) =
                        origins.next().with_context(|| format!("missing {section:?} source on item {id}"))?;
                    let present = self.typed.word_bits(line);
                    if present == 0 {
                        continue;
                    }

                    let source = if let Some(suffix) = path.strip_prefix("/effects/") {
                        let position = suffix.split('/').next().unwrap().parse::<usize>()?;
                        effects.entry(position).or_insert_with(Vec::new);
                        if suffix.contains('/') {
                            fields.push(path.clone());
                            Source::field(path, text)
                        } else {
                            let matching = matching_names(text, names, words_in(words, present))?;
                            effects.insert(position, matching);
                            Source::effect(text, position)
                        }
                    } else if let Some(suffix) = path.strip_prefix("/sets/") {
                        Source::set(&item["sets"][suffix.split('/').next().unwrap().parse::<usize>()?])
                    } else {
                        fields.push(path.clone());
                        Source::field(path, text)
                    };
                    let mut mask = 0;
                    for (index, word) in words.iter().enumerate() {
                        if present & (1 << index) != 0
                            && section.ranked_word(line, word).is_some_and(|hit| Some(hit.strength) == hits[index])
                        {
                            mask |= 1 << index;
                        }
                    }
                    if related.as_ref().is_some_and(|(winner, _)| winner.identity == source.identity) {
                        covered |= mask;
                    } else if mask != 0 && !masks.contains(&mask) {
                        masks.push(mask);
                        candidates.push((source, names.as_slice()));
                    }
                }
            }
            let needed = masks.iter().fold(0, |all, mask| all | mask) & !covered;
            for index in fewest_lines(&masks, needed, &mut HashMap::new()) {
                let assigned = masks[index] & needed & remaining;
                let (source, names) = candidates[index].clone();
                winners.push((assigned, source, names));
                remaining &= !assigned;
            }
            ensure!(origins.next().is_none(), "extra source on item {id}");
        }
        if remaining != 0 {
            let (source, names) = related.with_context(|| format!("missing source on item {id}"))?;
            winners.push((remaining, source, names));
        }
        winners.sort_by_key(|(mask, _, _)| mask.trailing_zeros());
        for (mask, source, names) in winners {
            let held = words_in(words, mask).collect::<Vec<_>>();
            let hidden = matching_names(&source.text, names, held.iter().copied())?;
            let reason = reasons.reason(source);
            reason["words"] = json!(held);
            reason["matching_names"] = json!(hidden);
        }
        let mut effect_names = effects
            .iter()
            .map(|(position, names)| json!({"kind":"effect","position":position,"matching_names":names}))
            .collect::<Vec<_>>();
        effect_names.extend(tier_names);
        let mut search = json!({"words":words,"effects":effects.keys().collect::<Vec<_>>(),"effect_names":effect_names,"sets":sets,"set_tiers":tiers,"fields":fields});
        for kind in SlotTypeKind::ALL {
            search[slot_collection_key(kind)] = self.slots.search_evidence(id, kind, &page.choices);
        }
        Ok(search)
    }
}

type TierHits = BTreeMap<i64, BTreeMap<usize, Vec<String>>>;

struct Page {
    sources: Sources,
    tiers: BTreeMap<i64, TierHits>,
    choices: HashMap<(SearchedKind, i64), Value>,
}

impl Page {
    fn from_sources(sources: Sources) -> Self {
        Self { sources, tiers: BTreeMap::new(), choices: HashMap::new() }
    }
}

pub(super) fn words_in(words: &[String], mask: u32) -> impl Iterator<Item = &str> {
    words.iter().enumerate().filter(move |(index, _)| mask & (1 << index) != 0).map(|(_, word)| word.as_str())
}

fn push_once<T: PartialEq>(values: &mut Vec<T>, value: T) {
    if !values.contains(&value) {
        values.push(value);
    }
}

pub(super) fn matching_names<'a>(
    text: &str,
    names: &[String],
    words: impl Iterator<Item = &'a str>,
) -> anyhow::Result<Vec<String>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let shown = SearchableText::of_name(text);
    let missing = words.filter(|word| shown.ranked_word(word).is_none()).collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let needed = (1u32 << missing.len()) - 1;
    let mut candidates = Vec::new();
    let mut covered = 0;
    for name in names {
        let searchable = SearchableText::of_name(name);
        let mut mask = 0;
        for (index, word) in missing.iter().enumerate() {
            if searchable.ranked_word(word).is_some() {
                mask |= 1 << index;
            }
        }
        if mask == needed {
            return Ok(vec![name.clone()]);
        }
        if mask != 0 {
            candidates.push((mask, name));
            covered |= mask;
        }
    }
    ensure!(covered == needed, "names do not explain {missing:?} on {text}");
    candidates.sort_by_key(|(mask, _)| (std::cmp::Reverse(mask.count_ones()), mask.trailing_zeros()));
    let masks = candidates.iter().map(|(mask, _)| *mask).collect::<Vec<_>>();
    Ok(fewest_lines(&masks, needed, &mut HashMap::new()).into_iter().map(|index| candidates[index].1.clone()).collect())
}

pub(super) fn hidden_filter(text: &str, name: &str) -> bool {
    let display = SearchableText::of_name(text);
    TypedSearch::from_text(name)
        .is_some_and(|typed| typed.distinct_words().iter().any(|word| display.ranked_word(word).is_none()))
}

#[derive(Clone)]
pub(super) struct Source {
    identity: Value,
    text: String,
}

impl Source {
    fn field(path: &str, text: &str) -> Self {
        Self { identity: json!({"kind":"field","path":path}), text: text.to_owned() }
    }
    pub(super) fn effect(text: &str, position: usize) -> Self {
        Self { identity: json!({"kind":"effect","position":position}), text: text.to_owned() }
    }
    pub(super) fn set(set: &Value) -> Self {
        Self {
            identity: json!({"kind":"set","slug":set["slug"]}),
            text: format!("set {}", set["name"].as_str().unwrap()),
        }
    }
    pub(super) fn choice(kind: SlotTypeKind, order: i64, choice: Value) -> Self {
        Self {
            identity: json!({"kind":"choice","slot":kind.as_str(),"sort_order":order,"choice":choice}),
            text: format!("can take {}", choice["name"].as_str().unwrap()),
        }
    }
}

#[derive(Default)]
pub(super) struct Reasons(Vec<Value>);

impl Reasons {
    fn reason(&mut self, source: Source) -> &mut Value {
        let same_source = |reason: &Value| {
            let other = &reason["source"];
            if source.identity["kind"] == "choice" {
                ["kind", "slug", "option_set_slug", "position"]
                    .iter()
                    .all(|key| other["choice"][*key] == source.identity["choice"][*key])
            } else {
                other == &source.identity
            }
        };
        if let Some(index) = self.0.iter().position(same_source) {
            return &mut self.0[index];
        }
        self.0.push(json!({"source":source.identity,"text":source.text,"matching_names":[],"words":[],"filters":[]}));
        self.0.last_mut().unwrap()
    }
    pub(super) fn add_filter(&mut self, source: Source, filter: &str, value: &str) {
        let reason = self.reason(source);
        if hidden_filter(reason["text"].as_str().unwrap(), value) {
            push_once(reason["matching_names"].as_array_mut().unwrap(), value.into());
        }
        let filters = reason["filters"].as_array_mut().unwrap();
        let contributor = json!({"filter":filter,"value":value});
        push_once(filters, contributor);
    }
}

pub(super) fn attach(
    db: &Connection,
    rows: &mut [Value],
    search: Option<ItemSearch<'_>>,
    filters: ItemListMatches,
    full: bool,
) -> Result<(), ApiError> {
    if search.is_none() && !filters.active() {
        for row in rows {
            row["matched"] = Value::Null;
        }
        return Ok(());
    }
    let ids = rows.iter().map(|row| row["id"].as_i64().unwrap()).collect::<Vec<_>>();
    let items = if full {
        ids.iter().copied().zip(rows.iter().cloned()).collect()
    } else {
        let mut items = rows.iter().map(|item| (item["id"].as_i64().unwrap(), json!({"name":item["name"]}))).collect();
        records::attach_sets(db, &ids, &mut items)?;
        items
    };
    let filter_sets = filters.tier_sets(&ids);
    let page = if let Some(query) = &search {
        query.page(db, &ids, &items, filter_sets)?
    } else {
        let sources = Sources::read(db, &ids, filter_sets, BTreeSet::new(), BTreeSet::new())?;
        Page::from_sources(sources)
    };
    for row in rows {
        let id = row["id"].as_i64().unwrap();
        let item = &items[&id];
        let mut reasons = Reasons::default();
        let mut matched = filters.evidence(id);
        matched["effect_names"] = filters.effect_names(id, &page.sources);
        matched["search"] = match &search {
            Some(query) => query.evidence(id, item, &page, &mut reasons)?,
            _ => Value::Null,
        };
        filters.add_reasons(id, item, &page.sources.items[&id], &mut reasons);
        matched["reasons"] = Value::Array(reasons.0);
        row["matched"] = matched;
    }
    Ok(())
}
