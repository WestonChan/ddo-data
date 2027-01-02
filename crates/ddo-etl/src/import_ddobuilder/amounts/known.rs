use super::settlement::{compare, Answers};
use super::{listed, AmountField, AmountOwner, ListedAmount, Outcome};
use crate::amount::{AmountIdentity, Dice, Flag, Group, Requirement};
use crate::build::XmlOwner;
use crate::import_ddobuilder::{audit, ImportReportEntry, OwnerKey, OwnerOutcome, OwnerPairs};
use crate::line_exceptions::issue_reference;
use crate::tree::DataFilePaths;
use crate::xml::items::Buff;
use anyhow::{ensure, Context, Result};
use rusqlite::Connection;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    task: Vec<Task>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Task {
    issue: String,
    rows: Vec<AmountIdentity>,
}

impl OwnerKey {
    pub(crate) fn owner_identity(label: &str) -> Option<String> {
        let mut parts = label.split_whitespace();
        let table = match parts.next()? {
            "item" => "items",
            "feat" => "feats",
            "augment" => "augments",
            "tier" => "set_bonuses",
            "choice" => "socket_option_sets",
            _ => return None,
        };
        Some(format!("{table}/{}", parts.next()?))
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Item(slug) => format!("item {slug}"),
            Self::Feat(slug) => format!("feat {slug}"),
            Self::Augment(slug) => format!("augment {slug}"),
            Self::Tier(slug, count) => format!("tier {slug} {count}"),
            Self::Option(slug, name, n) => format!("choice {slug} {name:?} {n}"),
        }
    }

    pub(crate) fn table(&self) -> &'static str {
        match self {
            Self::Item(_) => "items",
            Self::Feat(_) => "feats",
            Self::Augment(_) => "augments",
            Self::Tier(..) => "set_bonus_tiers",
            Self::Option(..) => "socket_options",
        }
    }
}

fn nonempty<T>(values: Vec<T>) -> Option<Vec<T>> {
    (!values.is_empty()).then_some(values)
}

impl AmountIdentity {
    pub(super) fn from_amount(root: &Path, row: &ListedAmount, pairs: &OwnerPairs, outcome: Outcome) -> Result<Self> {
        let mut entry = Self { amount: row.amount.clone(), ..Self::default() };
        entry.owner = match &row.owner {
            AmountOwner::Definition { kind, occurrence, definition, .. } => {
                entry.display_text = Some(definition.display_text.clone());
                entry.activation_conditions = nonempty(definition.conditions.clone());
                format!("definition {kind:?} {occurrence}")
            }
            AmountOwner::Entity { position, name, occurrence } => match pairs.get(position) {
                Some(OwnerOutcome::Written(key))
                    if outcome != Outcome::Unmapped(crate::AmountRefusal::MissingOwner) =>
                {
                    key.label()
                }
                _ => {
                    let choice = if matches!(position, XmlOwner::Option(..)) { "choice " } else { "" };
                    format!("source {} {choice}{occurrence} {name}", row.path.strip_prefix(root)?.display())
                }
            },
        };
        match &row.field {
            AmountField::Value { kind, buff, slot, .. } => {
                entry.effect = format!("Value{slot}");
                entry.set_buff(kind, buff);
            }
            AmountField::Effect { effect: e, kind, inline_buff, .. } => {
                entry.effect = kind.clone();
                entry.amount_type = e.amount_type.clone();
                entry.items = nonempty(e.targets.clone());
                entry.bonus = e.bonus.clone();
                entry.damage = e.damage.clone();
                entry.value = e.value.clone();
                entry.rank = e.rank;
                entry.cap = e.cap.clone();
                entry.stack_source = e.stack_source.clone();
                entry.display_name = e.display_name.clone();
                entry.dice = e.dice.as_ref().map(|d| {
                    let numbers = |values: &[f64]| values.iter().map(ToString::to_string).collect();
                    Dice {
                        counts: numbers(&d.counts),
                        sides: numbers(&d.sides),
                        bonuses: numbers(&d.bonuses),
                        damage: d.damage.clone(),
                    }
                });
                for (flag, set) in [
                    (Flag::Percent, e.is_percent),
                    (Flag::AppliesAsItemEffect, e.applies_as_item_effect),
                    (Flag::ItemSpecific, e.is_item_specific),
                    (Flag::Rare, e.is_rare),
                    (Flag::UpdatesAutomaticEffects, e.updates_automatic_effects),
                ] {
                    if set {
                        entry.flags.get_or_insert_default().push(flag);
                    }
                }
                entry.single_requirements = nonempty(e.typed.requirements.iter().map(|c| c.0.clone()).collect());
                entry.requirements = e.requirements.as_ref().filter(|r| !r.groups.is_empty()).map(|r| {
                    r.groups
                        .iter()
                        .map(|g| Group {
                            kind: g.kind.as_str().to_owned(),
                            description: g.display_description.clone(),
                            requirements: g
                                .requirements
                                .iter()
                                .map(|r| Requirement {
                                    kind: r.kind.clone(),
                                    items: r.items.clone(),
                                    value: r.value.clone(),
                                })
                                .collect(),
                        })
                        .collect()
                });
                if let Some((kind, buff)) = inline_buff {
                    entry.set_buff(kind, buff);
                }
            }
        }
        Ok(entry)
    }

    fn set_buff(&mut self, kind: &str, buff: &Buff) {
        self.buff = Some(kind.to_owned());
        self.item = buff.target.clone();
        self.item2 = buff.second_target.clone();
        self.bonus_type = buff.bonus_type.clone();
        self.description = buff.description.clone();
        self.buff_requirements = nonempty(buff.requirements.iter().map(|c| c.0.clone()).collect());
    }

    fn line(&self) -> Result<String> {
        inline_value(&toml::Value::try_from(self)?)
    }
}

fn inline_value(value: &toml::Value) -> Result<String> {
    match value {
        toml::Value::Table(fields) => {
            let entries = fields
                .iter()
                .map(|(key, value)| Ok(format!("{key} = {}", inline_value(value)?)))
                .collect::<Result<Vec<_>>>()?;
            Ok(format!("{{ {} }}", entries.join(", ")))
        }
        toml::Value::Array(values) => {
            let entries = values.iter().map(inline_value).collect::<Result<Vec<_>>>()?;
            Ok(format!("[{}]", entries.join(", ")))
        }
        toml::Value::String(text) if text.contains(['\n', '\r', '\t', '\u{85}', '\u{2028}', '\u{2029}']) => {
            Ok(serde_json::to_string(text)?
                .replace('\u{7f}', "\\u007F")
                .replace('\u{85}', "\\u0085")
                .replace('\u{2028}', "\\u2028")
                .replace('\u{2029}', "\\u2029"))
        }
        _ => Ok(value.to_string()),
    }
}

pub struct KnownAmounts {
    rows: BTreeMap<AmountIdentity, (String, usize)>,
}

impl KnownAmounts {
    pub fn parse(text: &str) -> Result<Self> {
        let record: Record = toml::from_str(text)?;
        let mut rows = BTreeMap::new();
        for task in record.task {
            ensure!(issue_reference(&task.issue).is_some(), "invalid issue reference {:?}", task.issue);
            ensure!(!task.rows.is_empty(), "empty task {}", task.issue);
            let mut last = None;
            for mut row in task.rows {
                ensure!(
                    !row.owner.trim().is_empty() && !row.effect.trim().is_empty() && !row.amount.trim().is_empty(),
                    "incomplete known amount"
                );
                ensure!(row.stats.is_none(), "known amounts cannot specify stats");
                ensure!(row.without.is_none(), "known amounts cannot specify without");
                let line = row.line()?;
                let count = row.count.take().unwrap_or(1);
                ensure!(count > 0, "zero count for {line}");
                ensure!(rows.insert(row, (task.issue.clone(), count)).is_none(), "duplicate known amount {line}");
                ensure!(last.as_ref().is_none_or(|previous| previous < &line), "known amounts out of order at {line}");
                last = Some(line);
            }
        }
        Ok(Self { rows })
    }

    pub fn verify_owners(&self, db: &Connection) -> Result<()> {
        let labels = OwnerKey::by_row(db)?.values().map(OwnerKey::label).collect::<BTreeSet<_>>();
        for row in self.rows.keys() {
            ensure!(
                row.owner.starts_with("source ") || row.owner.starts_with("definition ") || labels.contains(&row.owner),
                "unknown amount owner {:?}",
                row.owner
            );
        }
        Ok(())
    }
}

pub struct Finding {
    pub row: ListedAmount,
    pub outcome: Outcome,
    pub issue: Option<String>,
}

pub struct Findings {
    answers: Answers,
    pub amounts: Vec<Finding>,
    stale: BTreeMap<AmountIdentity, (String, usize)>,
}

impl KnownAmounts {
    pub fn findings(&self, root: &Path, pairs: &OwnerPairs, db: &Connection) -> Result<Findings> {
        let rows = listed(root)?;
        let (outcomes, answers) = compare(root, &rows, pairs, db)?;
        let mut stale = self.rows.clone();
        let mut amounts = Vec::with_capacity(rows.len());
        for (row, outcome) in rows.into_iter().zip(outcomes) {
            let mut issue = None;
            if matches!(outcome, Outcome::Unmapped(_)) {
                let entry = AmountIdentity::from_amount(root, &row, pairs, outcome)?;
                if let Some((task, remaining)) = stale.get_mut(&entry) {
                    issue = Some(task.clone());
                    *remaining -= 1;
                    if *remaining == 0 {
                        stale.remove(&entry);
                    }
                }
            }
            amounts.push(Finding { row, outcome, issue });
        }
        Ok(Findings { amounts, stale, answers })
    }
}

impl Answers {
    fn block(&self, paths: &DataFilePaths, index: usize, entry: &AmountIdentity) -> Result<String> {
        let (id, correction) = &self.corrections[index];
        let addresses = paths
            .correction_paths(*id)?
            .iter()
            .map(|path| format!("\n  {}: {}", path.display(), correction.label()))
            .collect::<String>();
        let note = BTreeMap::from([("answered_amount", [entry])]);
        let file = BTreeMap::from([("ddobuilder_correction", [note])]);
        let text = if correction.kind.table_name() == "feats" {
            crate::tree::typed_file_text(&BTreeMap::from([("row", [file])]))?
        } else {
            crate::tree::typed_file_text(&file)?
        };
        let block = text
            .lines()
            .position(|line| line.ends_with(".answered_amount]]"))
            .context("missing answered amount header")?;
        let block = text.lines().skip(block).collect::<Vec<_>>().join("\n");
        Ok(format!("{addresses}\n{block}"))
    }
}

pub(crate) fn entries(
    root: &Path,
    pairs: &OwnerPairs,
    db: &Connection,
    paths: &DataFilePaths,
    file: &Path,
) -> Result<Vec<ImportReportEntry>> {
    let text = std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
    let known = KnownAmounts::parse(&text).with_context(|| format!("reading {}", file.display()))?;
    let findings = known.findings(root, pairs, db)?;
    let mut entries = Vec::new();
    let mut warnings = BTreeMap::new();
    let mut unknown = BTreeMap::new();
    let mut listed = BTreeMap::new();
    let answers = findings.answers;
    for ((i, j), reason) in &answers.stale {
        let (id, correction) = &answers.corrections[*i];
        let entry = &correction.answered_amounts[*j];
        for path in paths.correction_paths(*id)? {
            entries.push(ImportReportEntry::new(
                path.clone(),
                "ANSWERED AMOUNT NOT FOUND",
                format!("{} {} — {reason}", correction.label(), entry.line()?),
                paths.identities(crate::tree::AppliedCorrection::TABLE, *id),
            ));
        }
    }
    for (index, Finding { row, outcome, issue }) in findings.amounts.into_iter().enumerate() {
        match outcome {
            Outcome::Shown | Outcome::Corrected => {}
            Outcome::Listed(effect) => *listed.entry(effect).or_insert(0usize) += 1,
            Outcome::Unmapped(cause) => {
                if let Some(task) = issue {
                    *warnings.entry((task, cause)).or_insert(0usize) += 1;
                } else {
                    let entry = AmountIdentity::from_amount(root, &row, pairs, outcome)?;
                    let (count, blocks) = unknown
                        .entry((entry, cause))
                        .or_insert_with(|| (0usize, BTreeSet::<&(usize, AmountIdentity)>::new()));
                    *count += 1;
                    if let Some(suggestions) = answers.suggestions.get(&index) {
                        blocks.extend(suggestions);
                    }
                }
            }
        }
    }
    let mut files = BTreeMap::new();
    if !unknown.is_empty() {
        for ((_, id), key) in OwnerKey::by_row(db)? {
            files.insert(key.label(), paths.path(key.table(), id)?);
        }
    }
    for ((mut row, cause), (unknown_count, blocks)) in unknown {
        let count = unknown_count + known.rows.get(&row).map_or(0, |(_, count)| *count);
        row.count = (count > 1).then_some(count);
        let mut detail = format!("{} — {}", row.line()?, cause.reason());
        for (i, entry) in blocks {
            detail.push_str(&answers.block(paths, *i, entry)?);
        }
        entries.push(ImportReportEntry::new(
            files.get(&row.owner).cloned().unwrap_or_else(|| PathBuf::from(audit::MAPPING_PATH)),
            "UNMAPPED AMOUNT",
            detail,
            OwnerKey::owner_identity(&row.owner).into_iter().collect(),
        ));
    }
    for ((task, cause), count) in warnings {
        let (repo, number) = issue_reference(&task).context("invalid task")?;
        entries.push(ImportReportEntry::new(
            file.into(),
            "KNOWN AMOUNT",
            format!("{} — {} — https://github.com/{repo}/issues/{number}", amount_count(count), cause.reason()),
            vec![],
        ));
    }
    for (mut row, (task, _)) in findings.stale {
        let count = known.rows[&row].1;
        row.count = (count > 1).then_some(count);
        entries.push(ImportReportEntry::new(
            file.into(),
            "KNOWN AMOUNT SETTLED",
            format!("{} — {task}", row.line()?),
            OwnerKey::owner_identity(&row.owner).into_iter().collect(),
        ));
    }
    for (effect, count) in listed {
        entries.push(ImportReportEntry::new(
            audit::MAPPING_PATH.into(),
            audit::LISTED_AMOUNT,
            format!("{} ({}) — {}", effect.kind, amount_count(count), effect.reason),
            vec![],
        ));
    }
    Ok(entries)
}

fn amount_count(count: usize) -> String {
    format!("{count} amount{}", if count == 1 { "" } else { "s" })
}
