use super::*;
use crate::tree::DataFilePaths;
use anyhow::Result;
use rusqlite::{Connection, Row};
use std::collections::BTreeMap;

fn rows<T>(db: &Connection, sql: &str, read: impl FnMut(&Row<'_>) -> rusqlite::Result<T>) -> Result<Vec<T>> {
    Ok(db.prepare(sql)?.query_map([], read)?.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn groups<T>(
    db: &Connection,
    sql: &str,
    read: impl FnMut(&Row<'_>) -> rusqlite::Result<(i64, T)>,
) -> Result<BTreeMap<i64, Vec<T>>> {
    let mut grouped = BTreeMap::<i64, Vec<T>>::new();
    for (owner, value) in rows(db, sql, read)? {
        grouped.entry(owner).or_default().push(value);
    }
    Ok(grouped)
}

impl WikiOverrides {
    pub fn from_database(db: &Connection) -> Result<Self> {
        let paths = DataFilePaths::from_database(db)?;
        let corrections = crate::corrections::Corrections::with_paths(db, &paths)?;
        Self::with_corrections(db, &paths, &corrections)
    }

    pub(crate) fn with_corrections(
        db: &Connection,
        paths: &DataFilePaths,
        corrections: &crate::corrections::Corrections,
    ) -> Result<Self> {
        let (per_item_slot_types, retired_socket_labels) = socket_label_assignments(db, corrections)?;
        Ok(Self {
            socket_option_sets: crate::build::ExistingSocketOptionSets::from_database(db)?,
            per_item_slot_types,
            retired_socket_labels,
            adventure_packs: adventure_packs(db, paths)?,
            quests: quests(db, paths)?,
            quest_loot: quest_loot(db, paths)?,
            crafting_systems: crafting_systems(db, paths)?,
            crafting_source_reasons: crafting_source_reasons(db, paths)?,
            crafting_stations: crafting_stations(db)?,
            crafting_ingredients: rows(
                db,
                "SELECT name,variant,tier,bind,source,is_item_placeholder FROM crafting_ingredients ORDER BY slug",
                |row| {
                    Ok(CraftingIngredient {
                        name: row.get(0)?,
                        variant: row.get(1)?,
                        tier: row.get(2)?,
                        bind: row.get(3)?,
                        source: row.get(4)?,
                        is_item_placeholder: row.get(5)?,
                    })
                },
            )?,
            quest_chains: quest_chains(db, paths)?,
            sagas: sagas(db, paths)?,
            vendors: vendors(db, paths)?,
            events: events(db, paths)?,
            items: items(db, paths)?,
            item_lists: item_lists(db, paths)?,
            item_rules: item_rules(db, paths)?,
            augments: augments(db, paths)?,
        })
    }
}

fn item_lists(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiItemList>> {
    let mut members = crate::tree::ItemListMember::by_list(db)?;
    rows(db, "SELECT id,name FROM item_lists ORDER BY slug", |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?
    .into_iter()
    .map(|(id, name)| {
        Ok(WikiItemList {
            name,
            items: members.remove(&id).unwrap_or_default(),
            file_name: paths.path("item_lists", id)?.display().to_string(),
        })
    })
    .collect()
}

fn item_rules(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiItemRule>> {
    let mut alternatives = crate::tree::ItemRuleAlternative::by_rule(db)?;
    rows(db, "SELECT id,name,requirement FROM item_rules ORDER BY slug", |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<String>>(2)?))
    })?
    .into_iter()
    .map(|(id, name, requirement)| {
        Ok(WikiItemRule {
            name,
            requirement,
            alternatives: alternatives.remove(&id).unwrap_or_default(),
            file_name: paths.path("item_rules", id)?.display().to_string(),
        })
    })
    .collect()
}

fn socket_label_assignments(
    db: &Connection,
    corrections: &crate::corrections::Corrections,
) -> Result<(Vec<PerItemSlotType>, std::collections::BTreeSet<String>)> {
    let relabels = corrections
        .entries
        .iter()
        .filter(|correction| {
            correction.kind == ddo_model::enums::CorrectionKind::ItemSocket && correction.field == "label"
        })
        .collect::<Vec<_>>();
    let declared_types =
        rows(db, "SELECT slug,label,family,variant,qualifier FROM augment_slot_types ORDER BY label", |row| {
            Ok(PerItemSlotType {
                slug: row.get(0)?,
                slot_type: crate::map::augment_slot::AugmentSlotType {
                    label: row.get(1)?,
                    family: row.get(2)?,
                    variant: row.get(3)?,
                    qualifier: row.get(4)?,
                },
            })
        })?;
    let retired = corrections
        .entries
        .iter()
        .filter(|correction| correction.kind == ddo_model::enums::CorrectionKind::ItemSocket)
        .filter_map(|correction| match correction.field.as_str() {
            "label" if correction.from.has_matching_target() => correction.from.as_text(),
            "remove" => correction.socket.as_deref(),
            _ => None,
        })
        .filter(|label| !declared_types.iter().any(|declared| declared.slot_type.label == *label))
        .map(str::to_owned)
        .collect();
    let carriers = rows(db,
        "SELECT DISTINCT t.label,i.name FROM item_augment_slots s JOIN augment_slot_types t ON t.id=s.slot_id JOIN items i ON i.id=s.item_id WHERE i.provenance<>'wiki'",
        |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?)),
    )?;
    let per_item_types = declared_types
        .into_iter()
        .filter(|declared| {
            let targets = relabels
                .iter()
                .filter(|correction| correction.to.as_text() == Some(declared.slot_type.label.as_str()))
                .collect::<Vec<_>>();
            !targets.is_empty()
                && carriers
                    .iter()
                    .filter(|(label, _)| *label == declared.slot_type.label)
                    .all(|(_, name)| targets.iter().any(|correction| correction.name == *name))
        })
        .collect();
    Ok((per_item_types, retired))
}

fn adventure_packs(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiAdventurePack>> {
    rows(
        db,
        "SELECT pack.id, pack.name FROM adventure_packs pack
          WHERE NOT EXISTS (
            SELECT 1 FROM quests his_quest
             WHERE his_quest.pack_id = pack.id AND his_quest.provenance <> 'wiki'
               AND NOT EXISTS (
                 SELECT 1 FROM corrections moved
                  WHERE moved.kind = 'quest' AND moved.field = 'pack'
                    AND (moved.name = his_quest.name OR moved.name IN (
                      SELECT renamed.name FROM corrections renamed
                       WHERE renamed.kind = 'quest' AND renamed.field = 'name'
                         AND json_extract(renamed.to_value, '$') = his_quest.name))))
            AND NOT EXISTS (
              SELECT 1 FROM corrections his_pack
               WHERE (his_pack.kind = 'quest' AND his_pack.field = 'pack'
                      AND json_extract(his_pack.from_value, '$') = pack.name)
                  OR (his_pack.kind = 'adventure_pack' AND his_pack.field = 'name'
                      AND json_extract(his_pack.to_value, '$') = pack.name))
          ORDER BY pack.slug",
        |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)),
    )?
    .into_iter()
    .map(|(id, name)| {
        Ok(WikiAdventurePack { name, file_name: paths.path("adventure_packs", id)?.display().to_string() })
    })
    .collect()
}

fn quests(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiQuest>> {
    rows(db, "SELECT q.*, p.name AS pack, patron.name AS patron FROM quests q LEFT JOIN adventure_packs p ON p.id=q.pack_id LEFT JOIN patrons patron ON patron.id=q.patron_id WHERE q.provenance='wiki' ORDER BY q.id", |row| {
        Ok((row.get::<_, i64>("id")?, WikiQuest {
            name: row.get("name")?,
            pack: row.get("pack")?,
            patron: row.get("patron")?,
            level: row.get("level")?,
            epic_level: row.get("epic_level")?,
            favor: row.get("favor")?,
            is_raid: Some(row.get("is_raid")?),
            difficulties: Some(serde_json::from_str(&row.get::<_, String>("difficulties")?).map_err(|error| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error)))?),
            file_name: String::new(),
        }))
    })?.into_iter().map(|(id, mut quest)| { quest.file_name=paths.path("quests",id)?.display().to_string(); Ok(quest) }).collect()
}

fn quest_loot(db: &Connection, paths: &DataFilePaths) -> Result<Vec<QuestLoot>> {
    let mut quests = BTreeMap::new();
    for (id, name, owner_kind, owner_name, loot_type, chest, rare, listed) in rows(db,
        "SELECT q.id,q.name,d.owner_kind,COALESCE(i.name,a.name),d.loot_type,d.chest,d.is_rare,(d.drop_text_segment IS NULL OR COALESCE(i.provenance, a.provenance) = 'wiki') FROM quest_drops d JOIN quests q ON q.id=d.quest_id LEFT JOIN items i ON d.owner_kind='item' AND i.id=d.owner_id LEFT JOIN augments a ON d.owner_kind='augment' AND a.id=d.owner_id WHERE d.is_rare=1 OR (d.drop_text_segment IS NULL OR COALESCE(i.provenance, a.provenance) = 'wiki') ORDER BY q.id,d.id",
        |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?,r.get::<_,bool>(6)?,r.get::<_,bool>(7)?)))? {
        let quest = quests.entry(id).or_insert_with(|| QuestLoot { name, rare:Vec::new(),rare_augments:Vec::new(),items:Vec::new(),augments:Vec::new(),file_name:String::new() });
        quest.file_name=paths.path("quests",id)?.display().to_string();
        if listed {
            let drop = ListedDrop::Described(DescribedListedDrop { name:owner_name.clone(),loot_type:Some(loot_type),chest:chest.clone() });
            if owner_kind=="item" { quest.items.push(drop); } else { quest.augments.push(drop); }
        }
        if rare {
            let drop = match chest { Some(chest)=>RareDrop::InChest(RareDropInChest {name:owner_name,chest}), None=>RareDrop::Named(owner_name) };
            if owner_kind=="item" {quest.rare.push(drop);} else {quest.rare_augments.push(drop);}
        }
    }
    Ok(quests.into_values().collect())
}

fn quest_chains(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiQuestChain>> {
    let mut quests=groups(db,"SELECT l.chain_id,q.name FROM quest_chain_quests l JOIN quests q ON q.id=l.quest_id ORDER BY l.chain_id,l.sort_order",|r| Ok((r.get(0)?,r.get::<_,String>(1)?)))?;
    let mut rewards=groups(db,"SELECT l.chain_id,i.name,l.is_rare FROM quest_chain_rewards l JOIN items i ON l.owner_kind='item' AND i.id=l.owner_id ORDER BY l.chain_id,l.id",|r| Ok((r.get(0)?,QuestChainReward::Described(DescribedQuestChainReward {name:r.get(1)?,rare:r.get(2)?}))))?;
    rows(db,"SELECT s.id,s.name,s.wiki_url,p.name FROM quest_chains s LEFT JOIN adventure_packs p ON p.id=s.pack_id ORDER BY s.id",|r|Ok((r.get::<_,i64>(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?.into_iter().map(|(id,name,wiki_url,pack)| Ok(WikiQuestChain {name,wiki_url,pack,quests:quests.remove(&id).unwrap_or_default(),rewards:rewards.remove(&id).unwrap_or_default(),file_name:paths.path("quest_chains",id)?.display().to_string()})).collect()
}

fn sagas(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiSaga>> {
    let mut quests = groups(
        db,
        "SELECT l.saga_id,q.name FROM saga_quests l JOIN quests q ON q.id=l.quest_id ORDER BY l.saga_id,l.sort_order",
        |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
    )?;
    let mut rewards=groups(db,"SELECT l.saga_id,i.name,l.is_rare,l.tier FROM saga_rewards l JOIN items i ON l.owner_kind='item' AND i.id=l.owner_id ORDER BY l.saga_id,l.id",|r| Ok((r.get(0)?,SagaReward::Described(DescribedSagaReward {name:r.get(1)?,rare:r.get(2)?,tier:r.get(3)?}))))?;
    rows(
        db,
        "SELECT s.id,s.name,s.wiki_url,p.name FROM sagas s LEFT JOIN adventure_packs p ON p.id=s.pack_id ORDER BY s.id",
        |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?
    .into_iter()
    .map(|(id, name, wiki_url, pack)| {
        Ok(WikiSaga {
            name,
            wiki_url,
            pack,
            quests: quests.remove(&id).unwrap_or_default(),
            rewards: rewards.remove(&id).unwrap_or_default(),
            file_name: paths.path("sagas", id)?.display().to_string(),
        })
    })
    .collect()
}

fn vendors(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiVendor>> {
    let mut prices = crate::vendor_prices::prices_by_offer(db)?;
    let mut items = BTreeMap::<i64, Vec<VendorItem>>::new();
    for (offer_id, vendor_id, item_id, name) in rows(db,
        "SELECT offer.id,offer.vendor_id,item.id,item.name FROM vendor_offers offer JOIN items item ON offer.owner_kind='item' AND item.id=offer.owner_id ORDER BY offer.vendor_id,offer.id",
        |row| Ok((row.get::<_,i64>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?,row.get::<_,String>(3)?)),
    )? {
        items.entry(vendor_id).or_default().push(VendorItem {
            name,
            price: prices.remove(&offer_id).unwrap_or_default(),
            file_name: paths.path("items", item_id)?.display().to_string(),
        });
    }
    rows(
        db,
        "SELECT v.id,v.name,v.wiki_url,v.location,p.name,q.name,e.name
        FROM vendors v LEFT JOIN adventure_packs p ON p.id=v.pack_id
        LEFT JOIN quests q ON q.id=v.quest_id LEFT JOIN events e ON e.id=v.event_id ORDER BY v.id",
        |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
    )?
    .into_iter()
    .map(|(id, name, wiki_url, location, pack, quest, event)| {
        Ok(WikiVendor {
            name,
            wiki_url,
            location,
            pack,
            quest,
            event,
            items: items.remove(&id).unwrap_or_default(),
            file_name: paths.path("vendors", id)?.display().to_string(),
        })
    })
    .collect()
}

fn events(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiEvent>> {
    let mut items=groups(db,"SELECT e.event_id,i.name FROM event_rewards e JOIN items i ON e.owner_kind='item' AND i.id=e.owner_id ORDER BY e.event_id,e.id",|r| Ok((r.get(0)?,r.get::<_,String>(1)?)))?;
    rows(db, "SELECT id,name,wiki_url FROM events ORDER BY id", |r| Ok((r.get::<_, i64>(0)?, r.get(1)?, r.get(2)?)))?
        .into_iter()
        .map(|(id, name, wiki_url)| {
            Ok(WikiEvent {
                name,
                wiki_url,
                items: items.remove(&id).unwrap_or_default(),
                file_name: paths.path("events", id)?.display().to_string(),
            })
        })
        .collect()
}

fn crafting_unlocks(db: &Connection, owner_column: &str) -> Result<BTreeMap<i64, Vec<CraftingUnlock>>> {
    groups(db, &format!("SELECT u.{owner_column},u.kind,q.name,p.name,pack.name,i.name,c.name,f.name,COALESCE(i.variant,c.variant),u.value,u.text FROM crafting_unlocks u LEFT JOIN quests q ON q.id=u.quest_id LEFT JOIN patrons p ON p.id=u.patron_id LEFT JOIN adventure_packs pack ON pack.id=u.pack_id LEFT JOIN items i ON i.id=u.item_id LEFT JOIN crafting_ingredients c ON c.id=u.crafting_ingredient_id LEFT JOIN feats f ON f.id=u.feat_id WHERE u.{owner_column} IS NOT NULL ORDER BY u.{owner_column},u.sort_order"), |row| Ok((row.get(0)?, CraftingUnlock {kind:ddo_model::enums::CraftingUnlockKind::parse(&row.get::<_,String>(1)?).expect("unlock kind constrained by schema"),quest:row.get(2)?,patron:row.get(3)?,pack:row.get(4)?,item:row.get(5)?,crafting_ingredient:row.get(6)?,feat:row.get(7)?,variant:row.get(8)?,value:row.get(9)?,text:row.get(10)?})))
}

fn crafting_stations(db: &Connection) -> Result<Vec<CraftingStation>> {
    let mut unlocks = crafting_unlocks(db, "station_id")?;
    rows(db, "SELECT s.id,s.name,s.variant,s.kind,s.place,q.name FROM crafting_stations s LEFT JOIN quests q ON q.id=s.quest_id ORDER BY s.sort_order,s.id", |row| {
        let id = row.get::<_,i64>(0)?;
        let kind = row.get::<_,String>(3)?;
        Ok(CraftingStation {name:row.get(1)?,variant:row.get(2)?,kind:ddo_model::enums::StationKind::parse(&kind).expect("station kind constrained by schema"),place:row.get(4)?,quest:row.get(5)?,unlocks:unlocks.remove(&id).unwrap_or_default()})
    })
}

fn ingredient_cost(row: &Row<'_>) -> rusqlite::Result<IngredientCost> {
    use ddo_model::enums::CostLineKind;
    let kind = CostLineKind::parse(&row.get::<_, String>("kind")?).expect("cost kind comes from the model");
    let name = Some(row.get::<_, String>("name")?);
    let mut cost = IngredientCost {
        ingredient: None,
        item: None,
        item_list: None,
        item_rule: None,
        variant: row.get("variant")?,
        quantity: row.get("quantity")?,
    };
    match kind {
        CostLineKind::Ingredient | CostLineKind::VendorCurrency => cost.ingredient = name,
        CostLineKind::Item => cost.item = name,
        CostLineKind::ItemList => cost.item_list = name,
        CostLineKind::ItemRule => cost.item_rule = name,
    }
    Ok(cost)
}

fn crafting_source_reasons(db: &Connection, paths: &DataFilePaths) -> Result<Vec<CraftingSourceReason>> {
    rows(db, "SELECT item.id,item.name,system.name,output.no_recipe_reason FROM crafting_outputs output JOIN items item ON output.owner_kind='item' AND item.id=output.owner_id JOIN crafting_systems system ON system.id=output.crafting_system_id WHERE output.no_recipe_reason IS NOT NULL ORDER BY item.id,system.id",
         |row| Ok((row.get::<_, i64>(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .into_iter().map(|(id,item,system,no_recipe_reason)| Ok(CraftingSourceReason { item,system,no_recipe_reason,file_name:paths.path("items",id)?.display().to_string() })).collect()
}

fn crafting_systems(db: &Connection, paths: &DataFilePaths) -> Result<Vec<CraftingSystem>> {
    let mut recipe_groups = crafting_recipe_groups(db)?;
    let mut stations = groups(db, "SELECT l.system_id,s.name,s.variant,l.note FROM crafting_system_stations l JOIN crafting_stations s ON s.id=l.station_id ORDER BY l.system_id,l.sort_order", |row| Ok((row.get(0)?, CraftingSystemStation {name:row.get(1)?,variant:row.get(2)?,note:row.get(3)?})))?;
    let mut unlocks = crafting_unlocks(db, "system_id")?;
    let mut recipe_unlocks = crafting_unlocks(db, "recipe_id")?;
    let mut families =
        groups(db, "SELECT system_id,family FROM crafting_system_families ORDER BY system_id,rowid", |r| {
            Ok((r.get(0)?, r.get::<_, String>(1)?))
        })?;
    let mut augments=groups(db,"SELECT r.recipe_id,a.name FROM crafting_recipe_augments r JOIN augments a ON a.id=r.augment_id ORDER BY r.recipe_id,r.sort_order",|r|Ok((r.get(0)?,r.get::<_,String>(1)?)))?;
    let mut costs = groups(
        db,
        &format!(
        "SELECT cost.recipe_id,{},cost.quantity,COALESCE(accepted_ingredient.variant,accepted_item.variant) AS variant
         FROM (SELECT *,NULL AS currency_id FROM crafting_recipe_ingredients) cost {}
         ORDER BY cost.recipe_id,cost.sort_order",
        ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
        ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str(),
    ),
        |row| Ok((row.get("recipe_id")?, ingredient_cost(row)?)),
    )?;
    let mut items = groups(db,"SELECT link.recipe_id,item.name FROM crafting_recipe_items link JOIN items item ON item.id=link.item_id ORDER BY link.recipe_id,link.sort_order",|row| Ok((row.get(0)?,row.get::<_,String>(1)?)))?;
    let mut recipes = BTreeMap::<i64, Vec<CraftingRecipe>>::new();
    for (id,system,tier,grants_slot,option,note,recipe_group,yields_ingredient,yields_variant) in rows(db,"SELECT r.id,r.system_id,r.tier,g.label,r.option,r.note,recipe_group.name,i.name,i.variant FROM crafting_recipes r LEFT JOIN augment_slot_types g ON g.id=r.grants_slot_id LEFT JOIN crafting_recipe_groups recipe_group ON recipe_group.id=r.recipe_group_id LEFT JOIN crafting_ingredients i ON i.id=r.yields_ingredient_id ORDER BY r.system_id,r.sort_order",|r|Ok((r.get::<_,i64>(0)?,r.get::<_,i64>(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?,r.get(7)?,r.get(8)?)))? {
        recipes.entry(system).or_default().push(CraftingRecipe{tier,grants_slot,option,note,recipe_group,yields_ingredient,yields_variant,items:items.remove(&id).unwrap_or_default(),augments:augments.remove(&id).unwrap_or_default(),cost:costs.remove(&id).unwrap_or_default(),unlocks:recipe_unlocks.remove(&id).unwrap_or_default()});
    }
    rows(db,"SELECT s.id,s.name,s.page,p.name,s.slot_order FROM crafting_systems s LEFT JOIN adventure_packs p ON p.id=s.pack_id ORDER BY s.id",|r|Ok((r.get::<_,i64>(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get::<_,Option<String>>(4)?.map(|text| ddo_model::enums::CraftingSlotOrder::parse(&text).expect("slot order constrained by schema")))))?.into_iter().map(|(id,name,wiki_url,pack,slot_order)|Ok(CraftingSystem{name,wiki_url,pack,slot_order,families:families.remove(&id).unwrap_or_default(),recipes:recipes.remove(&id).unwrap_or_default(),stations:stations.remove(&id).unwrap_or_default(),unlocks:unlocks.remove(&id).unwrap_or_default(),recipe_groups:recipe_groups.remove(&id).unwrap_or_default(),file_name:paths.path("crafting_systems",id)?.display().to_string()})).collect()
}

fn crafting_recipe_groups(db: &Connection) -> Result<BTreeMap<i64, Vec<CraftingRecipeGroup>>> {
    let mut effects = groups(db,"SELECT l.recipe_group_id,e.name,b.name,l.alias,l.value,l.value2,s.name FROM crafting_recipe_group_effects l JOIN effects e ON e.id=l.effect_id LEFT JOIN bonus_types b ON b.id=l.bonus_type_id LEFT JOIN equipment_slots s ON s.id=l.equipment_slot_id ORDER BY l.recipe_group_id,l.sort_order",|row|Ok((row.get(0)?,CraftingRecipeGroupEffect {effect:row.get(1)?,bonus_type:row.get(2)?,alias:row.get(3)?,value:row.get(4)?,value2:row.get(5)?,equipment_slot:row.get(6)?})))?;
    let mut costs = groups(db, &format!(
        "SELECT cost.recipe_group_id,cost.tier,{},cost.quantity,COALESCE(accepted_ingredient.variant,accepted_item.variant) AS variant
         FROM (SELECT *,NULL AS currency_id FROM crafting_recipe_group_costs) cost {}
         ORDER BY cost.recipe_group_id,cost.sort_order",
        ddo_model::schema::COST_LINE_REFERENCE_COLUMNS.as_str(),
        ddo_model::schema::COST_LINE_REFERENCE_JOINS.as_str(),
    ), |row| Ok((row.get("recipe_group_id")?, CraftingRecipeGroupCost { tier: row.get("tier")?, cost: ingredient_cost(row)? })))?;
    for group_costs in costs.values_mut() {
        group_costs.sort_by_key(|cost| ddo_model::enums::CraftingTier::sort_key(&cost.tier));
    }
    let mut modifiers = crate::tree::modifier_rows_by_owner(db)?;
    groups(db,"SELECT s.id,s.system_id,s.name,t.label,s.is_random,s.consumed_outputs FROM crafting_recipe_groups s LEFT JOIN augment_slot_types t ON t.id=s.slot_id ORDER BY s.system_id,s.sort_order",|row| {
        let id = row.get::<_,i64>(0)?;
        Ok((row.get(1)?,CraftingRecipeGroup {name:row.get(2)?,slot:row.get(3)?,is_random:row.get(4)?,consumed_outputs:row.get(5)?,effects:effects.remove(&id).unwrap_or_default(),costs:costs.remove(&id).unwrap_or_default(),modifiers:modifiers.remove(&("crafting_recipe_group".into(),id)).unwrap_or_default()}))
    })
}

#[derive(Default)]
struct WikiEffects {
    bonuses: Vec<WikiBonus>,
    effects: Vec<WikiNamedEffect>,
}

fn effects(db: &Connection, table: &str, owner: &str) -> Result<BTreeMap<i64, WikiEffects>> {
    let mut owners = BTreeMap::<i64, WikiEffects>::new();
    let sql=format!("SELECT l.{owner}_id,e.name,e.is_stat,e.is_group,l.value,l.value2,b.name,e.description_template,CASE WHEN EXISTS (SELECT 1 FROM effect_bonuses WHERE effect_id=e.id) THEN e.name ELSE e.verbose_name_template END FROM {owner}_effects l JOIN {table} o ON o.id=l.{owner}_id JOIN effects e ON e.id=l.effect_id LEFT JOIN bonus_types b ON b.id=l.bonus_type_id WHERE o.provenance='wiki' ORDER BY l.{owner}_id,l.sort_order");
    for (id, name, is_stat, is_group, value, value2, bonus_type, description, title) in rows(db, &sql, |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, bool>(2)?,
            r.get::<_, bool>(3)?,
            r.get::<_, Option<i64>>(4)?,
            r.get::<_, Option<i64>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
            r.get::<_, String>(8)?,
        ))
    })? {
        let owner = owners.entry(id).or_default();
        if let (Some(value), Some(bonus_type)) = (value, bonus_type) {
            owner.bonuses.push(WikiBonus {
                stat: is_stat.then(|| name.clone()),
                group: is_group.then(|| name.clone()),
                effect: (!is_stat && !is_group).then_some(name),
                bonus_type,
                value,
                value2,
            });
        } else {
            anyhow::ensure!(
                !is_stat && !is_group && value2.is_none(),
                "wiki effect {name:?} cannot be reconstructed from its amounts and type"
            );
            owner.effects.push(WikiNamedEffect { name: title, description, value, target: None });
        }
    }
    Ok(owners)
}

fn items(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiItem>> {
    let mut effects = effects(db, "items", "item")?;
    let mut clickies = crate::tree::ItemClickie::rows_by_item(db)?;
    let mut modifiers = crate::tree::modifier_rows_by_owner(db)?;
    let mut sockets=groups(db,"SELECT l.item_id,s.label FROM item_augment_slots l JOIN augment_slot_types s ON s.id=l.slot_id ORDER BY l.item_id,l.sort_order",|r|Ok((r.get(0)?,r.get::<_,String>(1)?)))?;
    let mut bypass = groups(db, "SELECT item_id,bypass FROM item_dr_bypass ORDER BY item_id,rowid", |r| {
        Ok((r.get(0)?, r.get::<_, String>(1)?))
    })?;
    let mut weapons = rows(db, "SELECT * FROM item_weapon_stats", |r| {
        Ok((
            r.get::<_, i64>("item_id")?,
            WikiWeaponStats {
                damage_dice_count: r.get("base_dice_count")?,
                damage_dice_sides: r.get("base_dice_sides")?,
                damage_dice_bonus: r.get("base_dice_bonus")?,
                damage_multiplier: r.get("damage_multiplier")?,
                critical_threat_range: r.get("critical_threat_range")?,
                critical_multiplier: r.get("critical_multiplier")?,
                attack_modifier: r.get("attack_modifier")?,
                damage_modifier: r.get("damage_modifier")?,
                handedness: r.get("handedness")?,
                dr_bypass: Vec::new(),
            },
        ))
    })?
    .into_iter()
    .collect::<BTreeMap<_, _>>();
    let mut armor = rows(db, "SELECT * FROM item_armor_stats", |r| {
        Ok((
            r.get::<_, i64>("item_id")?,
            WikiArmorStats {
                armor_type: r.get("armor_type")?,
                armor_bonus: r.get("armor_bonus")?,
                max_dex_bonus: r.get("max_dex_bonus")?,
                arcane_spell_failure: r.get("arcane_spell_failure")?,
                armor_check_penalty: r.get("armor_check_penalty")?,
                shield_bonus: r.get("shield_bonus")?,
                damage_reduction: r.get("damage_reduction")?,
                mithral_body: r.get("mithral_body")?,
                adamantine_body: r.get("adamantine_body")?,
            },
        ))
    })?
    .into_iter()
    .collect::<BTreeMap<_, _>>();
    rows(db,"SELECT i.*,s.name AS slot,m.name AS material FROM items i JOIN equipment_slots s ON s.id=i.slot_id LEFT JOIN item_materials m ON m.id=i.material_id WHERE i.provenance='wiki' ORDER BY i.id",|r|Ok((r.get::<_,i64>("id")?,WikiItem{
        name:r.get("name")?,wiki_url:r.get("wiki_url")?,slot:r.get("slot")?,category:r.get("item_category")?,item_type:r.get("item_type")?,minimum_level:r.get("minimum_level")?,enhancement_bonus:r.get("enhancement_bonus")?,material:r.get("material")?,race_required:r.get("race_required")?,description:r.get("description")?,drop_location:r.get("drop_location")?,set:r.get("set_bonus")?,accepts_sentience:r.get("accepts_sentience")?,is_minor_artifact:r.get("is_minor_artifact")?,
        augment_slots:Vec::new(),bonuses:Vec::new(),effects:Vec::new(),clickies:Vec::new(),modifiers:Vec::new(),weapon:None,armor:None,file_name:String::new()
    })))?.into_iter().map(|(id,mut item)|{
        item.file_name=paths.path("items",id)?.display().to_string();
        let grants=effects.remove(&id).unwrap_or_default();
        item.bonuses=grants.bonuses;item.effects=grants.effects;
        item.clickies=clickies.remove(&id).unwrap_or_default();
        item.modifiers=modifiers.remove(&("item".into(),id)).unwrap_or_default();
        item.augment_slots=sockets.remove(&id).unwrap_or_default();
        item.weapon=weapons.remove(&id).map(|mut weapon|{weapon.dr_bypass=bypass.remove(&id).unwrap_or_default();weapon});
        item.armor=armor.remove(&id);
        Ok(item)
    }).collect()
}

fn augments(db: &Connection, paths: &DataFilePaths) -> Result<Vec<WikiAugment>> {
    let mut effects = effects(db, "augments", "augment")?;
    let mut slots=groups(db,"SELECT l.augment_id,s.label FROM augment_slots l JOIN augment_slot_types s ON s.id=l.slot_id ORDER BY l.augment_id,l.rowid",|r|Ok((r.get(0)?,r.get::<_,String>(1)?)))?;
    rows(db, "SELECT * FROM augments WHERE provenance='wiki' ORDER BY id", |r| {
        Ok((
            r.get::<_, i64>("id")?,
            WikiAugment {
                name: r.get("name")?,
                family: r.get("family")?,
                min_level: r.get("min_level")?,
                description: r.get("description")?,
                effect_description: r.get("effect_description")?,
                set: r.get("set_bonus")?,
                slots: Vec::new(),
                bonuses: Vec::new(),
                effects: Vec::new(),
                file_name: String::new(),
            },
        ))
    })?
    .into_iter()
    .map(|(id, mut augment)| {
        augment.file_name = paths.path("augments", id)?.display().to_string();
        let grants = effects.remove(&id).unwrap_or_default();
        augment.bonuses = grants.bonuses;
        augment.effects = grants.effects;
        augment.slots = slots.remove(&id).unwrap_or_default();
        Ok(augment)
    })
    .collect()
}
