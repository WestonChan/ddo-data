use super::drop_text::DroppedLoot;
use super::modifiers::DerivedEffectLink;
use super::{joined_non_empty, json_number_array, trimmed_non_empty, BuildReport, TableWriter};
use crate::map::drop_location::drop_text_in_description;
use crate::map::effect_map::EFFECT_MAP;
use crate::problems::record_problem;
use crate::xml::augments::parse_augments_file;
use anyhow::{ensure, Context, Result};
use ddo_model::enums::{BonusType, ModifierSource};
use rusqlite::params;
use std::path::Path;

pub(crate) fn insert_augment_socket_grants(db: &rusqlite::Connection) -> Result<()> {
    let slots = db
        .prepare("SELECT label,id FROM augment_slot_types")?
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    let mut augments = db.prepare("SELECT id,name,adds_augment,grants_augment FROM augments WHERE adds_augment IS NOT NULL OR grants_augment IS NOT NULL ORDER BY id")?;
    let mut insert =
        db.prepare("INSERT INTO augment_socket_grants (augment_id,sort_order,slot_id) VALUES (?1,?2,?3)")?;
    for augment in augments.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<String>>(3)?,
        ))
    })? {
        let (id, name, adds, grants) = augment?;
        for (position, line) in adds
            .iter()
            .chain(grants.iter())
            .flat_map(|text| text.lines())
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .enumerate()
        {
            let slot = crate::map::augment_slot::AugmentSlotType::parse(line);
            let slot_id = slots
                .get(&slot.label)
                .with_context(|| format!("augment {name:?} grants unknown socket {line:?} (label {:?})", slot.label))?;
            insert.execute(params![id, i64::try_from(position)?, slot_id])?;
        }
    }
    Ok(())
}

impl TableWriter<'_> {
    pub(super) fn write_augments_file(
        &mut self,
        path: &Path,
        problems: &mut Vec<String>,
        report: &mut BuildReport,
    ) -> Result<()> {
        let (family, augments) = parse_augments_file(path)?;
        for augment in &augments {
            let written =
                self.write_augment(&family, augment, report).with_context(|| format!("augment {:?}", augment.name));
            if let Some(id) = record_problem(problems, written) {
                report.owner_ids.insert(super::XmlOwner::Augment(path.into(), augment.file_index), id);
            }
        }
        report.augment_count += augments.len();
        Ok(())
    }

    fn write_augment(
        &mut self,
        family: &str,
        augment: &crate::xml::augments::Augment,
        report: &mut BuildReport,
    ) -> Result<i64> {
        let description = trimmed_non_empty(augment.description.as_deref());
        let slug = self.reserve_augment_slug(&augment.name, description, augment.minimum_level, family)?;
        self.transaction.execute(
            "INSERT INTO augments (name, family, description, effect_description, min_level, icon, choose_level, levels,
                                   level_values, level_values2, dual_values, enter_value, suppress_set_bonus, set_bonus,
                                   adds_augment, grants_augment, weapon_class, slug)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                augment.name,
                family,
                description,
                joined_non_empty(&augment.effect_descriptions, "\n"),
                augment.minimum_level,
                trimmed_non_empty(augment.icon.as_deref()),
                augment.has_selectable_level,
                json_number_array(&augment.levels),
                json_number_array(&augment.level_values),
                json_number_array(&augment.second_level_values),
                augment.has_dual_values,
                augment.has_enterable_value,
                augment.suppresses_set_bonus,
                joined_non_empty(&augment.set_bonus_names, "\n"),
                joined_non_empty(&augment.added_augments, "\n"),
                trimmed_non_empty(augment.granted_augment.as_deref()),
                trimmed_non_empty(augment.weapon_class.as_deref()),
                slug,
            ],
        )?;
        let augment_id = self.transaction.last_insert_rowid();
        self.written.xml_identity_rows.record("augments", augment_id, &augment.name, description);
        if let Some(exception) = crate::line_exceptions::deferred_augment_split(&slug) {
            self.deferred_augment_splits.insert(augment_id, exception);
        }
        for set_name in augment.set_bonus_names.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
            self.pending_set_augment_links.push((augment_id, set_name.to_string()));
        }
        for slot_type_name in &augment.slot_types {
            let slot_type_id = self.ensure_augment_slot_type(slot_type_name)?;
            self.transaction.execute(
                "INSERT OR IGNORE INTO augment_slots (augment_id, slot_id) VALUES (?1, ?2)",
                params![augment_id, slot_type_id],
            )?;
        }
        for label in augment
            .added_augments
            .iter()
            .map(String::as_str)
            .chain(augment.granted_augment.as_deref())
            .flat_map(str::lines)
            .map(str::trim)
            .filter(|label| !label.is_empty())
        {
            self.ensure_augment_slot_type(label)?;
        }
        if let Some(description) = augment.description.as_deref() {
            let drop_description = self.corrected_description(&augment.name, family, description);
            self.link_augment_to_quests(augment_id, drop_description, report)?;
        }
        self.write_modifiers(ModifierSource::Augment, augment_id, &augment.effects)?;
        self.pending_derived_effects.push(super::PendingDerivedEffects {
            owner_kind: super::effects::EffectOwner::Augment,
            owner_id: augment_id,
            owner_name: augment.name.clone(),
            family: Some(family.to_string()),
            source: super::PendingEffectSource::Effects { effects: augment.effects.clone(), option_name: None },
        });
        Ok(augment_id)
    }

    pub(super) fn reserve_augment_slug(
        &mut self,
        name: &str,
        description: Option<&str>,
        level: Option<i64>,
        family: &str,
    ) -> Result<String> {
        let preferred = self.written.xml_identity_rows.next_slug("augments", name, description);
        std::iter::once(preferred)
            .chain(
                crate::tree::augment_slug_candidates(name, description.unwrap_or_default(), level, family)
                    .into_iter()
                    .map(|(identity, _)| identity),
            )
            .find(|identity| self.written.augment_slugs.insert(identity.clone()))
            .with_context(|| format!("augment {name:?} has no unique name variant"))
    }

    pub(super) fn collapse_source_backed_augment_lines(
        &self,
        augment_name: &str,
        mut links: Vec<DerivedEffectLink>,
    ) -> Result<Vec<DerivedEffectLink>> {
        for rule in EFFECT_MAP.augment_combined_lines.iter().filter(|rule| rule.augment == augment_name) {
            let first: Vec<usize> = links
                .iter()
                .enumerate()
                .filter_map(|(index, link)| {
                    self.effects.family(link.effect_id).filter(|family| family.name == rule.first_effect).map(|_| index)
                })
                .collect();
            let second: Vec<usize> = links
                .iter()
                .enumerate()
                .filter_map(|(index, link)| {
                    self.effects
                        .family(link.effect_id)
                        .filter(|family| family.name == rule.second_effect)
                        .map(|_| index)
                })
                .collect();
            ensure!(
                first.len() == 1 && second.len() == 1,
                "augment {augment_name:?} combined line needs one of each source effect"
            );
            let first_index = first[0];
            let second_index = second[0];
            let first_type = BonusType::parse(&rule.first_bonus_type).expect("validated first type");
            let second_type = BonusType::parse(&rule.second_bonus_type).expect("validated second type");
            ensure!(
                links[first_index].value == Some(rule.first_value_from)
                    && links[first_index].value2.is_none()
                    && links[first_index].bonus_type == Some(first_type)
                    && links[second_index].value == Some(rule.second_value)
                    && links[second_index].value2.is_none()
                    && links[second_index].bonus_type == Some(second_type),
                "augment {augment_name:?} changed from the cited combined-line source"
            );
            let effect_id = self
                .effects
                .family_named(&rule.effect_name)
                .ok_or_else(|| anyhow::anyhow!("augment {augment_name:?} needs effect {:?}", rule.effect_name))?
                .id;
            links[first_index] = DerivedEffectLink {
                alias: None,
                is_split_line: false,
                effect_id,
                bonus_type: self
                    .effects
                    .family(effect_id)
                    .expect("combined effect cached")
                    .uses_link_type
                    .then_some(first_type),
                value: Some(rule.first_value_from),
                value2: Some(rule.second_value),
            };
            links.remove(second_index);
        }
        Ok(links)
    }

    fn corrected_description<'a>(&'a self, name: &str, family: &str, description: &'a str) -> &'a str {
        self.augment_description_corrections
            .get(name.trim())
            .into_iter()
            .flatten()
            .filter(|correction| correction.family.as_deref().is_none_or(|corrected| corrected == family))
            .find(|correction| correction.from.as_text() == Some(description))
            .and_then(|correction| correction.to.as_text())
            .unwrap_or(description)
    }

    pub(super) fn link_augment_to_quests(
        &self,
        augment_id: i64,
        description: &str,
        report: &mut BuildReport,
    ) -> Result<()> {
        let Some(drop_text) = drop_text_in_description(description) else {
            return Ok(());
        };
        self.link_to_sources_named_in_drop_text(DroppedLoot::Augment(augment_id), &drop_text, report)?;
        for linked_quest in self.link_to_drop_text_quests(DroppedLoot::Augment(augment_id), &drop_text)? {
            report.quest_augment_loot_link_count += 1;
            if linked_quest.is_newly_rare {
                report.drop_text_rare_augment_link_count += 1;
            }
        }
        Ok(())
    }
}
