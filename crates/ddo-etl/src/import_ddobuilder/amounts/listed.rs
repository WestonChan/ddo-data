use super::{AmountField, AmountOwner, BuffUse, ListedAmount};
use crate::build::{files_with_extension, xml_vocabulary, XmlOwner};
use crate::map::buff::{AmountFrom, BuffResolver};
use crate::xml::{
    augments::{self, Augment},
    classes,
    effect::Effect,
    feats::{self, Feat},
    item_buffs::ItemBuffDefinition,
    items::{self, AugmentSlotOption, Buff, Item},
    races,
    set_bonuses::{self, SetBonusTier},
};
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn listed(root: &Path) -> Result<Vec<ListedAmount>> {
    let vocabulary = xml_vocabulary(root)?;
    let mut list = AmountList::default();
    let standard = root.join("Feats.xml");
    if standard.is_file() {
        list.add_feats(&standard, &feats::parse(&standard)?);
    }
    for path in files_with_extension(&root.join("Classes"), "xml")? {
        list.add_feats(&path, &classes::parse(&path)?.feats);
    }
    for path in files_with_extension(&root.join("Races"), "xml")? {
        list.add_feats(&path, &races::parse(&path)?.feats);
    }
    for path in files_with_extension(&root.join("Augments"), "xml")? {
        let (_, augments) = augments::parse_augments_file(&path)?;
        for Augment {
            file_index,
            name,
            effects,
            description: _,
            effect_descriptions: _,
            minimum_level: _,
            slot_types: _,
            icon: _,
            has_selectable_level: _,
            levels: _,
            level_values: _,
            second_level_values: _,
            has_dual_values: _,
            has_enterable_value: _,
            suppresses_set_bonus: _,
            set_bonus_names: _,
            added_augments: _,
            granted_augment: _,
            granted_conditional_augment: _,
            weapon_class: _,
        } in augments
        {
            let owner = list.entity(&path, XmlOwner::Augment(path.clone(), file_index), name);
            list.add_effects(&path, &owner, &effects, None);
        }
    }
    let sets = root.join("SetBonuses.xml");
    for path in
        sets.is_file().then_some(sets).into_iter().chain(files_with_extension(&root.join("FiligreeSets"), "xml")?)
    {
        for set in set_bonuses::parse_set_bonus_file(&path)?.set_bonuses {
            for SetBonusTier { set_index, tier_index, equipped_count, description: _, effects } in set.tiers {
                let owner = list.entity(
                    &path,
                    XmlOwner::Tier(path.clone(), set_index, tier_index),
                    format!("{} ({equipped_count})", set.name),
                );
                list.add_effects(&path, &owner, &effects, None);
            }
        }
    }
    for path in files_with_extension(&root.join("Items"), "item")? {
        for item in items::parse_item_file(&path)?.items {
            list.add_item(&path, item, &vocabulary.buff_resolver);
        }
    }
    list.add_definitions(&root.join("ItemBuffs.xml"), vocabulary.definitions, &vocabulary.buff_resolver);
    Ok(list.rows)
}

#[derive(Default)]
struct AmountList {
    rows: Vec<ListedAmount>,
    occurrences: BTreeMap<(PathBuf, &'static str, String), usize>,
    uses: BTreeMap<String, Vec<BuffUse>>,
}

fn nonzero(text: &str) -> bool {
    text.split_whitespace().any(|number| crate::amount::integer(number) != Ok(0))
}

impl AmountList {
    fn entity(&mut self, path: &Path, position: XmlOwner, name: String) -> AmountOwner {
        let occurrence = self.occurrences.entry((path.into(), position.kind().as_str(), name.clone())).or_default();
        *occurrence += 1;
        AmountOwner::Entity { position, name, occurrence: *occurrence }
    }

    fn add_feats(&mut self, path: &Path, feats: &[Feat]) {
        for (
            index,
            Feat {
                name,
                effects,
                description: _,
                acquire: _,
                icon: _,
                maximum_times_acquired: _,
                sphere: _,
                groups: _,
                requirements: _,
                stances: _,
                dcs: _,
                conditional_groups: _,
                automatic_acquisition: _,
                attack: _,
                sub_items: _,
            },
        ) in feats::in_file_order(feats)
        {
            let owner = self.entity(path, XmlOwner::Feat(path.into(), index), name.clone());
            self.add_effects(path, &owner, effects, None);
        }
    }

    fn add_item(&mut self, path: &Path, item: Item, resolver: &BuffResolver) {
        let Item {
            file_index,
            name,
            buffs,
            augment_slots,
            effects,
            icon: _,
            description: _,
            drop_location: _,
            minimum_level: _,
            equipment_slots: _,
            weapon: _,
            armor: _,
            attack_modifiers: _,
            damage_modifiers: _,
            dr_bypasses: _,
            damage_multiplier: _,
            base_dice: _,
            critical_multiplier: _,
            critical_threat_range: _,
            material: _,
            set_bonus_names: _,
            requirements: _,
            armor_bonus: _,
            maximum_dexterity_bonus: _,
            arcane_spell_failure: _,
            armor_check_penalty: _,
            shield_bonus: _,
            damage_reduction: _,
            mithral_body: _,
            adamantine_body: _,
            accepts_sentience: _,
            is_minor_artifact: _,
            is_greensteel: _,
        } = item;
        let position = XmlOwner::Item(path.into(), file_index);
        let owner = self.entity(path, position.clone(), name);
        self.add_effects(path, &owner, &effects, None);
        for (buff_index, buff) in buffs.into_iter().enumerate() {
            let buff = Arc::new(buff);
            let Buff {
                kind: _,
                target: _,
                second_target: _,
                values,
                bonus_type: _,
                description: _,
                effects,
                requirements: _,
            } = buff.as_ref();
            let kind = resolver.defined_type(&buff).to_owned();
            self.uses.entry(kind.clone()).or_default().push(BuffUse {
                buff_index,
                position: position.clone(),
                buff: buff.clone(),
            });
            for (value_index, (slot, amount)) in values.iter().enumerate() {
                if nonzero(amount) {
                    self.rows.push(ListedAmount {
                        path: path.into(),
                        owner: owner.clone(),
                        field: AmountField::Value {
                            kind: kind.clone(),
                            buff: buff.clone(),
                            slot: slot.clone(),
                            buff_index,
                            value_index,
                        },
                        amount: amount.clone(),
                    });
                }
            }
            self.add_effects(path, &owner, effects, Some((buff_index, &kind, &buff)));
        }
        for (slot_index, slot) in augment_slots.into_iter().enumerate() {
            for (
                option_index,
                AugmentSlotOption {
                    name,
                    effects,
                    description: _,
                    minimum_level: _,
                    icon: _,
                    granted_augments: _,
                    set_bonus_names: _,
                },
            ) in slot.options.into_iter().enumerate()
            {
                let owner =
                    self.entity(path, XmlOwner::Option(path.into(), file_index, slot_index, option_index), name);
                self.add_effects(path, &owner, &effects, None);
            }
        }
    }

    fn add_effects(
        &mut self,
        path: &Path,
        owner: &AmountOwner,
        effects: &[Effect],
        inline_buff: Option<(usize, &str, &Arc<Buff>)>,
    ) {
        for (effect_index, effect) in effects.iter().enumerate() {
            self.add_effect(path, owner, effect_index, effect, inline_buff, None);
        }
    }

    fn add_effect(
        &mut self,
        path: &Path,
        owner: &AmountOwner,
        effect_index: usize,
        effect: &Effect,
        inline_buff: Option<(usize, &str, &Arc<Buff>)>,
        value_slot: Option<usize>,
    ) {
        let Effect {
            types,
            amounts: _,
            typed,
            bonus: _,
            amount_type: _,
            targets: _,
            value: _,
            dice: _,
            damage: _,
            is_percent: _,
            rank: _,
            cap: _,
            stack_source: _,
            display_name: _,
            applies_as_item_effect: _,
            is_item_specific: _,
            is_rare: _,
            updates_automatic_effects: _,
            requirements: _,
            has_single_requirement: _,
        } = effect;
        for (amount_index, amount) in typed.amounts().iter().enumerate().filter(|(_, text)| nonzero(text)) {
            let effect = Arc::new(effect.clone());
            for (type_index, kind) in types.iter().enumerate() {
                self.rows.push(ListedAmount {
                    path: path.into(),
                    owner: owner.clone(),
                    field: AmountField::Effect {
                        kind: kind.clone(),
                        effect: effect.clone(),
                        effect_index,
                        amount_index,
                        type_index,
                        buff_index: inline_buff.map(|(index, ..)| index),
                        inline_buff: inline_buff.map(|(_, name, buff)| (name.to_owned(), buff.clone())),
                        value_slot,
                    },
                    amount: amount.to_owned(),
                });
            }
        }
    }

    fn add_definitions(
        &mut self,
        path: &Path,
        definitions: Vec<(String, ItemBuffDefinition)>,
        resolver: &BuffResolver,
    ) {
        let mut occurrences = BTreeMap::new();
        let uses_by_kind: BTreeMap<_, Arc<[BuffUse]>> =
            std::mem::take(&mut self.uses).into_iter().map(|(kind, users)| (kind, Arc::from(users))).collect();
        let mut last = BTreeMap::new();
        for (index, (kind, _)) in definitions.iter().enumerate() {
            last.insert(kind.clone(), index);
        }
        for (index, (kind, definition)) in definitions.into_iter().enumerate() {
            let definition = Arc::new(definition);
            let Some(uses) = uses_by_kind.get(&kind) else { continue };
            let occurrence = occurrences.entry(kind.clone()).or_insert(0);
            *occurrence += 1;
            let ItemBuffDefinition {
                display_text: _,
                bonus_type_name: _,
                fixed_amount: _,
                effects,
                has_activation_condition: _,
                conditions: _,
            } = definition.as_ref();
            let owner = AmountOwner::Definition {
                active: last[&kind] == index,
                kind,
                occurrence: *occurrence,
                uses: uses.clone(),
                definition: definition.clone(),
            };
            let mut has_previous_stat = false;
            for (effect_index, effect) in effects.iter().enumerate() {
                let value_slot = match definition.value_slot(has_previous_stat) {
                    Some(AmountFrom::ItemValue1) => Some(1),
                    Some(AmountFrom::ItemValue2) => Some(2),
                    _ => None,
                };
                self.add_effect(path, &owner, effect_index, effect, None, value_slot);
                has_previous_stat |= effect.types.iter().any(|kind| resolver.definition_stats(effect, kind).is_ok());
            }
        }
    }
}

#[test]
fn repeated_buff_uses_keep_their_positions_on_the_item() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Items")).unwrap();
    std::fs::write(root.path().join("ItemBuffs.xml"), "<Buffs><Buff><Type>Guard</Type><DisplayText>Guard %v1</DisplayText><Effect><Type>Guard</Type><AType>Simple</AType><Amount>9</Amount></Effect></Buff></Buffs>").unwrap();
    std::fs::write(root.path().join("Items/Guard.item"), "<Items><Item><Name>Guard</Name><Buff><Type>Guard</Type></Buff><Buff><Type>Other</Type></Buff><Buff><Type>Guard</Type></Buff></Item></Items>").unwrap();
    let rows = listed(root.path()).unwrap();
    let AmountOwner::Definition { uses, .. } = &rows[0].owner else { panic!() };
    assert_eq!(uses.iter().map(|u| u.buff_index).collect::<Vec<_>>(), [0, 2]);
}
