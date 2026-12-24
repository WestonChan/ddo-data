use super::WhereClause;
use crate::effect_names::searchable_effects;
use crate::error::ApiError;
use ddo_model::search_words::{SearchLines, SearchRank, TypedSearch};
use rusqlite::Connection;
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct SearchText(Option<TypedSearch>);

impl SearchText {
    pub(crate) fn different_word_count(&self) -> usize {
        self.0.as_ref().map_or(0, |typed| typed.distinct_words().len())
    }
}

impl<'de> Deserialize<'de> for SearchText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(TypedSearch::from_text(&String::deserialize(deserializer)?)))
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

impl WhereClause {
    pub(super) fn add_name_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        tables: &str,
        name_column: &str,
    ) -> Result<SearchOrder, ApiError> {
        let Some(typed) = &search.0 else { return Ok(SearchOrder::default()) };
        let mut names_by_rank = BTreeMap::<SearchRank, Vec<String>>::new();
        let mut statement = db.prepare_cached(&format!("SELECT DISTINCT {name_column} FROM {tables}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get::<_, String>(0)?;
            if let Some(rank) = typed.rank(&SearchLines::of_name(&name)) {
                names_by_rank.entry(rank).or_default().push(name);
            }
        }
        Ok(self.add_ranked_matches(name_column, names_by_rank, ()).order)
    }

    pub(crate) fn add_item_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        id_column: &str,
    ) -> Result<SearchOrder, ApiError> {
        let Some(typed) = &search.0 else { return Ok(SearchOrder::default()) };
        let words = typed.distinct_words();
        let holds_every_word = vec!["instr(lines, ?) > 0"; words.len()].join(" AND ");
        let mut statement =
            db.prepare_cached(&format!("SELECT item_id, lines FROM item_search_lines WHERE {holds_every_word}"))?;
        let mut rows = statement.query(rusqlite::params_from_iter(words))?;
        let mut ids_by_rank = BTreeMap::<SearchRank, Vec<i64>>::new();
        while let Some(row) = rows.next()? {
            if let Some(rank) = typed.rank(&SearchLines::from_stored(row.get(1)?)) {
                ids_by_rank.entry(rank).or_default().push(row.get(0)?);
            }
        }
        Ok(self.add_ranked_matches(id_column, ids_by_rank, ()).order)
    }

    pub(crate) fn add_effect_search(
        &mut self,
        db: &Connection,
        search: &SearchText,
        id_column: &str,
    ) -> Result<EffectSearch, ApiError> {
        let Some(typed) = &search.0 else {
            return Ok(EffectSearch { order: SearchOrder::default(), matched_alias_sql: "NULL".into() });
        };
        let mut ids_by_rank = BTreeMap::<SearchRank, Vec<i64>>::new();
        let mut matched_alias_by_id = BTreeMap::new();
        for effect in searchable_effects(db)? {
            if let Some(rank) = typed.rank(&effect.lines) {
                ids_by_rank.entry(rank).or_default().push(effect.id);
                if let Some(alias) = effect.matched_alias(typed) {
                    matched_alias_by_id.insert(effect.id, alias.to_string());
                }
            }
        }
        let BoundMatches { placeholder, order } = self.add_ranked_matches(id_column, ids_by_rank, matched_alias_by_id);
        let matched_alias_sql = format!("json_extract({placeholder}, '$.attached.\"' || {id_column} || '\"')");
        Ok(EffectSearch { order, matched_alias_sql })
    }

    fn add_ranked_matches<K: Serialize>(
        &mut self,
        key_column: &str,
        keys_by_rank: BTreeMap<SearchRank, Vec<K>>,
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
