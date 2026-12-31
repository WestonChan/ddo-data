use super::{AmountField, AmountOwner, BuffUse, ListedAmount};
use crate::build::{xml_vocabulary, AmountTarget, CorrectionKey, CorrectionNote, LineAmount, XmlOwner, XmlVocabulary};
use crate::groupings::Groupings;
use crate::import_ddobuilder::{recorded_changes, OwnerKey, OwnerOutcome, OwnerPairs, Records};
use crate::map::buff::{AmountFrom, BuffResolver, ResolvedBuff};
use crate::map::effect::{normalize_option_targets, LineTarget};
use crate::map::effect_map::{ListedEffect, EFFECT_MAP};
use crate::xml::items::Buff;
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
    let mut counts = Counts::default();
    let mut results = Vec::with_capacity(rows.len());
    for row in rows {
        counts.row = results.len();
        results.push(comparison.outcome(row, &mut counts)?);
    }
    let mut retry = BTreeSet::new();
    counts.states.retain(|_, state| {
        if state.sources.len() <= state.capacity {
            return false;
        }
        retry.append(&mut state.rows);
        true
    });
    counts.rechecking = true;
    for index in retry {
        results[index] = comparison.outcome(&rows[index], &mut counts)?;
    }
    Ok(results)
}

#[derive(Default)]
struct Counts {
    states: BTreeMap<(OwnerKey, LineAmount), Claims>,
    row: usize,
    rechecking: bool,
}

#[derive(Default)]
struct Claims {
    capacity: usize,
    sources: BTreeSet<(usize, usize)>,
    rows: BTreeSet<usize>,
}

impl Counts {
    fn contested(
        &mut self,
        key: &OwnerKey,
        source: (usize, usize),
        notes: &[CorrectionNote],
        state: &LineAmount,
    ) -> bool {
        let address = (key.clone(), state.clone());
        if self.rechecking {
            return self.states.contains_key(&address);
        }
        let claims = self.states.entry(address).or_insert_with(|| Claims {
            capacity: notes
                .iter()
                .filter(|n| matches!(n, CorrectionNote::Amount { before, .. } if before == state))
                .count(),
            ..Claims::default()
        });
        claims.sources.insert(source);
        claims.rows.insert(self.row);
        false
    }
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
    records: Records,
}

impl Witness {
    fn load(db: &Connection) -> Result<Self> {
        let groups = Groupings::from_database(db)?;
        let mut renames = BTreeMap::new();
        let records = recorded_changes(db, |c| {
            if c.kind == CorrectionKind::Effect && c.field == "name" {
                if let Some(name) = c.to.as_text() {
                    for old in c.upstream_names() {
                        renames.insert(old.to_owned(), name.to_owned());
                    }
                }
            }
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Eligibility {
    Settle,
    ContestOnly,
    Neither,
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
            Outcome::Corrected if answer == Outcome::Shown => answer = outcome,
            Outcome::Listed(_) | Outcome::Unmapped(_) if matches!(answer, Outcome::Shown | Outcome::Corrected) => {
                answer = outcome
            }
            _ => {}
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
    fn outcome(&self, row: &ListedAmount, counts: &mut Counts) -> Result<Outcome> {
        if let AmountField::Effect { kind, .. } = &row.field {
            if let Some(listed) = EFFECT_MAP.listed_effect(kind) {
                return Ok(Outcome::Listed(listed));
            }
        }
        match &row.owner {
            AmountOwner::Entity { position, .. } => self.on_owner(position, row, None, counts),
            AmountOwner::Definition { uses, .. } => {
                let mut results = Vec::new();
                for usage in uses.iter() {
                    if matches!(self.pairs.get(&usage.position),Some(OwnerOutcome::Written(key)) if self.witness.owners.contains_key(key))
                    {
                        results.push(self.on_owner(&usage.position, row, Some(usage), counts)?);
                    }
                }
                if results.is_empty() {
                    let first = uses.first().context("definition without users")?;
                    return self.on_owner(&first.position, row, Some(first), counts);
                }
                Ok(together(results))
            }
        }
    }

    fn on_owner(
        &self,
        position: &XmlOwner,
        row: &ListedAmount,
        usage: Option<&BuffUse>,
        counts: &mut Counts,
    ) -> Result<Outcome> {
        use AmountRefusal::*;
        let (key, owner, changes) = match self.pairs.get(position) {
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
                return Ok(self.record(key, MissingOwner).map_or_else(Outcome::Unmapped, |_| Outcome::Corrected))
            }
            Some(OwnerOutcome::Written(key)) => {
                let Some(owner) = self.witness.owners.get(key) else { return Ok(Outcome::Unmapped(MissingOwner)) };
                (key, owner, self.pairs.changes.get(key).map_or(&[][..], Vec::as_slice))
            }
        };
        let source = match (&row.field, usage) {
            (_, Some(user)) => (0, user.buff_index),
            (AmountField::Value { buff_index, .. }, _) => (0, *buff_index),
            (AmountField::Effect { effect_index, .. }, _) => {
                let tier = if let XmlOwner::Tier(_, _, index) = position { *index } else { 0 };
                (tier, *effect_index)
            }
        };
        let usage = usage.map(|u| u.buff.as_ref());
        let inputs = self.pairs.buffs.get(position).and_then(|buffs| buffs.get(source.1));
        let outcome =
            self.on_line(owner, changes, row, usage, inputs, |state| counts.contested(key, source, changes, state));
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
            if let Some(name) = name {
                return Ok(self.whole_line(owner, changes, &name, outcome));
            }
        }
        Ok(outcome)
    }

    fn on_line(
        &self,
        owner: &Owner,
        changes: &[CorrectionNote],
        row: &ListedAmount,
        usage: Option<&Buff>,
        inputs: Option<&crate::build::BuffInputs>,
        mut contested: impl FnMut(&LineAmount) -> bool,
    ) -> Outcome {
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
        let mut check = |target: AmountTarget, bonus: Option<BonusType>, number: i64, eligibility: Eligibility| {
            self.judge(
                owner,
                changes,
                LineAmount { target, bonus: bonus.map(|b| b.name().to_owned()), number },
                eligibility,
                &mut contested,
            )
        };
        match &row.field {
            AmountField::Value { buff, slot, value_index, .. } => {
                let Some(slot) = buff.slot_number(slot) else { return Outcome::Unmapped(BuffValue) };
                let eligibility = match inputs {
                    Some(used) if used.values.contains(&Some(*value_index)) => Eligibility::Settle,
                    _ => Eligibility::Neither,
                };
                let (Ok(bonus), Ok(resolved)) = (buffs.link_bonus_type(buff), buffs.resolved(buff)) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                match &resolved {
                    ResolvedBuff::EnhancementBonus(_) if slot == 1 => {
                        return check(AmountTarget::Enhancement, None, amount, eligibility)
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
                                check(
                                    AmountTarget::Stat(stat.stat.name.to_owned()),
                                    stat.bonus_type,
                                    amount,
                                    eligibility,
                                )
                            })
                            .peekable();
                        if checks.peek().is_some() {
                            return together(checks);
                        }
                    }
                    ResolvedBuff::NamedEffect { .. } | ResolvedBuff::Effect { .. } => {}
                }
                let Some(name) = buff_effect(buffs, buff, &resolved) else { return Outcome::Unmapped(BuffValue) };
                check(AmountTarget::Text(name, slot), bonus, amount, eligibility)
            }
            AmountField::Effect { effect, kind, value_slot, amount_index, effect_index, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let effects = &self.vocabulary.effect_resolver;
                let Ok(typed) = effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                let current =
                    amount_index + 1 == effect.typed.amounts().len() && effect.simple_integer_amount().is_ok();
                let eligibility = match &row.owner {
                    _ if !current => Eligibility::Neither,
                    AmountOwner::Entity { position: XmlOwner::Item(..), .. } => Eligibility::Neither,
                    AmountOwner::Entity { .. } => Eligibility::Settle,
                    AmountOwner::Definition { active: false, .. } => Eligibility::Neither,
                    AmountOwner::Definition { .. }
                        if inputs.is_some_and(|used| used.effects.contains(effect_index)) =>
                    {
                        Eligibility::Settle
                    }
                    AmountOwner::Definition { .. } if effect.is_plain() => Eligibility::ContestOnly,
                    AmountOwner::Definition { .. } => Eligibility::Neither,
                };
                let (bonus, number) = if let Some(buff) = usage {
                    let Ok(bonus) = buffs.effect_type_on_buff(buff, typed) else {
                        return Outcome::Unmapped(UnknownBonusType);
                    };
                    (bonus, value_slot.and_then(|slot| buff.value(slot)).unwrap_or(amount))
                } else {
                    (typed, amount)
                };
                let mut judge = |target| check(target, bonus, number, eligibility);
                let mut named = |name| judge(AmountTarget::Text(name, value_slot.unwrap_or(1)));
                match effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(stats)) if !stats.is_empty() => {
                        let defaults = inputs.map(|used| used.stat_defaults.as_slice()).unwrap_or_default();
                        let checks = stats.iter().map(|stat| {
                            let used = defaults.iter().any(|&(name, n, index)| {
                                stat.name == name && amount == n && index.is_none_or(|i| i == *effect_index)
                            });
                            let eligible = match eligibility {
                                Eligibility::ContestOnly if used => Eligibility::Settle,
                                other => other,
                            };
                            check(AmountTarget::Stat(stat.name.to_owned()), bonus, number, eligible)
                        });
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
}

impl Comparison<'_> {
    fn record(&self, key: &CorrectionKey, absent: AmountRefusal) -> Result<(), AmountRefusal> {
        let recorded = self.witness.records.get(key).ok_or(absent)?;
        if self.pairs.records.get(key) != Some(recorded) {
            return Err(AmountRefusal::OtherRecord);
        }
        Ok(())
    }

    fn whole_line(&self, owner: &Owner, changes: &[CorrectionNote], effect: &str, fallback: Outcome) -> Outcome {
        for note in changes {
            let CorrectionNote::ItemEffect { before, after, record } = note else { continue };
            if before != effect || !self.witness.records.contains_key(record) {
                continue;
            }
            if let Err(reason) = self.record(record, AmountRefusal::NoLine) {
                return Outcome::Unmapped(reason);
            }
            if after.as_ref().is_none_or(|name| {
                self.witness.records[record].0.as_text() == Some(effect)
                    && owner.links.iter().any(|link| link.effect == self.witness.current(name))
            }) {
                return Outcome::Corrected;
            }
        }
        fallback
    }

    fn judge(
        &self,
        owner: &Owner,
        changes: &[CorrectionNote],
        line: LineAmount,
        eligibility: Eligibility,
        contested: &mut impl FnMut(&LineAmount) -> bool,
    ) -> Outcome {
        let Err(reason) = self.witness.held(owner, &line) else { return Outcome::Shown };
        if eligibility == Eligibility::Neither
            || changes.is_empty()
            || (eligibility == Eligibility::ContestOnly && !matches!(line.target, AmountTarget::Stat(_)))
        {
            return Outcome::Unmapped(reason);
        }
        let mut reached = vec![(&line, false)];
        let mut failure = None;
        for note in changes {
            let CorrectionNote::Amount { before, after, records, line } = note else { continue };
            let mut follows = false;
            for (state, advanced) in &mut reached {
                if state.matches(before) {
                    *advanced = true;
                    follows = true;
                }
            }
            if !follows {
                continue;
            }
            if contested(before) {
                return Outcome::Unmapped(AmountRefusal::SharedCorrection);
            }
            if eligibility == Eligibility::ContestOnly {
                continue;
            }
            if matches!(before.target, AmountTarget::Text(..)) {
                for sibling in &changes[*line..] {
                    let CorrectionNote::Amount { before: stat, line: other, .. } = sibling else { break };
                    if other != line {
                        break;
                    }
                    if matches!(stat.target, AmountTarget::Stat(_)) && stat.number == before.number && contested(stat) {
                        return Outcome::Unmapped(AmountRefusal::SharedCorrection);
                    }
                }
            }
            for record in records {
                if let Err(cause) = self.record(record, reason) {
                    failure.get_or_insert(cause);
                }
            }
            if let Some(next) = after {
                reached.push((next, false));
            }
        }
        if let Some(cause) = failure {
            return Outcome::Unmapped(cause);
        }
        if eligibility == Eligibility::Settle
            && reached.iter().all(|(state, advanced)| *advanced || self.witness.held(owner, state).is_ok())
        {
            Outcome::Corrected
        } else {
            Outcome::Unmapped(reason)
        }
    }
}
