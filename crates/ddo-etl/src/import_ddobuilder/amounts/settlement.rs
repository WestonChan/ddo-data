use super::{AmountField, AmountOwner, ListedAmount};
use crate::build::{xml_vocabulary, CorrectionKey, XmlOwner, XmlVocabulary};
use crate::corrections::{can_answer_amount, Correction};
use crate::groupings::Groupings;
use crate::import_ddobuilder::{recorded_changes, OwnerKey, OwnerOutcome, OwnerPairs, Records};
use crate::map::buff::{AmountFrom, BuffResolver, ResolvedBuff};
use crate::map::effect::{normalize_option_targets, LineTarget};
use crate::map::effect_map::{ListedEffect, EFFECT_MAP};
use crate::xml::items::Buff;
use crate::{AmountIdentity, AmountRefusal};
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

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum AmountTarget {
    Stat(String),
    Text(String, usize),
    Enhancement,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LineAmount {
    target: AmountTarget,
    bonus: Option<String>,
    number: i64,
}

pub fn settle(root: &Path, rows: &[ListedAmount], pairs: &OwnerPairs, db: &Connection) -> Result<Vec<Outcome>> {
    Ok(compare(root, rows, pairs, db)?.0)
}

#[derive(Default)]
pub(super) struct Answers {
    pub suggestions: BTreeMap<usize, BTreeSet<(usize, AmountIdentity)>>,
    pub corrections: Vec<(i64, Correction)>,
    pub stale: BTreeMap<(usize, usize), String>,
}

pub(super) fn compare(
    root: &Path,
    rows: &[ListedAmount],
    pairs: &OwnerPairs,
    db: &Connection,
) -> Result<(Vec<Outcome>, Answers)> {
    let witness = Witness::load(db)?;
    let comparison = Comparison { witness, pairs, vocabulary: xml_vocabulary(root)? };
    let mut outcomes = vec![Outcome::Shown; rows.len()];
    let mut visits = Vec::new();
    let mut by_owner = BTreeMap::<&OwnerKey, OwnerVisits>::new();
    for position in pairs.owners.keys() {
        let Some(OwnerOutcome::Written(key)) = pairs.get(position) else { continue };
        let Some(owner) = comparison.witness.owners.get(key) else { continue };
        if owner.corrections.is_empty() {
            continue;
        }
        let group = by_owner.entry(key).or_default();
        let XmlOwner::Option(path, item, ..) = position else { continue };
        if let Some(OwnerOutcome::Written(carrier)) = pairs.get(&XmlOwner::Item(path.clone(), *item)) {
            group.carriers.insert(position, carrier);
        }
    }
    for (index, row) in rows.iter().enumerate() {
        if let AmountField::Effect { kind, .. } = &row.field {
            if let Some(listed) = EFFECT_MAP.listed_effect(kind) {
                outcomes[index] = Outcome::Listed(listed);
                continue;
            }
        }
        let mut visit = |position: &XmlOwner, buff: Option<&Buff>| -> Result<()> {
            let mut grant = GrantCheck::default();
            let outcome = comparison.on_owner(position, row, buff, &mut grant);
            if let Some(OwnerOutcome::Written(key)) = pairs.get(position) {
                if let Some(group) = by_owner.get_mut(key) {
                    let identity = AmountIdentity::from_amount(root, row, pairs, outcome)?.for_answer();
                    group.indices.push(visits.len());
                    visits.push(Visit { index, identity, grant, outcome, answered: BTreeSet::new(), mismatch: false });
                    return Ok(());
                }
            }
            outcomes[index] = together([outcomes[index], outcome]);
            Ok(())
        };
        match &row.owner {
            AmountOwner::Entity { position, .. } => visit(position, None)?,
            AmountOwner::Definition { uses, .. } => {
                let mut remaining = false;
                for usage in uses.iter() {
                    if matches!(pairs.get(&usage.position),Some(OwnerOutcome::Written(key)) if comparison.witness.owners.contains_key(key))
                    {
                        visit(&usage.position, Some(&usage.buff))?;
                        remaining = true;
                    }
                }
                if !remaining {
                    let first = uses.first().context("definition without users")?;
                    visit(&first.position, Some(&first.buff))?;
                }
            }
        }
    }
    let mut answers = Answers::default();
    let mut scopes = vec![BTreeMap::new(); comparison.witness.corrections.len()];
    for (&key, group) in &by_owner {
        for &i in &comparison.witness.owners[key].corrections {
            scopes[i].insert(key, group);
        }
    }
    for (i, (_, correction)) in comparison.witness.corrections.iter().enumerate() {
        let address = CorrectionKey::from_correction(correction);
        let recorded = comparison.record(&address, AmountRefusal::OtherRecord).is_ok();
        for (j, answer) in correction.answered_amounts.iter().enumerate() {
            let matches = match_answer(answer, &scopes[i], &visits, rows)?;
            if let Some(reason) = matches.problem {
                answers.stale.insert((i, j), reason);
            }
            for index in matches.indices {
                let visit = &mut visits[index];
                if visit.outcome == Outcome::Shown {
                    continue;
                }
                if !recorded {
                    visit.mismatch = true;
                } else if let Some(stats) = &answer.stats {
                    visit.answered.extend(stats.iter().cloned());
                } else {
                    visit.outcome = Outcome::Corrected;
                }
            }
        }
    }
    for (&key, group) in &by_owner {
        let owner = &comparison.witness.owners[key];
        for &index in &group.indices {
            let visit = &visits[index];
            let outcome = visit.verdict();
            outcomes[visit.index] = together([outcomes[visit.index], outcome]);
            if !matches!(outcome, Outcome::Unmapped(_)) {
                continue;
            }
            let suggestion = visit.suggestion(group.indices.iter().map(|&n| &visits[n]), rows)?;
            for &i in &owner.corrections {
                let correction = &comparison.witness.corrections[i].1;
                let mut entry = suggestion.clone();
                if let (Some(stats), Some(target)) = (&mut entry.stats, &correction.stat) {
                    if stats.contains(target) {
                        stats.retain(|stat| stat == target);
                    }
                }
                if correction.kind != CorrectionKind::Effect
                    && matches!(rows[visit.index].owner, AmountOwner::Entity { .. })
                {
                    let owner = std::mem::take(&mut entry.owner);
                    if (scopes[i].len() > 1 || group.carriers.len() > 1)
                        && match_answer(&entry, &scopes[i], &visits, rows)?.problem.is_some()
                    {
                        entry.owner = owner;
                    }
                }
                if correction.validate_answer(&entry).is_ok() {
                    answers.suggestions.entry(visit.index).or_default().insert((i, entry));
                }
            }
        }
    }
    answers.corrections = comparison.witness.corrections;
    Ok((outcomes, answers))
}

#[derive(Default)]
struct OwnerVisits<'a> {
    indices: Vec<usize>,
    carriers: BTreeMap<&'a XmlOwner, &'a OwnerKey>,
}

#[derive(Default)]
struct AnswerMatches {
    indices: Vec<usize>,
    problem: Option<String>,
}

fn match_answer(
    answer: &AmountIdentity,
    owners: &BTreeMap<&OwnerKey, &OwnerVisits>,
    visits: &[Visit],
    rows: &[ListedAmount],
) -> Result<AnswerMatches> {
    let mut result = AnswerMatches::default();
    let mut identity = None;
    let count = answer.count.unwrap_or(1);
    let mut missing = Vec::new();
    let mut short = BTreeSet::new();
    for (&owner, group) in owners {
        let mut copies = BTreeMap::<_, BTreeSet<usize>>::new();
        for &index in &group.indices {
            let visit = &visits[index];
            if !answer.matches(&visit.identity, matches!(rows[visit.index].owner, AmountOwner::Definition { .. }))? {
                continue;
            }
            let mut row = visit.identity.clone();
            if answer.owner.is_empty() {
                row.owner.clear();
            }
            if identity.as_ref().is_some_and(|first| first != &row) {
                return Ok(AnswerMatches {
                    indices: Vec::new(),
                    problem: Some("matches different amounts, add a field".into()),
                });
            }
            identity = Some(row);
            let occurrences = copies.entry(visit.choice(rows)).or_default();
            occurrences.insert(visit.index);
            if occurrences.len() <= count {
                if visit.grant.accepts(answer) {
                    result.indices.push(index);
                } else {
                    result.problem = Some("stats must name the stats this amount reaches".into());
                }
            }
        }
        if answer.owner.is_empty() {
            if copies.is_empty() {
                missing.push(owner.label());
            } else {
                for (&position, item) in &group.carriers {
                    if !copies.contains_key(&Some(position)) {
                        missing.push(format!("{} on {}", owner.label(), item.label()));
                    }
                }
            }
        }
        for (position, indices) in copies {
            if indices.len() < count {
                let carrier = position.and_then(|p| group.carriers.get(p).copied());
                short.insert(carrier.unwrap_or(owner).label());
            }
        }
    }
    let mut problems = result.problem.take().into_iter().collect::<Vec<_>>();
    if identity.is_none() {
        problems.push("no matching amount".into());
    } else if !missing.is_empty() {
        problems.push(format!("no matching amount on {}", missing.join(", ")));
    }
    if !short.is_empty() {
        problems.push(format!("fewer copies than count on {}", short.into_iter().collect::<Vec<_>>().join(", ")));
    }
    if !problems.is_empty() {
        result.problem = Some(problems.join(", "));
    }
    Ok(result)
}

struct Visit {
    index: usize,
    identity: AmountIdentity,
    grant: GrantCheck,
    outcome: Outcome,
    answered: BTreeSet<String>,
    mismatch: bool,
}

impl Visit {
    fn choice<'a>(&self, rows: &'a [ListedAmount]) -> Option<&'a XmlOwner> {
        match &rows[self.index].owner {
            AmountOwner::Entity { position: pos @ XmlOwner::Option(..), .. } => Some(pos),
            _ => None,
        }
    }

    fn suggestion<'a>(&self, visits: impl Iterator<Item = &'a Self>, rows: &[ListedAmount]) -> Result<AmountIdentity> {
        let mut entry = AmountIdentity {
            owner: self.identity.owner.clone(),
            effect: self.identity.effect.clone(),
            amount: self.identity.amount.clone(),
            buff: self.identity.buff.clone(),
            ..AmountIdentity::default()
        };
        let mut copies = BTreeSet::new();
        let mut alternatives = Vec::new();
        for visit in visits {
            if visit.identity == self.identity {
                if visit.choice(rows) == self.choice(rows) {
                    copies.insert(visit.index);
                }
            } else if entry.matches(&visit.identity, false)? {
                entry.clone_from(&self.identity);
                if entry.matches(&visit.identity, false)? {
                    let supplied = entry.fields()?;
                    let other = visit.identity.fields()?;
                    let fields =
                        other.keys().filter(|key| !supplied.contains_key(*key)).cloned().collect::<BTreeSet<_>>();
                    alternatives.push(fields);
                }
            }
        }
        if !alternatives.is_empty() {
            let mut without = alternatives.iter().flatten().cloned().collect::<BTreeSet<_>>();
            for field in without.clone() {
                without.remove(&field);
                if alternatives.iter().any(|fields| fields.is_disjoint(&without)) {
                    without.insert(field);
                }
            }
            entry.without = Some(without.into_iter().collect());
        }
        entry.count = (copies.len() > 1).then_some(copies.len());
        if self.grant.stats.len() > 1 {
            entry.stats = Some(self.grant.missing.difference(&self.answered).cloned().collect());
        }
        Ok(entry)
    }

    fn verdict(&self) -> Outcome {
        if !matches!(self.outcome, Outcome::Unmapped(_)) {
            return self.outcome;
        }
        if !self.grant.missing.is_empty() && self.grant.missing.is_subset(&self.answered) {
            Outcome::Corrected
        } else if self.mismatch {
            Outcome::Unmapped(AmountRefusal::OtherRecord)
        } else {
            self.outcome
        }
    }
}

#[derive(Default)]
struct GrantCheck {
    stats: BTreeSet<String>,
    missing: BTreeSet<String>,
}

impl GrantCheck {
    fn accepts(&self, answer: &AmountIdentity) -> bool {
        match &answer.stats {
            None => self.stats.len() <= 1,
            Some(stats) => !stats.is_empty() && stats.iter().all(|stat| self.stats.contains(stat)),
        }
    }
}

impl AmountIdentity {
    fn for_answer(mut self) -> Self {
        for field in [
            &mut self.amount_type,
            &mut self.bonus,
            &mut self.damage,
            &mut self.value,
            &mut self.cap,
            &mut self.stack_source,
            &mut self.display_name,
            &mut self.buff,
            &mut self.item,
            &mut self.item2,
            &mut self.bonus_type,
            &mut self.description,
            &mut self.display_text,
        ] {
            field.take_if(|text| text.is_empty());
        }
        self
    }

    fn matches(&self, row: &Self, definition: bool) -> Result<bool> {
        if self.amount != row.amount
            || self.effect != row.effect
            || (self.owner.is_empty() && definition)
            || (!self.owner.is_empty() && self.owner != row.owner)
        {
            return Ok(false);
        }
        let actual = row.fields()?;
        Ok(self.without.iter().flatten().all(|field| !actual.contains_key(field))
            && self.fields()?.iter().all(|(field, value)| {
                matches!(field.as_str(), "count" | "stats" | "without")
                    || actual.get(field) == Some(value)
                    || (value.as_str() == Some("") && !actual.contains_key(field))
            }))
    }
}

#[derive(Default)]
struct Owner {
    corrections: BTreeSet<usize>,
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
    corrections: Vec<(i64, Correction)>,
    owners: BTreeMap<OwnerKey, Owner>,
    groups: Groupings,
    renames: BTreeMap<String, String>,
    records: Records,
}

impl Witness {
    fn load(db: &Connection) -> Result<Self> {
        let groups = Groupings::from_database(db)?;
        let mut renames = BTreeMap::new();
        let mut corrections = Vec::new();
        let records = recorded_changes(db, |id, c| {
            if c.kind == CorrectionKind::Effect && c.field == "name" {
                if let Some(name) = c.to.as_text() {
                    for old in c.upstream_names() {
                        renames.insert(old.to_owned(), name.to_owned());
                    }
                }
            }
            if can_answer_amount(c.kind, &c.field) {
                corrections.push((id, c.clone()));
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
        let notes = crate::tree::CorrectionNoteIndex::from_database(db)?;
        let options = crate::build::SocketOptionTargets::from_database(db)?;
        let mut by_address = BTreeMap::<_, Vec<_>>::new();
        for (index, (_, correction)) in corrections.iter().enumerate() {
            by_address.entry((correction.kind.to_string(), correction.name.clone())).or_default().push(index);
        }
        let mut names = db.prepare(
            "SELECT 'items','item',id,name,NULL FROM items
             UNION ALL SELECT 'feats','feat',id,name,NULL FROM feats
             UNION ALL SELECT 'augments','augment',id,name,family FROM augments
             UNION ALL SELECT 'set_bonuses','set_bonus_tier',t.id,s.name,NULL FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id
             UNION ALL SELECT 'socket_option_sets','socket_option',o.id,s.slug,NULL FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id")?;
        let mut rows = names.query([])?;
        while let Some(row) = rows.next()? {
            let table: String = row.get(0)?;
            let kind: String = row.get(1)?;
            let id = row.get(2)?;
            let name: String = row.get(3)?;
            let family: Option<String> = row.get(4)?;
            let key = &ids[&(kind.as_str(), id)];
            let owner = owners.get_mut(key).context("missing correction owner")?;
            for address in notes.owner_addresses(&table, &name) {
                for &index in by_address.get(&address).into_iter().flatten() {
                    let correction = &corrections[index].1;
                    let applies = match key {
                        OwnerKey::Tier(_, count) => correction.equipped_count == Some(*count),
                        OwnerKey::Augment(_) => correction.family.is_none() || correction.family == family,
                        OwnerKey::Option(slug, ..) => options.option_id(correction, slug)? == Some(id),
                        _ => true,
                    };
                    if applies {
                        owner.corrections.insert(index);
                    }
                }
            }
            for link in &owner.links {
                for address in notes.owner_addresses("effects", &link.effect) {
                    if let Some(indices) = by_address.get(&address) {
                        owner.corrections.extend(indices);
                    }
                }
            }
        }
        Ok(Self { owners, groups, renames, records, corrections })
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
            Outcome::Unmapped(reason) if matches!(answer, Outcome::Unmapped(previous) if reason < previous) => {
                answer = outcome
            }
            Outcome::Corrected if answer == Outcome::Shown => answer = outcome,
            Outcome::Listed(_) | Outcome::Unmapped(_) if matches!(answer, Outcome::Shown | Outcome::Corrected) => {
                answer = outcome
            }
            _ => {}
        }
    }
    answer
}

#[test]
fn shared_definition_reasons_are_independent_of_the_order_of_owners() {
    for (index, &reason) in AmountRefusal::ALL.iter().enumerate() {
        let expected = Outcome::Unmapped(reason);
        for &other in &AmountRefusal::ALL[index..] {
            let second = Outcome::Unmapped(other);
            assert_eq!(together([Outcome::Shown, expected, Outcome::Corrected, second]), expected);
            assert_eq!(together([second, Outcome::Corrected, expected, Outcome::Shown]), expected);
        }
    }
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
    fn on_owner(
        &self,
        position: &XmlOwner,
        row: &ListedAmount,
        usage: Option<&Buff>,
        grant: &mut GrantCheck,
    ) -> Outcome {
        use AmountRefusal::*;
        let owner = match self.pairs.get(position) {
            None => {
                return Outcome::Unmapped(match position {
                    XmlOwner::Tier(..) => DuplicateSet,
                    XmlOwner::Item(..) => Cosmetic,
                    XmlOwner::Option(path, index, ..)
                        if self.pairs.get(&XmlOwner::Item(path.clone(), *index)).is_none() =>
                    {
                        Cosmetic
                    }
                    _ => MissingOwner,
                })
            }
            Some(OwnerOutcome::Removed(key)) => {
                return self.record(key, MissingOwner).map_or_else(Outcome::Unmapped, |_| Outcome::Corrected)
            }
            Some(OwnerOutcome::Written(key)) => {
                let Some(owner) = self.witness.owners.get(key) else { return Outcome::Unmapped(MissingOwner) };
                owner
            }
        };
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
        let mut check = |target: AmountTarget, bonus: Option<BonusType>, number: i64| {
            let line = LineAmount { target, bonus: bonus.map(|b| b.name().to_owned()), number };
            let held = self.witness.held(owner, &line);
            if let AmountTarget::Stat(stat) = line.target {
                grant.stats.insert(stat.clone());
                if held.is_err() {
                    grant.missing.insert(stat);
                }
            }
            held.map_or_else(Outcome::Unmapped, |_| Outcome::Shown)
        };
        match &row.field {
            AmountField::Value { buff, slot, .. } => {
                let Some(slot) = buff.slot_number(slot) else { return Outcome::Unmapped(BuffValue) };
                let (Ok(bonus), Ok(resolved)) = (buffs.link_bonus_type(buff), buffs.resolved(buff)) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                match &resolved {
                    ResolvedBuff::EnhancementBonus(_) if slot == 1 => {
                        return check(AmountTarget::Enhancement, None, amount)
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
                            .map(|stat| check(AmountTarget::Stat(stat.stat.name.to_owned()), stat.bonus_type, amount))
                            .peekable();
                        if checks.peek().is_some() {
                            return together(checks);
                        }
                    }
                    ResolvedBuff::NamedEffect { .. } | ResolvedBuff::Effect { .. } => {}
                }
                let Some(name) = buff_effect(buffs, buff, &resolved) else { return Outcome::Unmapped(BuffValue) };
                check(AmountTarget::Text(name, slot), bonus, amount)
            }
            AmountField::Effect { effect, kind, value_slot, .. } => {
                let mut effect = effect.as_ref().clone();
                if let AmountOwner::Entity { position: XmlOwner::Option(..), name, .. } = &row.owner {
                    normalize_option_targets(name, std::slice::from_mut(&mut effect));
                }
                let effects = &self.vocabulary.effect_resolver;
                let Ok(typed) = effects.parse_bonus_type(effect.bonus.as_deref().unwrap_or("")) else {
                    return Outcome::Unmapped(UnknownBonusType);
                };
                let (bonus, number) = if let Some(buff) = usage {
                    let Ok(bonus) = buffs.effect_type_on_buff(buff, typed) else {
                        return Outcome::Unmapped(UnknownBonusType);
                    };
                    (bonus, value_slot.and_then(|slot| buff.value(slot)).unwrap_or(amount))
                } else {
                    (typed, amount)
                };
                let mut judge = |target| check(target, bonus, number);
                let mut named = |name| judge(AmountTarget::Text(name, value_slot.unwrap_or(1)));
                match effects.line_target(&effect, kind) {
                    Some(LineTarget::Stats(stats)) if !stats.is_empty() => {
                        let checks =
                            stats.iter().map(|stat| check(AmountTarget::Stat(stat.name.to_owned()), bonus, number));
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
}
