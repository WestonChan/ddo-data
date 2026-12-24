use crate::database_tables::table_columns;
use crate::delta::{is_ours_only_column, is_rebuilt_column, TableMerge, TABLE_MERGES};
use anyhow::Result;
use rusqlite::{params, params_from_iter, types::Value as SqlValue, Connection};
use std::collections::{BTreeMap, BTreeSet};

const EFFECT_RANK_COLUMNS: [&str; 2] = ["tier", "tier_group_id"];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct FilledCell {
    pub table: String,
    pub slug: String,
    pub column: String,
    pub ours_id: i64,
}

fn is_effect_rank_column(table: &str, column: &str) -> bool {
    table == "effects" && EFFECT_RANK_COLUMNS.contains(&column)
}

fn is_blank(value: &SqlValue) -> bool {
    match value {
        SqlValue::Null => true,
        SqlValue::Text(text) => text.is_empty(),
        _ => false,
    }
}

struct ReferenceTarget {
    our_slugs_by_id: BTreeMap<i64, String>,
    his_ids_by_slug: BTreeMap<String, i64>,
}

fn row_ids_by_slug(db: &Connection, table: &str) -> Result<BTreeMap<String, i64>> {
    let mut statement = db.prepare(&format!("SELECT slug, id FROM \"{table}\" WHERE slug IS NOT NULL"))?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn references(db: &Connection, table: &str) -> Result<BTreeMap<String, String>> {
    let mut statement = db.prepare(&format!("PRAGMA foreign_key_list(\"{table}\")"))?;
    let rows = statement
        .query_map([], |row| Ok((row.get::<_, String>(3)?, row.get::<_, String>(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn rows_by_slug(
    db: &Connection,
    table: &str,
    row_key: &str,
    columns: &[&String],
) -> Result<BTreeMap<String, (i64, Vec<SqlValue>)>> {
    let selected = columns.iter().map(|column| format!(", \"{column}\"")).collect::<String>();
    let mut statement =
        db.prepare(&format!("SELECT slug, {row_key}{selected} FROM \"{table}\" WHERE slug IS NOT NULL"))?;
    let rows = statement
        .query_map([], |row| {
            let values =
                (0..columns.len()).map(|index| row.get::<_, SqlValue>(index + 2)).collect::<rusqlite::Result<_>>()?;
            Ok((row.get::<_, String>(0)?, (row.get::<_, i64>(1)?, values)))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn load_reference_target(his: &Connection, ours: &Connection, table: &str) -> Result<Option<ReferenceTarget>> {
    if !table_columns(his, table)?.iter().any(|column| column == "slug") {
        return Ok(None);
    }
    Ok(Some(ReferenceTarget {
        our_slugs_by_id: row_ids_by_slug(ours, table)?.into_iter().map(|(slug, id)| (id, slug)).collect(),
        his_ids_by_slug: row_ids_by_slug(his, table)?,
    }))
}

struct EffectRank {
    effect_id: i64,
    effect_slug: String,
    group_name: String,
    tier: i64,
}

fn effect_ranks(db: &Connection) -> Result<Vec<EffectRank>> {
    let mut statement = db.prepare(
        "SELECT e.id, e.slug, g.name, e.tier FROM effects e JOIN effect_tier_groups g ON g.id = e.tier_group_id
          WHERE e.slug IS NOT NULL ORDER BY g.name, e.tier",
    )?;
    let ranks = statement
        .query_map([], |row| {
            Ok(EffectRank {
                effect_id: row.get(0)?,
                effect_slug: row.get(1)?,
                group_name: row.get(2)?,
                tier: row.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(ranks)
}

fn unranked_effect_slugs(db: &Connection) -> Result<BTreeSet<String>> {
    let mut statement = db.prepare("SELECT slug FROM effects WHERE slug IS NOT NULL AND tier_group_id IS NULL")?;
    let slugs = statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(slugs)
}

fn fill_effect_ranks_from_ours(his: &Connection, ours: &Connection) -> Result<Vec<FilledCell>> {
    let his_unranked_effect_slugs = unranked_effect_slugs(his)?;
    let mut filled = Vec::new();
    for rank in effect_ranks(ours)? {
        if !his_unranked_effect_slugs.contains(&rank.effect_slug) {
            continue;
        }
        his.execute(
            "INSERT INTO effect_tier_groups (name) VALUES (?1) ON CONFLICT (name) DO NOTHING",
            [&rank.group_name],
        )?;
        his.execute(
            "UPDATE effects SET tier = ?2, tier_group_id = (SELECT id FROM effect_tier_groups WHERE name = ?3)
              WHERE slug = ?1",
            params![rank.effect_slug, rank.tier, rank.group_name],
        )?;
        filled.extend(EFFECT_RANK_COLUMNS.map(|column| FilledCell {
            table: "effects".to_string(),
            slug: rank.effect_slug.clone(),
            column: column.to_string(),
            ours_id: rank.effect_id,
        }));
    }
    Ok(filled)
}

pub fn fill_cells_from_ours(his: &Connection, ours: &Connection) -> Result<Vec<FilledCell>> {
    let mut filled = fill_effect_ranks_from_ours(his, ours)?;
    let mut reference_targets: BTreeMap<String, Option<ReferenceTarget>> = BTreeMap::new();
    for (table, rule) in TABLE_MERGES {
        let authored_columns_only = matches!(rule, TableMerge::Array { .. } | TableMerge::ArrayOwnedByOneOf { .. });
        if !matches!(rule, TableMerge::Entity { .. }) && !authored_columns_only {
            continue;
        }
        let columns = table_columns(his, table)?;
        if authored_columns_only && !columns.iter().any(|column| is_ours_only_column(table, column)) {
            continue;
        }
        let row_key = if authored_columns_only { "rowid" } else { "id" };
        if !columns.iter().any(|column| column == "slug") {
            continue;
        }
        let references = references(his, table)?;
        for target in references.values() {
            if !reference_targets.contains_key(target) {
                reference_targets.insert(target.clone(), load_reference_target(his, ours, target)?);
            }
        }
        let fillable: Vec<&String> = columns
            .iter()
            .filter(|column| !authored_columns_only || is_ours_only_column(table, column))
            .filter(|column| !matches!(column.as_str(), "id" | "slug") && !is_rebuilt_column(table, column))
            .filter(|column| !is_effect_rank_column(table, column))
            .filter(|column| references.get(*column).is_none_or(|target| reference_targets[target].is_some()))
            .collect();
        let our_rows = rows_by_slug(ours, table, row_key, &fillable)?;
        let his_rows = rows_by_slug(his, table, row_key, &fillable)?;
        for (slug, (our_id, our_values)) in &our_rows {
            let Some((his_id, his_values)) = his_rows.get(slug) else { continue };
            let mut assignments = Vec::new();
            for ((column, our_value), his_value) in fillable.iter().zip(our_values).zip(his_values) {
                if is_ours_only_column(table, column) {
                    if our_value != his_value {
                        assignments.push((*column, our_value.clone()));
                    }
                    continue;
                }
                if !is_blank(his_value) || is_blank(our_value) {
                    continue;
                }
                let value = match references.get(*column).and_then(|target| reference_targets[target].as_ref()) {
                    Some(target) => {
                        let SqlValue::Integer(referenced_id) = our_value else { continue };
                        let Some(id) =
                            target.our_slugs_by_id.get(referenced_id).and_then(|slug| target.his_ids_by_slug.get(slug))
                        else {
                            continue;
                        };
                        SqlValue::Integer(*id)
                    }
                    None => our_value.clone(),
                };
                assignments.push((*column, value));
                filled.push(FilledCell {
                    table: (*table).to_string(),
                    slug: slug.clone(),
                    column: (*column).clone(),
                    ours_id: *our_id,
                });
            }
            if assignments.is_empty() {
                continue;
            }
            let assigned = assignments
                .iter()
                .enumerate()
                .map(|(index, (column, _))| format!("\"{column}\" = ?{}", index + 2))
                .collect::<Vec<_>>()
                .join(", ");
            let parameters =
                std::iter::once(SqlValue::Integer(*his_id)).chain(assignments.into_iter().map(|(_, value)| value));
            his.execute(
                &format!("UPDATE \"{table}\" SET {assigned} WHERE {row_key} = ?1"),
                params_from_iter(parameters),
            )?;
        }
    }
    filled.sort();
    Ok(filled)
}

pub(crate) fn blanked_upstream(
    previous: &Connection,
    previous_filled: &[FilledCell],
    new_filled: &[FilledCell],
) -> Result<Vec<FilledCell>> {
    let mut previous_rows: BTreeMap<&str, BTreeMap<String, i64>> = BTreeMap::new();
    let mut blanked = Vec::new();
    for cell in new_filled {
        if previous_filled.binary_search(cell).is_ok() {
            continue;
        }
        if !previous_rows.contains_key(cell.table.as_str()) {
            previous_rows.insert(cell.table.as_str(), row_ids_by_slug(previous, &cell.table)?);
        }
        if previous_rows[cell.table.as_str()].contains_key(&cell.slug) {
            blanked.push(cell.clone());
        }
    }
    Ok(blanked)
}
