use super::super::file_types::*;
use crate::tree::tables::Modifier;
use anyhow::{ensure, Context, Result};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Armor in "item_armor_stats" {
        keys { item_id: i64 }
        fields {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            adamantine_body: Option<i64> => adamantine_body,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            arcane_spell_failure: Option<i64> => arcane_spell_failure,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            armor_bonus: Option<i64> => armor_bonus,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            armor_check_penalty: Option<i64> => armor_check_penalty,
            armor_type: String => armor_type,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            damage_reduction: Option<i64> => damage_reduction,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            max_dex_bonus: Option<i64> => max_dex_bonus,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            mithral_body: Option<i64> => mithral_body,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            shield_bonus: Option<i64> => shield_bonus,
        }
    }
}

pub(crate) type ItemCitation = super::super::Citation;

database_record! {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemClickie in "item_clickies" {
        keys { item_id: i64, sort_order: i64 }
        fields {
            name: String => name,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            clickie: Option<String> => clickie_id [optional_reference "clickies"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            spell: Option<String> => spell_id [optional_reference "spells"],
        }
    }
}

impl ItemClickie {
    pub(crate) fn rows_by_item(db: &Connection) -> Result<BTreeMap<i64, Vec<Self>>> {
        let mut select =
            db.prepare(&format!("SELECT {} FROM item_clickies ORDER BY item_id,sort_order", Self::select_columns()))?;
        let mut rows = BTreeMap::<i64, Vec<Self>>::new();
        for row in select.query_map([], |row| Ok((row.get("item_id")?, Self::from_row(row)?)))? {
            let (item_id, clickie) = row?;
            rows.entry(item_id).or_default().push(clickie);
        }
        Ok(rows)
    }

    pub(crate) fn write_clickie(&self, db: &Connection, item_id: i64, position: i64) -> Result<()> {
        self.insert(db, item_id, position)?;
        Ok(())
    }
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemDrBypass in "item_dr_bypass" {
        keys { item_id: i64 }
        fields {
            bypass: String => bypass,
        }
    }
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemEffect in "item_effects" {
        keys { item_id: i64, sort_order: i64 }
        fields {
            name: String => effect_id [reference "effects"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            alias: Option<String> => alias,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            bonus_type: Option<String> => bonus_type_id [optional_reference "bonus_types"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            value: Option<i64> => value,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            value2: Option<i64> => value2,
        }
    }
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemOptionNoRecipeReason in "item_option_no_recipe_reasons" {
        keys { item_id: i64, sort_order: i64, option_set_id: i64, option_id: i64 }
        fields {
            no_recipe_reason: String => no_recipe_reason,
        }
        projected {
            option: String => "(SELECT name FROM socket_options WHERE id=item_option_no_recipe_reasons.option_id)",
        }
    }
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Socket in "item_augment_slots" {
        context { option_set_id: Option<i64> }
        keys { item_id: i64, sort_order: i64 }
        fields {
            slot: String => slot_id [reference "augment_slot_types" "label"],
            #[serde(default, rename = "set", skip_serializing_if = "Option::is_none")]
            option_set: Option<String> => option_set_id [resolved_reference "socket_option_sets" option_set_id],
        }
        projected {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            set_variant: Option<String> => "(SELECT variant FROM socket_option_sets WHERE id=item_augment_slots.option_set_id)",
        }
        attached {
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            option_without_recipe: Vec<ItemOptionNoRecipeReason>,
        }
    }
}

impl Socket {
    pub(in crate::tree) fn named_set(&self) -> std::result::Result<Option<&str>, String> {
        if self.option_set.is_none() && self.set_variant.is_some() {
            return Err("socket set_variant requires set".into());
        }
        Ok(self.option_set.as_deref())
    }
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-source-reference" = true))]
pub(crate) struct ItemSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) no_recipe_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chest: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) price: Vec<crate::vendor_prices::VendorPrice>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub(crate) is_rare: bool,
    pub(crate) kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) loot_type: Option<String>,
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) unconfirmed_price_from: Option<String>,
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct Weapon in "item_weapon_stats" {
        keys { item_id: i64, damage: Option<String>, critical: Option<String> }
        fields {
            #[serde(default, skip_serializing_if = "Option::is_none")]
            attack_modifier: Option<String> => attack_modifier,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            base_dice_bonus: Option<i64> => base_dice_bonus,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            base_dice_count: Option<i64> => base_dice_count,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            base_dice_sides: Option<i64> => base_dice_sides,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            critical_multiplier: Option<i64> => critical_multiplier,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            critical_threat_range: Option<i64> => critical_threat_range,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            damage_modifier: Option<String> => damage_modifier,
            #[serde(default, skip_serializing_if = "Option::is_none")]
            damage_multiplier: Option<f64> => damage_multiplier,
            handedness: String => handedness,
            weapon_type: String => weapon_type_id [reference "weapon_types"],
        }
    }
}

database_record! {
    #[derive(Debug, Serialize, Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub(crate) struct ItemFile in "items" {
        keys { id: i64, slug: &str }
        fields {
            name: String => name [correctable],
            #[serde(default, skip_serializing_if = "crate::tree::file_types::is_false")]
            is_wiki_only: bool => provenance [wiki_only],
            #[serde(default, skip_serializing_if = "is_false")]
            accepts_sentience: bool => accepts_sentience [correctable],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            description: Option<String> => description [correctable],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            drop_location: Option<String> => drop_location [correctable] [trimmed],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            enhancement_bonus: Option<i64> => enhancement_bonus [correctable],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            icon: Option<String> => icon [correctable] [image ""],
            #[serde(default, skip_serializing_if = "is_false")]
            is_legacy: bool => is_legacy [correctable],
            #[serde(default, skip_serializing_if = "is_false")]
            is_minor_artifact: bool => is_minor_artifact [correctable],
            item_category: ItemCategoryFile => item_category [correctable] [enum_text],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            item_type: Option<String> => item_type [correctable],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            material: Option<String> => material_id [correctable] [optional_reference "item_materials"],
            minimum_level: i64 => minimum_level [correctable],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            race_required: Option<String> => race_required [correctable],
            slot: String => slot_id [correctable] [reference "equipment_slots"],
            #[serde(default, skip_serializing_if = "Option::is_none")]
            wiki_url: Option<String> => wiki_url [wiki "items"],
        }
        attached {
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            armor: Vec<Armor>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            citation: Vec<ItemCitation>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            clickie: Vec<ItemClickie>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            dr_bypass: Vec<ItemDrBypass>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            effect: Vec<ItemEffect>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            modifier: Vec<Modifier>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            removed: Vec<super::super::RemovedEntry>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            ddobuilder_correction: Vec<super::super::DdobuilderCorrection>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            game_bug_correction: Vec<crate::tree::GameBugCorrection>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            verification_request: Vec<crate::tree::VerificationRequest>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            socket: Vec<Socket>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            source: Vec<ItemSource>,
            #[serde(default, skip_serializing_if = "Vec::is_empty")]
            weapon: Vec<Weapon>,
        }
        derived_corrections {
            MEMBERSHIP_CORRECTIONS { set_bonus => set_bonus [SetName true] }
        }
    }

}

impl ItemFile {
    pub(in crate::tree) fn insert_modifiers(&self, db: &Connection, path: &Path, id: i64) -> Result<usize> {
        self.modifier.iter().enumerate().try_fold(0, |count, (position, modifier)| {
            modifier
                .write_modifier(db, "item", id, position as i64)
                .map(|written| count + written)
                .with_context(|| format!("{}: item modifier", path.display()))
        })
    }

    pub(in crate::tree) fn file_text(&self) -> anyhow::Result<String> {
        super::super::typed_file_text(self)
    }

    pub(in crate::tree) fn all_from_rows(
        db: &Connection,
        annotations: &super::super::annotations::EntityAnnotations,
        notes: &super::super::export::CorrectionNoteIndex,
        source_rows: &mut super::super::sources::SourcesByOwner,
        modifier_rows: &mut super::super::ModifierRowsByOwner,
    ) -> Result<BTreeMap<i64, Self>> {
        let mut files = BTreeMap::new();
        let mut select = db.prepare(&format!("SELECT {} FROM items ORDER BY id", Self::select_columns()))?;
        for row in select.query_map([], |row| Ok((row.get::<_, i64>("id")?, Self::from_row(row)?)))? {
            let (id, mut file) = row?;
            if let Some(annotation) = annotations.entity("items", id) {
                file.attach_annotations(annotations, id);
                file.removed.clone_from(&annotation.removed);
            }
            file.ddobuilder_correction.extend(notes.for_entity("items", &file.name));
            files.insert(id, file);
        }
        let mut select =
            db.prepare(&format!("SELECT {} FROM item_armor_stats ORDER BY item_id", Armor::select_columns()))?;
        for row in select.query_map([], |row| Ok((row.get::<_, i64>("item_id")?, Armor::from_row(row)?)))? {
            let (id, armor) = row?;
            files.get_mut(&id).with_context(|| format!("armor has no item {id}"))?.armor.push(armor);
        }
        let mut bypasses = db.prepare(&format!(
            "SELECT {} FROM item_dr_bypass ORDER BY item_id, rowid",
            ItemDrBypass::select_columns()
        ))?;
        for row in bypasses.query_map([], |row| Ok((row.get::<_, i64>("item_id")?, ItemDrBypass::from_row(row)?)))? {
            let (id, bypass) = row?;
            files.get_mut(&id).context("bypass has no item")?.dr_bypass.push(bypass);
        }
        let mut select =
            db.prepare(&format!("SELECT {} FROM item_weapon_stats ORDER BY item_id", Weapon::select_columns()))?;
        for row in select.query_map([], |row| Ok((row.get::<_, i64>("item_id")?, Weapon::from_row(row)?)))? {
            let (id, weapon) = row?;
            files.get_mut(&id).with_context(|| format!("weapon has no item {id}"))?.weapon.push(weapon);
        }
        let mut select = db.prepare(&format!(
            "SELECT {} FROM item_effects ORDER BY item_id, sort_order",
            ItemEffect::select_columns()
        ))?;
        for row in select.query_map([], |row| Ok((row.get::<_, i64>("item_id")?, ItemEffect::from_row(row)?)))? {
            let (id, effect) = row?;
            files.get_mut(&id).with_context(|| format!("effect link has no item {id}"))?.effect.push(effect);
        }
        for (id, clickies) in ItemClickie::rows_by_item(db)? {
            files.get_mut(&id).with_context(|| format!("clickie has no item {id}"))?.clickie = clickies;
        }
        let mut sockets = db.prepare(&format!(
            "SELECT {} FROM item_augment_slots ORDER BY item_id, sort_order",
            Socket::select_columns()
        ))?;
        let mut socket_locations = BTreeMap::new();
        for row in sockets.query_map([], |row| {
            Ok((row.get::<_, i64>("item_id")?, row.get::<_, i64>("sort_order")?, Socket::from_row(row)?))
        })? {
            let (id, order, socket) = row?;
            let sockets = &mut files.get_mut(&id).context("socket has no item")?.socket;
            socket_locations.insert((id, order), sockets.len());
            sockets.push(socket);
        }
        let mut reasons = db.prepare(&format!(
            "SELECT {} FROM item_option_no_recipe_reasons ORDER BY item_id,sort_order,(SELECT name FROM socket_options WHERE id=option_id)",
            ItemOptionNoRecipeReason::select_columns()
        ))?;
        for row in reasons.query_map([], |row| {
            Ok((
                row.get::<_, i64>("item_id")?,
                row.get::<_, i64>("sort_order")?,
                ItemOptionNoRecipeReason::from_row(row)?,
            ))
        })? {
            let (item, position, reason) = row?;
            files.get_mut(&item).context("reason has no item")?.socket[socket_locations[&(item, position)]]
                .option_without_recipe
                .push(reason);
        }
        for (id, entries) in std::mem::take(&mut source_rows.items) {
            let file = files.get_mut(&id).with_context(|| format!("sources have no item {id}"))?;
            if let Some(drop_location) = &file.drop_location {
                if let Some(raw_segment) = entries
                    .iter()
                    .filter_map(|source| source.drop_text_segment.as_deref())
                    .find(|segment| segment.trim_end() == drop_location && segment.len() > drop_location.len())
                {
                    file.drop_location = Some(raw_segment.to_string());
                }
            }
            file.source = entries
                .into_iter()
                .map(|source| ItemSource {
                    no_recipe_reason: source.no_recipe_reason,
                    chest: source.chest,
                    unconfirmed_price_from: source.unconfirmed_price_from,
                    price: source.price,
                    is_rare: source.is_rare,
                    kind: source.kind,
                    tier: source.tier,
                    loot_type: source.loot_type,
                    name: source.name,
                })
                .collect();
        }
        let item_modifier_keys = modifier_rows.keys().filter(|(kind, _)| kind == "item").cloned().collect::<Vec<_>>();
        for key in item_modifier_keys {
            let entries = modifier_rows.remove(&key).context("item modifier group disappeared")?;
            let file = files.get_mut(&key.1).with_context(|| format!("modifiers have no item {}", key.1))?;
            for record in entries {
                file.modifier.push(record);
            }
        }
        Ok(files)
    }

    pub(in crate::tree) fn insert_sockets(&self, db: &Connection, path: &Path, id: i64) -> Result<usize> {
        for (position, socket) in self.socket.iter().enumerate() {
            let location = || format!("{}: [[socket]] {}", path.display(), position + 1);
            let set = socket
                .named_set()
                .map_err(anyhow::Error::msg)
                .with_context(location)?
                .map(|name| {
                    crate::tree::crafting::socket_option_set_id(db, &socket.slot, name, socket.set_variant.as_deref())
                })
                .transpose()
                .with_context(location)?;
            socket
                .insert(db, set, id, position as i64)
                .with_context(|| format!("{}: socket {:?}", path.display(), socket.slot))?;
        }
        Ok(self.socket.len())
    }

    pub(in crate::tree) fn insert_clickies(&self, db: &Connection, path: &Path, id: i64) -> Result<usize> {
        for (position, clickie) in self.clickie.iter().enumerate() {
            clickie.insert(db, id, position as i64).with_context(|| format!("{}: item clickie", path.display()))?;
        }
        Ok(self.clickie.len())
    }

    pub(in crate::tree) fn insert_option_no_recipe_reasons(
        &self,
        db: &Connection,
        choices: &crate::tree::ItemSocketChoices<crate::tree::SocketOptionIds>,
    ) -> Result<()> {
        for (socket_position, socket) in self.socket.iter().enumerate() {
            let mut reasons = socket.option_without_recipe.iter().enumerate().collect::<Vec<_>>();
            reasons.sort_by_key(|(_, reason)| &reason.option);
            for (position, reason) in reasons {
                choices
                    .choice_on_socket(&self.name, &socket.slot, &reason.option, socket_position as i64)
                    .map_err(anyhow::Error::msg)
                    .and_then(|placement| crate::tree::insert_placed_option_no_recipe_reason(db, placement, reason))
                    .with_context(|| crate::tree::link_placement::reason_location(socket_position, position))?;
            }
        }
        Ok(())
    }

    pub(in crate::tree) fn insert_effect_links(&self, db: &Connection, path: &Path, id: i64) -> Result<usize> {
        for (position, effect) in self.effect.iter().enumerate() {
            effect.insert(db, id, position as i64).with_context(|| format!("{}: item effect", path.display()))?;
        }
        Ok(self.effect.len())
    }

    pub(in crate::tree) fn insert_weapon_stats(&self, db: &Connection, path: &Path, id: i64) -> Result<usize> {
        ensure!(self.weapon.len() <= 1, "{}: item has more than one weapon row", path.display());
        let Some(weapon) = self.weapon.first() else { return Ok(0) };
        let bypasses = self.dr_bypass.iter().map(|entry| entry.bypass.clone()).collect::<Vec<_>>();
        let base_dice = weapon
            .base_dice_count
            .zip(weapon.base_dice_sides)
            .map(|(count, sides)| (count, sides, weapon.base_dice_bonus));
        let damage =
            crate::build::weapon_damage_text(weapon.damage_multiplier, base_dice, self.enhancement_bonus, &bypasses);
        let critical = weapon.critical_threat_range.zip(weapon.critical_multiplier).map(|(range, multiplier)| {
            if range <= 1 {
                format!("20 / x{multiplier}")
            } else {
                format!("{}-20 / x{multiplier}", 21 - range)
            }
        });
        weapon.insert(db, id, damage, critical).with_context(|| format!("{}: item weapon", path.display()))?;
        Ok(1)
    }

    pub(in crate::tree) fn write_item(&self, db: &Connection, path: &Path, id: i64, identity: &str) -> Result<usize> {
        ensure!(
            id == super::super::ids::stable_hash(&["items", identity]),
            "{}: item id does not match its slug",
            path.display()
        );
        self.insert(db, id, identity).with_context(|| format!("{}: inserting item {:?}", path.display(), self.name))?;
        ensure!(self.armor.len() <= 1, "{}: item has more than one armor row", path.display());
        if let Some(armor) = self.armor.first() {
            armor.insert(db, id)?;
        }
        for bypass in &self.dr_bypass {
            bypass.insert(db, id)?;
        }
        Ok(1 + self.armor.len() + self.dr_bypass.len())
    }
}

impl ItemFile {
    pub(in crate::tree) fn insert_sources(
        &self,
        db: &Connection,
        id: i64,
        quest_epic_names: &BTreeMap<String, String>,
        aliases: &crate::map::source_alias::SourceAliases,
    ) -> Result<usize> {
        let owner = super::super::sources::SourceOwner {
            drop_text: self.drop_location.as_deref(),
            minimum_level: Some(self.minimum_level),
        };
        for source in &self.source {
            let source = super::super::sources::SourceInput {
                no_recipe_reason: source.no_recipe_reason.as_deref(),
                kind: &source.kind,
                tier: source.tier.as_deref(),
                name: &source.name,
                loot_type: source.loot_type.as_deref(),
                chest: source.chest.as_deref(),
                is_rare: source.is_rare,
                unconfirmed_price_from: source.unconfirmed_price_from.as_deref(),
                price: &source.price,
            };
            super::super::sources::insert_source(db, "items", id, &owner, &source, quest_epic_names, aliases)?;
        }
        Ok(self.source.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn weapon_labels_are_not_authorable_fields() {
        for field in ["damage", "critical"] {
            let contents = format!("weapon_type = 'Longsword'\nhandedness = 'One'\n{field} = 'invented'\n");
            let error = toml::from_str::<Weapon>(&contents).unwrap_err().to_string();
            assert!(error.contains(&format!("unknown field `{field}`")), "{error}");
        }
    }

    #[test]
    fn item_parent_fields_round_trip_through_typed_rows() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::ddl()).unwrap();
        let slots: super::super::EquipmentSlotsFile =
            toml::from_str("[[row]]\nname = 'Trinket'\ncategory = 'Equipment'\n").unwrap();
        let mut ids = super::super::super::ids::StableIds::default();
        slots.write_equipment_slots(&db, Path::new("effects/equipment-slots.toml"), &mut ids).unwrap();
        let file: ItemFile = toml::from_str(
            "name = 'Test Item'\nslot = 'Trinket'\nitem_category = 'Jewelry'\nminimum_level = 17\nis_legacy = true\n",
        )
        .unwrap();
        let id = super::super::super::ids::stable_hash(&["items", "test-item"]);
        file.write_item(&db, Path::new("test-item.toml"), id, "test-item").unwrap();
        let annotations = super::super::super::annotations::EntityAnnotations::from_database(&db).unwrap();
        let notes = super::super::super::export::CorrectionNoteIndex::from_database(&db).unwrap();
        let mut sources = super::super::super::sources::sources_by_owner(&db).unwrap();
        let mut modifiers = super::super::super::modifier_rows_by_owner(&db).unwrap();
        let restored = ItemFile::all_from_rows(&db, &annotations, &notes, &mut sources, &mut modifiers).unwrap();
        assert_eq!(restored[&id].name, "Test Item");
        assert_eq!(restored[&id].minimum_level, 17);
        assert!(restored[&id].is_legacy);
        assert_eq!(restored[&id].slot, "Trinket");
    }

    #[test]
    fn item_export_query_count_does_not_grow_with_items() {
        static QUERY_COUNT: AtomicUsize = AtomicUsize::new(0);
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(ddo_model::ddl()).unwrap();
        let slots: super::super::EquipmentSlotsFile =
            toml::from_str("[[row]]\nname = 'Trinket'\ncategory = 'Equipment'\n").unwrap();
        let mut ids = super::super::super::ids::StableIds::default();
        slots.write_equipment_slots(&db, Path::new("effects/equipment-slots.toml"), &mut ids).unwrap();
        db.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(|event| {
                if let TraceEvent::Stmt(_, _) = event {
                    QUERY_COUNT.fetch_add(1, Ordering::SeqCst);
                }
            }),
        );
        let mut counts = Vec::new();
        for name in ["First Item", "Second Item"] {
            let file: ItemFile = toml::from_str(&format!(
                "name = {name:?}\nslot = 'Trinket'\nitem_category = 'Jewelry'\nminimum_level = 17\n"
            ))
            .unwrap();
            let identity = super::super::super::slug(name);
            let id = super::super::super::ids::stable_hash(&["items", &identity]);
            file.write_item(&db, Path::new("items/test.toml"), id, &identity).unwrap();
            let annotations = super::super::super::annotations::EntityAnnotations::from_database(&db).unwrap();
            let notes = super::super::super::export::CorrectionNoteIndex::from_database(&db).unwrap();
            let mut sources = super::super::super::sources::sources_by_owner(&db).unwrap();
            let mut modifiers = super::super::super::modifier_rows_by_owner(&db).unwrap();
            QUERY_COUNT.store(0, Ordering::SeqCst);
            let restored = ItemFile::all_from_rows(&db, &annotations, &notes, &mut sources, &mut modifiers).unwrap();
            assert_eq!(restored.len(), counts.len() + 1);
            counts.push(QUERY_COUNT.load(Ordering::SeqCst));
        }
        assert_eq!(counts, vec![8, 8]);
    }
}
