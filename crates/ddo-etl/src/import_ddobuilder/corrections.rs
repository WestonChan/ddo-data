use crate::build::{StaleCorrection, StaleCorrectionCause, WikiBuildOptions};
use crate::corrections::{Correction, CorrectionValue, Corrections, UNFIT_CORRECTIONS};
use crate::problems::reject_problems;
use crate::wiki::WikiOverrides;
use anyhow::Result;
use ddo_model::DatasetVersion;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

pub(super) struct HisDatabase {
    pub(super) owner_ids: BTreeMap<crate::build::XmlOwner, i64>,
    pub(super) db: Connection,
    pub(super) first_stale: Vec<StaleCorrection>,
    pub(super) line_splits: Vec<crate::build::DerivedEffectSplit>,
    pub(super) held_back_effects: Vec<crate::build::DerivedEffectSplit>,
    pub(super) matched_set_tier_prose: BTreeSet<crate::build::SetTierProseMatch>,
    pub(super) replaced_wiki_rows: BTreeSet<ReplacedWikiRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct ReplacedWikiRow {
    pub(super) file_name: String,
    pub(super) row_kind: &'static str,
    pub(super) name: String,
}

fn replaced_wiki_rows(report: &crate::build::BuildReport) -> BTreeSet<ReplacedWikiRow> {
    [
        ("adventure pack", &report.superseded_wiki_adventure_packs),
        ("quest", &report.superseded_wiki_quests),
        ("item", &report.superseded_wiki_items),
        ("augment", &report.superseded_wiki_augments),
    ]
    .into_iter()
    .flat_map(|(row_kind, entries)| {
        entries.iter().map(move |entry| ReplacedWikiRow {
            file_name: entry.file_name.clone(),
            row_kind,
            name: entry.name.clone(),
        })
    })
    .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct CorrectionKey {
    pub(super) kind: String,
    pub(super) name: String,
    pub(super) qualifier: String,
    pub(super) field: String,
}

impl CorrectionKey {
    pub(super) fn from_correction(correction: &Correction) -> Self {
        Self {
            kind: correction.kind.as_str().into(),
            name: correction.name.clone(),
            qualifier: correction.qualifier(),
            field: correction.field.clone(),
        }
    }

    pub(super) fn matches(&self, stale: &StaleCorrection) -> bool {
        self.kind == stale.kind
            && self.name == stale.name
            && self.qualifier == stale.qualifier
            && self.field == stale.field
    }
}

#[derive(Debug)]
pub(super) enum CorrectionEvent {
    ResolvedCorrection { key: CorrectionKey, previous: String, new: String },
    Conflict { key: CorrectionKey, previous: String, new: String, ours: String },
}

pub(super) fn build_database_matching_his_values(
    groupings: &crate::groupings::Groupings,
    source: &Path,
    wiki: &WikiOverrides,
    corrections: &Corrections,
    version: &DatasetVersion,
) -> Result<HisDatabase> {
    build_matching_values(
        groupings,
        source,
        wiki,
        corrections,
        version,
        WikiBuildOptions { is_previous: false, defer_rune_arm_slots: true },
    )
}

pub(super) fn build_previous_matching_his_values(
    groupings: &crate::groupings::Groupings,
    source: &Path,
    wiki: &WikiOverrides,
    corrections: &Corrections,
    version: &DatasetVersion,
) -> Result<HisDatabase> {
    build_matching_values(
        groupings,
        source,
        wiki,
        corrections,
        version,
        WikiBuildOptions { is_previous: true, defer_rune_arm_slots: true },
    )
}

fn build_matching_values(
    groupings: &crate::groupings::Groupings,
    source: &Path,
    wiki: &WikiOverrides,
    corrections: &Corrections,
    version: &DatasetVersion,
    options: WikiBuildOptions,
) -> Result<HisDatabase> {
    let mut db = Connection::open_in_memory()?;
    let first_report =
        crate::build::build_with_wiki_references(groupings, source, wiki, corrections, &mut db, version, options)?;
    let replaced_wiki_rows = replaced_wiki_rows(&first_report);
    let first_stale = first_report.stale_corrections;
    let mut owner_ids = first_report.owner_ids;
    let mut line_splits = first_report.line_splits;
    let mut held_back_effects = first_report.held_back_effects;
    let mut matched_set_tier_prose = first_report.matched_set_tier_prose;
    let mut rebased = corrections.clone();
    let mut changed = false;
    let mut problems = Vec::new();
    for correction in &mut rebased.entries {
        let key = CorrectionKey::from_correction(correction);
        let Some(stale) = first_stale.iter().find(|stale| key.matches(stale)) else { continue };
        if has_unrepresentable_upstream_value(correction, stale) {
            continue;
        }
        if let StaleCorrectionCause::ValuesDisagree { maetrim_values, .. } = &stale.cause {
            if !has_unresolved_targets(correction, stale) {
                problems.push(format!("{}: his rows disagree: {}", correction.citation(), maetrim_values.join(" / ")));
            }
        }
        if let StaleCorrectionCause::ValueChanged { maetrim_value, .. } = &stale.cause {
            if !correction.from.has_matching_target() && !correction.to.has_matching_target() {
                problems.push(format!(
                    "{}: Maetrim's files have this target again (current value: {maetrim_value}), but the correction recorded it as missing and no longer holds our value; delete the correction, import, then add it again if it is still wanted",
                    correction.citation()
                ));
                continue;
            }
            if *maetrim_value != correction.to.to_json() {
                correction.from = CorrectionValue::from_json(maetrim_value)?;
                changed = true;
            }
        }
    }
    reject_problems(UNFIT_CORRECTIONS, &problems)?;
    if changed {
        db = Connection::open_in_memory()?;
        let report =
            crate::build::build_with_wiki_references(groupings, source, wiki, &rebased, &mut db, version, options)?;
        owner_ids = report.owner_ids;
        line_splits = report.line_splits;
        held_back_effects = report.held_back_effects;
        matched_set_tier_prose = report.matched_set_tier_prose;
        for stale in report.stale_corrections {
            let resolved = rebased.entries.iter().any(|correction| {
                CorrectionKey::from_correction(correction).matches(&stale)
                    && (has_unresolved_targets(correction, &stale)
                        || match &stale.cause {
                            StaleCorrectionCause::ValueChanged { maetrim_value, .. } => {
                                *maetrim_value == correction.to.to_json()
                            }
                            StaleCorrectionCause::RenameDoneUpstream { .. } => true,
                            StaleCorrectionCause::ValuesDisagree { .. } => false,
                        })
            });
            if !resolved {
                problems.push(format!("correction remains stale after rebasing: {stale:?}"));
            }
        }
        reject_problems(UNFIT_CORRECTIONS, &problems)?;
    }
    Ok(HisDatabase {
        db,
        owner_ids,
        first_stale,
        line_splits,
        held_back_effects,
        matched_set_tier_prose,
        replaced_wiki_rows,
    })
}

pub(super) fn has_unresolved_targets(correction: &Correction, stale: &StaleCorrection) -> bool {
    has_unrepresentable_upstream_value(correction, stale)
        || (correction.kind.corrects_a_bonus() && matches!(stale.cause, StaleCorrectionCause::ValuesDisagree { .. }))
        || (correction.targets_socket_option()
            && !correction.from.has_matching_target()
            && matches!(&stale.cause, StaleCorrectionCause::ValueChanged { maetrim_value, .. }
                if CorrectionValue::from_json(maetrim_value).is_ok_and(|value| !value.has_matching_target())))
}

fn has_unrepresentable_upstream_value(correction: &Correction, stale: &StaleCorrection) -> bool {
    let StaleCorrectionCause::ValueChanged { maetrim_value, .. } = &stale.cause else { return false };
    let Ok(upstream @ CorrectionValue::Texts(_)) = CorrectionValue::from_json(maetrim_value) else { return false };
    let mut rebased = correction.clone();
    rebased.from = upstream;
    rebased.correctable_field().is_ok_and(|field| rebased.validate_values(field).is_err())
}

fn upstream_value(correction: &Correction, stale: &[StaleCorrection]) -> String {
    let key = CorrectionKey::from_correction(correction);
    match stale.iter().find(|stale| key.matches(stale)).map(|stale| &stale.cause) {
        Some(StaleCorrectionCause::ValueChanged { maetrim_value, .. }) => maetrim_value.clone(),
        Some(StaleCorrectionCause::ValuesDisagree { maetrim_values, .. }) => maetrim_values.join(" / "),
        Some(StaleCorrectionCause::RenameDoneUpstream { .. }) => "renamed upstream".into(),
        None => correction.from.to_json(),
    }
}

pub(super) fn correction_events(
    previous_stale: &[StaleCorrection],
    new_stale: &[StaleCorrection],
    corrections: &Corrections,
    ours: &Connection,
    retained_item_sockets: &BTreeSet<String>,
) -> Result<Vec<CorrectionEvent>> {
    let mut statement = ours.prepare("SELECT kind, name, qualifier, field, to_value FROM corrections")?;
    let values = statement
        .query_map([], |row| {
            Ok((
                CorrectionKey { kind: row.get(0)?, name: row.get(1)?, qualifier: row.get(2)?, field: row.get(3)? },
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    let mut events = Vec::new();
    for correction in &corrections.entries {
        let key = CorrectionKey::from_correction(correction);
        let previous = upstream_value(correction, previous_stale);
        let new = upstream_value(correction, new_stale);
        let unresolved_targets =
            new_stale.iter().any(|stale| key.matches(stale) && has_unresolved_targets(correction, stale));
        let retained_socket = correction.kind == ddo_model::enums::CorrectionKind::ItemSocket
            && correction.field == "label"
            && retained_item_sockets.contains(&correction.name)
            && new_stale.iter().any(|stale| key.matches(stale));
        if previous == new && !unresolved_targets && !retained_socket {
            continue;
        }
        if new == correction.to.to_json() || new == "renamed upstream" {
            events.push(CorrectionEvent::ResolvedCorrection { key, previous, new });
        } else {
            let ours = values.get(&key).cloned().unwrap_or_else(|| correction.to.to_json());
            events.push(CorrectionEvent::Conflict { key, previous, new, ours });
        }
    }
    Ok(events)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corrections_with_disagreeing_rows_stop_the_import() {
        let scratch = tempfile::tempdir().unwrap();
        let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DataFiles");
        let source = scratch.path().join("source");
        for entry in walkdir::WalkDir::new(&original) {
            let entry = entry.unwrap();
            if !entry.file_type().is_file() {
                continue;
            }
            let target = source.join(entry.path().strip_prefix(&original).unwrap());
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(entry.path(), target).unwrap();
        }
        let augment_path = crate::input_paths::input_file(&source, "Augments/DinosaurBone.Augments.xml");
        let contents = std::fs::read_to_string(&augment_path).unwrap();
        let names = ["Voidscale", "Silverscale"];
        let duplicates = names
            .map(|name| {
                let name_position = contents.find(&format!("<Name>{name}</Name>")).unwrap();
                let start = contents[..name_position].rfind("<Augment>").unwrap();
                let end = start + contents[start..].find("</Augment>").unwrap() + "</Augment>".len();
                contents[start..end].replace("<Description>", "<Description>Different source prose: ")
            })
            .concat();
        std::fs::write(&augment_path, contents.replace("</Augments>", &format!("{duplicates}</Augments>"))).unwrap();
        let wiki = WikiOverrides::default();
        let corrections = Corrections {
            entries: names
                .map(|name| crate::corrections::Correction {
                    kind: ddo_model::enums::CorrectionKind::Augment,
                    name: name.into(),
                    field: "description".into(),
                    from: crate::corrections::CorrectionValue::Text("Previous text".into()),
                    to: crate::corrections::CorrectionValue::Text("Reviewed text".into()),
                    family: None,
                    socket: None,
                    option: None,
                    selection: None,
                    stance: None,
                    dc: None,
                    effect: None,
                    stat: None,
                    bonus_type: None,
                    bonus_value: None,
                    equipped_count: None,
                    reason: "Test disagreement between two XML augment records.".into(),
                    source: format!("https://ddowiki.com/page/Augment:{name}").into(),
                    read: "2026-10-17".into(),
                    file_name: "attack.toml".into(),
                })
                .to_vec(),
        };
        let error = build_database_matching_his_values(
            crate::groupings::fixture_groupings(),
            &source,
            &wiki,
            &corrections,
            &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
        )
        .err()
        .expect("variant descriptions must disagree");
        let message = format!("{error:#}");
        assert_eq!(message.lines().count(), 3, "{message}");
        for name in names {
            let expected = format!("correction file attack.toml: augment {name:?}.description: his rows disagree");
            assert!(message.contains(&expected), "{expected}: {message}");
        }
    }
}
