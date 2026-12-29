use super::effect_map::{EffectMap, EffectTargetQualifiers, ListedEffect, EFFECT_MAP};
use crate::xml::effect::Effect;
use crate::AmountRefusal;
use anyhow::Result;
use ddo_model::enums::BonusType;
use ddo_model::stats::Stat;
use std::{cell::RefCell, collections::BTreeMap};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DerivedBonus {
    pub stat: &'static Stat,
    pub bonus_type: Option<BonusType>,
    pub value: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BonusRefusal {
    MultipleTypes,
    EngineOnly(ListedEffect),
    Unmapped(AmountRefusal),
}

pub type BonusDerivation = Result<Vec<DerivedBonus>, BonusRefusal>;

pub enum LineTarget {
    Stats(Vec<&'static Stat>),
    Potency,
    Named { name: String, template: String, slots: i64 },
}

pub fn normalize_option_targets(name: &str, effects: &mut [Effect]) {
    let name = EFFECT_MAP
        .option_name_aliases
        .iter()
        .fold(name.to_owned(), |name, (source, replacement)| name.replace(source, replacement));
    for effect in effects.iter_mut().filter(|effect| effect.types.iter().any(|kind| kind == "TacticalDC")) {
        for (_, targets) in EFFECT_MAP.option_companion_targets.iter().filter(|(line, _)| name.contains(*line)) {
            effect.targets.retain(|target| !targets.contains(target));
        }
        for (_, aliases) in EFFECT_MAP.option_target_aliases.iter().filter(|(line, _)| name.contains(*line)) {
            for target in &mut effect.targets {
                if let Some(alias) = aliases.get(target) {
                    *target = alias.clone();
                }
            }
        }
    }
}

pub struct EffectResolver {
    unmapped_type_counts: RefCell<BTreeMap<String, usize>>,
    vocabulary: &'static EffectMap,
    qualifiers: EffectTargetQualifiers,
}

impl Default for EffectResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl EffectResolver {
    pub fn new() -> Self {
        Self {
            unmapped_type_counts: RefCell::default(),
            vocabulary: &EFFECT_MAP,
            qualifiers: EffectTargetQualifiers::default(),
        }
    }

    pub fn with_qualifiers(mut self, qualifiers: EffectTargetQualifiers) -> Self {
        self.qualifiers = qualifiers;
        self
    }

    pub fn qualified_targets(&self, effect: &Effect) -> Option<String> {
        self.vocabulary.qualified_targets(effect, &self.qualifiers)
    }

    pub fn qualified_targeted_name(&self, effect: &Effect) -> Option<String> {
        self.vocabulary.qualified_targeted_name(effect)
    }

    pub fn parse_bonus_type(&self, upstream_name: &str) -> Result<Option<BonusType>> {
        self.vocabulary.effect_bonus_type(upstream_name)
    }

    pub fn derive_bonuses(&self, effect: &Effect) -> Result<BonusDerivation> {
        let [effect_type] = effect.types.as_slice() else {
            return Ok(Err(BonusRefusal::MultipleTypes));
        };
        let amount = effect.simple_integer_amount();
        let bonus_type = match amount {
            Ok(_) => self.parse_bonus_type(effect.bonus.as_deref().unwrap_or(""))?,
            Err(_) => None,
        };
        if let Some(listed) = self.vocabulary.listed_effect(effect_type) {
            return Ok(Err(BonusRefusal::EngineOnly(listed)));
        }
        let value = match amount {
            Ok(value) => value,
            Err(cause) => return Ok(Err(BonusRefusal::Unmapped(cause))),
        };
        if !self.vocabulary.is_classified_effect_type(effect_type) {
            *self.unmapped_type_counts.borrow_mut().entry(effect_type.clone()).or_default() += 1;
            return Ok(Err(BonusRefusal::Unmapped(AmountRefusal::UnknownEffect)));
        }
        let Some(stats) = self.target_stats(effect) else {
            return Ok(Err(BonusRefusal::Unmapped(AmountRefusal::UnmappedTarget)));
        };
        Ok(Ok(stats.into_iter().map(|stat| DerivedBonus { stat, bonus_type, value }).collect()))
    }

    pub fn unmapped_type_counts(&self) -> BTreeMap<String, usize> {
        self.unmapped_type_counts.borrow().clone()
    }

    pub fn line_target(&self, effect: &Effect, kind: &str) -> Option<LineTarget> {
        if effect.types.len() == 1
            && (kind == "UniversalSpellPower"
                || kind == "SpellPower" && effect.targets.iter().all(|target| target == "All"))
            && matches!(effect.bonus.as_deref(), Some("Equipment" | "Insight" | "Insightful" | "Quality"))
        {
            return Some(LineTarget::Potency);
        }
        let member;
        let effect = if effect.types.len() == 1 && effect.types[0] == kind {
            effect
        } else {
            member = Effect { types: vec![kind.to_owned()], ..effect.clone() };
            &member
        };
        if let Some(stats) = self.target_stats(effect) {
            return Some(LineTarget::Stats(stats));
        }
        if let Some(name) = self.qualified_targeted_name(effect) {
            let valued = effect.simple_integer_amount().is_ok();
            let template = if valued {
                let (stat, targets) = name.split_once(" (").expect("qualified name has targets");
                format!("{stat} +{{1}}% ({targets}")
            } else {
                name.clone()
            };
            return Some(LineTarget::Named { name, template, slots: i64::from(valued) });
        }
        let stat = self.vocabulary.effect.fixed.get(kind)?;
        let target = self.qualified_targets(effect)?;
        let name = format!("{stat} ({target})");
        let unvalued = kind == "Weapon_CriticalRange" && effect.amount_type.as_deref() == Some("Stacks");
        let template = if unvalued { name.clone() } else { format!("{stat} +{{1}} ({target})") };
        Some(LineTarget::Named { name, template, slots: i64::from(!unvalued) })
    }

    pub(crate) fn target_stats(&self, effect: &Effect) -> Option<Vec<&'static Stat>> {
        if effect.types == ["AbilityBonus"] && effect.targets.iter().any(|target| target == "All") {
            return Some(
                ["Strength", "Dexterity", "Constitution", "Intelligence", "Wisdom", "Charisma"]
                    .into_iter()
                    .map(|name| Stat::by_name(name).expect("seeded ability stat"))
                    .collect(),
            );
        }
        self.vocabulary.stats_for_effect(effect, &self.qualifiers)
    }
}
