use super::{AmountField, AmountOwner, ListedAmount};
use crate::build::{xml_vocabulary, CorrectionKey, SocketOptionTargets, XmlOwner, XmlVocabulary};
use crate::corrections::{Correction, CorrectionValue, Corrections};
use crate::groupings::Groupings;
use crate::import_ddobuilder::{OwnerKey, OwnerOutcome, OwnerPairs};
use crate::map::buff::{AmountFrom, ResolvedBuff};
use crate::map::effect::{normalize_option_targets, LineTarget};
use crate::map::effect_map::{ListedEffect, EFFECT_MAP};
use crate::tree::CorrectionNoteIndex;
use crate::AmountRefusal;
use anyhow::{Context, Result};
use ddo_model::enums::{BonusType, CorrectionKind, EffectOwner};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Shown,
    Corrected,
    Listed(ListedEffect),
    Unmapped(AmountRefusal),
}

pub fn settle(root: &Path, rows: &[ListedAmount], pairs: &OwnerPairs, db: &Connection) -> Result<Vec<Outcome>> {
    let witness = Witness::load(db)?;
    let vocabulary = xml_vocabulary(root)?;
    let comparison = Comparison { witness, pairs, vocabulary };
    rows.iter().map(|row| comparison.outcome(row)).collect()
}

#[derive(Default)]
struct Owner {
    enhancement: Option<i64>,
    bonuses: Vec<Grant>,
    links: Vec<Link>,
    corrections: Vec<Correction>,
}

struct Grant {
    stat: String,
    bonus: Option<String>,
    amount: i64,
    effect: Option<String>,
}

struct Link {
    effect: String,
    bonus: Option<String>,
    values: [Option<i64>; 2],
}

struct Witness {
    owners: BTreeMap<OwnerKey, Owner>,
    groups: Groupings,
    effects: BTreeMap<String, Vec<Correction>>,
    removals: BTreeSet<CorrectionKey>,
}

impl Witness {
    fn load(db: &Connection) -> Result<Self> {
        let groups = Groupings::from_database(db)?;
        let notes = CorrectionNoteIndex::from_database(db)?;
        let sockets = SocketOptionTargets::from_database(db)?;
        let mut by_address = BTreeMap::<_, Vec<Correction>>::new();
        let mut removals = BTreeSet::new();
        Corrections::read_recorded(db, |_, c| {
            if c.field == "add" || c.from == c.to || c.from == CorrectionValue::Null || !c.from.has_matching_target() {
                return Ok(());
            }
            use CorrectionKind::*;
            match c.kind {
                Item | Augment | SetTier | ItemSocket
                    if c.field == "remove" && c.from == CorrectionValue::Integer(0) =>
                {
                    removals.insert(CorrectionKey::from_correction(&c));
                }
                Item | ItemEffect | ItemBonus | AugmentBonus | FeatBonus | SetTierBonus | SocketOptionBonus
                | Effect => {
                    by_address.entry((c.kind.to_string(), c.name.clone())).or_default().push(c);
                }
                Augment | SetTier | ItemSocket | Quest | Feat | Enhancement | EnhancementTree | Clickie
                | OptionalBuff | Filigree | Race | Class | AdventurePack | Patron | SetBonus | Spell | SocketOption
                | EffectDamage | SocketLabel => {}
            }
            Ok(())
        })?;
        let mut owners = BTreeMap::new();
        let mut effects = BTreeMap::new();
        let ids = OwnerKey::by_row(db)?;
        let mut query = db.prepare("SELECT 'item',i.id,'items',i.name,NULL,NULL,i.enhancement_bonus,i.provenance FROM items i
            UNION ALL SELECT 'augment',id,'augments',name,family,NULL,NULL,provenance FROM augments
            UNION ALL SELECT 'feat',id,'feats',name,NULL,NULL,NULL,NULL FROM feats
            UNION ALL SELECT 'set_bonus_tier',t.id,'set_bonuses',s.name,NULL,t.equipped_count,NULL,NULL FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id
            UNION ALL SELECT 'socket_option',o.id,'socket_option_sets',s.slug,NULL,NULL,NULL,NULL FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id
            UNION ALL SELECT 'effect',id,'effects',name,NULL,NULL,NULL,NULL FROM effects")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            let id: i64 = row.get(1)?;
            let table: String = row.get(2)?;
            let name: String = row.get(3)?;
            let family: Option<String> = row.get(4)?;
            let tier: Option<i64> = row.get(5)?;
            let provenance: Option<String> = row.get(7)?;
            let mut matched = Vec::new();
            for address in notes.owner_addresses(&table, &name) {
                for c in by_address.get(&address).into_iter().flatten() {
                    if c.family.as_ref().is_some_and(|f| Some(f) != family.as_ref())
                        || c.equipped_count != tier
                        || provenance.as_deref().is_some_and(|p| p != ddo_model::enums::Provenance::Maetrim.as_str())
                        || (c.targets_socket_option() && sockets.option_id(c, &name)? != Some(id))
                    {
                        continue;
                    }
                    matched.push(c.clone());
                }
            }
            if kind == "effect" {
                if !matched.is_empty() {
                    effects.insert(name, matched);
                }
            } else {
                let key = ids.get(&(kind.as_str(), id)).context("owner has no stable key")?;
                owners
                    .insert(key.clone(), Owner { enhancement: row.get(6)?, corrections: matched, ..Owner::default() });
            }
        }
        let mut bonuses = db.prepare("SELECT b.owner_kind,b.owner_id,s.name,t.name,b.amount,e.name FROM owner_bonuses b
            JOIN effects s ON s.id=b.stat_id LEFT JOIN bonus_types t ON t.id=b.bonus_type_id LEFT JOIN effects e ON e.id=b.via_effect_id")?;
        let mut rows = bonuses.query([])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            if let Some(owner) = ids.get(&(kind.as_str(), row.get(1)?)).and_then(|key| owners.get_mut(key)) {
                owner.bonuses.push(Grant {
                    stat: row.get(2)?,
                    bonus: row.get(3)?,
                    amount: row.get(4)?,
                    effect: row.get(5)?,
                });
            }
        }
        for kind in EffectOwner::ALL {
            if kind == EffectOwner::CraftingRecipeGroup {
                continue;
            }
            let (table, column) = kind.table();
            let mut links = db.prepare(&format!(
                "SELECT l.{column},e.name,t.name,COALESCE(l.value,e.default_value),COALESCE(l.value2,e.default_value2)
                FROM {table} l JOIN effects e ON e.id=l.effect_id LEFT JOIN bonus_types t ON t.id=l.bonus_type_id"
            ))?;
            let mut rows = links.query([])?;
            while let Some(row) = rows.next()? {
                let key = &ids[&(kind.as_str(), row.get(0)?)];
                owners.get_mut(key).context("effect link without owner")?.links.push(Link {
                    effect: row.get(1)?,
                    bonus: row.get(2)?,
                    values: [row.get(3)?, row.get(4)?],
                });
            }
        }
        Ok(Self { owners, groups, effects, removals })
    }
}

struct Comparison<'a> {
    witness: Witness,
    pairs: &'a OwnerPairs,
    vocabulary: XmlVocabulary,
}

fn single_amount(text: &str) -> Result<i64, AmountRefusal> {
    let mut values = text.split_whitespace().map(crate::amount::integer);
    let first = values.next().ok_or(AmountRefusal::NumberList)??;
    for value in values {
        if value? != first {
            return Err(AmountRefusal::NumberList);
        }
    }
    Ok(first)
}

fn together(results: impl IntoIterator<Item = Outcome>) -> Outcome {
    let mut answer = Outcome::Shown;
    for outcome in results {
        match outcome {
            Outcome::Shown => {}
            Outcome::Corrected => answer = outcome,
            Outcome::Listed(_) | Outcome::Unmapped(_) => return outcome,
        }
    }
    answer
}

impl Comparison<'_> {
    fn outcome(&self, row: &ListedAmount) -> Result<Outcome> {
        if let AmountField::Effect { kind, .. } = &row.field {
            if let Some(listed) = EFFECT_MAP.listed_effect(kind) {
                return Ok(Outcome::Listed(listed));
            }
        }
        match &row.owner {
            AmountOwner::Entity { position, .. } => self.on_owner(position, row, None),
            AmountOwner::Definition { uses, .. } => {
                let mut results = Vec::new();
                for usage in uses.iter() {
                    if matches!(self.pairs.get(&usage.position),Some(OwnerOutcome::Written(key)) if self.witness.owners.contains_key(key))
                    {
                        results.push(self.on_owner(&usage.position, row, Some(&usage.buff))?);
                    }
                }
                if results.is_empty() {
                    let first = uses.first().context("definition without users")?;
                    return self.on_owner(&first.position, row, Some(&first.buff));
                }
                Ok(together(results))
            }
        }
    }

    fn on_owner(
        &self,
        position: &XmlOwner,
        row: &ListedAmount,
        usage: Option<&crate::xml::items::Buff>,
    ) -> Result<Outcome> {
        use AmountRefusal::*;
        let owner = match self.pairs.get(position) {
            None => {
                return Ok(Outcome::Unmapped(match position {
                    XmlOwner::Tier(..) => DuplicateSet,
                    XmlOwner::Item(..) => Cosmetic,
                    XmlOwner::Option(path, index, ..)
                        if self.pairs.get(&XmlOwner::Item(path.clone(), *index)).is_none() =>
                    {
                        Cosmetic
                    }
                    _ => MissingOwner,
                }))
            }
            Some(OwnerOutcome::Removed(key)) => {
                return Ok(if self.witness.removals.contains(key) {
                    Outcome::Corrected
                } else {
                    Outcome::Unmapped(MissingOwner)
                })
            }
            Some(OwnerOutcome::Written(key)) => {
                let Some(owner) = self.witness.owners.get(key) else { return Ok(Outcome::Unmapped(MissingOwner)) };
                owner
            }
        };
        let amount = match single_amount(&row.amount) {
            Ok(number) => number,
            Err(reason) => return Ok(Outcome::Unmapped(reason)),
        };
        let buffs = &self.vocabulary.buff_resolver;
        match &row.field {
            AmountField::Value { buff, slot, .. } => {
                let slot = slot.parse::<usize>().unwrap_or(usize::MAX);
                let family = buffs.family_name(buff, None);
                let Ok(bonus) = buffs.link_bonus_type(buff) else { return Ok(Outcome::Unmapped(UnknownBonusType)) };
                let Ok(resolved) = buffs.resolved(buff) else { return Ok(Outcome::Unmapped(UnknownBonusType)) };
                let demand = Demand { stat: None, effect: &family, amount, slot, bonus };
                match resolved {
                    ResolvedBuff::EnhancementBonus(_) if slot == 1 => {
                        if owner.enhancement == Some(amount) {
                            return Ok(Outcome::Shown);
                        }
                        if owner.corrections.iter().any(|c| {
                            c.kind == CorrectionKind::Item
                                && c.field == "enhancement_bonus"
                                && c.from == CorrectionValue::Integer(amount)
                        }) {
                            return Ok(Outcome::Corrected);
                        }
                        Ok(Outcome::Unmapped(if owner.enhancement.is_some() { OtherNumber } else { BuffValue }))
                    }
                    ResolvedBuff::EnhancementBonus(_) => Ok(Outcome::Unmapped(BuffValue)),
                    ResolvedBuff::Bonuses { stats, .. } => {
                        let mut checks = Vec::new();
                        for stat in stats {
                            if matches!(
                                (slot, stat.amount_from),
                                (1, AmountFrom::ItemValue1) | (2, AmountFrom::ItemValue2)
                            ) {
                                checks.push(self.witness.check(
                                    owner,
                                    &Demand { stat: Some(stat.stat.name), bonus: stat.bonus_type, ..demand },
                                )?);
                            }
                        }
                        if checks.is_empty() {
                            return self.witness.check(owner, &demand);
                        }
                        Ok(together(checks))
                    }
                    ResolvedBuff::NamedEffect { name } => {
                        self.witness.check(owner, &Demand { effect: &name, ..demand })
                    }
                    ResolvedBuff::Effect { .. } => self.witness.check(owner, &demand),
                }
            }
            AmountField::Effect { effect, kind, value_slot, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let effects = &self.vocabulary.effect_resolver;
                let Ok(typed) = effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return Ok(Outcome::Unmapped(UnknownBonusType));
                };
                let Ok(resolved) = usage.map(|buff| buffs.resolved(buff)).transpose() else {
                    return Ok(Outcome::Unmapped(UnknownBonusType));
                };
                let bonus = match usage {
                    Some(buff) => match buffs.link_bonus_type(buff) {
                        Ok(bonus) => bonus,
                        Err(_) => return Ok(Outcome::Unmapped(UnknownBonusType)),
                    },
                    None => typed,
                };
                let slot = value_slot.unwrap_or(1);
                let amount = value_slot.and_then(|s| usage.and_then(|buff| buff.value(s))).unwrap_or(amount);
                let family = usage.map(|b| buffs.family_name(b, None));
                let demand = Demand { stat: None, effect: family.as_deref().unwrap_or(kind), amount, slot, bonus };
                match effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(stats)) if !stats.is_empty() => {
                        let mut checks = Vec::new();
                        for stat in stats {
                            let bonus = match &resolved {
                                Some(ResolvedBuff::Bonuses { stats, .. }) => {
                                    stats.iter().find(|s| s.stat.name == stat.name).map_or(typed, |s| s.bonus_type)
                                }
                                _ => typed,
                            };
                            checks.push(self.witness.check(owner, &Demand { stat: Some(stat.name), bonus, ..demand })?);
                        }
                        let answer = together(checks);
                        Ok(match answer {
                            Outcome::Unmapped(NoLine) => Outcome::Unmapped(match effect.amount_type.as_deref() {
                                None | Some("") => MissingType,
                                Some("Simple") if usage.is_some() && !effect.is_plain() => NonPlain,
                                Some("Simple") => NoLine,
                                Some(_) => UnsupportedType,
                            }),
                            _ => answer,
                        })
                    }
                    Some(LineTarget::Potency) => self.witness.check(owner, &Demand { effect: "Potency", ..demand }),
                    Some(LineTarget::Named { name, .. }) => {
                        self.witness.check(owner, &Demand { effect: &name, ..demand })
                    }
                    None | Some(LineTarget::Stats(_)) => {
                        if family.is_some() && effect.types.len() == 1 {
                            let answer = self.witness.check(owner, &demand)?;
                            if answer != Outcome::Unmapped(BuffValue) {
                                return Ok(answer);
                            }
                        }
                        Ok(Outcome::Unmapped(if EFFECT_MAP.is_classified_effect_type(kind) {
                            UnmappedTarget
                        } else {
                            UnknownEffect
                        }))
                    }
                }
            }
        }
    }
}

struct Demand<'a> {
    stat: Option<&'a str>,
    effect: &'a str,
    amount: i64,
    slot: usize,
    bonus: Option<BonusType>,
}

impl Link {
    fn value(&self, slot: usize) -> Option<i64> {
        slot.checked_sub(1).and_then(|index| self.values.get(index)).copied().flatten()
    }
}

impl Demand<'_> {
    fn bonus_matches(&self, bonus: Option<&str>) -> bool {
        self.bonus.is_none_or(|expected| Some(expected.name()) == bonus)
    }
}

impl Witness {
    fn named_result(&self, link: &Link, want: &Demand<'_>) -> Outcome {
        use AmountRefusal::*;
        let value = link.value(want.slot);
        let rules = self.groups.effect_named(&link.effect).map_or(&[][..], |effect| effect.bonuses.as_slice());
        let matches = |rule: &crate::groupings::GroupingBonus| {
            rule.constant == Some(want.amount)
                || (usize::try_from(rule.amount_from).ok() == Some(want.slot) && value == Some(want.amount))
        };
        if value != Some(want.amount) && !rules.iter().any(matches) {
            let numbered = link.values.iter().any(Option::is_some) || rules.iter().any(|rule| rule.constant.is_some());
            return Outcome::Unmapped(if numbered { OtherNumber } else { NoNumber });
        }
        let accepts = match link.bonus.as_deref() {
            Some(name) => want.bonus_matches(Some(name)),
            None => {
                want.bonus.is_none()
                    || rules.iter().all(|rule| rule.bonus_type.is_none())
                    || rules.iter().any(|rule| {
                        matches(rule) && rule.bonus_type.as_deref().is_some_and(|name| want.bonus_matches(Some(name)))
                    })
            }
        };
        if accepts {
            Outcome::Shown
        } else {
            Outcome::Unmapped(OtherType)
        }
    }

    fn same_effect(&self, name: &str, expected: &str) -> bool {
        name == expected
            || self
                .effects
                .get(name)
                .is_some_and(|notes| notes.iter().any(|c| c.field == "name" && c.upstream_names().contains(&expected)))
    }

    fn check(&self, owner: &Owner, want: &Demand<'_>) -> Result<Outcome> {
        use AmountRefusal::*;
        let mut reason = if want.stat.is_some() { NoLine } else { BuffValue };
        if let Some(stat) = want.stat {
            for grant in owner.bonuses.iter().filter(|g| g.stat == stat) {
                if grant.amount == want.amount {
                    if want.bonus_matches(grant.bonus.as_deref()) {
                        return Ok(Outcome::Shown);
                    }
                    reason = OtherType;
                } else if reason != OtherType {
                    reason = OtherNumber;
                }
            }
        } else {
            for link in &owner.links {
                if self.same_effect(&link.effect, want.effect) {
                    match self.named_result(link, want) {
                        Outcome::Unmapped(cause) => reason = cause,
                        outcome => return Ok(outcome),
                    }
                }
            }
        }
        if self.corrected(owner, want)? {
            return Ok(Outcome::Corrected);
        }
        Ok(Outcome::Unmapped(reason))
    }

    fn corrected(&self, owner: &Owner, want: &Demand<'_>) -> Result<bool> {
        let upstream = CorrectionValue::Integer(want.amount);
        let matching_type = |link: &Link| {
            want.bonus_matches(link.bonus.as_deref())
                || owner.bonuses.iter().any(|g| {
                    g.effect.as_ref() == Some(&link.effect)
                        && want.stat.is_none_or(|stat| g.stat == stat)
                        && want.bonus_matches(g.bonus.as_deref())
                })
        };
        let corrected_type_shows = |c: &Correction, link: Option<&Link>| {
            let Some(old) = c.from.as_text() else { return false };
            let Some(new) = c.to.as_text() else { return false };
            if want.bonus.map(BonusType::name) != Some(old) {
                return false;
            }
            if let Some(stat) = want.stat {
                owner.bonuses.iter().any(|g| {
                    g.amount == want.amount
                        && g.stat == stat
                        && g.bonus.as_deref() == Some(new)
                        && link.is_none_or(|l| g.effect.as_ref() == Some(&l.effect) || l.effect == stat)
                })
            } else {
                link.is_some_and(|l| {
                    l.bonus.as_deref() == Some(new)
                        && self.named_result(l, &Demand { bonus: None, ..*want }) == Outcome::Shown
                })
            }
        };
        let applies = |c: &Correction| -> Result<bool> {
            let (Some(name), Some(stat)) = (c.stat.as_deref(), want.stat) else { return Ok(false) };
            Ok(name == stat
                || self.groups.effect_named(name).is_some() && self.groups.expanded_stat_names(name)?.contains(stat))
        };
        let mut translated = BTreeSet::new();
        for c in &owner.corrections {
            if c.kind.corrects_a_bonus()
                && c.field == "bonus_type"
                && c.bonus_value.is_none_or(|v| v == want.amount)
                && want.bonus.is_some_and(|b| c.from.as_text() == Some(b.name()))
                && applies(c)?
            {
                if corrected_type_shows(c, None) {
                    return Ok(true);
                }
                if let Some(name) = c.to.as_text() {
                    translated.insert(name);
                }
            }
        }
        for c in &owner.corrections {
            if c.kind.corrects_a_bonus()
                && matches!(c.field.as_str(), "value" | "remove")
                && c.from == upstream
                && c.bonus_value.is_none_or(|v| v == want.amount)
                && (want.bonus_matches(c.bonus_type.as_deref())
                    || (c.field == "value" && c.bonus_type.as_deref().is_some_and(|name| translated.contains(name))))
                && applies(c)?
            {
                return Ok(true);
            }
            if c.kind != CorrectionKind::ItemEffect {
                continue;
            }
            let name = if c.field == "effect" { c.from.as_text() } else { c.effect.as_deref() };
            let Some(name) = name else { continue };
            if !self.same_effect(name, want.effect) && want.stat != Some(name) {
                continue;
            }
            match c.field.as_str() {
                "remove" | "effect" => return Ok(true),
                "value" | "value2"
                    if matches!((c.field.as_str(), want.slot), ("value", 1) | ("value2", 2))
                        && c.from == upstream
                        && (want.bonus.is_none()
                            || owner.links.iter().any(|l| self.same_effect(&l.effect, name) && matching_type(l))) =>
                {
                    return Ok(true)
                }
                "bonus_type"
                    if owner
                        .links
                        .iter()
                        .any(|l| self.same_effect(&l.effect, name) && corrected_type_shows(c, Some(l))) =>
                {
                    return Ok(true)
                }
                _ => {}
            }
        }
        for link in &owner.links {
            let Some(notes) = self.effects.get(&link.effect) else { continue };
            let named = self.same_effect(&link.effect, want.effect);
            let on_line = want.stat.is_some_and(|stat| {
                link.effect == stat
                    || owner.bonuses.iter().any(|g| g.stat == stat && g.effect.as_ref() == Some(&link.effect))
            });
            if want.stat.is_none() && !named {
                continue;
            }
            for c in notes {
                if c.stat.is_some() && want.stat.is_some() && !applies(c)? {
                    continue;
                }
                if c.stat.is_none() && !named && !on_line {
                    continue;
                }
                match c.field.as_str() {
                    "default_value" if want.slot == 1 && c.from == upstream && matching_type(link) => return Ok(true),
                    "default_value2" if want.slot == 2 && c.from == upstream && matching_type(link) => return Ok(true),
                    "constant" if c.from == upstream && matching_type(link) => return Ok(true),
                    "bonus_type" if corrected_type_shows(c, Some(link)) => return Ok(true),
                    "remove"
                        if applies(c)?
                            && (c.from == upstream
                                || matches!(
                                    &c.from, CorrectionValue::EffectBonus(b) if (b.constant == Some(want.amount)
                                        || (named && b.amount_from > 0 && usize::try_from(b.amount_from).ok() == Some(want.slot)
                                            && link.value(want.slot) == Some(want.amount)))
                                        && want.bonus_matches(b.bonus_type.as_deref().or(link.bonus.as_deref()))
                                )) =>
                    {
                        return Ok(true)
                    }
                    _ => {}
                }
            }
        }
        Ok(false)
    }
}
