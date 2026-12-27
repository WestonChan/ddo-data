use ddo_model::effect_names::addressable_effect_names;
use rusqlite::{Connection, OptionalExtension};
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

pub(crate) fn expanded_effect_names(db: &Connection) -> rusqlite::Result<BTreeMap<i64, Vec<String>>> {
    let names_by_effect = addressable_effect_names(db)?;
    let targets_by_effect = targets_by_effect(db)?;
    let targets_of = |id: i64| targets_by_effect.get(&id).into_iter().flatten().copied();
    Ok(names_by_effect
        .keys()
        .map(|&id| {
            let granted_ids = targets_of(id)
                .flat_map(|target| std::iter::once(target).chain(targets_of(target)))
                .collect::<BTreeSet<_>>();
            let names = std::iter::once(id)
                .chain(granted_ids)
                .flat_map(|effect| names_by_effect[&effect].all().map(str::to_owned))
                .collect();
            (id, names)
        })
        .collect())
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
