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
    corrections: Vec<(i64, Correction)>,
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
    effects: BTreeMap<String, Vec<(i64, Correction)>>,
    renames: BTreeMap<String, String>,
    removals: BTreeSet<CorrectionKey>,
}

impl Witness {
    fn load(db: &Connection) -> Result<Self> {
        let groups = Groupings::from_database(db)?;
        let notes = CorrectionNoteIndex::from_database(db)?;
        let sockets = SocketOptionTargets::from_database(db)?;
        let mut by_address = BTreeMap::<_, Vec<(i64, Correction)>>::new();
        let mut removals = BTreeSet::new();
        let mut renames = BTreeMap::new();
        Corrections::read_recorded(db, |order, c| {
            if c.kind == CorrectionKind::Effect && c.field == "name" {
                if let Some(name) = c.to.as_text() {
                    for old in c.upstream_names() {
                        renames.insert(old.to_owned(), name.to_owned());
                    }
                }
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
                    by_address.entry((c.kind.to_string(), c.name.clone())).or_default().push((order, c));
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
                for (order, c) in by_address.get(&address).into_iter().flatten() {
                    if c.family.as_ref().is_some_and(|f| Some(f) != family.as_ref())
                        || c.equipped_count != tier
                        || provenance.as_deref().is_some_and(|p| p != ddo_model::enums::Provenance::Maetrim.as_str())
                        || (c.targets_socket_option() && sockets.option_id(c, &name)? != Some(id))
                    {
                        continue;
                    }
                    matched.push((*order, c.clone()));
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
        Ok(Self { owners, groups, effects, renames, removals })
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
        let mut buffs = &self.vocabulary.buff_resolver;
        let alternate;
        if let AmountOwner::Definition { kind, definition, active: false, .. } = &row.owner {
            alternate = buffs.with_definition(kind, definition);
            buffs = &alternate;
        }
        let mut line = Line {
            effect: None,
            stats: BTreeSet::new(),
            stat: None,
            bonus: None,
            amount,
            slot: 1,
            source: Source::Typed,
            writable: true,
        };
        match &row.field {
            AmountField::Value { buff, slot, value_index, .. } => {
                line.slot = slot.parse().unwrap_or(usize::MAX);
                line.writable =
                    matches!(line.slot, 1 | 2) && !buff.values[value_index + 1..].iter().any(|(s, _)| s == slot);
                let (Ok(bonus), Ok(resolved)) = (buffs.link_bonus_type(buff), buffs.resolved(buff)) else {
                    return Ok(Outcome::Unmapped(UnknownBonusType));
                };
                line.bonus = bonus;
                line.effect = Some(buffs.family_name(buff, None));
                match resolved {
                    ResolvedBuff::EnhancementBonus(_) if line.slot == 1 => line.source = Source::Enhancement,
                    ResolvedBuff::EnhancementBonus(_) => return Ok(Outcome::Unmapped(BuffValue)),
                    ResolvedBuff::Bonuses { stats, .. } => {
                        line.buff_stats(buffs, buff, &stats);
                        let mut checks = Vec::new();
                        for stat in stats {
                            if matches!(
                                (line.slot, stat.amount_from),
                                (1, AmountFrom::ItemValue1) | (2, AmountFrom::ItemValue2)
                            ) {
                                line.stat = Some(stat.stat.name);
                                line.bonus = stat.bonus_type;
                                checks.push(self.witness.judge(owner, line.clone())?);
                            }
                        }
                        if !checks.is_empty() {
                            return Ok(together(checks));
                        }
                    }
                    ResolvedBuff::NamedEffect { name } => line.effect = Some(name),
                    ResolvedBuff::Effect { .. } => {}
                }
                self.witness.judge(owner, line)
            }
            AmountField::Effect { effect, kind, value_slot, amount_index, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let effects = &self.vocabulary.effect_resolver;
                let Ok(typed) = effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return Ok(Outcome::Unmapped(UnknownBonusType));
                };
                line.bonus = typed;
                line.writable =
                    amount_index + 1 == effect.typed.amounts().len() && effect.simple_integer_amount().is_ok();
                if let Some(buff) = usage {
                    let Ok(bonus) = buffs.effect_type_on_buff(buff, typed) else {
                        return Ok(Outcome::Unmapped(UnknownBonusType));
                    };
                    line.bonus = bonus;
                    line.writable &=
                        matches!(row.owner, AmountOwner::Definition { active: true, .. }) && effect.is_plain();
                    line.effect = Some(buffs.family_name(buff, None));
                    match buffs.resolved(buff) {
                        Ok(ResolvedBuff::Bonuses { stats, .. }) => line.buff_stats(buffs, buff, &stats),
                        Ok(ResolvedBuff::NamedEffect { name }) => line.effect = Some(name),
                        _ => line.writable = false,
                    }
                    line.source = match value_slot {
                        Some(slot) => {
                            line.slot = *slot;
                            if let Some(value) = buff.value(*slot) {
                                line.amount = value;
                                Source::Typed
                            } else {
                                Source::Default
                            }
                        }
                        None => Source::Constant,
                    };
                } else {
                    line.writable &= !matches!(position, XmlOwner::Item(..));
                    for member in &effect.types {
                        if let Some(LineTarget::Stats(stats)) = effects.line_target(&effect, member) {
                            line.stats.extend(stats.iter().map(|s| s.name.to_owned()));
                        }
                    }
                }
                match effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(stats)) if !stats.is_empty() => {
                        let mut checks = Vec::new();
                        for stat in stats {
                            line.stat = Some(stat.name);
                            let mut target = line.clone();
                            target.writable &= target.stats.contains(stat.name);
                            checks.push(self.witness.judge(owner, target)?);
                        }
                        Ok(match together(checks) {
                            Outcome::Unmapped(NoLine) => Outcome::Unmapped(match effect.amount_type.as_deref() {
                                None | Some("") => MissingType,
                                Some("Simple") if usage.is_some() && !effect.is_plain() => NonPlain,
                                Some("Simple") => NoLine,
                                Some(_) => UnsupportedType,
                            }),
                            answer => answer,
                        })
                    }
                    Some(LineTarget::Potency) => {
                        line.effect = Some("Potency".into());
                        self.witness.judge(owner, line)
                    }
                    Some(LineTarget::Named { name, .. }) => {
                        line.effect = Some(name);
                        self.witness.judge(owner, line)
                    }
                    _ => {
                        if usage.is_some() && effect.types.len() == 1 {
                            let answer = self.witness.judge(owner, line)?;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Typed,
    Default,
    Constant,
    Enhancement,
}

#[derive(Clone)]
struct Line {
    effect: Option<String>,
    stats: BTreeSet<String>,
    stat: Option<&'static str>,
    bonus: Option<BonusType>,
    amount: i64,
    slot: usize,
    source: Source,
    writable: bool,
}

impl Line {
    fn buff_stats(
        &mut self,
        buffs: &crate::map::buff::BuffResolver,
        buff: &crate::xml::items::Buff,
        stats: &[crate::map::buff::ResolvedStat],
    ) {
        self.stats = stats.iter().map(|s| s.stat.name.to_owned()).collect();
        self.effect = Some(if buffs.defined_type(buff) == "SkillBonusAbility" {
            format!("{} Skills", buff.target.as_deref().unwrap_or_default().trim())
        } else {
            buffs.family_name(buff, stats.first().map(|s| s.stat.name))
        });
    }

    fn accepts(&self, bonus: Option<&str>) -> bool {
        self.bonus.is_none_or(|b| Some(b.name()) == bonus)
    }

    fn change_type(&mut self, c: &Correction) {
        let current = self.bonus.map_or(CorrectionValue::Null, |b| CorrectionValue::Text(b.name().to_string()));
        if current == c.from {
            if let Some(next) = c.to.as_text().and_then(BonusType::parse) {
                self.bonus = Some(next);
            }
        }
    }

    fn change_number(&mut self, c: &Correction) {
        if c.from == CorrectionValue::Integer(self.amount) {
            if let CorrectionValue::Integer(value) = c.to {
                self.amount = value;
            }
        }
    }
}

impl Witness {
    fn current<'a>(&'a self, name: &'a str) -> &'a str {
        self.renames.get(name).map_or(name, String::as_str)
    }

    fn held(&self, owner: &Owner, line: &Line) -> Result<(), AmountRefusal> {
        use AmountRefusal::*;
        if line.source == Source::Enhancement {
            return match owner.enhancement {
                Some(n) if n == line.amount => Ok(()),
                Some(_) => Err(OtherNumber),
                None => Err(BuffValue),
            };
        }
        if let Some(stat) = line.stat {
            let mut reason = NoLine;
            for grant in owner.bonuses.iter().filter(|g| g.stat == stat) {
                if grant.amount == line.amount {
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
        let name = self.current(line.effect.as_deref().expect("text line has an effect"));
        let rules = self.groups.effect_named(name).map_or(&[][..], |e| e.bonuses.as_slice());
        let mut reason = BuffValue;
        for link in owner.links.iter().filter(|l| l.effect == name) {
            let value = line.slot.checked_sub(1).and_then(|i| link.values.get(i)).copied().flatten();
            if value != Some(line.amount) && !rules.iter().any(|r| r.constant == Some(line.amount)) {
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
                            (r.constant == Some(line.amount)
                                || (value == Some(line.amount)
                                    && usize::try_from(r.amount_from).ok() == Some(line.slot)))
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

    fn judge(&self, owner: &Owner, mut line: Line) -> Result<Outcome> {
        let Err(reason) = self.held(owner, &line) else { return Ok(Outcome::Shown) };
        if !line.writable {
            return Ok(Outcome::Unmapped(reason));
        }
        let mut corrections = owner.corrections.iter().collect::<Vec<_>>();
        if let Some(name) = line.effect.as_deref() {
            let current = self.current(name);
            if owner.links.iter().any(|l| l.effect == current) {
                corrections.extend(self.effects.get(current).into_iter().flatten());
            }
        }
        corrections.sort_by_key(|(id, c)| (phase(c), *id));
        for (_, c) in corrections {
            if c.kind.corrects_a_bonus() {
                if self.apply_bonus(&mut line, c)? {
                    return Ok(Outcome::Corrected);
                }
                continue;
            }
            let field = c.field.as_str();
            if line.source == Source::Enhancement {
                if c.kind == CorrectionKind::Item && field == "enhancement_bonus" {
                    line.change_number(c);
                }
                continue;
            }
            let Some(name) = line.effect.as_deref() else { continue };
            let matches_name = |address: Option<&str>| address.is_some_and(|s| self.current(s) == self.current(name));
            match c.kind {
                CorrectionKind::ItemEffect if field == "effect" && matches_name(c.from.as_text()) => {
                    if let Some(next) = c.to.as_text() {
                        if self.current(next) != self.current(name)
                            && owner.links.iter().any(|l| l.effect == self.current(next))
                        {
                            return Ok(Outcome::Corrected);
                        }
                    }
                }
                CorrectionKind::ItemEffect if matches_name(c.effect.as_deref()) => match field {
                    "remove" if c.from == CorrectionValue::Integer(0) && c.to == CorrectionValue::Integer(1) => {
                        return Ok(Outcome::Corrected)
                    }
                    "bonus_type" => line.change_type(c),
                    "value" | "value2"
                        if line.source == Source::Typed && line.slot == if field == "value" { 1 } else { 2 } =>
                    {
                        line.change_number(c)
                    }
                    _ => {}
                },
                CorrectionKind::Effect if matches_name(Some(&c.name)) => match field {
                    "default_value" if line.source == Source::Default && line.slot == 1 => line.change_number(c),
                    _ if line.stat.is_none() || line.stat != c.stat.as_deref() => {}
                    "constant" if line.source == Source::Constant => line.change_number(c),
                    "bonus_type" => line.change_type(c),
                    "remove" if c.to == CorrectionValue::Null => {
                        let removed = match &c.from {
                            CorrectionValue::Integer(n) => line.source == Source::Constant && line.amount == *n,
                            CorrectionValue::EffectBonus(b) => {
                                let number = if line.source == Source::Constant {
                                    b.constant == Some(line.amount)
                                } else {
                                    usize::try_from(b.amount_from).ok() == Some(line.slot)
                                        && owner.links.iter().any(|l| {
                                            l.effect == self.current(name)
                                                && l.values.get(line.slot - 1) == Some(&Some(line.amount))
                                                && line.accepts(b.bonus_type.as_deref().or(l.bonus.as_deref()))
                                        })
                                };
                                b.target == line.stat.unwrap()
                                    && number
                                    && b.bonus_type.as_deref().is_none_or(|t| line.accepts(Some(t)))
                            }
                            _ => false,
                        };
                        if removed {
                            return Ok(Outcome::Corrected);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        Ok(if self.held(owner, &line).is_ok() { Outcome::Corrected } else { Outcome::Unmapped(reason) })
    }

    fn apply_bonus(&self, line: &mut Line, c: &Correction) -> Result<bool> {
        let (Some(target), Some(stat)) = (c.stat.as_deref(), line.stat) else { return Ok(false) };
        if c.bonus_value.is_some_and(|n| n != line.amount)
            || c.bonus_type.as_deref() != Some(line.bonus.map_or(crate::corrections::NULL_SPELLING, BonusType::name))
        {
            return Ok(false);
        }
        if c.field == "lines" {
            if matches!(c.from, CorrectionValue::StatSets(_)) && c.upstream_line_stats()?.contains(&line.stats) {
                if let Some((name, stats)) =
                    c.line_partition_stats(&self.groups)?.into_iter().find(|(_, s)| s.contains(stat))
                {
                    line.stats = stats;
                    line.effect = Some(name);
                }
            }
            return Ok(false);
        }
        if target != stat
            && line.effect.as_deref() != Some(target)
            && (self.groups.effect_named(target).is_none() || self.groups.expanded_stat_names(target)? != line.stats)
        {
            return Ok(false);
        }
        match c.field.as_str() {
            "bonus_type" => line.change_type(c),
            "value" => line.change_number(c),
            "remove" if c.from == CorrectionValue::Integer(line.amount) && c.to == CorrectionValue::Null => {
                return Ok(true)
            }
            _ => {}
        }
        Ok(false)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Phase {
    Untyped,
    StatRemoval,
    Split,
    Bonus,
    LinkRemoval,
    Merge,
    Field,
    Rename,
}

fn phase(c: &Correction) -> Phase {
    if c.kind.corrects_a_bonus() {
        match c.field.as_str() {
            "bonus_type" if c.from == CorrectionValue::Null => Phase::Untyped,
            "remove"
                if c.kind != CorrectionKind::ItemBonus
                    && c.stat.as_deref().and_then(ddo_model::stats::Stat::by_name).is_some() =>
            {
                Phase::StatRemoval
            }
            "remove" => Phase::LinkRemoval,
            "lines" if c.is_line_merge() => Phase::Merge,
            "lines" => Phase::Split,
            _ => Phase::Bonus,
        }
    } else if c.field == "name" {
        Phase::Rename
    } else {
        Phase::Field
    }
}
