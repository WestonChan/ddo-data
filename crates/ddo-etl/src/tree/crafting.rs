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

fn optional_matching_option_set<Set>(
    label: &str,
    name: &str,
    variant: Option<&str>,
    sets_by_variant: impl IntoIterator<Item = (Option<String>, Set)>,
) -> std::result::Result<Option<Set>, String> {
    let mut matches = sets_by_variant
        .into_iter()
        .filter(|(set_variant, _)| variant.is_none() || set_variant.as_deref() == variant)
        .collect::<Vec<_>>();
    prefer_unqualified(&mut matches, variant, |(set_variant, _)| set_variant.as_deref());
    if matches.len() > 1 {
        return Err(format!(
            "socket option set {name:?} on {label:?} matched {} rows: {:?}; specify set_variant when ambiguous",
            matches.len(),
            matches.iter().map(|(set_variant, _)| set_variant).collect::<Vec<_>>()
        ));
    }
    Ok(matches.pop().map(|(_, set)| set))
}

pub(super) fn matching_option_set<Set>(
    label: &str,
    name: &str,
    variant: Option<&str>,
    sets_by_variant: impl IntoIterator<Item = (Option<String>, Set)>,
) -> std::result::Result<Set, String> {
    optional_matching_option_set(label, name, variant, sets_by_variant)?.ok_or_else(|| {
        let variant = variant.map(|variant| format!(" with set_variant {variant:?}")).unwrap_or_default();
        format!("socket option set {name:?} on {label:?}{variant} matched 0 rows")
    })
}

fn option_set_ids_by_variant(db: &Connection, label: &str, name: &str) -> Result<Vec<(Option<String>, i64)>> {
    let mut query = db.prepare_cached("SELECT s.variant,s.id FROM socket_option_sets s JOIN augment_slot_types l ON l.id=s.slot_id WHERE l.label=?1 AND s.name=?2")?;
    let sets =
        query.query_map([label, name], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(sets)
}

pub(crate) fn socket_option_set_id(db: &Connection, label: &str, name: &str, variant: Option<&str>) -> Result<i64> {
    matching_option_set(label, name, variant, option_set_ids_by_variant(db, label, name)?).map_err(anyhow::Error::msg)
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
    let label = label.as_deref().unwrap();
    let sets_by_variant = option_set_ids_by_variant(db, label, set)?;
    let Some(set_id) =
        optional_matching_option_set(label, set, variant, sets_by_variant).map_err(anyhow::Error::msg)?
    else {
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

pub(crate) struct SocketOptionIds {
    pub(crate) item_id: i64,
    pub(crate) sort_order: i64,
    pub(crate) slot_id: i64,
    pub(crate) option_set_id: Option<i64>,
    pub(crate) option_id: Option<i64>,
}

pub(crate) struct OfferedOption<Ids> {
    pub(super) position: i64,
    pub(super) has_set: bool,
    pub(super) name: Option<String>,
    pub(super) ids: Ids,
}

pub(crate) struct ItemSocketChoices<Ids> {
    offers: std::collections::BTreeMap<String, std::collections::BTreeMap<String, Vec<OfferedOption<Ids>>>>,
}

impl<Ids> Default for ItemSocketChoices<Ids> {
    fn default() -> Self {
        Self { offers: std::collections::BTreeMap::new() }
    }
}

impl ItemSocketChoices<SocketOptionIds> {
    pub(crate) fn from_database(db: &Connection) -> Result<Self> {
        let mut choices = Self::default();
        let mut query = db.prepare("SELECT name FROM items")?;
        for name in query.query_map([], |row| row.get::<_, String>(0))? {
            choices.add_item(&name?);
        }
        let mut query = db.prepare(
            "SELECT item.name,slot.label,socket.item_id,socket.sort_order,socket.slot_id,socket.option_set_id,choice.id,choice.name
             FROM item_augment_slots socket JOIN items item ON item.id=socket.item_id
             JOIN augment_slot_types slot ON slot.id=socket.slot_id
             LEFT JOIN socket_options choice ON choice.set_id=socket.option_set_id
             ORDER BY socket.item_id,socket.sort_order,choice.name",
        )?;
        for row in query.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                SocketOptionIds {
                    item_id: row.get(2)?,
                    sort_order: row.get(3)?,
                    slot_id: row.get(4)?,
                    option_set_id: row.get(5)?,
                    option_id: row.get(6)?,
                },
                row.get::<_, Option<String>>(7)?,
            ))
        })? {
            let (item, label, ids, name) = row?;
            let offered = OfferedOption { position: ids.sort_order, has_set: ids.option_set_id.is_some(), name, ids };
            choices.add_option(&item, &label, offered);
        }
        Ok(choices)
    }
}

impl ItemSocketChoices<SocketOptionIds> {
    pub(crate) fn choice_on_set(
        &self,
        item: &str,
        label: &str,
        option: &str,
        option_set_id: i64,
    ) -> std::result::Result<&SocketOptionIds, String> {
        let offered = self.offered_option(item, label, Some(option))?;
        let shares_label = self.offers[item][label].iter().any(|other| other.position != offered.position);
        if shares_label && offered.ids.option_set_id != Some(option_set_id) {
            return Err(format!(
                "option {option:?} belongs to a different socket, [[socket]] {}",
                offered.position + 1
            ));
        }
        Ok(&offered.ids)
    }
}

impl<Ids> ItemSocketChoices<Ids> {
    pub(super) fn add_item(&mut self, item: &str) {
        self.offers.entry(item.into()).or_default();
    }

    pub(super) fn add_option(&mut self, item: &str, label: &str, offered: OfferedOption<Ids>) {
        self.offers.entry(item.into()).or_default().entry(label.into()).or_default().push(offered);
    }

    pub(super) fn has_item(&self, item: &str) -> bool {
        self.offers.contains_key(item)
    }

    pub(crate) fn offered_options(&self, item: &str, label: &str) -> String {
        let names = self
            .offers
            .get(item)
            .and_then(|sockets| sockets.get(label))
            .into_iter()
            .flatten()
            .filter_map(|offered| offered.name.as_ref())
            .map(|name| format!("{name:?}"))
            .collect::<std::collections::BTreeSet<_>>();
        if names.is_empty() {
            "no options".into()
        } else {
            names.into_iter().collect::<Vec<_>>().join(", ")
        }
    }

    pub(crate) fn choice(&self, item: &str, label: &str, option: Option<&str>) -> std::result::Result<&Ids, String> {
        self.offered_option(item, label, option).map(|offered| &offered.ids)
    }

    pub(crate) fn choice_on_socket(
        &self,
        item: &str,
        label: &str,
        option: &str,
        position: i64,
    ) -> std::result::Result<&Ids, String> {
        let offered = self.offered_option(item, label, Some(option))?;
        if offered.position != position {
            return Err(format!(
                "option {option:?} belongs to a different socket, [[socket]] {}",
                offered.position + 1
            ));
        }
        Ok(&offered.ids)
    }

    fn offered_option(
        &self,
        item: &str,
        label: &str,
        option: Option<&str>,
    ) -> std::result::Result<&OfferedOption<Ids>, String> {
        let sockets = self.offers.get(item).ok_or_else(|| format!("no such item {item:?}"))?;
        let offered = sockets
            .get(label)
            .ok_or_else(|| format!("item {item:?} has no such socket {label:?}; offers no options on this socket"))?;
        let offers = self.offered_options(item, label);
        let matching = offered
            .iter()
            .filter(|offered| offered.name.as_deref() == option && (option.is_some() || !offered.has_set))
            .collect::<Vec<_>>();
        match (matching.as_slice(), option) {
            ([only], _) => Ok(only),
            ([], None) => Err(format!("item {item:?} socket {label:?} requires an option; offers: {offers}")),
            ([], Some(name)) => Err(format!("item {item:?} socket {label:?} has no option {name:?}; offers: {offers}")),
            (several, Some(name)) => Err(format!(
                "item {item:?} socket {label:?} has option {name:?} {} times; offers: {offers}",
                several.len()
            )),
            (several, None) => {
                Err(format!("item {item:?} has {} sockets {label:?} and no options to tell them apart", several.len()))
            }
        }
    }
}

pub(crate) fn named_option(option: Option<&str>) -> String {
    option.map_or_else(|| "no option".into(), |name| format!("option {name:?}"))
}

#[derive(Default)]
pub(crate) struct RecipeUpgradeWriter {
    sockets: std::collections::BTreeSet<(i64, i64, i64)>,
}

impl RecipeUpgradeWriter {
    pub(crate) fn insert_upgrade(
        &mut self,
        db: &Connection,
        recipe_id: i64,
        recipe_group_id: i64,
        socket: &SocketOptionIds,
        upgrade: &super::kinds::crafting_system::CraftingSystemRecipeUpgrade,
    ) -> Result<()> {
        let is_new_socket = self.sockets.insert((recipe_id, socket.item_id, socket.sort_order));
        if is_new_socket || socket.option_id.is_none() {
            upgrade.insert(db, recipe_id, recipe_group_id, socket.slot_id, socket.item_id, socket.sort_order)?;
        }
        if let (Some(set_id), Some(option_id)) = (socket.option_set_id, socket.option_id) {
            super::kinds::crafting_system::CraftingRecipeUpgradeOption {
                name: upgrade.option.clone().context("upgrade option has no name")?,
            }
            .insert(db, recipe_id, socket.item_id, socket.sort_order, set_id, option_id)?;
        }
        Ok(())
    }
}

pub(crate) fn insert_placed_option_no_recipe_reason(
    db: &Connection,
    socket: &SocketOptionIds,
    reason: &super::kinds::item::ItemOptionNoRecipeReason,
) -> Result<()> {
    reason.insert(
        db,
        socket.item_id,
        socket.sort_order,
        socket.option_set_id.context("reason requires a set")?,
        socket.option_id.context("reason requires an option")?,
    )?;
    Ok(())
}

pub(crate) fn recipe_upgrades(
    db: &Connection,
) -> Result<Vec<(i64, super::kinds::crafting_system::CraftingSystemRecipeUpgrade)>> {
    use super::kinds::crafting_system::{CraftingRecipeUpgradeOption, CraftingSystemRecipeUpgrade};
    let mut upgrades_by_socket = std::collections::BTreeMap::new();
    let mut query =
        db.prepare(&format!("SELECT {} FROM crafting_recipe_upgrades", CraftingSystemRecipeUpgrade::select_columns()))?;
    for row in query.query_map([], |row| {
        Ok((
            (row.get::<_, i64>("recipe_id")?, row.get::<_, i64>("item_id")?, row.get::<_, i64>("sort_order")?),
            CraftingSystemRecipeUpgrade::from_row(row)?,
        ))
    })? {
        let (key, upgrade) = row?;
        upgrades_by_socket.insert(key, (upgrade, Vec::new()));
    }
    let mut query = db.prepare(&format!(
        "SELECT {} FROM crafting_recipe_upgrade_options",
        CraftingRecipeUpgradeOption::select_columns()
    ))?;
    for row in query.query_map([], |row| {
        Ok((
            (row.get::<_, i64>("recipe_id")?, row.get::<_, i64>("item_id")?, row.get::<_, i64>("sort_order")?),
            CraftingRecipeUpgradeOption::from_row(row)?,
        ))
    })? {
        let (key, option) = row?;
        upgrades_by_socket.get_mut(&key).context("upgrade option has no upgrade")?.1.push(option.name);
    }
    let mut upgrades = Vec::new();
    for ((recipe, _, _), (upgrade, options)) in upgrades_by_socket {
        if options.is_empty() {
            upgrades.push((recipe, upgrade));
        } else {
            for name in options {
                upgrades.push((recipe, CraftingSystemRecipeUpgrade { item: upgrade.item.clone(), option: Some(name) }));
            }
        }
    }
    upgrades.sort_by(|(left_recipe, left), (right_recipe, right)| {
        (left_recipe, &left.item, &left.option).cmp(&(right_recipe, &right.item, &right.option))
    });
    Ok(upgrades)
}

pub(crate) struct NamedOptionReason {
    pub(crate) item_id: i64,
    pub(crate) item: String,
    pub(crate) label: String,
    pub(crate) option_set_id: i64,
    pub(crate) reason: super::kinds::item::ItemOptionNoRecipeReason,
}

pub(crate) fn item_option_no_recipe_reasons(db: &Connection) -> Result<Vec<NamedOptionReason>> {
    use super::kinds::item::ItemOptionNoRecipeReason;
    let mut query = db.prepare(&format!("SELECT {},(SELECT name FROM items WHERE id=item_id) AS item_name,(SELECT slot.label FROM item_augment_slots socket JOIN augment_slot_types slot ON slot.id=socket.slot_id WHERE socket.item_id=item_option_no_recipe_reasons.item_id AND socket.sort_order=item_option_no_recipe_reasons.sort_order) AS slot_label FROM item_option_no_recipe_reasons ORDER BY item_id,sort_order,(SELECT name FROM socket_options WHERE id=option_id)",ItemOptionNoRecipeReason::select_columns()))?;
    let rows = query
        .query_map([], |row| {
            Ok(NamedOptionReason {
                item_id: row.get("item_id")?,
                item: row.get("item_name")?,
                label: row.get("slot_label")?,
                option_set_id: row.get("option_set_id")?,
                reason: ItemOptionNoRecipeReason::from_row(row)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::matching_option_set;

    #[test]
    fn a_socket_names_the_stated_variant_then_the_plain_set_then_the_only_one() {
        let chosen = |variants: &[Option<&'static str>], stated| {
            let sets = variants.iter().map(|variant| (variant.map(String::from), variant.unwrap_or("plain")));
            matching_option_set("label", "Choices", stated, sets)
        };
        assert_eq!(chosen(&[None, Some("2")], Some("2")), Ok("2"));
        assert_eq!(chosen(&[Some("2"), None], None), Ok("plain"));
        assert_eq!(chosen(&[Some("2")], None), Ok("2"));
        assert!(chosen(&[Some("2"), Some("3")], None)
            .unwrap_err()
            .contains("matched 2 rows: [Some(\"2\"), Some(\"3\")]"));
        assert!(chosen(&[None], Some("2")).unwrap_err().contains("with set_variant \"2\" matched 0 rows"));
        assert!(chosen(&[], None).unwrap_err().contains("matched 0 rows"));
    }
}
