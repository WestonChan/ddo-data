use crate::map::effect_map::EFFECT_MAP;
use crate::xml::effect::Effect;
use crate::xml::items::Buff;
use crate::AmountRefusal;
use ddo_model::enums::ModifierSource;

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
    Listed(&'static str),
    Refused(AmountRefusal),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmountRecord {
    pub source: ModifierSource,
    pub owner_id: i64,
    pub row_index: usize,
    pub field: AmountField,
    pub outcome: AmountOutcome,
    pub detail: String,
}

pub(super) struct AmountOwner<'a> {
    pub(super) source: ModifierSource,
    pub(super) id: i64,
    pub(super) name: &'a str,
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
                source: self.source,
                owner_id: self.id,
                row_index,
                field: AmountField::EffectType(index),
                outcome,
                detail,
            });
        }
    }

    pub(super) fn record_item_effects(&self, effects: &[Effect], records: &mut Vec<AmountRecord>) {
        for (row_index, effect) in effects.iter().enumerate() {
            let outcomes = effect.types.iter().map(|kind| match EFFECT_MAP.effect.engine_only.get(kind) {
                Some(reason) => AmountOutcome::Listed(reason),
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
                source: self.source,
                owner_id: self.id,
                row_index,
                field: AmountField::BuffValue(slot),
                outcome,
                detail,
            });
        }
    }
}
