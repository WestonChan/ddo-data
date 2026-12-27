use super::{
    matching::ItemListMatches,
    records,
    slot_choices::{self, MatchingSockets, SearchSlots},
    slot_collection_key,
};
use crate::{error::ApiError, SearchNames};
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

    fn card(&self, kind: SearchedKind, id: i64) -> Option<SearchableText<'_>> {
        SearchableText::from_stored(&self.buffer[self.offsets.get(&(kind, id))?.clone()])
    }
}

pub(crate) struct ItemSearch<'a> {
    typed: &'a TypedSearch,
    texts: SearchTexts,
    missing: HashMap<i64, u32>,
    sets: HashMap<i64, u32>,
    slots: SearchSlots,
}

impl<'a> ItemSearch<'a> {
    pub(crate) fn rank_relations(
        db: &Connection,
        typed: &'a TypedSearch,
        texts: SearchTexts,
        mut missing: HashMap<i64, u32>,
        related: &BTreeMap<SearchedKind, HashMap<i64, u32>>,
        ranked: &mut BTreeMap<MatchRank, Vec<i64>>,
    ) -> Result<Self, ApiError> {
        let sets = related.get(&SearchedKind::Set).cloned().unwrap_or_default();
        let mut statement = db.prepare_cached("SELECT item_id,set_id FROM set_bonus_items")?;
        let mut rows = statement.query([])?;
        let mut set_matches = HashMap::new();
        while let Some(row) = rows.next()? {
            let item = row.get(0)?;
            let set = row.get::<_, i64>(1)?;
            if let (Some(&needed), Some(&bits)) = (missing.get(&item), sets.get(&set)) {
                if needed & bits == needed {
                    ranked.entry(MatchRank::Set).or_default().push(item);
                    set_matches.insert(item, needed);
                    missing.remove(&item);
                }
            }
        }
        let slots = slot_choices::matching_words(db, &missing, related, ranked)?;
        missing.extend(set_matches);
        Ok(Self { typed, texts, missing, sets, slots })
    }

    fn page(&self, db: &Connection, ids: &[i64], items: &crate::db::Records) -> Result<Page, ApiError> {
        let mut set_ids = BTreeSet::new();
        for item in items.values() {
            for set in item["sets"].as_array().unwrap() {
                let id = set["id"].as_i64().unwrap();
                if self.sets.contains_key(&id) {
                    set_ids.insert(id);
                }
            }
        }
        let mut statement = db.prepare_cached(
            "SELECT t.set_id,t.equipped_count FROM set_bonus_tiers t JOIN set_bonus_tier_effects e ON e.tier_id=t.id
             WHERE t.set_id IN (SELECT value FROM json_each(?1)) ORDER BY t.set_id,t.equipped_count,e.sort_order",
        )?;
        let mut rows = statement.query([json!(set_ids).to_string()])?;
        let mut tiers_by_set = BTreeMap::<i64, Vec<i64>>::new();
        while let Some(row) = rows.next()? {
            tiers_by_set.entry(row.get(0)?).or_default().push(row.get(1)?);
        }
        let mut matches = BTreeMap::new();
        for (id, tiers) in tiers_by_set {
            let card = self.texts.card(SearchedKind::Set, id).context("missing set search text")?;
            let mut hits = BTreeMap::<i64, Vec<usize>>::new();
            let mut positions = BTreeMap::<i64, usize>::new();
            if tiers.len() != card.lines(Section::Gives).count() {
                return Err(anyhow::anyhow!("wrong tier line count for set {id}").into());
            }
            for (tier, line) in tiers.into_iter().zip(card.lines(Section::Gives)) {
                let position = positions.entry(tier).or_default();
                if self.typed.word_bits(line) != 0 {
                    hits.entry(tier).or_default().push(*position);
                }
                *position += 1;
            }
            matches.insert(id, hits);
        }
        Ok(Page { names: SearchNames::for_items(db, ids)?, slots: self.slots.page(db, ids)?, tiers: matches })
    }

    fn evidence(&self, id: i64, item: &Value, page: &mut Page, reasons: &mut Reasons) -> anyhow::Result<Value> {
        let words = self.typed.distinct_words();
        let needed = self.missing.get(&id).copied().unwrap_or_default();
        let mut related = None;
        let mut sets = Vec::new();
        let mut tiers = Vec::new();
        for set in item["sets"].as_array().unwrap() {
            let set_id = set["id"].as_i64().unwrap();
            let Some(bits) = self.sets.get(&set_id) else { continue };
            if needed != 0 && needed & bits == needed && related.is_none() {
                related = Some(Source::set(set));
            }
            sets.push(set);
        }
        sets.sort_by(|left, right| crate::query::compare_ordered_fields(left, right, &["name", "slug"]));
        let sets = sets
            .into_iter()
            .map(|set| {
                if let Some(hits) = page.tiers.get(&set["id"].as_i64().unwrap()) {
                    for (tier, effects) in hits {
                        tiers.push(json!({"set_slug":set["slug"],"tier":tier,"effects":effects}));
                    }
                }
                json!({"id":set["id"],"name":set["name"],"slug":set["slug"]})
            })
            .collect::<Vec<_>>();
        if needed != 0 && related.is_none() {
            related = page.slots.covering(id, needed);
        }
        let mut effects = BTreeSet::new();
        let mut fields = Vec::new();
        let mut winners = vec![None; words.len()];
        if let Some(card) = self.texts.card(SearchedKind::Item, id) {
            let (_, sources) = page.names.text_with_sources(SearchedKind::Item, id, item)?;
            let hits = words.iter().map(|word| card.ranked_word(word)).collect::<Vec<_>>();
            for (index, hit) in hits.iter().enumerate() {
                if hit.as_ref().is_some_and(|hit| hit.line().is_none()) {
                    winners[index] = Some(Source::field("/name", item["name"].as_str().unwrap()));
                    if fields.is_empty() {
                        fields.push("/name".to_owned());
                    }
                }
            }
            for section in Section::ALL {
                let mut origins = sources.iter().filter(|source| source.section == section);
                for (line_index, line) in card.lines(section).enumerate() {
                    let origin = origins.next().with_context(|| format!("missing {section:?} source on item {id}"))?;
                    if self.typed.word_bits(line) == 0 {
                        continue;
                    }
                    let path = &origin.path;
                    let source = if let Some(suffix) = path.strip_prefix("/effects/") {
                        let position = suffix.split('/').next().unwrap().parse::<usize>()?;
                        effects.insert(position);
                        if suffix.contains('/') {
                            fields.push(path.clone());
                            Source::field(path, &origin.text)
                        } else {
                            Source::effect(item, position)
                        }
                    } else if let Some(suffix) = path.strip_prefix("/sets/") {
                        Source::set(&item["sets"][suffix.split('/').next().unwrap().parse::<usize>()?])
                    } else {
                        fields.push(path.clone());
                        Source::field(path, &origin.text)
                    };
                    for (index, hit) in hits.iter().enumerate() {
                        if hit.as_ref().and_then(|hit| hit.line()) == Some((section, line_index)) {
                            winners[index] = Some(source.clone());
                        }
                    }
                }
                ensure!(origins.next().is_none(), "extra {section:?} source on item {id}");
            }
        }
        for (index, (word, winner)) in words.iter().zip(winners).enumerate() {
            let source = if needed & (1 << index) != 0 { related.clone() } else { winner };
            reasons.add_word(source.with_context(|| format!("no source for {word} on item {id}"))?, word);
        }
        let mut search = json!({"words":words,"effects":effects,"sets":sets,"set_tiers":tiers,"fields":fields});
        for kind in SlotTypeKind::ALL {
            search[slot_collection_key(kind)] = page.slots.evidence_for(id, kind, None);
        }
        Ok(search)
    }
}

struct Page {
    names: SearchNames,
    slots: MatchingSockets,
    tiers: BTreeMap<i64, BTreeMap<i64, Vec<usize>>>,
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
    pub(super) fn effect(item: &Value, position: usize) -> Self {
        Self {
            identity: json!({"kind":"effect","position":position}),
            text: item["effects"][position]["verbose_name"].as_str().unwrap().to_owned(),
        }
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
                other["choice"] == source.identity["choice"]
            } else {
                other == &source.identity
            }
        };
        if let Some(index) = self.0.iter().position(same_source) {
            return &mut self.0[index];
        }
        self.0.push(json!({"source":source.identity,"text":source.text,"words":[],"filters":[]}));
        self.0.last_mut().unwrap()
    }
    fn add_word(&mut self, source: Source, word: &str) {
        self.reason(source)["words"].as_array_mut().unwrap().push(word.into());
    }
    pub(super) fn add_filter(&mut self, source: Source, filter: &str, value: &str) {
        let filters = self.reason(source)["filters"].as_array_mut().unwrap();
        let contributor = json!({"filter":filter,"value":value});
        if !filters.contains(&contributor) {
            filters.push(contributor);
        }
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
        records::reason_records(db, &ids, search.is_some())?
    };
    let mut page = search.as_ref().map(|query| query.page(db, &ids, &items)).transpose()?;
    for row in rows {
        let id = row["id"].as_i64().unwrap();
        let item = &items[&id];
        let mut reasons = Reasons::default();
        let mut matched = filters.evidence(id);
        matched["search"] = match (&search, &mut page) {
            (Some(query), Some(page)) => query.evidence(id, item, page, &mut reasons)?,
            _ => Value::Null,
        };
        filters.add_reasons(id, item, &mut reasons);
        matched["reasons"] = Value::Array(reasons.0);
        row["matched"] = matched;
    }
    Ok(())
}
