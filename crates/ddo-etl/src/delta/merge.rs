use super::compute::{snapshot_delta, DatabaseSnapshot, RowAddress};
use super::table_merges::position_column;
use super::{table_merge, ArrayKey, RowFields, TableMerge, TABLE_MERGES};
use crate::problems::{record_problem, reject_problems};
use anyhow::{ensure, Context, Result};
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection};
use std::collections::{BTreeMap, BTreeSet};

const MISSING_REFERENCES: &str = "references the merge cannot resolve";

#[derive(Debug, Default)]
pub struct MergeOutcome {
    pub applied: BTreeMap<String, AppliedCounts>,
    pub conflicts: Vec<Conflict>,
    pub declined_removals: Vec<DeclinedRemoval>,
    pub absent_in_ours: Vec<AbsentChange>,
    pub kept_corrections: Vec<String>,
    pub inserted: Vec<(String, i64)>,
    pub deleted: Vec<DeletedEntity>,
    pub unplaced_socket_links: Vec<UnplacedSocketLink>,
}

#[derive(Debug)]
pub struct UnplacedSocketLink {
    pub owner_table: &'static str,
    pub owner_id: i64,
    pub detail: String,
}

#[derive(Debug, Default)]
pub struct AppliedCounts {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub arrays_replaced: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConflictSubject {
    Column(String),
    Array(&'static str),
}

#[derive(Debug)]
pub struct Conflict {
    pub table: String,
    pub identity: String,
    pub ours_id: i64,
    pub subject: ConflictSubject,
    pub previous: String,
    pub new: String,
    pub ours: String,
}

#[derive(Debug)]
pub struct DeclinedRemoval {
    pub table: String,
    pub identity: String,
    pub ours_id: i64,
    pub reason: RemovalDeclineReason,
    pub position_renumbered: bool,
}

#[derive(Debug)]
pub struct DeletedEntity {
    pub table: String,
    pub identity: String,
    pub ours_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemovalDeclineReason {
    Annotated,
    EditedByUs,
    ReferencedBy(String),
    OwnerKept(String),
}

#[derive(Debug)]
pub struct AbsentChange {
    pub table: String,
    pub identity: String,
    pub subject: ConflictSubject,
    pub previous: String,
    pub new: String,
}

#[derive(Default)]
struct MergeEdits {
    columns: BTreeMap<RowAddress, BTreeMap<String, RowAddress>>,
    inserted: BTreeSet<RowAddress>,
    deleted: BTreeSet<RowAddress>,
    removals: BTreeMap<String, RowAddress>,
    current_positions: BTreeMap<RowAddress, i64>,
    incoming_positions: BTreeMap<RowAddress, i64>,
    outcome: MergeOutcome,
}

struct NamedRecipeUpgrade {
    recipe_identity: String,
    recipe_name: String,
    slot_label: String,
    system_id: i64,
    upgrade: crate::tree::CraftingSystemRecipeUpgrade,
}

struct DetachedSocketLinks {
    upgrades: Vec<NamedRecipeUpgrade>,
    reasons: Vec<crate::tree::NamedOptionReason>,
}

struct UpgradeRecipe {
    id: i64,
    system_id: i64,
    sort_order: i64,
    recipe_group_id: Option<i64>,
    slot_label: Option<String>,
}

impl DetachedSocketLinks {
    fn from_database(db: &Connection, identities: &mut super::IdentityIndex) -> Result<Self> {
        let mut query = db.prepare("SELECT recipe.id,recipe.option,recipe.system_id,slot.label FROM crafting_recipes recipe LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id LEFT JOIN augment_slot_types slot ON slot.id=recipe_group.slot_id")?;
        let recipes = query
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    (row.get::<_, String>(1)?, row.get::<_, i64>(2)?, row.get::<_, Option<String>>(3)?),
                ))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        let mut upgrades = Vec::new();
        for (recipe_id, upgrade) in crate::tree::recipe_upgrades(db)? {
            let (recipe_name, system_id, slot_label) = recipes.get(&recipe_id).context("upgrade has no recipe")?;
            upgrades.push(NamedRecipeUpgrade {
                recipe_identity: identities.identity("crafting_recipes", recipe_id)?,
                recipe_name: recipe_name.clone(),
                slot_label: slot_label.clone().context("upgrade recipe has no slot")?,
                system_id: *system_id,
                upgrade,
            });
        }
        Ok(Self { upgrades, reasons: crate::tree::item_option_no_recipe_reasons(db)? })
    }

    fn place(self, db: &Connection) -> Result<Vec<UnplacedSocketLink>> {
        let mut identities = super::IdentityIndex::from_db(db)?;
        let choices = crate::tree::ItemSocketChoices::from_database(db)?;
        let mut recipes_by_identity = BTreeMap::new();
        let mut query = db.prepare("SELECT recipe.id,recipe.system_id,recipe.sort_order,recipe.recipe_group_id,slot.label FROM crafting_recipes recipe LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.id=recipe.recipe_group_id LEFT JOIN augment_slot_types slot ON slot.id=recipe_group.slot_id")?;
        for row in query.query_map([], |row| {
            Ok(UpgradeRecipe {
                id: row.get(0)?,
                system_id: row.get(1)?,
                sort_order: row.get(2)?,
                recipe_group_id: row.get(3)?,
                slot_label: row.get(4)?,
            })
        })? {
            let recipe = row?;
            recipes_by_identity.insert(identities.identity("crafting_recipes", recipe.id)?, recipe);
        }
        let mut refused = Vec::new();
        let mut placed_upgrades = Vec::new();
        for named_upgrade in self.upgrades {
            let recipe = recipes_by_identity.get(&named_upgrade.recipe_identity);
            let placement = match recipe.and_then(|recipe| recipe.slot_label.as_deref()) {
                Some(label) => {
                    choices.choice(&named_upgrade.upgrade.item, label, named_upgrade.upgrade.option.as_deref())
                }
                None => Err(format!(
                    "no such socketed recipe {:?}; item offers: {}",
                    named_upgrade.recipe_name,
                    choices.offered_options(&named_upgrade.upgrade.item, &named_upgrade.slot_label)
                )),
            };
            match placement {
                Ok(socket) => placed_upgrades.push((
                    recipe.context("placed upgrade has no recipe")?,
                    socket,
                    named_upgrade.upgrade,
                )),
                Err(reason) => refused.push(UnplacedSocketLink {
                    owner_table: "crafting_systems",
                    owner_id: named_upgrade.system_id,
                    detail: format!(
                        "recipe {:?}; item {:?}; {}: {reason}",
                        named_upgrade.recipe_name,
                        named_upgrade.upgrade.item,
                        crate::tree::named_option(named_upgrade.upgrade.option.as_deref())
                    ),
                }),
            }
        }
        placed_upgrades.sort_by(|(left_recipe, _, left), (right_recipe, _, right)| {
            (left_recipe.system_id, left_recipe.sort_order, &left.item, &left.option).cmp(&(
                right_recipe.system_id,
                right_recipe.sort_order,
                &right.item,
                &right.option,
            ))
        });
        let mut writer = crate::tree::RecipeUpgradeWriter::default();
        for (recipe, socket, upgrade) in placed_upgrades {
            writer.insert_upgrade(
                db,
                recipe.id,
                recipe.recipe_group_id.context("placed upgrade has no group")?,
                socket,
                &upgrade,
            )?;
        }
        let mut placed_reasons = Vec::new();
        for named_reason in self.reasons {
            match choices.choice_on_set(
                &named_reason.item,
                &named_reason.label,
                &named_reason.reason.option,
                named_reason.option_set_id,
            ) {
                Ok(socket) => placed_reasons.push((socket, named_reason.reason)),
                Err(reason) => refused.push(UnplacedSocketLink {
                    owner_table: "items",
                    owner_id: named_reason.item_id,
                    detail: format!(
                        "item {:?}; socket {:?}; option {:?}; no_recipe_reason {:?}: {reason}",
                        named_reason.item,
                        named_reason.label,
                        named_reason.reason.option,
                        named_reason.reason.no_recipe_reason
                    ),
                }),
            }
        }
        placed_reasons.sort_by(|(left_socket, left), (right_socket, right)| {
            (left_socket.item_id, left_socket.sort_order, &left.option).cmp(&(
                right_socket.item_id,
                right_socket.sort_order,
                &right.option,
            ))
        });
        for (socket, reason) in placed_reasons {
            crate::tree::insert_placed_option_no_recipe_reason(db, socket, &reason)?;
        }
        Ok(refused)
    }
}

pub(crate) fn clear_rederived_tables(db: &Connection) -> Result<()> {
    for (table, rule) in TABLE_MERGES {
        if matches!(rule, TableMerge::Rederived) {
            db.execute(&format!("DELETE FROM \"{table}\""), [])?;
        }
    }
    Ok(())
}

pub fn merge_delta_into(
    ours: &mut Connection,
    previous: &Connection,
    new: &Connection,
    annotated: &BTreeSet<(String, i64)>,
) -> Result<MergeOutcome> {
    merge_delta_keeping_item_sockets(ours, previous, new, annotated, &BTreeSet::new())
}

pub(crate) fn merge_delta_keeping_item_sockets(
    ours: &mut Connection,
    previous: &Connection,
    new: &Connection,
    annotated: &BTreeSet<(String, i64)>,
    retained_item_sockets: &BTreeSet<String>,
) -> Result<MergeOutcome> {
    ensure!(ours.is_autocommit(), "merge requires a connection outside a transaction");
    let mut previous = DatabaseSnapshot::without_socket_links(previous)?;
    let mut new = DatabaseSnapshot::without_socket_links(new)?;
    let mut current = DatabaseSnapshot::without_socket_links(ours)?;
    let upstream_delta = snapshot_delta(&mut previous, &mut new)?;
    let local_delta = snapshot_delta(&mut previous, &mut current)?;
    let mut edits = MergeEdits::default();
    let mut changes_by_table = upstream_delta.entities;
    changes_by_table.insert(crate::tree::AppliedCorrection::TABLE.into(), upstream_delta.correction_notes);
    for (table, changes) in changes_by_table {
        for identity in changes.removed {
            if table == crate::tree::AppliedCorrection::TABLE {
                if entity_row(&current, &table, &identity).is_some() {
                    edits.outcome.kept_corrections.push(identity);
                }
            } else if let Some(address) = entity_row(&current, &table, &identity) {
                edits.removals.insert(identity, address.clone());
            }
        }
        for identity in changes.added {
            let incoming = entity_row(&new, &table, &identity).unwrap().clone();
            if let Some(address) = entity_row(&current, &table, &identity).cloned() {
                for (column, incoming_value) in new.normalized_fields(&incoming)? {
                    if is_group_position(&new, &incoming, &column)? {
                        continue;
                    }
                    let local_value = current.normalized_fields(&address)?[&column].clone();
                    if local_value != incoming_value {
                        edits.outcome.conflicts.push(Conflict {
                            table: table.clone(),
                            identity: identity.clone(),
                            ours_id: current.id(&address)?,
                            subject: ConflictSubject::Column(column.clone()),
                            previous: "absent".into(),
                            new: new.report_cell(&incoming, &column)?.to_string(),
                            ours: current.report_cell(&address, &column)?.to_string(),
                        });
                    }
                }
            } else {
                edits.inserted.insert(incoming);
                edits.outcome.applied.entry(table.clone()).or_default().added += 1;
            }
        }
        for change in changes.changed {
            let incoming = entity_row(&new, &table, &change.identity).unwrap().clone();
            if is_group_position(&new, &incoming, &change.column)? {
                continue;
            }
            let Some(address) = entity_row(&current, &table, &change.identity).cloned() else {
                edits.outcome.absent_in_ours.push(AbsentChange {
                    table: table.clone(),
                    identity: change.identity,
                    subject: ConflictSubject::Column(change.column),
                    previous: change.previous,
                    new: change.new,
                });
                continue;
            };
            if table == crate::tree::AppliedCorrection::TABLE {
                let fields = current.fields(&address);
                if fields.get("kind") == Some(&SqlValue::Text("item_socket".into()))
                    && fields.get("field") == Some(&SqlValue::Text("label".into()))
                    && matches!(fields.get("name"), Some(SqlValue::Text(name)) if retained_item_sockets.contains(name))
                {
                    continue;
                }
            }
            let local_value = current.normalized_fields(&address)?[&change.column].clone();
            if local_value == change.new {
                continue;
            }
            if local_value == change.previous {
                let incoming = entity_row(&new, &table, &change.identity).unwrap().clone();
                edits.columns.entry(address).or_default().insert(change.column, incoming);
                edits.outcome.applied.entry(table.clone()).or_default().changed += 1;
            } else {
                edits.outcome.conflicts.push(Conflict {
                    table: table.clone(),
                    identity: change.identity.clone(),
                    ours_id: current.id(&address)?,
                    subject: ConflictSubject::Column(change.column.clone()),
                    previous: previous
                        .report_cell(&entity_row(&previous, &table, &change.identity).unwrap().clone(), &change.column)?
                        .to_string(),
                    new: new
                        .report_cell(&entity_row(&new, &table, &change.identity).unwrap().clone(), &change.column)?
                        .to_string(),
                    ours: current.report_cell(&address, &change.column)?.to_string(),
                });
            }
        }
    }
    let keys: BTreeSet<_> =
        previous.array_rows.keys().chain(new.array_rows.keys()).chain(current.array_rows.keys()).cloned().collect();
    for key in keys {
        let before = previous.normalized_array(&key)?;
        let incoming = new.normalized_array(&key)?;
        let local = current.normalized_array(&key)?;
        let table = array_table(&key).to_string();
        let local_owner = entity_row(&current, &table, &key.owner).cloned();
        let retained_socket_array = table == "items"
            && key.array == "socket"
            && local_owner.as_ref().is_some_and(|address| {
                matches!(current.fields(address).get("name"), Some(SqlValue::Text(name)) if retained_item_sockets.contains(name))
            });
        if key.owner != "dataset" && entity_row(&new, &table, &key.owner).is_none() {
            continue;
        }
        let added_owner = key.owner != "dataset"
            && entity_row(&previous, &table, &key.owner).is_none()
            && entity_row(&new, &table, &key.owner).is_some();
        if edits.removals.contains_key(&key.owner) || (before == incoming && !added_owner && !retained_socket_array) {
            continue;
        }
        if key.array == "source" {
            let column = if table == "items" { "drop_location" } else { "description" };
            let owner = match local_owner.as_ref() {
                Some(row) if !edits.columns.get(row).is_some_and(|changes| changes.contains_key(column)) => {
                    current.fields(row)
                }
                _ => new.fields(entity_row(&new, &table, &key.owner).unwrap()),
            };
            let text = match owner.get(column) {
                Some(SqlValue::Text(description)) if table == "augments" => {
                    crate::map::drop_location::drop_text_in_description(description).unwrap_or_default()
                }
                Some(SqlValue::Text(text)) => text.clone(),
                _ => String::new(),
            };
            let offers =
                current.array_rows.get(&key).into_iter().flatten().filter(|row| row.table == "vendor_offers").count();
            if crate::map::hand_in::single_hand_in(&text, offers).is_err() {
                continue;
            }
        }
        let inserted_owner =
            entity_row(&new, &table, &key.owner).is_some_and(|address| edits.inserted.contains(address));
        if key.owner != "dataset" && local_owner.is_none() && !inserted_owner {
            edits.outcome.absent_in_ours.push(AbsentChange {
                table,
                identity: key.owner,
                subject: ConflictSubject::Array(key.array),
                previous: array_text(&before),
                new: array_text(&incoming),
            });
        } else if local == incoming {
            continue;
        } else if !retained_socket_array
            && (inserted_owner || (!added_owner && local == before) || key.owner == "dataset" && local == before)
        {
            edits.deleted.extend(current.array_rows.get(&key).into_iter().flatten().cloned());
            edits.inserted.extend(new.array_rows.get(&key).into_iter().flatten().cloned());
            if !inserted_owner {
                edits.outcome.applied.entry(table).or_default().arrays_replaced += 1;
            }
        } else {
            let differing = (0..before.len().max(incoming.len()).max(local.len()))
                .filter(|index| before.get(*index) != incoming.get(*index) || before.get(*index) != local.get(*index))
                .collect();
            let previous_text = previous.report_array(&key, &differing)?;
            let new_text = new.report_array(&key, &differing)?;
            let ours_text = current.report_array(&key, &differing)?;
            edits.outcome.conflicts.push(Conflict {
                table,
                identity: key.owner,
                ours_id: local_owner.as_ref().map(|address| current.id(address)).transpose()?.unwrap_or(0),
                subject: ConflictSubject::Array(key.array),
                previous: if added_owner { "absent".into() } else { previous_text },
                new: new_text,
                ours: ours_text,
            });
        }
    }
    let mut edited_entities: BTreeSet<_> = local_delta.arrays.keys().map(|key| key.owner.clone()).collect();
    for (table, changes) in &local_delta.entities {
        for change in &changes.changed {
            let address = entity_row(&current, table, &change.identity).unwrap();
            if !is_group_position(&current, address, &change.column)? {
                edited_entities.insert(change.identity.clone());
            }
        }
    }
    let linked_items = {
        let mut query = ours.prepare(
            "SELECT upgrade.item_id,'recipe ' || recipe.option FROM crafting_recipe_upgrades upgrade
             JOIN crafting_recipes recipe ON recipe.id=upgrade.recipe_id
             UNION ALL SELECT item_id,'no recipe reason: ' || no_recipe_reason FROM item_option_no_recipe_reasons",
        )?;
        let references =
            query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        references
    };
    decline_removals(&mut edits, &mut current, &mut new, annotated, &edited_entities, &linked_items)?;
    assign_merged_positions(&mut edits, &mut previous, &mut current, &mut new)?;
    let foreign_keys: bool = ours.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
    ours.pragma_update(None, "foreign_keys", false)?;
    let applied = (|| -> Result<MergeOutcome> {
        let transaction = ours.transaction()?;
        let socket_links = DetachedSocketLinks::from_database(&transaction, &mut current.index)?;
        for (table, rule) in TABLE_MERGES {
            if matches!(rule, TableMerge::SocketLink { .. }) {
                transaction.execute(&format!("DELETE FROM \"{table}\""), [])?;
            }
        }
        clear_rederived_tables(&transaction)?;
        apply_edits(&transaction, &mut edits, &mut current, &mut new)?;
        crate::build::remove_low_level_rune_arm_extra_slots(&transaction, &BTreeMap::new())?;
        edits.outcome.unplaced_socket_links = socket_links.place(&transaction)?;
        let violations = transaction
            .prepare("PRAGMA foreign_key_check")?
            .query_map([], |row| {
                Ok(format!(
                    "merge foreign key check failed: {} row {} references {}",
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        reject_problems(MISSING_REFERENCES, &violations)?;
        transaction.commit()?;
        Ok(edits.outcome)
    })();
    let restored = ours.pragma_update(None, "foreign_keys", foreign_keys);
    let outcome = applied?;
    restored?;
    Ok(outcome)
}

fn entity_row<'a>(snapshot: &'a DatabaseSnapshot, table: &str, identity: &str) -> Option<&'a RowAddress> {
    snapshot.entity_rows.get(table)?.get(identity)
}

fn is_group_position(snapshot: &DatabaseSnapshot, address: &RowAddress, column: &str) -> Result<bool> {
    let Some(TableMerge::Entity { owner_column: Some(owner), position_column: Some(position) }) =
        table_merge(&address.table)
    else {
        return Ok(false);
    };
    Ok(column == *position && snapshot.reference(address, owner)?.is_some())
}

fn array_table(key: &ArrayKey) -> &str {
    if key.owner == "dataset" {
        key.array
    } else {
        key.owner.split('/').next().unwrap()
    }
}

fn array_text(rows: &[String]) -> String {
    rows.join("\n")
}

fn removal_rows(
    edits: &MergeEdits,
    current: &DatabaseSnapshot,
    declined: &BTreeMap<String, RemovalDeclineReason>,
) -> BTreeSet<RowAddress> {
    let mut removed = edits.deleted.clone();
    for (identity, address) in &edits.removals {
        if !declined.contains_key(identity) {
            removed.insert(address.clone());
            for (key, rows) in &current.array_rows {
                if &key.owner == identity {
                    removed.extend(rows.iter().cloned());
                }
            }
        }
    }
    for identity in declined.keys() {
        if let Some(key) = current.array_keys.get(&edits.removals[identity]) {
            for row in current.array_rows.get(key).into_iter().flatten() {
                removed.remove(row);
            }
        }
    }
    removed
}

fn decline_removals(
    edits: &mut MergeEdits,
    current: &mut DatabaseSnapshot,
    new: &mut DatabaseSnapshot,
    annotated: &BTreeSet<(String, i64)>,
    edited_entities: &BTreeSet<String>,
    linked_items: &BTreeMap<i64, String>,
) -> Result<()> {
    let mut incoming_identities = BTreeSet::new();
    for ((table, id), address) in &new.rows_by_id {
        if new.array_keys.contains_key(address) {
            incoming_identities.insert(new.index.identity(table, *id)?);
        }
    }
    for ((table, id), address) in &current.rows_by_id {
        if edits.deleted.contains(address) && current.array_keys.contains_key(address) {
            let identity = current.index.identity(table, *id)?;
            if !incoming_identities.contains(&identity) {
                edits.removals.insert(identity, address.clone());
            }
        }
    }
    if edits.removals.is_empty() {
        return Ok(());
    }
    let mut declined = BTreeMap::new();
    let mut identities_by_address: BTreeMap<_, _> =
        edits.removals.iter().map(|(identity, address)| (address.clone(), identity.clone())).collect();
    for (key, rows) in &current.array_rows {
        if edits.removals.contains_key(&key.owner) {
            for address in rows {
                identities_by_address.insert(address.clone(), key.owner.clone());
            }
        }
    }
    for (identity, address) in &edits.removals {
        let id = current.id(address)?;
        if let Some(reference) = linked_items.get(&id).filter(|_| address.table == "items") {
            declined.insert(identity.clone(), RemovalDeclineReason::ReferencedBy(reference.clone()));
        } else if annotated.contains(&(address.table.clone(), current.id(address)?)) {
            declined.insert(identity.clone(), RemovalDeclineReason::Annotated);
        } else if edited_entities.contains(identity) {
            declined.insert(identity.clone(), RemovalDeclineReason::EditedByUs);
        }
    }
    loop {
        let previous_count = declined.len();
        for (identity, address) in &edits.removals {
            if declined.contains_key(identity) {
                continue;
            }
            if let Some(TableMerge::Entity { owner_column: Some(column), .. }) = table_merge(&address.table) {
                if let Some(owner) = current.reference(address, column)? {
                    if let Some(owner_identity) = identities_by_address.get(&owner) {
                        if declined.contains_key(owner_identity) {
                            declined.insert(identity.clone(), RemovalDeclineReason::OwnerKept(owner_identity.clone()));
                        }
                    }
                }
            }
        }
        let deleted = removal_rows(edits, current, &declined);
        for (table, contents) in &current.tables {
            if matches!(table_merge(table), Some(TableMerge::Rederived | TableMerge::DatasetVersion)) {
                continue;
            }
            for row_index in 0..contents.rows.len() {
                let address = RowAddress { table: table.clone(), row_index };
                if deleted.contains(&address) {
                    continue;
                }
                for column in &contents.columns {
                    if column == "id" {
                        continue;
                    }
                    if edits.columns.get(&address).is_some_and(|columns| columns.contains_key(column)) {
                        continue;
                    }
                    if let Some(target) = current.reference(&address, column)? {
                        if let Some(identity) = identities_by_address.get(&target) {
                            let referrer = if let Some(key) = current.array_keys.get(&address) {
                                let mut owner = address.clone();
                                let label = loop {
                                    let fields = current.fields(&owner);
                                    if let Some(SqlValue::Text(name)) =
                                        fields.get("option").or_else(|| fields.get("name"))
                                    {
                                        break Some(name.clone());
                                    }
                                    let owner_column = match table_merge(&owner.table) {
                                        Some(TableMerge::Array { owner_column, .. }) => Some(*owner_column),
                                        Some(TableMerge::ArrayOwnedByOneOf { owner_columns, .. }) => owner_columns
                                            .iter()
                                            .copied()
                                            .find(|column| matches!(fields.get(*column), Some(SqlValue::Integer(_)))),
                                        _ => None,
                                    };
                                    let Some(column) = owner_column else { break None };
                                    let Some(parent) = current.reference(&owner, column)? else { break None };
                                    owner = parent;
                                };
                                let target_identity = current.index.identity(&target.table, current.id(&target)?)?;
                                match label {
                                    Some(name) => format!("{} / {name} references {target_identity}", key.owner),
                                    _ => format!("{} / {} references {target_identity}", key.owner, key.array),
                                }
                            } else {
                                current.index.identity(table, current.id(&address)?)?
                            };
                            declined.entry(identity.clone()).or_insert(RemovalDeclineReason::ReferencedBy(referrer));
                        }
                    }
                }
            }
        }
        if previous_count == declined.len() {
            break;
        }
    }
    let kept_array_keys = declined
        .keys()
        .filter_map(|identity| current.array_keys.get(&edits.removals[identity]).cloned())
        .collect::<BTreeSet<_>>();
    for key in &kept_array_keys {
        edits.inserted.retain(|address| new.array_keys.get(address) != Some(key));
        if let Some(counts) = edits.outcome.applied.get_mut(array_table(key)) {
            counts.arrays_replaced = counts.arrays_replaced.saturating_sub(1);
        }
    }
    edits.deleted = removal_rows(edits, current, &declined);
    for (identity, address) in &edits.removals {
        if let Some(reason) = declined.remove(identity) {
            edits.outcome.declined_removals.push(DeclinedRemoval {
                table: address.table.clone(),
                identity: identity.clone(),
                ours_id: current.id(address)?,
                reason,
                position_renumbered: false,
            });
        } else if !current.array_keys.contains_key(address) {
            edits.outcome.applied.entry(address.table.clone()).or_default().removed += 1;
            edits.outcome.deleted.push(DeletedEntity {
                table: address.table.clone(),
                identity: identity.clone(),
                ours_id: current.id(address)?,
            });
        }
    }
    Ok(())
}

type OrderedEntitiesByOwner = BTreeMap<(String, String), Vec<(i64, String, RowAddress)>>;

fn ordered_entities(snapshot: &mut DatabaseSnapshot) -> Result<OrderedEntitiesByOwner> {
    let mut groups: OrderedEntitiesByOwner = BTreeMap::new();
    for (table, rows) in snapshot.entity_rows.clone() {
        let Some(TableMerge::Entity { owner_column: Some(owner_column), .. }) = table_merge(&table) else { continue };
        let Some(position_column) = position_column(&table) else { continue };
        for (identity, address) in rows {
            let Some(owner) = snapshot.reference(&address, owner_column)? else { continue };
            let owner_identity = snapshot.index.identity(&owner.table, snapshot.id(&owner)?)?;
            let SqlValue::Integer(position) = snapshot.fields(&address)[position_column] else {
                anyhow::bail!("{table} position is not an integer")
            };
            groups.entry((table.clone(), owner_identity)).or_default().push((position, identity, address));
        }
    }
    for rows in groups.values_mut() {
        rows.sort();
    }
    Ok(groups)
}

fn assign_merged_positions(
    edits: &mut MergeEdits,
    previous: &mut DatabaseSnapshot,
    current: &mut DatabaseSnapshot,
    new: &mut DatabaseSnapshot,
) -> Result<()> {
    let before = ordered_entities(previous)?;
    let incoming = ordered_entities(new)?;
    let local = ordered_entities(current)?;
    let keys = before.keys().chain(incoming.keys()).cloned().collect::<BTreeSet<_>>();
    for key in keys {
        let previous_rows = before.get(&key).cloned().unwrap_or_default();
        let incoming_rows = incoming.get(&key).cloned().unwrap_or_default();
        if previous_rows
            .iter()
            .map(|(position, identity, _)| (position, identity))
            .eq(incoming_rows.iter().map(|(position, identity, _)| (position, identity)))
        {
            continue;
        }
        let local_rows = local.get(&key).cloned().unwrap_or_default();
        let previous_identities = previous_rows.iter().map(|(_, identity, _)| identity.clone()).collect::<Vec<_>>();
        let incoming_identities = incoming_rows.iter().map(|(_, identity, _)| identity.clone()).collect::<Vec<_>>();
        let local_identities = local_rows.iter().map(|(_, identity, _)| identity.clone()).collect::<Vec<_>>();
        let common_order = |identities: &[String], other: &[String]| {
            identities.iter().filter(|identity| other.contains(identity)).cloned().collect::<Vec<_>>()
        };
        let ours_changed = common_order(&local_identities, &previous_identities)
            != common_order(&previous_identities, &local_identities);
        let his_changed = common_order(&incoming_identities, &previous_identities)
            != common_order(&previous_identities, &incoming_identities);
        if ours_changed
            && his_changed
            && common_order(&local_identities, &incoming_identities)
                != common_order(&incoming_identities, &local_identities)
        {
            let owner_table = key.1.split('/').next().unwrap();
            if let Some(owner) = entity_row(current, owner_table, &key.1) {
                edits.outcome.conflicts.push(Conflict {
                    table: owner_table.into(),
                    identity: key.1.clone(),
                    ours_id: current.id(owner)?,
                    subject: ConflictSubject::Array(position_column(&key.0).unwrap()),
                    previous: serde_json::to_string(&previous_identities)?,
                    new: serde_json::to_string(&incoming_identities)?,
                    ours: serde_json::to_string(&local_identities)?,
                });
            }
        }
        let incoming_by_identity = incoming_rows
            .iter()
            .map(|(position, identity, _)| (identity.clone(), *position))
            .collect::<BTreeMap<_, _>>();
        let mut positions = Vec::new();
        for (position, identity, address) in local_rows {
            if edits.deleted.contains(&address) {
                continue;
            }
            let incoming_position = incoming_by_identity.get(&identity);
            positions.push((
                if ours_changed { position } else { incoming_position.copied().unwrap_or(position) },
                incoming_position.is_none(),
                identity,
                false,
                address,
            ));
        }
        positions.sort();
        for (offset, (position, identity, address)) in incoming_rows.iter().enumerate() {
            if !edits.inserted.contains(address) {
                continue;
            }
            let entry = (*position, false, identity.clone(), true, address.clone());
            if ours_changed {
                let insertion_index = incoming_rows[..offset]
                    .iter()
                    .rev()
                    .find_map(|(_, preceding, _)| positions.iter().position(|(_, _, name, _, _)| name == preceding))
                    .map(|index| index + 1)
                    .or_else(|| {
                        incoming_rows[offset + 1..].iter().find_map(|(_, following, _)| {
                            positions.iter().position(|(_, _, name, _, _)| name == following)
                        })
                    })
                    .unwrap_or(0);
                positions.insert(insertion_index, entry);
            } else {
                positions.push(entry);
            }
        }
        if !ours_changed {
            positions.sort();
        }
        for (position, (_, _, identity, is_incoming, address)) in positions.into_iter().enumerate() {
            let position = i64::try_from(position)?;
            if is_incoming {
                edits.incoming_positions.insert(address, position);
            } else {
                let changed =
                    current.fields(&address)[position_column(&address.table).unwrap()] != SqlValue::Integer(position);
                if changed
                    && !edits
                        .columns
                        .get(&address)
                        .is_some_and(|columns| columns.contains_key(position_column(&address.table).unwrap()))
                {
                    edits.outcome.applied.entry(address.table.clone()).or_default().changed += 1;
                }
                for removal in &mut edits.outcome.declined_removals {
                    if removal.identity == identity {
                        removal.position_renumbered = changed;
                    }
                }
                edits.current_positions.insert(address, position);
            }
        }
    }
    Ok(())
}

struct TranslatedRows {
    ids: BTreeMap<RowAddress, i64>,
    entities: BTreeMap<String, i64>,
}

impl TranslatedRows {
    fn from_edits(edits: &MergeEdits, current: &mut DatabaseSnapshot, new: &mut DatabaseSnapshot) -> Result<Self> {
        let mut entities = BTreeMap::new();
        for ((table, id), address) in &current.rows_by_id {
            if !edits.deleted.contains(address)
                && !matches!(table_merge(table), Some(TableMerge::Rederived | TableMerge::DatasetVersion))
            {
                entities.insert(current.index.identity(table, *id)?, *id);
            }
        }
        let mut maximum_ids = BTreeMap::new();
        for (table, id) in current.rows_by_id.keys() {
            let maximum = maximum_ids.entry(table.clone()).or_insert(0_i64);
            *maximum = (*maximum).max(*id);
        }
        let mut allocated = current.rows_by_id.keys().cloned().collect::<BTreeSet<_>>();
        let mut ids = BTreeMap::new();
        for address in &edits.inserted {
            let Some(SqlValue::Integer(original_id)) = new.fields(address).get("id").cloned() else { continue };
            let is_entity =
                matches!(table_merge(&address.table), Some(TableMerge::Entity { .. } | TableMerge::Corrections { .. }));
            let maximum = maximum_ids.entry(address.table.clone()).or_insert(0);
            let assigned = if is_entity && !allocated.contains(&(address.table.clone(), original_id)) {
                original_id
            } else {
                maximum.checked_add(1).context("merge exhausted integer row ids")?
            };
            *maximum = (*maximum).max(assigned);
            allocated.insert((address.table.clone(), assigned));
            ids.insert(address.clone(), assigned);
            entities.insert(new.index.identity(&address.table, original_id)?, assigned);
        }
        Ok(Self { ids, entities })
    }

    fn cell(&self, address: &RowAddress, column: &str, new: &mut DatabaseSnapshot) -> Result<SqlValue> {
        if column == "id" {
            if let Some(id) = self.ids.get(address) {
                return Ok(SqlValue::Integer(*id));
            }
        }
        let Some(target) = new.reference(address, column)? else { return Ok(new.fields(address)[column].clone()) };
        let translated = if let Some(id) = self.ids.get(&target) {
            *id
        } else {
            let target_id = new.id(&target)?;
            let identity = new.index.identity(&target.table, target_id)?;
            let referrer = if let Some(key) = new.array_keys.get(address) {
                key.owner.clone()
            } else {
                new.index.identity(&address.table, new.id(address)?)?
            };
            *self.entities.get(&identity).with_context(|| {
                format!(
                    "his {referrer} ({}.{column}) references {identity}, which the data files no longer have",
                    address.table
                )
            })?
        };
        Ok(SqlValue::Integer(translated))
    }

    fn reject_missing_references(&self, edits: &MergeEdits, new: &mut DatabaseSnapshot) -> Result<()> {
        let mut problems = Vec::new();
        for address in &edits.inserted {
            for column in new.tables[&address.table].columns.clone() {
                record_problem(&mut problems, self.cell(address, &column, new));
            }
        }
        for (column, incoming) in edits.columns.values().flatten() {
            record_problem(&mut problems, self.cell(incoming, column, new));
        }
        reject_problems(MISSING_REFERENCES, &problems)
    }

    fn fields(&self, address: &RowAddress, new: &mut DatabaseSnapshot) -> Result<RowFields> {
        new.tables[&address.table]
            .columns
            .clone()
            .into_iter()
            .map(|column| Ok((column.clone(), self.cell(address, &column, new)?)))
            .collect()
    }
}

fn apply_edits(
    db: &Connection,
    edits: &mut MergeEdits,
    current: &mut DatabaseSnapshot,
    new: &mut DatabaseSnapshot,
) -> Result<()> {
    let translation = TranslatedRows::from_edits(edits, current, new)?;
    translation.reject_missing_references(edits, new)?;
    for (table, contents) in &current.tables {
        let mut delete = db.prepare(&format!("DELETE FROM \"{table}\" WHERE rowid = ?1"))?;
        for address in edits.deleted.iter().filter(|address| &address.table == table) {
            delete.execute([contents.rows[address.row_index].0])?;
        }
    }
    for table in current.tables.keys() {
        let addresses = edits.current_positions.keys().filter(|address| &address.table == table).collect::<Vec<_>>();
        if addresses.is_empty() {
            continue;
        }
        let minimum = current.tables[table]
            .rows
            .iter()
            .map(|(_, row)| {
                let column = current.tables[table]
                    .columns
                    .iter()
                    .position(|column| Some(column.as_str()) == position_column(table))
                    .unwrap();
                match row[column] {
                    SqlValue::Integer(position) => position,
                    _ => 0,
                }
            })
            .min()
            .unwrap_or(0);
        let position = position_column(table).unwrap();
        let mut statement = db.prepare(&format!("UPDATE \"{table}\" SET \"{position}\" = ?1 WHERE rowid = ?2"))?;
        for (offset, address) in addresses.into_iter().enumerate() {
            let temporary =
                minimum.checked_sub(i64::try_from(offset)? + 1).context("merge exhausted temporary positions")?;
            statement.execute([temporary, current.tables[table].rows[address.row_index].0])?;
        }
    }
    let mut pending = edits.inserted.clone();
    let mut insert_statements = BTreeMap::new();
    for address in &pending {
        if !insert_statements.contains_key(&address.table) {
            let columns = &new.tables[&address.table].columns;
            let quoted = columns.iter().map(|column| format!("\"{column}\"")).collect::<Vec<_>>().join(", ");
            let placeholders = vec!["?"; columns.len()].join(", ");
            insert_statements.insert(
                address.table.clone(),
                db.prepare(&format!("INSERT INTO \"{}\" ({quoted}) VALUES ({placeholders})", address.table))?,
            );
        }
    }
    while !pending.is_empty() {
        let before = pending.len();
        let mut blocked_tables = BTreeSet::new();
        for address in pending.clone() {
            if blocked_tables.contains(&address.table) {
                continue;
            }
            let columns = new.tables[&address.table].columns.clone();
            let dependencies = columns
                .iter()
                .filter(|column| column.as_str() != "id")
                .map(|column| new.reference(&address, column))
                .collect::<Result<Vec<_>>>()?;
            if dependencies.iter().flatten().any(|target| target != &address && pending.contains(target)) {
                blocked_tables.insert(address.table.clone());
                continue;
            }
            let mut fields = translation.fields(&address, new)?;
            if let Some(position) = edits.incoming_positions.get(&address) {
                fields.insert(position_column(&address.table).unwrap().into(), SqlValue::Integer(*position));
            }
            insert_statements
                .get_mut(&address.table)
                .unwrap()
                .execute(params_from_iter(columns.iter().map(|column| &fields[column])))
                .with_context(|| format!("inserting {} row {}", address.table, address.row_index))?;
            if matches!(table_merge(&address.table), Some(TableMerge::Entity { .. } | TableMerge::Corrections { .. })) {
                edits.outcome.inserted.push((address.table.clone(), translation.ids[&address]));
            }
            pending.remove(&address);
        }
        ensure!(pending.len() < before, "cyclic references among inserted rows");
    }
    for (table, contents) in &current.tables {
        let assignments =
            contents.columns.iter().map(|column| format!("\"{column}\" = ?")).collect::<Vec<_>>().join(", ");
        let mut update = db.prepare(&format!("UPDATE \"{table}\" SET {assignments} WHERE rowid = ?"))?;
        let mut translated_references = BTreeMap::new();
        for row_index in 0..contents.rows.len() {
            let address = RowAddress { table: table.clone(), row_index };
            if edits.deleted.contains(&address)
                || matches!(table_merge(table), Some(TableMerge::Rederived | TableMerge::DatasetVersion))
            {
                continue;
            }
            for column in &contents.columns {
                if column == "id" || edits.columns.get(&address).is_some_and(|columns| columns.contains_key(column)) {
                    continue;
                }
                let Some(target) = current.reference(&address, column)? else { continue };
                let old_id = current.id(&target)?;
                let identity = current.index.identity(&target.table, old_id)?;
                if let Some(id) = translation.entities.get(&identity).filter(|id| **id != old_id) {
                    translated_references
                        .entry(address.clone())
                        .or_insert_with(BTreeMap::new)
                        .insert(column.clone(), SqlValue::Integer(*id));
                }
            }
        }
        let addresses = edits
            .columns
            .keys()
            .chain(edits.current_positions.keys())
            .chain(translated_references.keys())
            .filter(|address| &address.table == table)
            .cloned()
            .collect::<BTreeSet<_>>();
        for address in &addresses {
            let columns = edits.columns.get(address);
            let mut fields = current.fields(address);
            if let Some(references) = translated_references.get(address) {
                fields.extend(references.clone());
            }
            for (column, incoming) in columns.into_iter().flatten() {
                fields.insert(column.clone(), translation.cell(incoming, column, new)?);
            }
            if let Some(position) = edits.current_positions.get(address) {
                fields.insert(position_column(&address.table).unwrap().into(), SqlValue::Integer(*position));
            }
            let mut values = contents.columns.iter().map(|column| fields[column].clone()).collect::<Vec<_>>();
            values.push(SqlValue::Integer(contents.rows[address.row_index].0));
            update
                .execute(params_from_iter(values))
                .with_context(|| format!("updating {table} row {}", address.row_index))?;
        }
    }
    Ok(())
}
