use rusqlite::Connection;
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectNames {
    pub own_name: String,
    pub aliases: Vec<String>,
}

impl EffectNames {
    pub fn all(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.own_name).chain(&self.aliases).map(String::as_str)
    }
}

pub fn addressable_effect_names(db: &Connection) -> rusqlite::Result<BTreeMap<i64, EffectNames>> {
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
