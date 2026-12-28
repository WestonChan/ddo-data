use super::WhereClause;
use crate::error::ApiError;
use crate::routes::v1::items::RelatedMatches;
use crate::word_groups::{HeldWords, SearchTexts, WordGroup};
use ddo_model::effect_names::addressable_effect_names;
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{MatchRank, SearchableText, TypedSearch};
use rusqlite::Connection;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Default)]
pub(crate) struct SearchText {
    typed: Option<TypedSearch>,
    #[cfg(test)]
    scanned: std::cell::Cell<(i64, i64)>,
}

impl SearchText {
    #[cfg(test)]
    pub(crate) fn texts_scanned(&self) -> (i64, i64) {
        self.scanned.get()
    }

    pub(crate) fn different_word_count(&self) -> usize {
        self.typed.as_ref().map_or(0, |typed| typed.distinct_words().len())
    }
}

impl<'de> Deserialize<'de> for SearchText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self {
            typed: TypedSearch::from_text(&String::deserialize(deserializer)?),
            #[cfg(test)]
            scanned: Default::default(),
        })
    }
}

#[derive(Default)]
#[must_use]
pub(crate) struct SearchOrder(Vec<String>);

impl SearchOrder {
    pub(crate) fn then(mut self, usual_order: &str) -> String {
        self.0.push(usual_order.to_string());
        self.0.join(", ")
    }
}

pub(crate) struct EffectSearch {
    pub(crate) order: SearchOrder,
    pub(crate) matched_alias_sql: String,
}

struct BoundMatches {
    placeholder: String,
    order: SearchOrder,
}

struct TextMatches<R> {
    ranked: BTreeMap<R, Vec<i64>>,
    texts: SearchTexts,
    missing: HashMap<i64, u32>,
    related: RelatedMatches,
}

fn scan_texts(
    db: &Connection,
    kinds: impl Iterator<Item = SearchedKind> + Clone,
    mut visit: impl FnMut(SearchedKind, i64, &str) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let requested = kinds.clone().map(|kind| format!("('{}')", kind.table_name())).collect::<Vec<_>>().join(",");
    let mut statement = db.prepare_cached(&format!(
        "SELECT owner_kind,owner_id,text
             FROM (VALUES {requested}) AS requested CROSS JOIN search_texts
             WHERE owner_kind = requested.column1"
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let owner = row.get_ref(0)?.as_str().map_err(anyhow::Error::from)?;
        let id: i64 = row.get(1)?;
        let stored = row.get_ref(2)?.as_str().map_err(anyhow::Error::from)?;
        let kind = kinds
            .clone()
            .find(|kind| kind.table_name() == owner)
            .ok_or_else(|| anyhow::anyhow!("unknown search owner {owner}"))?;
        visit(kind, id, stored)?;
    }
    Ok(())
}

pub(crate) struct MenuSearch<'a> {
    typed: &'a TypedSearch,
    texts: SearchTexts,
    matching_kinds: BTreeSet<SearchedKind>,
}

impl MenuSearch<'_> {
    pub(crate) fn words(&self) -> &[String] {
        self.typed.distinct_words()
    }

    pub(crate) fn has_matching_card(&self, kind: SearchedKind) -> bool {
        self.matching_kinds.contains(&kind)
    }

    pub(crate) fn word_group<'a>(
        &self,
        rows: impl Iterator<Item = (Option<(SearchedKind, i64)>, &'a str)>,
    ) -> anyhow::Result<Option<WordGroup>> {
        let mut candidates = Vec::new();
        for (owner, name) in rows {
            let stored = match owner {
                Some((kind, id)) => std::borrow::Cow::Borrowed(
                    self.texts.stored(kind, id).ok_or_else(|| anyhow::anyhow!("missing {kind:?} text {id}"))?,
                ),
                None => std::borrow::Cow::Owned(SearchableText::of_name(name).as_stored()),
            };
            let held = HeldWords { given: self.typed.given_word_bits(&stored), card: self.typed.word_bits(&stored) };
            candidates.push((held, stored));
        }
        Ok(WordGroup::select(
            self.words(),
            0,
            false,
            candidates
                .iter()
                .map(|(held, text)| (*held, || SearchableText::from_stored(text).expect("stored menu text"), ())),
        ))
    }
}

impl SearchText {
    pub(crate) fn menu_search(
        &self,
        db: &Connection,
        kinds: &BTreeSet<SearchedKind>,
    ) -> Result<Option<MenuSearch<'_>>, ApiError> {
        let Some(typed) = &self.typed else { return Ok(None) };
        let mut texts = SearchTexts::default();
        let mut matching_kinds = BTreeSet::new();
        if !kinds.is_empty() {
            scan_texts(db, kinds.iter().copied(), |kind, id, stored| {
                if !matching_kinds.contains(&kind) && typed.given_word_bits(stored) != 0 {
                    matching_kinds.insert(kind);
                }
                texts.retain(kind, id, stored);
                Ok(())
            })?;
        }
        Ok(Some(MenuSearch { typed, texts, matching_kinds }))
    }

    fn read_matches<R: Ord>(
        &self,
        db: &Connection,
        primary: SearchedKind,
        related: &[SearchedKind],
        order: impl Fn(&TypedSearch, &str, MatchRank) -> R,
    ) -> Result<Option<TextMatches<R>>, ApiError> {
        let Some(typed) = &self.typed else { return Ok(None) };
        let mut matches = TextMatches {
            ranked: BTreeMap::new(),
            texts: SearchTexts::default(),
            missing: HashMap::new(),
            related: RelatedMatches::default(),
        };
        let all_words = u32::MAX >> (u32::BITS as usize - typed.distinct_words().len());
        let kinds = std::iter::once(primary).chain(related.iter().copied());
        scan_texts(db, kinds, |kind, id, stored| {
            #[cfg(test)]
            {
                let (own, other) = self.scanned.get();
                self.scanned.set(if kind == primary { (own + 1, other) } else { (own, other + 1) });
            }
            if kind != primary {
                let given = typed.given_word_bits(stored);
                if given != 0 {
                    matches.texts.retain(kind, id, stored);
                }
                if kind == SearchedKind::Set {
                    if given != 0 {
                        matches.related.sets.insert(id, given);
                    }
                } else {
                    let card = if given == all_words { given } else { typed.word_bits(stored) };
                    if card != 0 {
                        matches.related.choices.insert((kind, id), HeldWords { given, card });
                    }
                }
                return Ok(());
            }
            let missing = all_words & !typed.word_bits(stored);
            if kind == SearchedKind::Item && missing != all_words {
                matches.texts.retain(kind, id, stored);
            }
            if missing == 0 {
                let rank = SearchableText::from_stored(stored)
                    .and_then(|card| typed.rank(&card))
                    .ok_or_else(|| anyhow::anyhow!("invalid search text for {kind:?} {id}"))?;
                matches.ranked.entry(order(typed, stored, rank)).or_default().push(id);
            } else if !related.is_empty() {
                matches.missing.insert(id, missing);
            }
            Ok(())
        })?;
        Ok(Some(matches))
    }
}

impl WhereClause {
    pub(super) fn add_card_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        kind: SearchedKind,
        id_column: &str,
        single_slot: bool,
    ) -> Result<SearchOrder, ApiError> {
        let matches = search.read_matches(db, kind, &[], |typed, stored, rank| {
            let needs_details =
                single_slot && typed.given_word_bits(stored).count_ones() as usize != typed.distinct_words().len();
            (needs_details, rank)
        })?;
        let Some(matches) = matches else { return Ok(SearchOrder::default()) };
        Ok(self.add_ranked_matches(id_column, matches.ranked, ()).order)
    }

    pub(super) fn add_name_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        tables: &str,
        name_column: &str,
    ) -> Result<SearchOrder, ApiError> {
        let Some(typed) = &search.typed else { return Ok(SearchOrder::default()) };
        let mut names_by_rank = BTreeMap::<MatchRank, Vec<String>>::new();
        let mut statement = db.prepare_cached(&format!("SELECT DISTINCT {name_column} FROM {tables}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get::<_, String>(0)?;
            if let Some(rank) = typed.rank(&SearchableText::of_name(&name)) {
                names_by_rank.entry(rank).or_default().push(name);
            }
        }
        Ok(self.add_ranked_matches(name_column, names_by_rank, ()).order)
    }

    pub(crate) fn add_item_search<'a>(
        &mut self,
        db: &Connection,
        search: &'a SearchText,
        explicit_sort: bool,
    ) -> Result<(String, SearchOrder, Option<crate::routes::v1::items::ItemSearch<'a>>), ApiError> {
        use crate::routes::v1::items::ItemSearch;
        let related = [SearchedKind::Set, SearchedKind::Augment, SearchedKind::SocketOption];
        let Some(typed) = &search.typed else { return Ok((String::new(), SearchOrder::default(), None)) };
        let mut matches = search.read_matches(db, SearchedKind::Item, &related, |_, _, rank| rank)?.unwrap();
        let evidence = ItemSearch::rank_relations(
            db,
            typed,
            matches.texts,
            matches.missing,
            &matches.related,
            &mut matches.ranked,
        )?;
        if explicit_sort {
            let matches = self.add_ranked_matches("i.id", matches.ranked, ());
            return Ok((String::new(), matches.order, Some(evidence)));
        }
        for ids in matches.ranked.values_mut() {
            ids.sort_unstable();
        }
        let groups = matches.ranked.into_values().collect::<Vec<_>>();
        let placeholder = self.bind(serde_json::to_string(&groups).unwrap());
        let ranks = format!("json_each({placeholder}) ranks CROSS JOIN json_each(ranks.value) hit CROSS JOIN ");
        self.add_condition("i.id = hit.value");
        Ok((ranks, SearchOrder(vec!["ranks.key".to_owned()]), Some(evidence)))
    }

    pub(crate) fn add_effect_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        rows: super::RowSearch<'_>,
    ) -> Result<EffectSearch, ApiError> {
        let super::RowSearch::Card(kind, id_column) = rows else { unreachable!("effects search their cards") };
        let (Some(typed), Some(matches)) = (&search.typed, search.read_matches(db, kind, &[], |_, _, rank| rank)?)
        else {
            return Ok(EffectSearch { order: SearchOrder::default(), matched_alias_sql: "NULL".into() });
        };
        let names = addressable_effect_names(db)?;
        let whole_match = |name: &str| typed.rank(&SearchableText::of_name(name)).is_some();
        let mut matched_alias_by_id = BTreeMap::new();
        for id in matches.ranked.values().flatten() {
            let effect = &names[id];
            if !whole_match(&effect.own_name) {
                if let Some(alias) = effect.aliases.iter().find(|alias| whole_match(alias)) {
                    matched_alias_by_id.insert(*id, alias);
                }
            }
        }
        let BoundMatches { placeholder, order } =
            self.add_ranked_matches(id_column, matches.ranked, matched_alias_by_id);
        let matched_alias_sql = format!("json_extract({placeholder}, '$.attached.\"' || {id_column} || '\"')");
        Ok(EffectSearch { order, matched_alias_sql })
    }

    fn add_ranked_matches<K: Serialize>(
        &mut self,
        key_column: &str,
        keys_by_rank: BTreeMap<impl Ord, Vec<K>>,
        attached: impl Serialize,
    ) -> BoundMatches {
        let key_groups = keys_by_rank.into_values().collect::<Vec<_>>();
        let placeholder = self.add_bound_condition(
            &format!("+{key_column} IN (SELECT value FROM json_tree(?, '$.ranked') WHERE type <> 'array')"),
            serde_json::json!({"ranked": key_groups, "attached": attached}).to_string(),
        );
        let groups_before_the_last = 0..key_groups.len().saturating_sub(1);
        let order = SearchOrder(
            groups_before_the_last
                .map(|group| {
                    format!("+{key_column} NOT IN (SELECT value FROM json_each({placeholder}, '$.ranked[{group}]'))")
                })
                .collect(),
        );
        BoundMatches { placeholder, order }
    }
}
