use super::WhereClause;
use crate::error::ApiError;
use ddo_model::search_words::{SearchLines, SearchRank, TypedSearch};
use rusqlite::Connection;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default)]
#[must_use]
pub(crate) struct SearchOrder(Vec<String>);

impl SearchOrder {
    pub(crate) fn then(mut self, usual_order: &str) -> String {
        self.0.push(usual_order.to_string());
        self.0.join(", ")
    }
}

impl WhereClause {
    pub(super) fn add_name_search(
        &mut self,
        db: &Connection,
        typed_text: Option<&str>,
        tables: &str,
        name_column: &str,
    ) -> Result<SearchOrder, ApiError> {
        let Some(typed) = typed_text.and_then(TypedSearch::from_text) else { return Ok(SearchOrder::default()) };
        let mut names_by_rank = BTreeMap::<SearchRank, Vec<String>>::new();
        let mut statement = db.prepare_cached(&format!("SELECT DISTINCT {name_column} FROM {tables}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let name = row.get::<_, String>(0)?;
            if let Some(rank) = typed.rank(&SearchLines::of_name(&name)) {
                names_by_rank.entry(rank).or_default().push(name);
            }
        }
        Ok(self.add_ranked_matches(name_column, names_by_rank))
    }

    fn add_ranked_matches<K: Serialize>(
        &mut self,
        key_column: &str,
        keys_by_rank: BTreeMap<SearchRank, Vec<K>>,
    ) -> SearchOrder {
        let key_groups = keys_by_rank.into_values().collect::<Vec<_>>();
        let placeholder = self.add_bound_condition(
            &format!("+{key_column} IN (SELECT value FROM json_tree(?) WHERE type <> 'array')"),
            serde_json::json!(key_groups).to_string(),
        );
        let groups_before_the_last = 0..key_groups.len().saturating_sub(1);
        SearchOrder(
            groups_before_the_last
                .map(|group| format!("+{key_column} NOT IN (SELECT value FROM json_each({placeholder}, '$[{group}]'))"))
                .collect(),
        )
    }
}
