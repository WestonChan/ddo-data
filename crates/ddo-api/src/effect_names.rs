use ddo_model::search_words::{SearchLines, TypedSearch};
use rusqlite::{Connection, OptionalExtension};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct ResolvedEffectName {
    pub(crate) effect_id: i64,
    pub(crate) alias_name: Option<String>,
}

pub(crate) fn resolve_effect_name(db: &Connection, text: &str) -> rusqlite::Result<Option<ResolvedEffectName>> {
    db.query_row(
        "SELECT effect_id, alias_name FROM effect_names
          WHERE (name = ?1 OR slug = ?1) AND (alias_name IS NULL OR slug IS NOT NULL)
          ORDER BY alias_order LIMIT 1",
        [text],
        |row| Ok(ResolvedEffectName { effect_id: row.get(0)?, alias_name: row.get(1)? }),
    )
    .optional()
}

const EFFECT_NAME_SEARCH_SQL: &str = "EXISTS (
    SELECT 1 FROM effect_names searched WHERE searched.effect_id = {effect_id}
       AND (searched.alias_name IS NULL OR searched.slug IS NOT NULL)
       AND searched.name LIKE '%' || {query} || '%' ESCAPE '\\')";

pub(crate) fn effect_name_search_sql(effect_id: &str, query: &str) -> String {
    EFFECT_NAME_SEARCH_SQL.replace("{effect_id}", effect_id).replace("{query}", query)
}

pub(crate) struct SearchableEffect {
    pub(crate) id: i64,
    pub(crate) lines: SearchLines,
    names: EffectNames,
}

impl SearchableEffect {
    pub(crate) fn matched_alias(&self, typed: &TypedSearch) -> Option<&str> {
        let is_whole_match = |name: &String| typed.rank(&SearchLines::of_name(name)).is_some();
        if is_whole_match(&self.names.own_name) {
            return None;
        }
        self.names.aliases.iter().find(|alias| is_whole_match(alias)).map(String::as_str)
    }
}

struct EffectNames {
    own_name: String,
    aliases: Vec<String>,
}

impl EffectNames {
    fn lines(&self) -> SearchLines {
        let mut lines = SearchLines::of_name(&self.own_name);
        for alias in &self.aliases {
            lines.add_line(alias);
        }
        lines
    }
}

pub(crate) fn searchable_effects(db: &Connection) -> rusqlite::Result<Vec<SearchableEffect>> {
    let names_by_effect = names_by_effect(db)?;
    let lines_by_effect = names_by_effect.iter().map(|(id, names)| (*id, names.lines())).collect::<BTreeMap<_, _>>();
    let targets_by_effect = targets_by_effect(db)?;
    let targets_of = |id: i64| targets_by_effect.get(&id).into_iter().flatten().copied();
    let effects = names_by_effect.into_iter().map(|(id, names)| {
        let granted_ids = targets_of(id)
            .flat_map(|target| std::iter::once(target).chain(targets_of(target)))
            .collect::<BTreeSet<_>>();
        let mut lines = lines_by_effect[&id].clone();
        for granted_id in granted_ids {
            lines.add_lines_of(&lines_by_effect[&granted_id]);
        }
        SearchableEffect { id, lines, names }
    });
    Ok(effects.collect())
}

fn names_by_effect(db: &Connection) -> rusqlite::Result<BTreeMap<i64, EffectNames>> {
    let mut names_by_effect = BTreeMap::<i64, EffectNames>::new();
    let mut statement = db.prepare_cached(
        "SELECT effect_id, name FROM effect_names WHERE alias_name IS NULL OR slug IS NOT NULL
          ORDER BY effect_id, alias_order",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let name = row.get(1)?;
        match names_by_effect.entry(row.get(0)?) {
            Entry::Vacant(effect) => {
                effect.insert(EffectNames { own_name: name, aliases: Vec::new() });
            }
            Entry::Occupied(mut effect) => effect.get_mut().aliases.push(name),
        }
    }
    Ok(names_by_effect)
}

fn targets_by_effect(db: &Connection) -> rusqlite::Result<BTreeMap<i64, BTreeSet<i64>>> {
    let mut targets_by_effect = BTreeMap::<i64, BTreeSet<i64>>::new();
    let mut statement = db.prepare_cached("SELECT effect_id, target_effect_id FROM effect_bonuses")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        targets_by_effect.entry(row.get(0)?).or_default().insert(row.get(1)?);
    }
    Ok(targets_by_effect)
}
