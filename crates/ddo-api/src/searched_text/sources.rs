use super::walker::LineSource;
use anyhow::{Context, Result};
use ddo_model::{enums::SearchedKind, search_words::Section};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};

pub(super) fn projects(kind: SearchedKind) -> bool {
    matches!(kind, SearchedKind::Item | SearchedKind::Set | SearchedKind::Augment | SearchedKind::SocketOption)
}

pub(super) fn encode(kind: SearchedKind, record: &Value, lines: &[LineSource]) -> Result<String> {
    let given = lines.iter().filter(|line| line.section == Section::Gives);
    let encoded = match kind {
        SearchedKind::Item => {
            let ordered =
                Section::ALL.into_iter().flat_map(|section| lines.iter().filter(move |line| line.section == section));
            let sources = ordered.map(|line| (&line.path, &line.text, &line.names)).collect::<Vec<_>>();
            serde_json::to_string(&sources)?
        }
        SearchedKind::Set => {
            let mut effects = Vec::new();
            for line in given {
                let (tier, position) = line
                    .path
                    .strip_prefix("/tiers/")
                    .and_then(|path| path.split_once("/effects/"))
                    .context("expected a set tier effect")?;
                let count =
                    record["tiers"][tier.parse::<usize>()?]["equipped_count"].as_i64().context("missing tier count")?;
                effects.push((
                    count,
                    position.parse::<usize>()?,
                    line.names.iter().chain([&line.text]).collect::<Vec<_>>(),
                ));
            }
            serde_json::to_string(&effects)?
        }
        SearchedKind::Augment | SearchedKind::SocketOption => {
            let names = given.flat_map(|line| line.names.iter().chain([&line.text])).collect::<Vec<_>>();
            serde_json::to_string(&names)?
        }
        _ => unreachable!(),
    };
    Ok(encoded)
}

pub(crate) type ItemLines = Vec<(String, String, Vec<String>)>;
type TierLines = Vec<(i64, usize, Vec<String>)>;

#[derive(Default)]
pub(crate) struct Sources {
    pub(crate) items: HashMap<i64, ItemLines>,
    pub(crate) sets: HashMap<i64, TierLines>,
    pub(crate) choices: HashMap<(SearchedKind, i64), Vec<String>>,
}

impl Sources {
    pub(crate) fn read(
        db: &Connection,
        ids: &[i64],
        sets: BTreeSet<i64>,
        augments: BTreeSet<i64>,
        options: BTreeSet<i64>,
    ) -> Result<Self> {
        let owners = json!({
            (SearchedKind::Item.table_name()):ids,
            (SearchedKind::Set.table_name()):sets,
            (SearchedKind::Augment.table_name()):augments,
            (SearchedKind::SocketOption.table_name()):options
        });
        let mut statement = db.prepare_cached(
            "SELECT s.owner_kind,s.owner_id,s.text
            FROM json_each(?1) kinds CROSS JOIN json_each(kinds.value) ids CROSS JOIN search_sources s
            WHERE s.owner_kind=kinds.key AND s.owner_id=ids.value",
        )?;
        let mut rows = statement.query([owners.to_string()])?;
        let mut page = Self::default();
        while let Some(row) = rows.next()? {
            let kind = row.get_ref(0)?.as_str()?;
            let id = row.get(1)?;
            let text = row.get_ref(2)?.as_str()?;
            if kind == SearchedKind::Item.table_name() {
                page.items.insert(id, serde_json::from_str(text)?);
            } else if kind == SearchedKind::Set.table_name() {
                page.sets.insert(id, serde_json::from_str(text)?);
            } else {
                let kind = if kind == SearchedKind::Augment.table_name() {
                    SearchedKind::Augment
                } else {
                    SearchedKind::SocketOption
                };
                page.choices.insert((kind, id), serde_json::from_str(text)?);
            }
        }
        anyhow::ensure!(
            page.items.len() == ids.len()
                && page.sets.len() == sets.len()
                && page.choices.len() == augments.len() + options.len(),
            "missing search sources"
        );
        Ok(page)
    }
}
