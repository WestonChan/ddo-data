use super::{listed, settle, AmountField, AmountOwner, ListedAmount, Outcome};
use crate::build::XmlOwner;
use crate::import_ddobuilder::{audit, ImportReportEntry, OwnerKey, OwnerOutcome, OwnerPairs};
use crate::line_exceptions::issue_reference;
use crate::tree::DataFilePaths;
use crate::xml::items::Buff;
use anyhow::{ensure, Context, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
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
    rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    kind: String,
    items: Vec<String>,
    value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    kind: String,
    description: Option<String>,
    requirements: Vec<Requirement>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dice {
    counts: Vec<String>,
    sides: Vec<String>,
    bonuses: Vec<String>,
    damage: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    owner: String,
    effect: String,
    #[serde(rename = "type")]
    amount_type: Option<String>,
    amount: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    items: Vec<String>,
    bonus: Option<String>,
    damage: Option<String>,
    value: Option<String>,
    dice: Option<Dice>,
    rank: Option<i64>,
    cap: Option<String>,
    stack_source: Option<String>,
    display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    flags: Vec<Flag>,
    requirements: Option<Vec<Group>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    single_requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    buff_requirements: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    activation_conditions: Vec<String>,

    buff: Option<String>,
    item: Option<String>,
    item2: Option<String>,
    bonus_type: Option<String>,
    description: Option<String>,
    display_text: Option<String>,
    count: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Flag {
    Percent,
    AppliesAsItemEffect,
    ItemSpecific,
    Rare,
    UpdatesAutomaticEffects,
}

impl OwnerKey {
    fn label(&self) -> String {
        match self {
            Self::Item(slug) => format!("item {slug}"),
            Self::Feat(slug) => format!("feat {slug}"),
            Self::Augment(slug) => format!("augment {slug}"),
            Self::Tier(slug, count) => format!("tier {slug} {count}"),
            Self::Option(slug, name, n) => format!("choice {slug} {name:?} {n}"),
        }
    }

    fn table(&self) -> &'static str {
        match self {
            Self::Item(_) => "items",
            Self::Feat(_) => "feats",
            Self::Augment(_) => "augments",
            Self::Tier(..) => "set_bonus_tiers",
            Self::Option(..) => "socket_options",
        }
    }
}

impl Row {
    fn from_amount(root: &Path, row: &ListedAmount, pairs: &OwnerPairs, outcome: Outcome) -> Result<Self> {
        let mut entry = Self { amount: row.amount.clone(), ..Self::default() };
        entry.owner = match &row.owner {
            AmountOwner::Definition { kind, occurrence, definition, .. } => {
                entry.display_text = Some(definition.display_text.clone());
                entry.activation_conditions.clone_from(&definition.conditions);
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
                entry.items = e.targets.clone();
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
                        entry.flags.push(flag);
                    }
                }
                entry.single_requirements = e.typed.requirements.iter().map(|c| c.0.clone()).collect();
                entry.requirements = e.requirements.as_ref().map(|r| {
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
        self.buff_requirements = buff.requirements.iter().map(|c| c.0.clone()).collect();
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
    rows: BTreeMap<Row, (String, usize)>,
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
    pub amounts: Vec<Finding>,
    stale: BTreeMap<Row, (String, usize)>,
}

impl KnownAmounts {
    pub fn findings(&self, root: &Path, pairs: &OwnerPairs, db: &Connection) -> Result<Findings> {
        let rows = listed(root)?;
        let outcomes = settle(root, &rows, pairs, db)?;
        let mut stale = self.rows.clone();
        let mut amounts = Vec::with_capacity(rows.len());
        for (row, outcome) in rows.into_iter().zip(outcomes) {
            let mut issue = None;
            if matches!(outcome, Outcome::Unmapped(_)) {
                let entry = Row::from_amount(root, &row, pairs, outcome)?;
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
        Ok(Findings { amounts, stale })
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
    for Finding { row, outcome, issue } in findings.amounts {
        match outcome {
            Outcome::Shown | Outcome::Corrected => {}
            Outcome::Listed(effect) => *listed.entry(effect).or_insert(0usize) += 1,
            Outcome::Unmapped(cause) => {
                if let Some(task) = issue {
                    *warnings.entry((task, cause)).or_insert(0usize) += 1;
                } else {
                    let entry = Row::from_amount(root, &row, pairs, outcome)?;
                    *unknown.entry((entry, cause)).or_insert(0usize) += 1;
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
    for ((mut row, cause), unknown_count) in unknown {
        let count = unknown_count + known.rows.get(&row).map_or(0, |(_, count)| *count);
        row.count = (count > 1).then_some(count);
        entries.push(ImportReportEntry {
            path: files.get(&row.owner).cloned().unwrap_or_else(|| PathBuf::from(audit::MAPPING_PATH)),
            category: "UNMAPPED AMOUNT",
            detail: format!("{} — {}", row.line()?, cause.reason()),
        });
    }
    for ((task, cause), count) in warnings {
        let (repo, number) = issue_reference(&task).context("invalid task")?;
        entries.push(ImportReportEntry {
            path: file.into(),
            category: "KNOWN AMOUNT",
            detail: format!("{} — {} — https://github.com/{repo}/issues/{number}", amount_count(count), cause.reason()),
        });
    }
    for (mut row, (task, _)) in findings.stale {
        let count = known.rows[&row].1;
        row.count = (count > 1).then_some(count);
        entries.push(ImportReportEntry {
            path: file.into(),
            category: "KNOWN AMOUNT SETTLED",
            detail: format!("{} — {task}", row.line()?),
        });
    }
    for (effect, count) in listed {
        entries.push(ImportReportEntry {
            path: audit::MAPPING_PATH.into(),
            category: audit::LISTED_AMOUNT,
            detail: format!("{} ({}) — {}", effect.kind, amount_count(count), effect.reason),
        });
    }
    Ok(entries)
}

fn amount_count(count: usize) -> String {
    format!("{count} amount{}", if count == 1 { "" } else { "s" })
}
