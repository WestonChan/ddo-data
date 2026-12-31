use super::{AmountField, AmountOwner, ListedAmount};
use crate::build::{xml_vocabulary, AmountTarget, CorrectionKey, CorrectionNote, LineAmount, XmlOwner, XmlVocabulary};
use crate::corrections::{CorrectionValue, Corrections};
use crate::groupings::Groupings;
use crate::import_ddobuilder::{OwnerKey, OwnerOutcome, OwnerPairs};
use crate::map::buff::{AmountFrom, BuffResolver, ResolvedBuff};
use crate::map::effect::{normalize_option_targets, LineTarget};
use crate::map::effect_map::{ListedEffect, EFFECT_MAP};
use crate::xml::items::Buff;
use crate::AmountRefusal;
use anyhow::{Context, Result};
use ddo_model::enums::{BonusType, CorrectionKind, EffectOwner};
use rusqlite::Connection;
use std::collections::BTreeMap;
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
}

struct Grant {
    stat: String,
    bonus: Option<String>,
    amount: i64,
}

struct Link {
    effect: String,
    bonus: Option<String>,
    values: [Option<i64>; 2],
}

struct Witness {
    owners: BTreeMap<OwnerKey, Owner>,
    groups: Groupings,
    renames: BTreeMap<String, String>,
    records: BTreeMap<CorrectionKey, CorrectionValue>,
}

impl Witness {
    fn load(db: &Connection) -> Result<Self> {
        let groups = Groupings::from_database(db)?;
        let mut records = BTreeMap::new();
        let mut renames = BTreeMap::new();
        Corrections::read_recorded(db, |_, c| {
            if c.kind == CorrectionKind::Effect && c.field == "name" {
                if let Some(name) = c.to.as_text() {
                    for old in c.upstream_names() {
                        renames.insert(old.to_owned(), name.to_owned());
                    }
                }
            }
            records.insert(CorrectionKey::from_correction(&c), c.from);
            Ok(())
        })?;
        let ids = OwnerKey::by_row(db)?;
        let mut owners = ids.values().map(|key| (key.clone(), Owner::default())).collect::<BTreeMap<_, _>>();
        let mut items = db.prepare("SELECT id,enhancement_bonus FROM items WHERE enhancement_bonus IS NOT NULL")?;
        let mut rows = items.query([])?;
        while let Some(row) = rows.next()? {
            let key = &ids[&("item", row.get(0)?)];
            owners.get_mut(key).context("enhancement without item")?.enhancement = row.get(1)?;
        }
        let mut bonuses = db.prepare(
            "SELECT b.owner_kind,b.owner_id,s.name,t.name,b.amount FROM owner_bonuses b
            JOIN effects s ON s.id=b.stat_id LEFT JOIN bonus_types t ON t.id=b.bonus_type_id",
        )?;
        let mut rows = bonuses.query([])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            if let Some(owner) = ids.get(&(kind.as_str(), row.get(1)?)).and_then(|key| owners.get_mut(key)) {
                owner.bonuses.push(Grant { stat: row.get(2)?, bonus: row.get(3)?, amount: row.get(4)? });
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
        Ok(Self { owners, groups, renames, records })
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

fn buff_effect(buffs: &BuffResolver, buff: &Buff, resolved: &ResolvedBuff) -> Option<String> {
    match resolved {
        ResolvedBuff::EnhancementBonus(_) => None,
        ResolvedBuff::NamedEffect { name } => Some(name.clone()),
        ResolvedBuff::Bonuses { .. } if buffs.defined_type(buff) == "SkillBonusAbility" => {
            Some(format!("{} Skills", buff.target.as_deref()?.trim()))
        }
        ResolvedBuff::Bonuses { stats, .. } => Some(buffs.family_name(buff, stats.first().map(|s| s.stat.name))),
        ResolvedBuff::Effect { .. } => Some(buffs.family_name(buff, None)),
    }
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

    fn on_owner(&self, position: &XmlOwner, row: &ListedAmount, usage: Option<&Buff>) -> Result<Outcome> {
        use AmountRefusal::*;
        let (owner, changes) = match self.pairs.get(position) {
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
                return Ok(if self.witness.records.contains_key(key) {
                    Outcome::Corrected
                } else {
                    Outcome::Unmapped(MissingOwner)
                })
            }
            Some(OwnerOutcome::Written(key)) => {
                let Some(owner) = self.witness.owners.get(key) else { return Ok(Outcome::Unmapped(MissingOwner)) };
                (owner, self.pairs.changes.get(key).map_or(&[][..], Vec::as_slice))
            }
        };
        let outcome = self.on_line(owner, changes, row, usage);
        if !matches!(outcome, Outcome::Unmapped(_))
            || changes.is_empty()
            || matches!(row.owner, AmountOwner::Definition { active: false, .. })
        {
            return Ok(outcome);
        }
        let buff = match &row.field {
            AmountField::Value { buff, .. } | AmountField::Effect { inline_buff: Some((_, buff)), .. } => {
                Some(buff.as_ref())
            }
            AmountField::Effect { .. } => usage,
        };
        if let Some(buff) = buff {
            let buffs = &self.vocabulary.buff_resolver;
            let name = buffs.resolved(buff).ok().and_then(|resolved| buff_effect(buffs, buff, &resolved));
            if name.is_some_and(|name| self.witness.whole_line_corrected(owner, changes, &name)) {
                return Ok(Outcome::Corrected);
            }
        }
        Ok(outcome)
    }

    fn on_line(&self, owner: &Owner, changes: &[CorrectionNote], row: &ListedAmount, usage: Option<&Buff>) -> Outcome {
        use AmountRefusal::*;
        let amount = match single_amount(&row.amount) {
            Ok(number) => number,
            Err(reason) => return Outcome::Unmapped(reason),
        };
        let mut buffs = &self.vocabulary.buff_resolver;
        let alternate;
        if let AmountOwner::Definition { kind, definition, active: false, .. } = &row.owner {
            alternate = buffs.with_definition(kind, definition);
            buffs = &alternate;
        }
        let check = |target: AmountTarget, bonus: Option<BonusType>, number: i64, writable: bool| {
            self.witness.judge(
                owner,
                changes,
                LineAmount { target, bonus: bonus.map(|b| b.name().to_owned()), number },
                writable,
            )
        };
        match &row.field {
            AmountField::Value { buff, slot, value_index, .. } => {
                let writable = !buff.values[value_index + 1..].iter().any(|(s, _)| s == slot);
                let slot = slot.parse().unwrap_or(usize::MAX);
                let (Ok(bonus), Ok(resolved)) = (buffs.link_bonus_type(buff), buffs.resolved(buff)) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                match &resolved {
                    ResolvedBuff::EnhancementBonus(_) if slot == 1 => {
                        return check(AmountTarget::Enhancement, None, amount, writable)
                    }
                    ResolvedBuff::EnhancementBonus(_) => return Outcome::Unmapped(BuffValue),
                    ResolvedBuff::Bonuses { stats, .. } => {
                        let mut checks = stats
                            .iter()
                            .filter(|stat| {
                                matches!(
                                    (slot, stat.amount_from),
                                    (1, AmountFrom::ItemValue1) | (2, AmountFrom::ItemValue2)
                                )
                            })
                            .map(|stat| {
                                check(AmountTarget::Stat(stat.stat.name.to_owned()), stat.bonus_type, amount, writable)
                            })
                            .peekable();
                        if checks.peek().is_some() {
                            return together(checks);
                        }
                    }
                    ResolvedBuff::NamedEffect { .. } | ResolvedBuff::Effect { .. } => {}
                }
                let Some(name) = buff_effect(buffs, buff, &resolved) else { return Outcome::Unmapped(BuffValue) };
                check(AmountTarget::Text(name, slot), bonus, amount, writable)
            }
            AmountField::Effect { effect, kind, value_slot, amount_index, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let effects = &self.vocabulary.effect_resolver;
                let Ok(typed) = effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                let writable = amount_index + 1 == effect.typed.amounts().len()
                    && effect.simple_integer_amount().is_ok()
                    && match row.owner {
                        AmountOwner::Definition { active, .. } => active && effect.is_plain(),
                        AmountOwner::Entity { ref position, .. } => !matches!(position, XmlOwner::Item(..)),
                    };
                let (bonus, number) = if let Some(buff) = usage {
                    let Ok(bonus) = buffs.effect_type_on_buff(buff, typed) else {
                        return Outcome::Unmapped(UnknownBonusType);
                    };
                    (bonus, value_slot.and_then(|slot| buff.value(slot)).unwrap_or(amount))
                } else {
                    (typed, amount)
                };
                let judge = |target| check(target, bonus, number, writable);
                let named = |name| judge(AmountTarget::Text(name, value_slot.unwrap_or(1)));
                match effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(stats)) if !stats.is_empty() => {
                        let checks = stats.iter().map(|stat| judge(AmountTarget::Stat(stat.name.to_owned())));
                        match together(checks) {
                            Outcome::Unmapped(NoLine) => Outcome::Unmapped(match effect.amount_type.as_deref() {
                                None | Some("") => MissingType,
                                Some("Simple") if usage.is_some() && !effect.is_plain() => NonPlain,
                                Some("Simple") => NoLine,
                                Some(_) => UnsupportedType,
                            }),
                            answer => answer,
                        }
                    }
                    Some(LineTarget::Potency) => named("Potency".into()),
                    Some(LineTarget::Named { name, .. }) => named(name),
                    _ => {
                        if let Some(buff) = usage.filter(|_| effect.types.len() == 1) {
                            let name = buffs
                                .resolved(buff)
                                .ok()
                                .and_then(|resolved| buff_effect(buffs, buff, &resolved))
                                .unwrap_or_else(|| buffs.family_name(buff, None));
                            let answer = named(name);
                            if answer != Outcome::Unmapped(BuffValue) {
                                return answer;
                            }
                        }
                        Outcome::Unmapped(if EFFECT_MAP.is_classified_effect_type(kind) {
                            UnmappedTarget
                        } else {
                            UnknownEffect
                        })
                    }
                }
            }
        }
    }
}

impl LineAmount {
    fn accepts(&self, bonus: Option<&str>) -> bool {
        self.bonus.is_none() || self.bonus.as_deref() == bonus
    }

    fn matches(&self, before: &Self) -> bool {
        self.target == before.target
            && self.number == before.number
            && (self.accepts(before.bonus.as_deref())
                || (matches!(self.target, AmountTarget::Text(..)) && before.bonus.is_none()))
    }
}

impl Witness {
    fn current<'a>(&'a self, name: &'a str) -> &'a str {
        self.renames.get(name).map_or(name, String::as_str)
    }

    fn held(&self, owner: &Owner, line: &LineAmount) -> Result<(), AmountRefusal> {
        use AmountRefusal::*;
        if line.target == AmountTarget::Enhancement {
            return match owner.enhancement {
                Some(n) if n == line.number => Ok(()),
                Some(_) => Err(OtherNumber),
                None => Err(BuffValue),
            };
        }
        if let AmountTarget::Stat(stat) = &line.target {
            let mut reason = NoLine;
            for grant in owner.bonuses.iter().filter(|g| &g.stat == stat) {
                if grant.amount == line.number {
                    if line.accepts(grant.bonus.as_deref()) {
                        return Ok(());
                    }
                    reason = OtherType;
                } else if reason != OtherType {
                    reason = OtherNumber;
                }
            }
            return Err(reason);
        }
        let AmountTarget::Text(name, slot) = &line.target else { unreachable!() };
        let name = self.current(name);
        let rules = self.groups.effect_named(name).map_or(&[][..], |e| e.bonuses.as_slice());
        let mut reason = BuffValue;
        for link in owner.links.iter().filter(|l| l.effect == name) {
            let value = slot.checked_sub(1).and_then(|i| link.values.get(i)).copied().flatten();
            if value != Some(line.number) && !rules.iter().any(|r| r.constant == Some(line.number)) {
                if reason != OtherType {
                    reason = if link.values.iter().any(Option::is_some) || rules.iter().any(|r| r.constant.is_some()) {
                        OtherNumber
                    } else {
                        NoNumber
                    };
                }
                continue;
            }
            let accepts = match link.bonus.as_deref() {
                Some(b) => line.accepts(Some(b)),
                None => {
                    rules.iter().all(|r| r.bonus_type.is_none())
                        || rules.iter().any(|r| {
                            (r.constant == Some(line.number)
                                || (value == Some(line.number) && usize::try_from(r.amount_from).ok() == Some(*slot)))
                                && line.accepts(r.bonus_type.as_deref())
                        })
                }
            };
            if accepts {
                return Ok(());
            }
            reason = OtherType;
        }
        Err(reason)
    }

    fn whole_line_corrected(&self, owner: &Owner, changes: &[CorrectionNote], effect: &str) -> bool {
        changes.iter().any(|note| {
            let CorrectionNote::ItemEffect { before, after, record } = note else { return false };
            if before != effect {
                return false;
            }
            let Some(upstream) = self.records.get(record) else { return false };
            match after {
                None => true,
                Some(name) => {
                    upstream.as_text() == Some(effect)
                        && owner.links.iter().any(|link| link.effect == self.current(name))
                }
            }
        })
    }

    fn judge(&self, owner: &Owner, changes: &[CorrectionNote], mut line: LineAmount, writable: bool) -> Outcome {
        let Err(reason) = self.held(owner, &line) else { return Outcome::Shown };
        if writable {
            let mut followed = false;
            for note in changes {
                let CorrectionNote::Amount { before, after, records } = note else { continue };
                if !line.matches(before) {
                    continue;
                }
                if !records.iter().all(|record| self.records.contains_key(record)) {
                    return Outcome::Unmapped(reason);
                }
                let Some(after) = after else { return Outcome::Corrected };
                line = after.clone();
                followed = true;
            }
            if followed && self.held(owner, &line).is_ok() {
                return Outcome::Corrected;
            }
        }
        Outcome::Unmapped(reason)
    }
}
