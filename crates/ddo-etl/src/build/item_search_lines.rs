use anyhow::{Context, Result};
use ddo_model::bonus_type_wording::{bonus_type_line_word, BonusTypeWording};
use ddo_model::effect_line::{
    effect_line_tables_sql, EffectLine, EffectLineAmounts, EFFECT_LINE_AMOUNTS_AND_TYPES_SQL, EFFECT_LINE_NAMES_SQL,
};
use ddo_model::effect_names::{addressable_effect_names, EffectNames};
use ddo_model::search_words::SearchLines;
use rusqlite::{params, Connection};
use std::collections::BTreeMap;

const ITEM_KINDS_SQL: &str = "SELECT i.id, i.name, slot.name, i.item_category, i.item_type, material.name
    FROM items i JOIN equipment_slots slot ON slot.id = i.slot_id
    LEFT JOIN item_materials material ON material.id = i.material_id";

const ITEM_BONUSES_SQL: &str =
    "SELECT ob.owner_id, ob.effect_link_order, ob.stat_id, bonus_type.name, ob.group_effect_id
    FROM owner_bonuses ob LEFT JOIN bonus_types bonus_type ON bonus_type.id = ob.bonus_type_id
    WHERE ob.owner_kind = 'item'
    ORDER BY ob.owner_id, ob.effect_link_order, ob.effect_bonus_order, ob.group_member_order";

const ITEM_SETS_SQL: &str = "SELECT member.item_id, bonus_set.name FROM set_bonus_items member
    JOIN set_bonuses bonus_set ON bonus_set.id = member.set_id
    JOIN items i ON i.id = member.item_id
    ORDER BY member.item_id, (bonus_set.name <> i.set_bonus), bonus_set.name";

const ITEM_PACKS_SQL: &str = "SELECT DISTINCT loot.item_id, pack.name FROM loot_adventure_packs loot
    JOIN adventure_packs pack ON pack.id = loot.pack_id
    WHERE loot.item_id IS NOT NULL ORDER BY loot.item_id, pack.name";

type LinesByItem = BTreeMap<i64, SearchLines>;

pub(crate) fn insert_item_search_lines(db: &Connection) -> Result<()> {
    let mut lines_by_item = item_kind_lines(db)?;
    add_enchantment_lines(db, &mut lines_by_item)?;
    for names_sql in [ITEM_SETS_SQL, ITEM_PACKS_SQL] {
        add_name_lines(db, names_sql, &mut lines_by_item)?;
    }
    let mut insert = db.prepare("INSERT INTO item_search_lines (item_id, lines) VALUES (?1, ?2)")?;
    for (item_id, lines) in &lines_by_item {
        insert.execute(params![item_id, lines.as_stored()])?;
    }
    Ok(())
}

fn item_kind_lines(db: &Connection) -> Result<LinesByItem> {
    let mut lines_by_item = LinesByItem::new();
    let mut statement = db.prepare(ITEM_KINDS_SQL)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let mut lines = SearchLines::of_name(&row.get::<_, String>(1)?);
        lines.add_line(&row.get::<_, String>(2)?);
        let item_type = row.get::<_, Option<String>>(4)?.unwrap_or_default();
        lines.add_line(&format!("{} {item_type}", row.get::<_, String>(3)?));
        lines.add_line(&row.get::<_, Option<String>>(5)?.unwrap_or_default());
        lines_by_item.insert(row.get(0)?, lines);
    }
    Ok(lines_by_item)
}

fn add_enchantment_lines(db: &Connection, lines_by_item: &mut LinesByItem) -> Result<()> {
    let names_by_effect = addressable_effect_names(db)?;
    let bonus_words_by_link = bonus_words_by_link(db, &names_by_effect)?;
    let mut statement = db.prepare(&format!(
        "SELECT j.item_id, j.sort_order, j.effect_id, {EFFECT_LINE_NAMES_SQL}, {EFFECT_LINE_AMOUNTS_AND_TYPES_SQL}
           FROM {} ORDER BY j.item_id, j.sort_order",
        effect_line_tables_sql("item_effects")
    ))?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let (item_id, link_order) = (row.get(0)?, row.get(1)?);
        let bonus_type = row.get::<_, Option<String>>("bonus_type")?.unwrap_or_default();
        let home_bonus_type = row.get::<_, Option<String>>("home_bonus_type")?;
        let (name, verbose_name_template) =
            (row.get::<_, String>("name")?, row.get::<_, String>("verbose_name_template")?);
        let line = EffectLine {
            name: &name,
            verbose_name_template: &verbose_name_template,
            omits_bonus_type: row.get("omits_bonus_type")?,
            amounts: EffectLineAmounts { first: row.get("template_value")?, second: row.get("template_value2")? },
            bonus_type: &bonus_type,
            home_bonus_type: home_bonus_type.as_deref(),
        };
        let mut words = vec![line.verbose_name()];
        words.extend(names_by_effect[&row.get::<_, i64>(2)?].all().map(str::to_string));
        words.extend(bonus_type_words(&bonus_type));
        words.extend(bonus_words_by_link.get(&(item_id, link_order)).cloned());
        item_lines(lines_by_item, item_id)?.add_line(&words.join(" "));
    }
    Ok(())
}

fn bonus_words_by_link(
    db: &Connection,
    names_by_effect: &BTreeMap<i64, EffectNames>,
) -> Result<BTreeMap<(i64, i64), String>> {
    let mut words_by_link = BTreeMap::<(i64, i64), Vec<String>>::new();
    let mut statement = db.prepare(ITEM_BONUSES_SQL)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let words = words_by_link.entry((row.get(0)?, row.get(1)?)).or_default();
        words.extend(names_by_effect[&row.get::<_, i64>(2)?].all().map(str::to_string));
        words.extend(bonus_type_words(&row.get::<_, Option<String>>(3)?.unwrap_or_default()));
        if let Some(group_id) = row.get::<_, Option<i64>>(4)? {
            words.extend(names_by_effect[&group_id].all().map(str::to_string));
        }
    }
    Ok(words_by_link.into_iter().map(|(link, words)| (link, words.join(" "))).collect())
}

fn bonus_type_words(bonus_type: &str) -> impl Iterator<Item = String> {
    let line_word = bonus_type_line_word(bonus_type, None, BonusTypeWording::Enchantment);
    std::iter::once(bonus_type).chain(line_word).map(str::to_string).collect::<Vec<_>>().into_iter()
}

fn add_name_lines(db: &Connection, names_sql: &str, lines_by_item: &mut LinesByItem) -> Result<()> {
    let mut statement = db.prepare(names_sql)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        item_lines(lines_by_item, row.get(0)?)?.add_line(&row.get::<_, String>(1)?);
    }
    Ok(())
}

fn item_lines(lines_by_item: &mut LinesByItem, item_id: i64) -> Result<&mut SearchLines> {
    lines_by_item.get_mut(&item_id).with_context(|| format!("no item has id {item_id}"))
}
