use anyhow::{ensure, Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

pub static RECIPE_COSTS_REPEATING_GROUP_COSTS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let kinds = ddo_model::enums::CostLineKind::crafting_kinds().collect::<Vec<_>>();
    let names = kinds.iter().map(|kind| format!("{}.name", kind.file_key())).collect::<Vec<_>>().join(",");
    let matching = kinds
        .iter()
        .map(|kind| format!("shared.{column}=own.{column}", column = kind.column()))
        .collect::<Vec<_>>()
        .join(" OR ");
    let joins = kinds
        .iter()
        .map(|kind| {
            format!(
                "LEFT JOIN {} {alias} ON {alias}.id=own.{}",
                kind.table_name(),
                kind.column(),
                alias = kind.file_key()
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "SELECT recipe.option AS name,recipe.id AS id,
        recipe_group.name || ': ' || recipe.tier || ': ' || COALESCE({names}) AS detail
        FROM crafting_recipe_ingredients own
        JOIN crafting_recipe_inherited_costs shared ON shared.recipe_id=own.recipe_id AND ({matching})
        JOIN crafting_recipes recipe ON recipe.id=own.recipe_id
        JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id
        {joins}"
    )
});

pub(crate) fn reject_repeated_group_costs(db: &Connection, recipe_id: i64) -> Result<()> {
    let repeated = db
        .prepare_cached(&format!(
            "SELECT name,detail FROM ({}) WHERE id=?1",
            RECIPE_COSTS_REPEATING_GROUP_COSTS.as_str()
        ))?
        .query_row([recipe_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .optional()?;
    if let Some((recipe, detail)) = repeated {
        anyhow::bail!("recipe {recipe:?} has an own cost already charged by recipe group {detail}");
    }
    Ok(())
}

fn prefer_unqualified<T>(matches: &mut Vec<T>, variant: Option<&str>, row_variant: impl Fn(&T) -> Option<&str>) {
    if variant.is_none() && matches.iter().any(|row| row_variant(row).is_none()) {
        matches.retain(|row| row_variant(row).is_none());
    }
}

pub(crate) fn socket_option_set_slug(label: &str, name: &str, variant: Option<&str>) -> String {
    format!("{}-{}", crate::tree::slug(label), crate::tree::qualified_slug(name, variant))
}

pub(crate) fn socket_option_set_id(db: &Connection, label: &str, name: &str, variant: Option<&str>) -> Result<i64> {
    optional_socket_option_set_id(db, label, name, variant)?
        .with_context(|| format!("socket option set {name:?} on {label:?} matched 0 rows"))
}

fn optional_socket_option_set_id(
    db: &Connection,
    label: &str,
    name: &str,
    variant: Option<&str>,
) -> Result<Option<i64>> {
    let mut query = db.prepare_cached("SELECT s.id,s.variant FROM socket_option_sets s JOIN augment_slot_types l ON l.id=s.slot_id WHERE l.label=?1 AND s.name=?2 AND (?3 IS NULL OR s.variant=?3)")?;
    let mut matches = query
        .query_map(params![label, name, variant], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    prefer_unqualified(&mut matches, variant, |row| row.1.as_deref());
    ensure!(
        matches.len() <= 1,
        "socket option set {name:?} on {label:?} matched {} rows: {:?}; specify set_variant when ambiguous",
        matches.len(),
        matches.iter().map(|(_, variant)| variant).collect::<Vec<_>>()
    );
    Ok(matches.first().map(|row| row.0))
}

pub(crate) fn recipe_focus_path(note: &str) -> Option<String> {
    let word_after = |label: &str| {
        note.split_once(label)
            .and_then(|(_, remainder)| remainder.split(|character: char| !character.is_ascii_alphabetic()).next())
            .filter(|word| !word.is_empty())
    };
    if let (Some(invasion), Some(subjugation)) = (word_after("Invasion focus of "), word_after("Subjugation focus of "))
    {
        return Some(format!("Invasion {invasion} / Subjugation {subjugation}"));
    }
    if let (Some(focus), Some(gem), Some(essence)) =
        (word_after("focus type "), word_after("gem type "), word_after("essence type "))
    {
        return Some(format!("{focus}:{gem}:{essence}"));
    }
    note.split_once("(page code ")
        .and_then(|(_, remainder)| remainder.split_once(')'))
        .map(|(page_code, _)| page_code.to_string())
}

pub(crate) fn ingredient_id(db: &Connection, name: &str, variant: Option<&str>) -> Result<i64> {
    qualified_reference_id(db, "crafting_ingredients", name, variant)
}

pub(crate) fn qualified_reference_id(
    db: &Connection,
    table: &'static str,
    name: &str,
    variant: Option<&str>,
) -> Result<i64> {
    let matches = qualified_reference_matches(db, table, name, variant)?;
    ensure!(
        matches.len() == 1,
        "{table} {name:?} matched {} rows: {:?}; specify its variant when ambiguous",
        matches.len(),
        matches.iter().map(|(_, variant)| variant).collect::<Vec<_>>()
    );
    Ok(matches[0].0)
}

fn qualified_reference_matches(
    db: &Connection,
    table: &'static str,
    name: &str,
    variant: Option<&str>,
) -> Result<Vec<(i64, Option<String>)>> {
    let mut query =
        db.prepare_cached(&format!("SELECT id,variant FROM {table} WHERE name=?1 AND (?2 IS NULL OR variant=?2)"))?;
    let mut matches = query
        .query_map(params![name, variant], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<String>>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    prefer_unqualified(&mut matches, variant, |row| row.1.as_deref());
    Ok(matches)
}

pub(crate) struct CostReference {
    kind: ddo_model::enums::CostLineKind,
    id: i64,
}

impl CostReference {
    pub(crate) fn id_for(&self, kind: ddo_model::enums::CostLineKind) -> Option<i64> {
        (self.kind == kind).then_some(self.id)
    }
}

pub(crate) struct CostLineNames<'a> {
    pub(crate) ingredient: Option<&'a str>,
    pub(crate) item: Option<&'a str>,
    pub(crate) item_list: Option<&'a str>,
    pub(crate) item_rule: Option<&'a str>,
    pub(crate) variant: Option<&'a str>,
}

impl CostLineNames<'_> {
    fn name(&self, kind: ddo_model::enums::CostLineKind) -> Option<&str> {
        use ddo_model::enums::CostLineKind;
        match kind {
            CostLineKind::Ingredient | CostLineKind::VendorCurrency => self.ingredient,
            CostLineKind::Item => self.item,
            CostLineKind::ItemList => self.item_list,
            CostLineKind::ItemRule => self.item_rule,
        }
    }
}

pub(crate) fn cost_reference(
    db: &Connection,
    names: CostLineNames<'_>,
    includes_currency: bool,
) -> Result<CostReference> {
    use ddo_model::enums::CostLineKind;
    let declared =
        CostLineKind::crafting_kinds().filter_map(|kind| names.name(kind).map(|name| (kind, name))).collect::<Vec<_>>();
    ensure!(declared.len() == 1, "a cost row must name exactly one ingredient, item, item_list or item_rule");
    let (declared_kind, name) = declared[0];
    let key = declared_kind.file_key();
    let variant = names.variant;
    ensure!(
        matches!(declared_kind, CostLineKind::Ingredient | CostLineKind::Item) || variant.is_none(),
        "{key} {name:?} does not take a variant"
    );
    let kinds = CostLineKind::ALL
        .iter()
        .copied()
        .filter(|kind| (includes_currency || *kind != CostLineKind::VendorCurrency) && kind.file_key() == key);
    let mut matches = Vec::new();
    for kind in kinds {
        let table = kind.table_name();
        if matches!(kind, CostLineKind::Ingredient | CostLineKind::Item) {
            matches.extend(
                qualified_reference_matches(db, table, name, variant)?
                    .into_iter()
                    .map(|(id, variant)| (CostReference { kind, id }, variant)),
            );
        } else if variant.is_none() {
            let mut query = db.prepare_cached(&format!("SELECT id FROM {table} WHERE name=?1"))?;
            let ids = query.query_map([name], |row| row.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
            matches.extend(ids.into_iter().map(|id| (CostReference { kind, id }, None)));
        }
    }
    ensure!(
        matches.len() == 1,
        "cost {key} {name:?} matched {} rows: {:?}; specify its variant when ambiguous",
        matches.len(),
        matches.iter().map(|(reference, variant)| (reference.kind.table_name(), variant)).collect::<Vec<_>>()
    );
    Ok(matches.remove(0).0)
}

pub(crate) fn recipe_set_option_id(
    db: &Connection,
    recipe_group_id: Option<i64>,
    set: &str,
    variant: Option<&str>,
    name: &str,
) -> Result<i64> {
    recipe_set_option_id_if_set_exists(db, recipe_group_id, set, variant, name)?
        .with_context(|| format!("socket option set {set:?} matched 0 rows on its recipe group socket"))
}

pub(crate) fn recipe_set_option_id_if_set_exists(
    db: &Connection,
    recipe_group_id: Option<i64>,
    set: &str,
    variant: Option<&str>,
    name: &str,
) -> Result<Option<i64>> {
    let label: Option<String> = db
        .query_row(
            "SELECT l.label FROM crafting_recipe_groups recipe_group JOIN augment_slot_types l ON l.id=recipe_group.slot_id WHERE recipe_group.id=?1",
            [recipe_group_id],
            |row| row.get(0),
        )
        .optional()?;
    ensure!(label.is_some(), "recipe set option {name:?} in {set:?} requires a socketed recipe group");
    let Some(set_id) = optional_socket_option_set_id(db, label.as_deref().unwrap(), set, variant)? else {
        return Ok(None);
    };
    let mut query = db.prepare_cached("SELECT id FROM socket_options WHERE set_id=?1 AND name=?2")?;
    let matches =
        query.query_map(params![set_id, name], |row| row.get::<_, i64>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    ensure!(
        matches.len() == 1,
        "recipe set option {name:?} in {set:?} matched {} rows on its recipe group socket: {:?}",
        matches.len(),
        variant
    );
    Ok(Some(matches[0]))
}
