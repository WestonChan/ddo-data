use crate::map::buff::{AmountFrom, ResolvedBuff};
use crate::map::effect_map::{ListedEffect, EFFECT_MAP};
use crate::xml::effect::Effect;
use crate::xml::items::Buff;
use crate::AmountRefusal;
use ddo_model::enums::ModifierSource;
use std::collections::BTreeSet;

pub fn amount_exclusion(source: ModifierSource) -> Option<&'static str> {
    use ModifierSource::*;
    match source {
        Feat | Augment | SetBonusTier | SocketOption | Item => None,
        CraftingRecipeGroup => Some("recipe groups have authored lines only"),
        Filigree => Some("individual filigrees have only modifiers"),
        Clickie => Some("clickies have no effect lines"),
        Enhancement | EnhancementSelection => Some("enhancements and their selections have only modifiers"),
        Spell => Some("spells have no effect lines"),
        Stance => Some("stances have no effect lines"),
        GuildBuff | OptionalBuff => Some("guild and optional buffs have only modifiers"),
        FeatFollowOn | EnhancementFollowOn | EnhancementSelectionFollowOn => Some("follow-on modifiers have no lines"),
        FeatThisAttack | EnhancementThisAttack | EnhancementSelectionThisAttack => {
            Some("this-attack modifiers have no lines")
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmountField {
    EffectType(usize),
    BuffValue(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmountOutcome {
    Line,
    Removed,
    Listed(ListedEffect),
    Refused(AmountRefusal),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AmountSource {
    Owner(ModifierSource, i64),
    BuffDefinition(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmountRecord {
    pub source: AmountSource,
    pub row_index: usize,
    pub field: AmountField,
    pub outcome: AmountOutcome,
    pub detail: String,
}

pub(super) struct AmountOwner<'a> {
    pub(super) source: AmountSource,
    pub(super) name: &'a str,
}

#[derive(Default)]
pub(super) struct DefinitionUses {
    items: BTreeSet<i64>,
    missing: BTreeSet<(usize, usize)>,
}

impl super::TableWriter<'_> {
    pub(super) fn observe_definition(
        &mut self,
        item_id: i64,
        buff: &Buff,
        resolved: &ResolvedBuff,
        carried: [Option<i64>; 2],
    ) {
        let kind = self.buff_resolver.defined_type(buff);
        let Some(definition) = self.buff_resolver.definition(kind) else { return };
        let uses = self.definition_uses.entry(kind.to_owned()).or_default();
        uses.items.insert(item_id);
        let values = [buff.value, buff.second_value];
        let mut defaults = definition.default_amounts().enumerate().peekable();
        for (row, effect) in definition.effects.iter().enumerate() {
            if effect.amounts.iter().all(|amount| *amount == 0.0) {
                continue;
            }
            let default = defaults.next_if(|(_, (index, _))| *index == row);
            let slot_matches = |index: usize, amount: i64| {
                carried
                    .get(index)
                    .copied()
                    .flatten()
                    .is_some_and(|value| value == amount || Some(value) == values[index])
            };
            if default.is_some_and(|(slot, (_, amount))| slot_matches(slot, amount)) {
                continue;
            }
            if let ResolvedBuff::Bonuses { stats, .. } = resolved {
                let covered = stats.iter().any(|stat| {
                    let Some((source_row, amount)) = stat.definition_amount else { return false };
                    source_row == row
                        && match stat.amount_from {
                            AmountFrom::Constant(value) => value == amount,
                            AmountFrom::ItemValue1 => slot_matches(0, amount),
                            AmountFrom::ItemValue2 => slot_matches(1, amount),
                        }
                });
                if covered {
                    continue;
                }
            }
            for (index, kind) in effect.types.iter().enumerate() {
                if let (ResolvedBuff::NamedEffect { name }, Some((slot, (_, amount)))) = (resolved, default) {
                    let replacement = values.get(slot).copied().flatten();
                    if self.buff_resolver.definition_stats(effect, kind).is_ok_and(|(stats, _)| {
                        !stats.is_empty()
                            && stats.iter().all(|stat| self.groupings.grants_constant(name, stat, amount, replacement))
                    }) {
                        continue;
                    }
                }
                uses.missing.insert((row, index));
            }
        }
    }

    pub(super) fn record_definition_amounts(&mut self) {
        for (kind, uses) in &self.definition_uses {
            let definition = self.buff_resolver.definition(kind).expect("observed definition");
            let count = uses.items.len();
            let unit = if count == 1 { "item" } else { "items" };
            let owner = AmountOwner {
                source: AmountSource::BuffDefinition(kind.clone()),
                name: &format!("buff definition {kind:?} ({count} {unit})"),
            };
            for (row, effect) in definition.effects.iter().enumerate() {
                let outcomes = effect.types.iter().enumerate().map(|(index, kind)| {
                    if let Some(listed) = EFFECT_MAP.listed_effect(kind) {
                        return AmountOutcome::Listed(listed);
                    }
                    if !uses.missing.contains(&(row, index)) {
                        return AmountOutcome::Line;
                    }
                    let cause =
                        self.buff_resolver.definition_stats(effect, kind).err().unwrap_or(AmountRefusal::NoLine);
                    AmountOutcome::Refused(cause)
                });
                owner.record_effect(row, effect, &effect.targets, outcomes, &mut self.amounts);
            }
        }
    }
}

impl AmountOwner<'_> {
    pub(super) fn record_effect(
        &self,
        row_index: usize,
        effect: &Effect,
        targets: &[String],
        outcomes: impl IntoIterator<Item = AmountOutcome>,
        records: &mut Vec<AmountRecord>,
    ) {
        if effect.amounts.iter().all(|amount| *amount == 0.0) {
            return;
        }
        for (index, outcome) in outcomes.into_iter().enumerate() {
            let kind = &effect.types[index];
            let amounts = effect.amounts.iter().map(f64::to_string).collect::<Vec<_>>().join(" ");
            let detail = format!(
                "{} effect {kind:?}, AType {:?}, Amount [{amounts}], targets {:?}, bonus {:?}",
                self.name,
                effect.amount_type.as_deref().unwrap_or(""),
                targets,
                effect.bonus.as_deref().unwrap_or("")
            );
            records.push(AmountRecord {
                source: self.source.clone(),
                row_index,
                field: AmountField::EffectType(index),
                outcome,
                detail,
            });
        }
    }

    pub(super) fn record_item_effects(&self, effects: &[Effect], records: &mut Vec<AmountRecord>) {
        for (row_index, effect) in effects.iter().enumerate() {
            let outcomes = effect.types.iter().map(|kind| match EFFECT_MAP.listed_effect(kind) {
                Some(listed) => AmountOutcome::Listed(listed),
                None => AmountOutcome::Refused(AmountRefusal::NoLine),
            });
            self.record_effect(row_index, effect, &effect.targets, outcomes, records);
        }
    }

    pub(super) fn record_buff(
        &self,
        row_index: usize,
        kind: &str,
        buff: &Buff,
        carried: [Option<i64>; 2],
        records: &mut Vec<AmountRecord>,
    ) {
        for (index, amount) in [buff.value, buff.second_value].into_iter().enumerate() {
            let Some(amount) = amount.filter(|amount| *amount != 0) else { continue };
            let slot = index + 1;
            let outcome = if carried[index] == Some(amount) {
                AmountOutcome::Line
            } else {
                AmountOutcome::Refused(AmountRefusal::BuffValue)
            };
            let targets = [&buff.target, &buff.second_target].into_iter().flatten().collect::<Vec<_>>();
            let detail = format!(
                "{} buff {kind:?}, Value{slot} {amount}, targets {targets:?}, bonus {:?}",
                self.name,
                buff.bonus_type.as_deref().unwrap_or("")
            );
            records.push(AmountRecord {
                source: self.source.clone(),
                row_index,
                field: AmountField::BuffValue(slot),
                outcome,
                detail,
            });
        }
    }
}
