use super::drop_text::{
    insert_source_link_unless_linked_as, insert_source_link_unless_loot_linked_there, mark_quest_source_link_rare,
    DroppedLoot, SourceLink,
};
use super::effects::EffectOwner;
use super::items::{ArmorStatsRow, ItemRow, WeaponStatsRow};
use super::{BuildReport, ProbableDuplicateWikiEntry, SupersededWikiEntry, TableWriter};
use crate::problems::{record_owner_problems, record_problem, reject_problems};
use crate::wiki::{
    CraftingRecipe, CraftingSystem, ListedDrop, WikiAdventurePack, WikiAugment, WikiBonus, WikiItem, WikiNamedEffect,
    WikiOverrides, WikiQuest,
};
use anyhow::{bail, ensure, Context, Result};
use ddo_model::enums::{CorrectionKind, CostLineKind, LootType, Provenance};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::{HashMap, HashSet};

pub(super) const UNFIT_WIKI_FACTS: &str = "wiki facts that do not fit";

fn apply_crafting_source_reasons(
    db: &Transaction,
    references: &OverlayReferences,
    reasons: &[crate::wiki::CraftingSourceReason],
    is_previous: bool,
    problems: &mut Vec<String>,
) -> Result<()> {
    for reason in reasons {
        let item_id = references.id(db, "items", &reason.item)?;
        let system_id = references.id(db, "crafting_systems", &reason.system)?;
        let written = db.execute(
            "UPDATE crafting_outputs SET no_recipe_reason=?1 WHERE owner_kind='item' AND owner_id=?2 AND crafting_system_id=?3",
            params![reason.no_recipe_reason,item_id,system_id],
        )?;
        if !is_previous && written != 1 {
            problems.push(format!(
                "{}: item {:?} has no crafting source {:?} for no_recipe_reason",
                reason.file_name, reason.item, reason.system
            ));
        }
    }
    Ok(())
}

pub(super) fn apply_wiki_overrides(
    transaction: &Transaction,
    references: &OverlayReferences,
    wiki_overrides: &WikiOverrides,
    effects: &mut super::effects::EffectCache<'_>,
    report: &mut BuildReport,
    is_previous: bool,
) -> Result<()> {
    let mut problems = Vec::new();
    apply_crafting_source_reasons(
        transaction,
        references,
        &wiki_overrides.crafting_source_reasons,
        is_previous,
        &mut problems,
    )?;
    insert_wiki_item_lists(transaction, &wiki_overrides.item_lists, &mut problems)?;
    insert_wiki_item_rules(transaction, &wiki_overrides.item_rules, &mut problems)?;
    for quest_loot in &wiki_overrides.quest_loot {
        let citation = format!("wiki quest_loot {:?} ({})", quest_loot.name, quest_loot.file_name);
        let quest_id = references.id(transaction, "quests", &quest_loot.name)?.with_context(|| {
            format!(
                "{citation}: no quest has this name in Quests.xml or Challenges.xml; fix the name to match Maetrim's"
            )
        });
        let Some(quest_id) = record_problem(&mut problems, quest_id) else { continue };
        for listed_item in &quest_loot.items {
            let item_name = listed_item.name();
            let item_id = references.id(transaction, "items", item_name)?.with_context(|| {
                format!("{citation}: listed item {item_name:?} is not in Maetrim's items or a wiki item; names must match exactly")
            });
            let Some(item_id) = record_problem(&mut problems, item_id) else { continue };
            report.wiki_added_quest_loot_link_count +=
                insert_listed_loot_link(transaction, quest_id, DroppedLoot::Item(item_id), listed_item)?;
            report.wiki_loot_drop_count += 1;
        }
        for listed_augment in &quest_loot.augments {
            let augment_name = listed_augment.name();
            let augment_ids = references.ids(transaction, "augments", augment_name, None)?;
            if augment_ids.is_empty() {
                problems.push(format!("{citation}: listed augment {augment_name:?} is not in Maetrim's augments or a wiki augment; names must match exactly"));
                continue;
            }
            for augment_id in augment_ids {
                report.wiki_added_quest_augment_loot_link_count +=
                    insert_listed_loot_link(transaction, quest_id, DroppedLoot::Augment(augment_id), listed_augment)?;
            }
            report.wiki_loot_augment_drop_count += 1;
        }
        for rare_item in &quest_loot.rare {
            let item_name = rare_item.name();
            let item_id = references.id(transaction, "items", item_name)?.with_context(|| {
                format!("{citation}: rare item {item_name:?} is not in Maetrim's items; report it upstream rather than adding it here")
            });
            let Some(item_id) = record_problem(&mut problems, item_id) else { continue };
            report.wiki_added_quest_loot_link_count +=
                mark_rare_loot(transaction, quest_id, DroppedLoot::Item(item_id), rare_item.chest())?;
            report.wiki_rare_drop_count += 1;
        }
        for rare_augment in &quest_loot.rare_augments {
            let augment_name = rare_augment.name();
            let augment_ids = references.ids(transaction, "augments", augment_name, None)?;
            if augment_ids.is_empty() {
                problems.push(format!("{citation}: rare augment {augment_name:?} is not in Maetrim's augments; names must match his exactly"));
                continue;
            }
            for augment_id in augment_ids {
                report.wiki_added_quest_augment_loot_link_count +=
                    mark_rare_loot(transaction, quest_id, DroppedLoot::Augment(augment_id), rare_augment.chest())?;
            }
            report.wiki_rare_augment_drop_count += 1;
        }
        report.wiki_quest_loot_entry_count += 1;
    }
    report.wiki_crafting_ingredient_count += wiki_overrides.crafting_ingredients.len();
    for station in &wiki_overrides.crafting_stations {
        let station_id = crate::tree::qualified_reference_id(
            transaction,
            "crafting_stations",
            &station.name,
            station.variant.as_deref(),
        )?;
        for (position, unlock) in station.unlocks.iter().enumerate() {
            unlock_record(unlock).write_unlock(
                transaction,
                crate::tree::CraftingUnlockOwner::Station(station_id),
                position as i64,
            )?;
        }
    }
    for crafting_system in &wiki_overrides.crafting_systems {
        let mut system_problems = Vec::new();
        let written = insert_crafting_system_contents(
            transaction,
            references,
            crafting_system,
            effects,
            report,
            &mut system_problems,
        );
        record_problem(&mut system_problems, written);
        let citation = format!("wiki {} crafting {:?}", crafting_system.file_name, crafting_system.name);
        record_owner_problems(&mut problems, &citation, system_problems);
    }
    reject_problems(UNFIT_WIKI_FACTS, &problems)
}

fn insert_wiki_item_lists(
    transaction: &Transaction,
    lists: &[crate::wiki::WikiItemList],
    problems: &mut Vec<String>,
) -> Result<()> {
    for list in lists {
        let slug = crate::tree::slug(&list.name);
        let id = crate::tree::xml_overlay_id("item_lists", &slug)?;
        transaction.execute("INSERT INTO item_lists (id,slug,name) VALUES (?1,?2,?3)", params![id, slug, list.name])?;
        let inserted = crate::tree::ItemListMember::insert_members(transaction, id, &list.items)
            .with_context(|| format!("wiki {} item list {:?}", list.file_name, list.name));
        record_problem(problems, inserted);
    }
    Ok(())
}

fn insert_wiki_item_rules(
    transaction: &Transaction,
    rules: &[crate::wiki::WikiItemRule],
    problems: &mut Vec<String>,
) -> Result<()> {
    for rule in rules {
        let slug = crate::tree::slug(&rule.name);
        let id = crate::tree::xml_overlay_id("item_rules", &slug)?;
        transaction.execute(
            "INSERT INTO item_rules (id,slug,name,requirement) VALUES (?1,?2,?3,?4)",
            params![id, slug, rule.name, rule.requirement],
        )?;
        let inserted = crate::tree::ItemRuleAlternative::insert_alternatives(transaction, id, &rule.alternatives)
            .with_context(|| format!("wiki {} item rule {:?}", rule.file_name, rule.name));
        record_problem(problems, inserted);
    }
    Ok(())
}

pub(super) fn write_wiki_adventure_packs(
    transaction: &Transaction,
    references: &OverlayReferences,
    wiki_adventure_packs: &[WikiAdventurePack],
    report: &mut BuildReport,
) -> Result<()> {
    let mut problems = Vec::new();
    for WikiAdventurePack { name, file_name } in wiki_adventure_packs {
        if references.id(transaction, "adventure_packs", name)?.is_some() {
            report
                .superseded_wiki_adventure_packs
                .push(SupersededWikiEntry { name: name.clone(), file_name: file_name.clone() });
            continue;
        }
        let inserted = insert_wiki_adventure_pack(transaction, name)
            .with_context(|| format!("wiki {file_name} adventure pack {name:?}"));
        record_problem(&mut problems, inserted);
    }
    reject_problems(UNFIT_WIKI_FACTS, &problems)
}

fn insert_wiki_adventure_pack(transaction: &Transaction, name: &str) -> Result<()> {
    let slug = crate::tree::xml_entity_slug("adventure_packs", name, None);
    let maetrim_name: Option<String> = transaction
        .query_row("SELECT name FROM adventure_packs WHERE slug = ?1", [&slug], |row| row.get(0))
        .optional()?;
    if let Some(maetrim_name) = maetrim_name {
        bail!("Maetrim's files hold this pack as {maetrim_name:?}, and both names give the slug {slug:?}; rename ours to his spelling");
    }
    transaction.execute(
        "INSERT INTO adventure_packs (id, slug, name) VALUES (?1, ?2, ?3)",
        params![crate::tree::xml_overlay_id("adventure_packs", &slug)?, slug, name],
    )?;
    Ok(())
}

pub(super) fn write_wiki_quests(
    transaction: &Transaction,
    references: &OverlayReferences,
    wiki_quests: &[WikiQuest],
    report: &mut BuildReport,
) -> Result<()> {
    let maetrim_quest_names_and_epic_names: Vec<(String, Option<String>)> = {
        let mut statement = transaction.prepare("SELECT name, epic_name FROM quests ORDER BY name")?;
        let names = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        names
    };
    let maetrim_quest_names: Vec<String> =
        maetrim_quest_names_and_epic_names.iter().map(|(name, _)| name.clone()).collect();
    let maetrim_quest_name_set: HashSet<&str> = maetrim_quest_names.iter().map(String::as_str).collect();
    let mut maetrim_quest_names_by_normalised_name = names_by_normalised_name(&maetrim_quest_names);
    for (name, epic_name) in &maetrim_quest_names_and_epic_names {
        if let Some(epic_name) = epic_name {
            maetrim_quest_names_by_normalised_name.entry(normalised_name(epic_name)).or_insert(name.as_str());
        }
    }
    let mut problems = Vec::new();
    for wiki_quest in wiki_quests {
        if maetrim_quest_name_set.contains(wiki_quest.name.as_str()) {
            report
                .superseded_wiki_quests
                .push(SupersededWikiEntry { name: wiki_quest.name.clone(), file_name: wiki_quest.file_name.clone() });
            report.wiki_quest_superseded_count += 1;
            continue;
        }
        let inserted = insert_wiki_quest(transaction, references, wiki_quest)
            .with_context(|| format!("wiki {} quest {:?}", wiki_quest.file_name, wiki_quest.name));
        if record_problem(&mut problems, inserted).is_none() {
            continue;
        }
        report.wiki_quest_created_count += 1;
        if let Some(maetrim_name) = maetrim_quest_names_by_normalised_name.get(&normalised_name(&wiki_quest.name)) {
            report.probable_duplicate_wiki_quests.push(ProbableDuplicateWikiEntry {
                name: wiki_quest.name.clone(),
                maetrim_name: (*maetrim_name).to_string(),
            });
            report.wiki_quest_probable_duplicate_count += 1;
        }
    }
    reject_problems(UNFIT_WIKI_FACTS, &problems)
}

fn insert_wiki_quest(transaction: &Transaction, references: &OverlayReferences, wiki_quest: &WikiQuest) -> Result<()> {
    let pack_name = wiki_quest.pack.as_deref().expect("validated pack");
    let pack_id = references.adventure_pack_id(transaction, pack_name)?;
    let patron_id = match &wiki_quest.patron {
        Some(patron_name) => Some(references.id(transaction, "patrons", patron_name)?.with_context(|| {
            format!("patron {patron_name:?} is not a patron in Maetrim's Patrons.xml; use his spelling")
        })?),
        None => None,
    };
    transaction.execute(
        "INSERT INTO quests (name, pack_id, patron_id, level, epic_level, favor, is_raid, difficulties, provenance, slug, id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![wiki_quest.name, pack_id, patron_id, wiki_quest.level, wiki_quest.epic_level, wiki_quest.favor, wiki_quest.is_raid.unwrap_or_default(), serde_json::to_string(wiki_quest.difficulties.as_deref().unwrap_or_default())?, Provenance::Wiki.as_str(), crate::tree::xml_entity_slug("quests", &wiki_quest.name, None), crate::tree::xml_overlay_id("quests", &crate::tree::xml_entity_slug("quests", &wiki_quest.name, None))?],
    )?;
    Ok(())
}

pub(super) fn write_wiki_crafting_systems(transaction: &Transaction, wiki_overrides: &WikiOverrides) -> Result<()> {
    for ingredient in &wiki_overrides.crafting_ingredients {
        let slug = crate::tree::qualified_slug(&ingredient.name, ingredient.variant.as_deref());
        transaction.execute(
            "INSERT INTO crafting_ingredients (id,slug,name,variant,tier,bind,source,is_item_placeholder) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                crate::tree::xml_overlay_id("crafting_ingredients", &slug)?,
                slug,
                ingredient.name,
                ingredient.variant,
                ingredient.tier,
                ingredient.bind,
                ingredient.source,
                ingredient.is_item_placeholder
            ],
        )?;
    }
    for (position, station) in wiki_overrides.crafting_stations.iter().enumerate() {
        let slug = crate::tree::qualified_slug(&station.name, station.variant.as_deref());
        let quest_id = station
            .quest
            .as_deref()
            .map(|name| {
                transaction.query_row("SELECT id FROM quests WHERE name=?1", [name], |row| row.get::<_, i64>(0))
            })
            .transpose()?;
        transaction.execute("INSERT INTO crafting_stations (id,slug,name,variant,kind,place,quest_id,sort_order) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",params![crate::tree::xml_overlay_id("crafting_stations",&slug)?,slug,station.name,station.variant,station.kind.as_str(),station.place,quest_id,position as i64])?;
    }
    for crafting_system in &wiki_overrides.crafting_systems {
        transaction.execute(
            "INSERT INTO crafting_systems (name, page, slug, id, slot_order) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                crafting_system.name,
                crafting_system.wiki_url,
                crate::tree::xml_entity_slug("crafting_systems", &crafting_system.name, None),
                crate::tree::xml_overlay_id(
                    "crafting_systems",
                    &crate::tree::xml_entity_slug("crafting_systems", &crafting_system.name, None)
                )?,
                crafting_system.slot_order.map(|order| order.as_str())
            ],
        )?;
    }
    Ok(())
}

fn insert_crafting_system_contents(
    transaction: &Transaction,
    references: &OverlayReferences,
    crafting_system: &CraftingSystem,
    effects: &mut super::effects::EffectCache<'_>,
    report: &mut BuildReport,
    problems: &mut Vec<String>,
) -> Result<()> {
    let pack_id = match &crafting_system.pack {
        Some(pack_name) => record_problem(problems, references.adventure_pack_id(transaction, pack_name)),
        None => None,
    };
    for family in &crafting_system.families {
        let family_has_augments: bool = transaction.query_row(
            "SELECT EXISTS (SELECT 1 FROM augments WHERE family = ?1)",
            params![family],
            |r| r.get(0),
        )?;
        if !family_has_augments {
            problems.push(format!("family {family:?} has no augments in Maetrim's Augments/; a family is an augment file's name before .Augments.xml"));
        }
    }
    let system_id = references
        .id(transaction, "crafting_systems", &crafting_system.name)?
        .context("the crafting system row is written before his items")?;
    transaction.execute("UPDATE crafting_systems SET pack_id = ?2 WHERE id = ?1", params![system_id, pack_id])?;
    for (position, station) in crafting_system.stations.iter().enumerate() {
        let station_id = crate::tree::qualified_reference_id(
            transaction,
            "crafting_stations",
            &station.name,
            station.variant.as_deref(),
        )?;
        transaction.execute(
            "INSERT INTO crafting_system_stations (system_id,station_id,sort_order,note) VALUES (?1,?2,?3,?4)",
            params![system_id, station_id, position as i64, station.note],
        )?;
    }
    for family in &crafting_system.families {
        transaction.execute(
            "INSERT OR IGNORE INTO crafting_system_families (system_id, family) VALUES (?1, ?2)",
            params![system_id, family],
        )?;
    }
    for (position, unlock) in crafting_system.unlocks.iter().enumerate() {
        unlock_record(unlock).write_unlock(
            transaction,
            crate::tree::CraftingUnlockOwner::System(system_id),
            position as i64,
        )?;
    }
    for (position, recipe_group) in crafting_system.recipe_groups.iter().enumerate() {
        let inserted =
            insert_crafting_recipe_group(transaction, references, system_id, recipe_group, position, effects);
        record_problem(problems, inserted);
    }
    for (sort_order, recipe) in crafting_system.recipes.iter().enumerate() {
        let mut recipe_problems = Vec::new();
        let inserted = insert_crafting_recipe(
            transaction,
            references,
            crafting_system,
            system_id,
            sort_order,
            recipe,
            &mut recipe_problems,
        );
        record_problem(&mut recipe_problems, inserted);
        record_owner_problems(problems, &format!("recipe {:?}", recipe.option), recipe_problems);
        report.wiki_crafting_recipe_count += 1;
    }
    report.wiki_crafting_system_count += 1;
    Ok(())
}

fn insert_crafting_recipe(
    transaction: &Transaction,
    references: &OverlayReferences,
    crafting_system: &CraftingSystem,
    system_id: i64,
    sort_order: usize,
    recipe: &CraftingRecipe,
    problems: &mut Vec<String>,
) -> Result<()> {
    let recipe_group_id = recipe
        .recipe_group
        .as_deref()
        .map(|name| {
            transaction.query_row(
                "SELECT id FROM crafting_recipe_groups WHERE system_id=?1 AND name=?2",
                params![system_id, name],
                |row| row.get::<_, i64>(0),
            )
        })
        .transpose()?;
    let yielded_ingredient = recipe
        .yields_ingredient
        .as_deref()
        .map(|name| crate::tree::ingredient_id(transaction, name, recipe.yields_variant.as_deref()))
        .transpose()?;
    let granted_slot_type_id = recipe
        .grants_slot
        .as_deref()
        .map(|label| slot_type_id_labelled(transaction, references, "grants_slot", label))
        .transpose()?;
    transaction.execute(
        "INSERT INTO crafting_recipes (system_id, tier, grants_slot_id, option, note, focus_path, sort_order,recipe_group_id,yields_ingredient_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,?9)",
        params![
            system_id,
            recipe.tier,
            granted_slot_type_id,
            recipe.option,
            recipe.note,
            recipe.note.as_deref().and_then(crate::tree::recipe_focus_path),
            sort_order as i64,recipe_group_id,yielded_ingredient
        ],
    )?;
    let recipe_id = transaction.last_insert_rowid();
    for (position, unlock) in recipe.unlocks.iter().enumerate() {
        unlock_record(unlock).write_unlock(
            transaction,
            crate::tree::CraftingUnlockOwner::Recipe(recipe_id),
            position as i64,
        )?;
    }
    for (position, name) in recipe.items.iter().enumerate() {
        let item_id = references.id(transaction, "items", name)?.with_context(|| {
            format!("{}: recipe {:?} item {name:?} is missing", crafting_system.file_name, recipe.option)
        });
        let Some(item_id) = record_problem(problems, item_id) else { continue };
        transaction.execute(
            "INSERT INTO crafting_recipe_items (recipe_id,item_id,sort_order) VALUES (?1,?2,?3)",
            params![recipe_id, item_id, position as i64],
        )?;
    }
    let mut augment_order = 0_i64;
    for augment_name in &recipe.augments {
        let augment_ids = augment_ids_named_in(transaction, references, augment_name, &crafting_system.families)?;
        if augment_ids.is_empty() {
            problems.push(format!(
                "augment {augment_name:?} is in none of the families {}; names must match Maetrim's exactly",
                crafting_system.families.join(", ")
            ));
        }
        for augment_id in augment_ids {
            transaction.execute(
                "INSERT OR IGNORE INTO crafting_recipe_augments (recipe_id, augment_id, sort_order) VALUES (?1, ?2, ?3)",
                params![recipe_id, augment_id, augment_order],
            )?;
            augment_order += 1;
        }
    }
    let columns = ["recipe_id", "sort_order", "quantity"]
        .into_iter()
        .chain(CostLineKind::crafting_kinds().map(CostLineKind::column))
        .collect::<Vec<_>>();
    let parameters = std::iter::repeat_n("?", columns.len()).collect::<Vec<_>>().join(",");
    let mut insert_cost = transaction.prepare_cached(&format!(
        "INSERT INTO crafting_recipe_ingredients ({}) VALUES ({parameters})",
        columns.join(",")
    ))?;
    for (sort_order, cost) in recipe.cost.iter().enumerate() {
        let Some(reference) = record_problem(problems, crafting_cost_reference(transaction, cost)) else { continue };
        let values = [recipe_id.into(), (sort_order as i64).into(), cost.quantity.into()]
            .into_iter()
            .chain(CostLineKind::crafting_kinds().map(|kind| rusqlite::types::Value::from(reference.id_for(kind))));
        insert_cost.execute(rusqlite::params_from_iter(values))?;
    }
    crate::tree::reject_repeated_group_costs(transaction, recipe_id)?;
    Ok(())
}

fn crafting_cost_reference(
    transaction: &Transaction,
    cost: &crate::wiki::IngredientCost,
) -> Result<crate::tree::CostReference> {
    crate::tree::cost_reference(
        transaction,
        crate::tree::CostLineNames {
            ingredient: cost.ingredient.as_deref(),
            item: cost.item.as_deref(),
            item_list: cost.item_list.as_deref(),
            item_rule: cost.item_rule.as_deref(),
            variant: cost.variant.as_deref(),
        },
        false,
    )
}

fn insert_crafting_recipe_group(
    transaction: &Transaction,
    references: &OverlayReferences,
    system_id: i64,
    recipe_group: &crate::wiki::CraftingRecipeGroup,
    position: usize,
    effects: &mut super::effects::EffectCache<'_>,
) -> Result<()> {
    let slot_id = recipe_group
        .slot
        .as_deref()
        .map(|label| slot_type_id_labelled(transaction, references, "recipe group slot", label))
        .transpose()?;
    transaction.execute(
        "INSERT INTO crafting_recipe_groups (system_id,sort_order,name,slot_id,is_random,consumed_outputs) VALUES (?1,?2,?3,?4,?5,?6)",
        params![system_id, position as i64, recipe_group.name, slot_id, recipe_group.is_random, recipe_group.consumed_outputs],
    )?;
    let recipe_group_id = transaction.last_insert_rowid();
    for (position, line) in recipe_group.effects.iter().enumerate() {
        let effect_id = effects
            .ensure_named_effect(&line.effect)
            .with_context(|| format!("recipe group {:?}", recipe_group.name))?;
        let bonus_type = line
            .bonus_type
            .as_deref()
            .map(|name| {
                ddo_model::enums::BonusType::parse(name).with_context(|| format!("unknown bonus type {name:?}"))
            })
            .transpose()?;
        effects.insert_link(
            (EffectOwner::CraftingRecipeGroup, recipe_group_id),
            effect_id,
            line.alias.as_deref(),
            bonus_type,
            (line.value, line.value2),
            position,
        )?;
        let equipment_slot = line
            .equipment_slot
            .as_deref()
            .map(|name| {
                transaction
                    .query_row("SELECT id FROM equipment_slots WHERE name=?1", [name], |row| row.get::<_, i64>(0))
            })
            .transpose()?;
        transaction.execute(
            "UPDATE crafting_recipe_group_effects SET equipment_slot_id=?1 WHERE recipe_group_id=?2 AND sort_order=?3",
            params![equipment_slot, recipe_group_id, position as i64],
        )?;
    }
    for (position, modifier) in recipe_group.modifiers.iter().enumerate() {
        modifier.write_modifier(transaction, "crafting_recipe_group", recipe_group_id, position as i64)?;
    }
    let columns = ["recipe_group_id", "tier", "sort_order", "quantity"]
        .into_iter()
        .chain(CostLineKind::crafting_kinds().map(CostLineKind::column))
        .collect::<Vec<_>>();
    let parameters = std::iter::repeat_n("?", columns.len()).collect::<Vec<_>>().join(",");
    let mut insert_cost = transaction.prepare_cached(&format!(
        "INSERT INTO crafting_recipe_group_costs ({}) VALUES ({parameters})",
        columns.join(",")
    ))?;
    let mut positions = std::collections::BTreeMap::new();
    for cost in &recipe_group.costs {
        let reference = crafting_cost_reference(transaction, &cost.cost)?;
        let position = positions.entry(&cost.tier).or_insert(0_i64);
        let values = [recipe_group_id.into(), cost.tier.clone().into(), (*position).into(), cost.cost.quantity.into()]
            .into_iter()
            .chain(CostLineKind::crafting_kinds().map(|kind| rusqlite::types::Value::from(reference.id_for(kind))));
        insert_cost.execute(rusqlite::params_from_iter(values))?;
        *position += 1;
    }
    Ok(())
}

fn unlock_record(unlock: &crate::wiki::CraftingUnlock) -> crate::tree::CraftingUnlockRecord {
    crate::tree::CraftingUnlockRecord {
        kind: unlock.kind,
        quest: unlock.quest.clone(),
        patron: unlock.patron.clone(),
        pack: unlock.pack.clone(),
        item: unlock.item.clone(),
        crafting_ingredient: unlock.crafting_ingredient.clone(),
        feat: unlock.feat.clone(),
        variant: unlock.variant.clone(),
        value: unlock.value,
        text: unlock.text.clone(),
    }
}

fn slot_type_id_labelled(
    transaction: &Transaction,
    references: &OverlayReferences,
    field: &str,
    label: &str,
) -> Result<i64> {
    references.id(transaction, "augment_slot_types", label)?.with_context(|| {
        format!("{field} {label:?} is not a socket label in Maetrim's files; use one /v1/augment-slot-types lists")
    })
}

fn augment_ids_named_in(
    transaction: &Transaction,
    references: &OverlayReferences,
    augment_name: &str,
    families: &[String],
) -> Result<Vec<i64>> {
    let mut augment_ids = Vec::new();
    for family in families {
        augment_ids.extend(references.ids(transaction, "augments", augment_name, Some(family))?);
    }
    Ok(augment_ids)
}

fn mark_rare_loot(transaction: &Transaction, quest_id: i64, loot: DroppedLoot, chest: Option<&str>) -> Result<usize> {
    let added_link_count = insert_source_link_unless_loot_linked_there(
        transaction,
        &SourceLink::from_quest(quest_id, loot, LootType::Chest),
    )?;
    mark_quest_source_link_rare(transaction, quest_id, loot, chest)?;
    Ok(added_link_count)
}

fn insert_listed_loot_link(
    transaction: &Transaction,
    quest_id: i64,
    loot: DroppedLoot,
    listed_drop: &ListedDrop,
) -> Result<usize> {
    let listed_source_link =
        SourceLink { chest: listed_drop.chest(), ..SourceLink::from_quest(quest_id, loot, listed_drop.loot_type()) };
    let added_links = if listed_drop.names_loot_type() {
        insert_source_link_unless_linked_as(transaction, &listed_source_link)
    } else {
        insert_source_link_unless_loot_linked_there(transaction, &listed_source_link)
    }?;
    Ok(added_links)
}

#[derive(Default)]
pub(super) struct OverlayReferences {
    active_renames: std::cell::RefCell<std::collections::BTreeMap<(String, String), OverlayRename>>,
}

struct OverlayRename {
    original_name: String,
    rows: Vec<(i64, Option<String>)>,
}

impl OverlayReferences {
    pub(super) fn known_names(
        &self,
        transaction: &Transaction,
    ) -> Result<std::collections::BTreeSet<(String, String)>> {
        let mut names = std::collections::BTreeSet::new();
        let mut identities = std::collections::BTreeSet::new();
        for table in [
            "quests",
            "adventure_packs",
            "patrons",
            "items",
            "augments",
            "set_bonuses",
            "augment_slot_types",
            "feats",
            "races",
            "enhancements",
            "spells",
            "clickies",
        ] {
            let column = if table == "augment_slot_types" { "label" } else { "name" };
            let mut statement = transaction.prepare(&format!("SELECT id,{column} FROM {table}"))?;
            for row in statement.query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))? {
                let (id, name) = row?;
                identities.insert((table.to_string(), id));
                names.insert((table.to_string(), name));
            }
        }
        for ((table, name), rename) in self.active_renames.borrow().iter() {
            if rename.rows.iter().any(|(id, _)| identities.contains(&(table.clone(), *id))) {
                names.insert((table.clone(), name.clone()));
            }
        }
        Ok(names)
    }

    pub(super) fn capture_renames(
        &self,
        transaction: &Transaction,
        corrections: &crate::corrections::Corrections,
    ) -> Result<()> {
        let renames = corrections
            .entries
            .iter()
            .filter(|correction| {
                correction.field == "name"
                    && correction.selection.is_none()
                    && correction.kind != CorrectionKind::SocketOption
            })
            .collect::<Vec<_>>();
        let mut rows_by_table = std::collections::BTreeMap::new();
        for correction in &renames {
            let table = correction.kind.table_name();
            if rows_by_table.contains_key(table) {
                continue;
            }
            let column = correction.kind.name_column();
            let family = if table == "augments" { "family" } else { "NULL" };
            let mut statement =
                transaction.prepare(&format!("SELECT id, {column}, {family} FROM {table} ORDER BY id"))?;
            let rows = statement
                .query_map([], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows_by_table.insert(table, rows);
        }
        let mut active = self.active_renames.borrow_mut();
        for correction in renames {
            let Some(corrected_name) = correction.to.as_text() else {
                continue;
            };
            let original_name = correction.name.as_str();
            let upstream_names = correction.upstream_names();
            let table = correction.kind.table_name();
            let rows = rows_by_table[table]
                .iter()
                .filter(|(_, name, family)| {
                    upstream_names.contains(&name.as_str())
                        && correction.family.as_ref().is_none_or(|expected| family.as_ref() == Some(expected))
                })
                .map(|(id, _, family)| (*id, family.clone()))
                .collect::<Vec<_>>();
            if rows.is_empty() {
                continue;
            }
            let rename = active
                .entry((table.to_string(), corrected_name.to_string()))
                .or_insert_with(|| OverlayRename { original_name: original_name.into(), rows: Vec::new() });
            ensure!(
                rename.original_name == original_name,
                "converging {table} name corrections {:?} -> {corrected_name:?} and {original_name:?} -> {corrected_name:?}",
                rename.original_name
            );
            for row in rows {
                if !rename.rows.contains(&row) {
                    rename.rows.push(row);
                }
            }
        }
        Ok(())
    }

    pub(super) fn corrected_name(&self, table: &str, id: i64) -> Option<String> {
        self.active_renames.borrow().iter().find_map(|((owner_table, name), rename)| {
            (owner_table == table && rename.rows.iter().any(|(row_id, _)| *row_id == id)).then(|| name.clone())
        })
    }

    fn upstream_name(&self, table: &str, name: &str) -> String {
        self.active_renames
            .borrow()
            .get(&(table.into(), name.into()))
            .map_or_else(|| name.to_owned(), |rename| rename.original_name.clone())
    }

    pub(super) fn ids(
        &self,
        transaction: &Transaction,
        table: &str,
        name: &str,
        family: Option<&str>,
    ) -> Result<Vec<i64>> {
        if let Some(rename) = self.active_renames.borrow().get(&(table.into(), name.into())) {
            if table == "augment_slot_types" {
                return Ok(vec![super::corrections::canonical_socket_label_id(transaction, rename.rows[0].0, name)?]);
            }
            return Ok(rename
                .rows
                .iter()
                .filter(|(_, row_family)| family.is_none_or(|expected| row_family.as_deref() == Some(expected)))
                .map(|(id, _)| *id)
                .collect());
        }
        let column = if table == "augment_slot_types" { "label" } else { "name" };
        let family_column = if table == "augments" { "family" } else { "NULL" };
        let mut statement = transaction.prepare(&format!(
            "SELECT id FROM {table} WHERE {column} = ?1 AND (?2 IS NULL OR {family_column} = ?2) ORDER BY id"
        ))?;
        let ids = statement.query_map(params![name, family], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(ids)
    }

    pub(super) fn id(&self, transaction: &Transaction, table: &str, name: &str) -> Result<Option<i64>> {
        Ok(self.ids(transaction, table, name, None)?.first().copied())
    }

    pub(super) fn adventure_pack_id(&self, transaction: &Transaction, name: &str) -> Result<i64> {
        self.id(transaction, "adventure_packs", name)?.with_context(|| {
            format!("pack {name:?} is not an adventure pack in Maetrim's Quests.xml or Challenges.xml, nor one only our data files have; use his spelling")
        })
    }
}

impl TableWriter<'_> {
    pub(super) fn write_wiki_items(&mut self, wiki_items: &[WikiItem], report: &mut BuildReport) -> Result<()> {
        let maetrim_item_names: Vec<String> = {
            let mut statement = self.transaction.prepare("SELECT name FROM items ORDER BY name")?;
            let names = statement.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            names
        };
        let maetrim_item_name_set: HashSet<&str> = maetrim_item_names.iter().map(String::as_str).collect();
        let maetrim_item_names_by_normalised_name = names_by_normalised_name(&maetrim_item_names);
        let maetrim_item_names_by_slug: HashMap<String, &str> = maetrim_item_names
            .iter()
            .map(|name| (crate::tree::xml_entity_slug("items", name, None), name.as_str()))
            .collect();
        let maetrim_item_names_by_unprefixed_name: HashMap<String, &str> =
            maetrim_item_names.iter().map(|name| (unprefixed_item_name(name), name.as_str())).collect();
        let mut effect_ids_by_folded_name = self.text_effect_ids_by_folded_name();
        let mut problems = Vec::new();
        for wiki_item in wiki_items {
            if maetrim_item_name_set.contains(wiki_item.name.as_str()) {
                report
                    .superseded_wiki_items
                    .push(SupersededWikiEntry { name: wiki_item.name.clone(), file_name: wiki_item.file_name.clone() });
                report.wiki_item_superseded_count += 1;
                continue;
            }
            let citation =
                || format!("wiki {} item {:?} ({})", wiki_item.file_name, wiki_item.name, wiki_item.wiki_url);
            let slug = crate::tree::xml_entity_slug("items", &wiki_item.name, None);
            if let Some(maetrim_name) = maetrim_item_names_by_slug.get(&slug) {
                problems.push(format!(
                    "{}: Maetrim's files hold this item as {maetrim_name:?}, and both names give the slug {slug:?}; rename ours to his spelling",
                    citation()
                ));
                continue;
            }
            let written = self.write_wiki_item(wiki_item, &mut effect_ids_by_folded_name).with_context(citation);
            let Some(item_id) = record_problem(&mut problems, written) else { continue };
            self.link_to_sources_named_in_drop_text(DroppedLoot::Item(item_id), &wiki_item.drop_location, report)?;
            report.wiki_item_written_count += 1;
            if let Some(maetrim_name) = maetrim_item_names_by_normalised_name
                .get(&normalised_name(&wiki_item.name))
                .or_else(|| maetrim_item_names_by_unprefixed_name.get(&unprefixed_item_name(&wiki_item.name)))
            {
                report.probable_duplicate_wiki_items.push(ProbableDuplicateWikiEntry {
                    name: wiki_item.name.clone(),
                    maetrim_name: (*maetrim_name).to_string(),
                });
                report.wiki_item_probable_duplicate_count += 1;
            }
        }
        reject_problems(UNFIT_WIKI_FACTS, &problems)
    }

    fn write_wiki_item(
        &mut self,
        wiki_item: &WikiItem,
        effect_ids_by_folded_name: &mut HashMap<String, (i64, i64)>,
    ) -> Result<i64> {
        let material_id = match &wiki_item.material {
            Some(material_name) => Some(*self.written.material_ids_by_name.get(material_name).with_context(|| {
                format!(
                    "material {material_name:?} is not a material of Maetrim's items; use one /v1/items/{{id}} shows"
                )
            })?),
            None => None,
        };
        if let Some(set_name) = &wiki_item.set {
            if !self
                .written
                .set_bonus_ids_by_name
                .contains_key(&self.overlay_references.upstream_name("set_bonuses", set_name))
            {
                bail!("set {set_name:?} is not a set in Maetrim's SetBonuses.xml or FiligreeSets/; use his spelling");
            }
        }
        let slot_type_ids = wiki_item
            .augment_slots
            .iter()
            .map(|label| {
                self.overlay_references.id(self.transaction, "augment_slot_types", label)?.with_context(|| {
                    format!("augment_slots label {label:?} is not a socket label in Maetrim's files; use one /v1/augment-slot-types lists")
                })
            })
            .collect::<Result<Vec<i64>>>()?;
        let item_id = self.insert_item_row(&ItemRow {
            name: &wiki_item.name,
            equipment_slot: wiki_item.equipment_slot(),
            category: wiki_item.item_category(),
            item_type: wiki_item.item_type.as_deref(),
            minimum_level: Some(wiki_item.minimum_level),
            enhancement_bonus: wiki_item.enhancement_bonus,
            material_id,
            race_required: wiki_item.race_required.clone(),
            icon: None,
            description: wiki_item.description.as_deref(),
            drop_location: Some(&wiki_item.drop_location),
            set_bonus: wiki_item.set.as_deref(),
            accepts_sentience: wiki_item.accepts_sentience,
            is_minor_artifact: wiki_item.is_minor_artifact,
            wiki_url: wiki_item.wiki_url.clone(),
            provenance: Provenance::Wiki,
        })?;
        if let Some(weapon) = &wiki_item.weapon {
            let weapon_type = wiki_item.weapon_type().with_context(|| {
                format!("weapon type {:?} is not in the weapon type seed list", wiki_item.item_type)
            })?;
            self.insert_weapon_stats(
                item_id,
                &WeaponStatsRow {
                    weapon_type_id: weapon_type.id,
                    base_dice_count: weapon.damage_dice_count,
                    base_dice_sides: weapon.damage_dice_sides,
                    base_dice_bonus: weapon.damage_dice_bonus,
                    damage_multiplier: weapon.damage_multiplier,
                    critical_threat_range: weapon.critical_threat_range,
                    critical_multiplier: weapon.critical_multiplier,
                    attack_modifier: weapon.attack_modifier.clone(),
                    damage_modifier: weapon.damage_modifier.clone(),
                    handedness: Some(weapon.handedness()),
                    enhancement_bonus: wiki_item.enhancement_bonus,
                    dr_bypasses: &weapon.dr_bypass,
                },
            )?;
        }
        if let (Some(armor), Some(armor_type)) = (&wiki_item.armor, wiki_item.armor_type()) {
            self.insert_armor_stats(
                item_id,
                &ArmorStatsRow {
                    armor_type,
                    armor_bonus: armor.armor_bonus,
                    max_dex_bonus: armor.max_dex_bonus,
                    arcane_spell_failure: armor.arcane_spell_failure,
                    armor_check_penalty: armor.armor_check_penalty,
                    shield_bonus: armor.shield_bonus,
                    damage_reduction: armor.damage_reduction,
                    mithral_body: armor.mithral_body,
                    adamantine_body: armor.adamantine_body,
                },
            )?;
        }
        self.link_wiki_enchantments(
            (EffectOwner::Item, item_id),
            &wiki_item.bonuses,
            &wiki_item.effects,
            effect_ids_by_folded_name,
        )?;
        for (sort_order, slot_type_id) in slot_type_ids.into_iter().enumerate() {
            self.insert_item_augment_slot(item_id, sort_order, slot_type_id)?;
        }
        for (position, clickie) in wiki_item.clickies.iter().enumerate() {
            let mut clickie = clickie.clone();
            clickie.clickie =
                clickie.clickie.as_deref().map(|name| self.overlay_references.upstream_name("clickies", name));
            clickie.spell = clickie.spell.as_deref().map(|name| self.overlay_references.upstream_name("spells", name));
            clickie.write_clickie(self.transaction, item_id, position as i64)?;
        }
        for (position, modifier) in wiki_item.modifiers.iter().enumerate() {
            modifier.write_modifier(self.transaction, "item", item_id, position as i64)?;
        }
        if let Some(set_name) = &wiki_item.set {
            self.pending_set_item_links.push((item_id, self.overlay_references.upstream_name("set_bonuses", set_name)));
        }
        Ok(item_id)
    }

    fn ensure_wiki_effect(&mut self, bonus: &WikiBonus) -> Result<(i64, Option<ddo_model::enums::BonusType>)> {
        let bonus_type = bonus.bonus_type();
        if let Some(group_name) = bonus.group.as_deref() {
            ensure!(bonus.value2.is_none(), "wiki group {group_name:?} reads one value");
            return Ok((
                self.effects.ensure_group(&self.overlay_references.upstream_name("effects", group_name))?,
                Some(bonus_type),
            ));
        }
        if let Some(effect_name) = bonus.effect.as_deref() {
            ensure!(bonus.value2.is_none(), "wiki effect {effect_name:?} reads one value");
            let family = self
                .effects
                .family_named(&self.overlay_references.upstream_name("effects", effect_name))
                .with_context(|| format!("wiki effect {effect_name:?} was not written"))?;
            ensure!(!family.is_stat && family.amount_count == 1, "wiki effect {effect_name:?} must read one value");
            return Ok((family.id, Some(bonus_type)));
        }
        let stat = ddo_model::stats::Stat::by_name(&self.overlay_references.upstream_name("effects", bonus.name()))
            .expect("validated wiki stat");
        let count = if bonus.value2.is_some() { 2 } else { 1 };
        let family_name = stat.name.to_string();
        if self.effects.family_named(&family_name).is_some_and(|family| family.verbose_name_template.is_empty()) {
            let verbose_name_template = if count == 2 {
                format!("%b1 {family_name} +{{1}} {{2}}")
            } else {
                format!("%b1 {family_name} +{{1}}")
            };
            self.effects.ensure_family(&family_name, &verbose_name_template, None, count)?;
        }
        let (effect_id, uses_link_type) = match self.effects.family_named(&family_name) {
            Some(family) if family.amount_count >= count => (family.id, family.uses_link_type),
            Some(family) => anyhow::bail!(
                "wiki bonus {family_name:?} carries {count} amounts but its shared family allows {}",
                family.amount_count
            ),
            None => {
                let verbose_name_template = if count == 2 {
                    format!("%b1 {family_name} +{{1}} {{2}}")
                } else {
                    format!("%b1 {family_name} +{{1}}")
                };
                (self.effects.ensure_family(&family_name, &verbose_name_template, None, count)?, true)
            }
        };
        self.effects.ensure_stat(effect_id, stat, (!uses_link_type).then_some(bonus_type), 1, None, 0)?;
        Ok((
            effect_id,
            (uses_link_type || self.effects.family(effect_id).is_some_and(|family| family.is_stat))
                .then_some(bonus_type),
        ))
    }

    pub(super) fn write_wiki_augments(
        &mut self,
        wiki_augments: &[WikiAugment],
        report: &mut BuildReport,
    ) -> Result<()> {
        let maetrim_augment_names_by_family: HashMap<String, Vec<String>> = {
            let mut statement = self
                .transaction
                .prepare("SELECT family, name FROM augments WHERE provenance = ?1 ORDER BY family, name")?;
            let mut names_by_family: HashMap<String, Vec<String>> = HashMap::new();
            for family_and_name in statement
                .query_map([Provenance::Maetrim.as_str()], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            {
                let (family, name) = family_and_name?;
                names_by_family.entry(family).or_default().push(name);
            }
            names_by_family
        };
        let mut effect_ids_by_folded_name = self.text_effect_ids_by_folded_name();
        let mut problems = Vec::new();
        for wiki_augment in wiki_augments {
            let citation = format!("wiki {} augment {:?}", wiki_augment.file_name, wiki_augment.name);
            let maetrim_family_names = maetrim_augment_names_by_family.get(&wiki_augment.family).with_context(|| {
                format!(
                    "{citation}: family {:?} has no augments in Maetrim's Augments/; a family is an augment file's name before .Augments.xml",
                    wiki_augment.family
                )
            });
            let Some(maetrim_family_names) = record_problem(&mut problems, maetrim_family_names) else { continue };
            if maetrim_family_names.contains(&wiki_augment.name) {
                report.superseded_wiki_augments.push(SupersededWikiEntry {
                    name: wiki_augment.name.clone(),
                    file_name: wiki_augment.file_name.clone(),
                });
                report.wiki_augment_superseded_count += 1;
                continue;
            }
            let written = self
                .write_wiki_augment(wiki_augment, &mut effect_ids_by_folded_name, report)
                .with_context(|| citation.clone());
            if record_problem(&mut problems, written).is_none() {
                continue;
            }
            report.wiki_augment_written_count += 1;
            if let Some(maetrim_name) =
                names_by_normalised_name(maetrim_family_names).get(&normalised_name(&wiki_augment.name))
            {
                report.probable_duplicate_wiki_augments.push(ProbableDuplicateWikiEntry {
                    name: wiki_augment.name.clone(),
                    maetrim_name: (*maetrim_name).to_string(),
                });
                report.wiki_augment_probable_duplicate_count += 1;
            }
        }
        reject_problems(UNFIT_WIKI_FACTS, &problems)
    }

    fn write_wiki_augment(
        &mut self,
        wiki_augment: &WikiAugment,
        effect_ids_by_folded_name: &mut HashMap<String, (i64, i64)>,
        report: &mut BuildReport,
    ) -> Result<()> {
        if let Some(set_name) = &wiki_augment.set {
            if !self
                .written
                .set_bonus_ids_by_name
                .contains_key(&self.overlay_references.upstream_name("set_bonuses", set_name))
            {
                bail!("set {set_name:?} is not a set in Maetrim's SetBonuses.xml or FiligreeSets/; use his spelling");
            }
        }
        let slot_type_ids = wiki_augment
            .slots
            .iter()
            .map(|label| {
                self.overlay_references.id(self.transaction, "augment_slot_types", label)?.with_context(|| {
                    format!("slots label {label:?} is not a socket label in Maetrim's files; use one /v1/augment-slot-types lists")
                })
            })
            .collect::<Result<Vec<i64>>>()?;
        let slug = self.reserve_augment_slug(
            &wiki_augment.name,
            Some(&wiki_augment.description),
            Some(wiki_augment.min_level),
            &wiki_augment.family,
        )?;
        self.transaction.execute(
            "INSERT INTO augments (name, family, description, effect_description, min_level, set_bonus, provenance, slug, id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                wiki_augment.name,
                wiki_augment.family,
                wiki_augment.description,
                wiki_augment.effect_description,
                wiki_augment.min_level,
                wiki_augment.set,
                Provenance::Wiki.as_str(),
                slug,
                crate::tree::xml_overlay_id("augments", &slug)?,
            ],
        )?;
        let augment_id = self.transaction.last_insert_rowid();
        for slot_type_id in slot_type_ids {
            self.transaction.execute(
                "INSERT OR IGNORE INTO augment_slots (augment_id, slot_id) VALUES (?1, ?2)",
                params![augment_id, slot_type_id],
            )?;
        }
        self.link_wiki_enchantments(
            (EffectOwner::Augment, augment_id),
            &wiki_augment.bonuses,
            &wiki_augment.effects,
            effect_ids_by_folded_name,
        )?;
        if let Some(set_name) = &wiki_augment.set {
            self.pending_set_augment_links
                .push((augment_id, self.overlay_references.upstream_name("set_bonuses", set_name)));
        }
        self.link_augment_to_quests(augment_id, &wiki_augment.description, report)
    }

    fn text_effect_ids_by_folded_name(&self) -> HashMap<String, (i64, i64)> {
        let mut text_families: Vec<_> =
            self.effects.families().filter(|family| !self.effects.has_stats(family.id)).collect();
        text_families.sort_by_key(|family| family.id);
        let mut effect_ids_by_folded_name = HashMap::new();
        for family in text_families {
            effect_ids_by_folded_name
                .entry(folded_effect_name(&family.name))
                .or_insert((family.id, family.amount_count));
        }
        effect_ids_by_folded_name
    }

    fn link_wiki_enchantments(
        &mut self,
        owner: (EffectOwner, i64),
        bonuses: &[WikiBonus],
        effects: &[WikiNamedEffect],
        effect_ids_by_folded_name: &mut HashMap<String, (i64, i64)>,
    ) -> Result<()> {
        for (sort_order, bonus) in bonuses.iter().enumerate() {
            let (effect_id, link_bonus_type) = self.ensure_wiki_effect(bonus)?;
            self.effects.insert_link(
                owner,
                effect_id,
                None,
                link_bonus_type,
                (Some(bonus.value), bonus.value2),
                sort_order,
            )?;
        }
        for (sort_order, effect) in effects.iter().enumerate() {
            let (effect_id, count) = self.wiki_effect_id(effect, effect_ids_by_folded_name)?;
            let bonus_type = self.effects.family(effect_id).and_then(|family| {
                if family.is_stat {
                    Some(ddo_model::enums::BonusType::Equipment)
                } else if family.uses_link_type {
                    self.effects.unique_link_bonus_type(effect_id)
                } else {
                    None
                }
            });
            self.effects.insert_link(
                owner,
                effect_id,
                None,
                bonus_type,
                (if count > 0 { effect.value } else { None }, None),
                bonuses.len() + sort_order,
            )?;
        }
        Ok(())
    }

    fn wiki_effect_id(
        &mut self,
        effect: &WikiNamedEffect,
        effect_ids_by_folded_name: &mut HashMap<String, (i64, i64)>,
    ) -> Result<(i64, i64)> {
        let effect_name = self.overlay_references.upstream_name("effects", &effect.name);
        let folded_name = folded_effect_name(&effect_name);
        if let Some(effect_id) = effect_ids_by_folded_name.get(&folded_name) {
            return Ok(*effect_id);
        }
        let matching_stat_family = self.effects.family_named(&effect_name).and_then(|family| {
            (!family.uses_link_type
                && self.effects.has_stats(family.id)
                && ((family.amount_count == 0
                    && family.description_template.as_deref() == effect.description.as_deref())
                    || (family.amount_count > 0 && effect.value.is_some())))
            .then_some((family.id, family.amount_count))
        });
        let effect_id = match matching_stat_family {
            Some(identity) => identity,
            None => (self.effects.ensure_wiki_text(&effect_name, effect.description.as_deref())?, 0),
        };
        effect_ids_by_folded_name.insert(folded_name, effect_id);
        Ok(effect_id)
    }
}

pub(super) fn folded_effect_name(effect_name: &str) -> String {
    effect_name
        .to_lowercase()
        .chars()
        .filter(|character| !matches!(character, ' ' | '-' | ':' | ',' | '.' | '\''))
        .collect()
}

fn names_by_normalised_name(names: &[String]) -> HashMap<String, &str> {
    let mut names_by_normalised_name = HashMap::new();
    for name in names {
        names_by_normalised_name.entry(normalised_name(name)).or_insert(name.as_str());
    }
    names_by_normalised_name
}

fn normalised_name(name: &str) -> String {
    let lowercase_name = name.trim().to_lowercase();
    let name_without_level = lowercase_name
        .strip_suffix(')')
        .and_then(|before_paren| before_paren.rsplit_once("(level "))
        .filter(|(_, level)| !level.is_empty() && level.bytes().all(|b| b.is_ascii_digit()))
        .map_or(lowercase_name.as_str(), |(before_level, _)| before_level);
    name_without_level.chars().filter(|character| character.is_alphanumeric()).collect()
}

fn unprefixed_item_name(name: &str) -> String {
    let lowercase = name.trim().to_lowercase();
    let unprefixed = ["epic ", "legendary ", "heroic "]
        .into_iter()
        .find_map(|prefix| lowercase.strip_prefix(prefix))
        .unwrap_or(&lowercase);
    unprefixed.chars().filter(|character| character.is_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::unprefixed_item_name;

    #[test]
    fn rarity_prefix_and_level_case_do_not_hide_a_duplicate() {
        assert_eq!(
            unprefixed_item_name("Epic Docent of Shadow (Level 28)"),
            unprefixed_item_name("Docent of Shadow (level 28)")
        );
        assert_ne!(
            unprefixed_item_name("Legendary Docent of Shadow (Level 32)"),
            unprefixed_item_name("Docent of Shadow (level 28)")
        );
    }
}
