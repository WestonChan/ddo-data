pub mod amounts;
mod audit;
mod blanks;
mod corrections;
mod icons;
mod report;
mod sockets;
mod trial;
pub use trial::{prepare_trial, try_import, PreparedTrial, Trial, TRIAL_NOTICE};

pub use blanks::{fill_cells_from_ours, FilledCell};
pub use report::{DdobuilderImportReport, ImportReportEntry, ImportTableCounts};

use crate::build::{CorrectionKey, Removals, XmlOwner};
use crate::corrections::{Correction, CorrectionValue, Corrections};
#[cfg(test)]
use crate::delta::merge_delta_into;
use crate::delta::{database_delta, merge_delta_keeping_item_sockets};
use crate::problems::reject_problems;
use crate::tree::{self, DataFilePaths};
use crate::wiki::WikiOverrides;
use anyhow::{anyhow, ensure, Context, Error, Result};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub struct DdobuilderImportOptions {
    pub known_amounts: PathBuf,
    pub source_dir: PathBuf,
    pub previous_dir: PathBuf,
    pub data_dir: PathBuf,
    pub sha: Option<String>,
    pub previous_sha: Option<String>,
}

pub fn validate_previous_commit(
    data_dir: &Path,
    previous_dir: &Path,
    previous_sha: Option<String>,
) -> Result<ddo_model::DatasetVersion> {
    ensure!(data_dir.is_dir(), "data directory {} does not exist", data_dir.display());
    let path = data_dir.join("upstream/commit.toml");
    let contents = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let commit: toml::Value = toml::from_str(&contents)?;
    let recorded = commit.get("sha").and_then(toml::Value::as_str).context("upstream/commit.toml has no sha")?;
    let previous = crate::upstream::dataset_version(previous_dir, previous_sha);
    ensure!(
        previous.upstream_sha == recorded,
        "previous commit {} does not match recorded commit {recorded}",
        previous.upstream_sha
    );
    Ok(previous)
}

fn build_normalized_database(
    db: &Connection,
    source: &Path,
    destination: &Path,
    derived: tree::DerivedTables,
) -> Result<Connection> {
    tree::export_ddobuilder_tree(db, source, destination)?;
    let mut normalized = Connection::open_in_memory()?;
    tree::build_from_files(
        destination,
        &tree::file_texts(destination)?,
        Some(crate::icons::IconIndex::from_data(destination)),
        derived,
        &mut normalized,
    )
    .map_err(|error| anyhow!(format!("{error:#}").replace(&format!("{}/", destination.display()), "")))?;
    Ok(normalized)
}

const PREVIOUS_BUILD: &str = "building the previous DataFiles";
const NEW_BUILD: &str = "building the new DataFiles";

fn reject_failed_builds(previous: Option<&Error>, new: Option<&Error>) -> Result<()> {
    let previous = previous.map(|error| format!("{error:#}"));
    let new = new.map(|error| format!("{error:#}"));
    if previous.is_some() && previous == new {
        let shared = previous.unwrap_or_default();
        return Err(anyhow!(shared).context("building the previous DataFiles and the new DataFiles"));
    }
    let failures = [(PREVIOUS_BUILD, previous), (NEW_BUILD, new)]
        .into_iter()
        .filter_map(|(build, failure)| failure.map(|failure| format!("{build}: {failure}")))
        .collect::<Vec<_>>();
    reject_problems("failed builds of his files", &failures)
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum OwnerKey {
    Item(String),
    Feat(String),
    Augment(String),
    Tier(String, i64),
    Option(String, String, i64),
}

impl OwnerKey {
    pub fn by_row(db: &Connection) -> Result<BTreeMap<(&'static str, i64), Self>> {
        let mut owners = BTreeMap::new();
        for (kind, table, constructor) in [
            ("item", "items", Self::Item as fn(String) -> Self),
            ("feat", "feats", Self::Feat),
            ("augment", "augments", Self::Augment),
        ] {
            let mut statement = db.prepare(&format!("SELECT id,slug FROM {table}"))?;
            let mut rows = statement.query([])?;
            while let Some(row) = rows.next()? {
                owners.insert((kind, row.get(0)?), constructor(row.get(1)?));
            }
        }
        let mut tiers = db.prepare(
            "SELECT t.id,s.slug,t.equipped_count FROM set_bonus_tiers t JOIN set_bonuses s ON s.id=t.set_id",
        )?;
        let mut rows = tiers.query([])?;
        while let Some(row) = rows.next()? {
            owners.insert(("set_bonus_tier", row.get(0)?), Self::Tier(row.get(1)?, row.get(2)?));
        }
        let mut options = db.prepare(
            "SELECT o.id, s.slug, o.name, ROW_NUMBER() OVER(PARTITION BY o.set_id,o.name ORDER BY o.option_order)
             FROM socket_options o JOIN socket_option_sets s ON s.id=o.set_id",
        )?;
        let mut rows = options.query([])?;
        while let Some(row) = rows.next()? {
            owners.insert(("socket_option", row.get(0)?), Self::Option(row.get(1)?, row.get(2)?, row.get(3)?));
        }
        Ok(owners)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnerOutcome {
    Written(OwnerKey),
    Removed(CorrectionKey),
}

type Records = BTreeMap<CorrectionKey, (CorrectionValue, CorrectionValue)>;

fn recorded_changes(db: &Connection, mut visit: impl FnMut(i64, &Correction)) -> Result<Records> {
    let mut records = BTreeMap::new();
    Corrections::read_recorded(db, |id, c| {
        visit(id, &c);
        records.insert(CorrectionKey::from_correction(&c), (c.from.ordered(), c.to.ordered()));
        Ok(())
    })?;
    Ok(records)
}

#[derive(Debug, Default)]
pub struct OwnerPairs {
    records: Records,
    owners: BTreeMap<XmlOwner, OwnerOutcome>,
    removed_sockets: BTreeMap<(PathBuf, usize, usize), OwnerOutcome>,
}

impl OwnerPairs {
    pub fn from_build(db: &Connection, ids: BTreeMap<XmlOwner, i64>, removals: Removals) -> Result<Self> {
        let keys = OwnerKey::by_row(db)?;
        let mut pairs = Self { records: recorded_changes(db, |_, _| {})?, ..Self::default() };
        for (position, id) in ids {
            let address = (position.kind().as_str(), id);
            if let Some(correction) = removals.owners.get(&address) {
                pairs.owners.insert(position, OwnerOutcome::Removed(correction.clone()));
                continue;
            }
            if let XmlOwner::Item(path, index) = &position {
                for (&(_, slot), correction) in removals.sockets.range((id, 0)..=(id, usize::MAX)) {
                    pairs
                        .removed_sockets
                        .insert((path.clone(), *index, slot), OwnerOutcome::Removed(correction.clone()));
                }
            }
            if let Some(key) = keys.get(&address) {
                pairs.owners.insert(position, OwnerOutcome::Written(key.clone()));
            }
        }
        Ok(pairs)
    }

    pub fn get(&self, position: &XmlOwner) -> Option<&OwnerOutcome> {
        if let XmlOwner::Option(path, index, slot, _) = position {
            if let Some(removed @ OwnerOutcome::Removed(_)) = self.owners.get(&XmlOwner::Item(path.clone(), *index)) {
                return Some(removed);
            }
            if let Some(removed) = self.removed_sockets.get(&(path.clone(), *index, *slot)) {
                return Some(removed);
            }
        }
        self.owners.get(position)
    }
}

pub struct NormalizedUpstreamDatabase {
    images: trial::Images,
    pub owners: OwnerPairs,
    pub db: Connection,
    pub line_splits: Vec<crate::build::DerivedEffectSplit>,
    pub held_back_effects: Vec<crate::build::DerivedEffectSplit>,
    matched_set_tier_prose: BTreeSet<crate::build::SetTierProseMatch>,
    filled: Vec<FilledCell>,
    first_stale: Vec<crate::build::StaleCorrection>,
    replaced_wiki_rows: BTreeSet<corrections::ReplacedWikiRow>,
}

struct ImportFacts {
    wiki: WikiOverrides,
    groupings: crate::groupings::Groupings,
}

impl ImportFacts {
    fn from_database(db: &Connection, paths: &DataFilePaths, corrections: &Corrections) -> Result<Self> {
        Ok(Self {
            wiki: WikiOverrides::with_corrections(db, paths, corrections)?,
            groupings: crate::groupings::Groupings::from_database(db)?,
        })
    }
}

pub fn normalized_upstream_database(
    source: &Path,
    ours: &Connection,
    version: &ddo_model::DatasetVersion,
    is_previous: bool,
    destination: &Path,
) -> Result<NormalizedUpstreamDatabase> {
    let paths = DataFilePaths::from_database(ours)?;
    let corrections = Corrections::with_paths(ours, &paths)?;
    let facts = ImportFacts::from_database(ours, &paths, &corrections)?;
    let build = UpstreamBuild {
        source,
        version,
        is_previous,
        destination: Some(destination),
        derived: tree::DerivedTables::All,
    };
    let upstream = build.normalize(filled_database(ours, build.xml(&facts, &corrections)))?;
    crate::build::filter_imported_rune_arm_sockets(&upstream.db, &Default::default())?;
    Ok(upstream)
}

struct UpstreamBuild<'a> {
    source: &'a Path,
    version: &'a ddo_model::DatasetVersion,
    is_previous: bool,
    destination: Option<&'a Path>,
    derived: tree::DerivedTables,
}

impl UpstreamBuild<'_> {
    fn xml(&self, facts: &ImportFacts, corrections: &Corrections) -> Result<corrections::HisDatabase> {
        let ImportFacts { wiki, groupings } = facts;
        if self.is_previous {
            corrections::build_previous_matching_his_values(groupings, self.source, wiki, corrections, self.version)
        } else {
            corrections::build_database_matching_his_values(groupings, self.source, wiki, corrections, self.version)
        }
    }

    fn normalize(
        &self,
        built: Result<(corrections::HisDatabase, Vec<FilledCell>)>,
    ) -> Result<NormalizedUpstreamDatabase> {
        let (upstream, filled) = built?;
        let (db, images) = if let Some(destination) = self.destination {
            (build_normalized_database(&upstream.db, self.source, destination, self.derived)?, trial::Images::default())
        } else {
            trial::normalize(&upstream.db, self.source)?
        };
        Ok(NormalizedUpstreamDatabase {
            images,
            db,
            owners: upstream.owners,
            line_splits: upstream.line_splits,
            held_back_effects: upstream.held_back_effects,
            matched_set_tier_prose: upstream.matched_set_tier_prose,
            filled,
            first_stale: upstream.first_stale,
            replaced_wiki_rows: upstream.replaced_wiki_rows,
        })
    }
}

fn both_builds<T: Send>(previous: impl FnOnce() -> T + Send, new: impl FnOnce() -> T) -> (T, T) {
    std::thread::scope(|scope| {
        let previous = scope.spawn(previous);
        let new = new();
        (previous.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)), new)
    })
}

fn filled_database(
    ours: &Connection,
    upstream: Result<corrections::HisDatabase>,
) -> Result<(corrections::HisDatabase, Vec<FilledCell>)> {
    let upstream = upstream?;
    let filled = blanks::fill_cells_from_ours(&upstream.db, ours)?;
    Ok((upstream, filled))
}

fn verification_differences(delta: &crate::delta::DatabaseDelta) -> Vec<(String, String)> {
    let mut differences = Vec::new();
    for (table, changes) in delta
        .entities
        .iter()
        .chain(std::iter::once((&crate::tree::AppliedCorrection::TABLE.to_string(), &delta.correction_notes)))
    {
        differences
            .extend(changes.added.iter().map(|identity| (identity.clone(), format!("{table}: added {identity}"))));
        differences
            .extend(changes.removed.iter().map(|identity| (identity.clone(), format!("{table}: removed {identity}"))));
        differences.extend(changes.changed.iter().map(|change| {
            (
                change.identity.clone(),
                format!("{}.{}: merged={:?} rebuilt={:?}", change.identity, change.column, change.previous, change.new),
            )
        }));
    }
    for (key, change) in &delta.arrays {
        differences.push((
            key.owner.clone(),
            format!("{} [{}]: merged={:?} rebuilt={:?}", key.owner, key.array, change.previous, change.new),
        ));
    }

    differences
}

fn verify_staging(merged: &Connection, staging: &Path, check: &Path) -> Result<Connection> {
    let mut rebuilt = Connection::open_in_memory()?;
    tree::build_from_data(staging, &mut rebuilt)?;
    tree::export_database(&rebuilt, check)?;
    let staged = tree::data_file_bytes(staging)?;
    let exported = tree::data_file_bytes(check)?;
    let differences: Vec<_> = staged
        .keys()
        .chain(exported.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|path| staged.get(*path) != exported.get(*path))
        .take(50)
        .map(|path| path.display().to_string())
        .collect();
    let mut problems = Vec::new();
    if !differences.is_empty() {
        problems.push(format!("V1 export is not byte-stable:\n{}", differences.join("\n")));
    }
    let delta = database_delta(merged, &rebuilt)?;
    if !delta.is_empty() {
        problems.push(format!(
            "V2 export does not preserve merged authored rows:\n{}",
            verification_differences(&delta)
                .into_iter()
                .take(50)
                .map(|(_, detail)| detail)
                .collect::<Vec<_>>()
                .join("\n")
        ));
    }
    reject_problems("failed export checks", &problems)?;
    Ok(rebuilt)
}

pub fn import_ddobuilder(options: &DdobuilderImportOptions) -> Result<DdobuilderImportReport> {
    let scratch = tempfile::tempdir()?;
    let mut report = prepare(options, scratch.path(), None)?;
    report.files = tree::replace_data_files(&scratch.path().join("staging"), &options.data_dir)?;
    Ok(report)
}

fn prepare(
    options: &DdobuilderImportOptions,
    scratch: &Path,
    mut trial: Option<&mut trial::Preparation>,
) -> Result<DdobuilderImportReport> {
    let previous_version =
        validate_previous_commit(&options.data_dir, &options.previous_dir, options.previous_sha.clone())?;
    let new_version = crate::upstream::dataset_version(&options.source_dir, options.sha.clone());

    let mut ours = Connection::open_in_memory()?;
    let texts = tree::file_texts(&options.data_dir)?;
    let original = tree::build_from_files(
        &options.data_dir,
        &texts,
        Some(crate::icons::IconIndex::from_data(&options.data_dir)),
        tree::DerivedTables::Import,
        &mut ours,
    )?;
    let old_paths = DataFilePaths::from_database(&ours)?;
    let corrections = Corrections::with_paths(&ours, &old_paths)?;
    let facts = ImportFacts::from_database(&ours, &old_paths, &corrections)?;
    let annotated = tree::annotated_entities(&ours)?;
    let previous_tree = scratch.join("previous");
    let new_tree = scratch.join("new");
    let earlier = UpstreamBuild {
        source: &options.previous_dir,
        version: &previous_version,
        is_previous: true,
        destination: trial.is_none().then_some(&previous_tree),
        derived: tree::DerivedTables::Import,
    };
    let incoming = UpstreamBuild {
        source: &options.source_dir,
        version: &new_version,
        is_previous: false,
        destination: trial.is_none().then_some(&new_tree),
        derived: tree::DerivedTables::Import,
    };
    let (previous, new) = both_builds(|| earlier.xml(&facts, &corrections), || incoming.xml(&facts, &corrections));
    let previous = filled_database(&ours, previous);
    let new = filled_database(&ours, new);
    let (previous, new) = both_builds(|| earlier.normalize(previous), || incoming.normalize(new));
    reject_failed_builds(previous.as_ref().err(), new.as_ref().err())?;
    let (mut previous, new) = (previous?, new?);
    let mut applicable = corrections.clone();
    applicable.entries.retain(|correction| {
        !new.first_stale.iter().any(|stale| {
            corrections::CorrectionKey::from_correction(correction).matches(stale)
                && corrections::has_unresolved_targets(correction, stale)
        })
    });
    if applicable.entries.len() != corrections.entries.len() {
        let original_stale = previous.first_stale;
        let retry_tree = scratch.join("previous-without-unresolved-corrections");
        let retry = UpstreamBuild { destination: trial.is_none().then_some(&retry_tree), ..earlier };
        previous = retry.normalize(filled_database(&ours, retry.xml(&facts, &applicable))).context(PREVIOUS_BUILD)?;
        previous.first_stale = original_stale;
    }
    let incoming_paths = DataFilePaths::from_database(&new.db)?;
    if let Some(state) = trial.as_deref_mut() {
        state.start(
            texts,
            original.record_files,
            [&old_paths, &DataFilePaths::from_database(&previous.db)?, &incoming_paths],
            [previous.images, new.images],
        )?;
    }
    sockets::filter_rune_arm_sockets_for_merge(&ours, &previous.db, &new.db)?;
    let blanked_upstream = blanks::blanked_upstream(&previous.db, &previous.filled, &new.filled)?;
    let mut mapping_audits = if trial.is_none() { audit::entries(&options.source_dir)? } else { Vec::new() };
    mapping_audits.extend(audit::conflicting_buff_definitions(&options.previous_dir, &options.source_dir)?);
    mapping_audits.extend(audit::unmapped_damage_targets(&new.db)?);
    if trial.as_ref().is_none_or(|state| state.effects) {
        crate::build::effect_vocabulary::insert_data_effect_vocabulary(&new.db)?;
        mapping_audits.extend(audit::effect_homes(&facts.groupings, &new.db, &incoming_paths)?);
    }
    mapping_audits
        .extend(audit::unmatched_set_tier_prose(&previous.matched_set_tier_prose, &new.matched_set_tier_prose));
    let retired_sockets =
        sockets::RetiredItemSockets::from_databases(&ours, &new.db, facts.wiki.retired_socket_labels)?;
    let events = corrections::correction_events(
        &previous.first_stale,
        &new.first_stale,
        &corrections,
        &ours,
        &retired_sockets.retained_items,
    )?;
    let offers = crate::build::hand_ins::copy_offers(&ours, &previous.db, &new.db)?;
    let mut outcome = merge_delta_keeping_item_sockets(
        &mut ours,
        &previous.db,
        &new.db,
        &annotated,
        &retired_sockets.retained_items,
    )?;
    retired_sockets.discard_unreferenced_additions(&mut ours, &mut outcome)?;
    crate::build::hand_ins::decide_prices(offers, &ours)?;
    ours.execute("UPDATE dataset_version SET upstream_sha = ?1", [&new_version.upstream_sha])?;
    tree::DerivedTables::Import.rederive(&ours)?;
    let (rebuilt, icons) = if let Some(state) = trial.as_deref_mut() {
        (state.rebuild(tree::rendered_export(&ours)?.contents_by_path)?, icons::IconMerge::default())
    } else {
        let staging = scratch.join("staging");
        tree::export_database(&ours, &staging)?;
        let referenced = tree::referenced_data_icons(&staging)?
            .into_iter()
            .map(|reference| {
                let (kind, _, name) = crate::icons::image_reference_parts(&reference.kind, &reference.icon)?;
                Ok((kind.to_string(), format!("{name}.png")))
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let mut icons = icons::merge_icon_files(&previous_tree, &new_tree, &options.data_dir, &staging, &referenced)?;
        crate::icons::place_enhancement_icons_beside_trees(&staging)?;
        ensure!(
            crate::icons::enhancement_icon_actions(&staging)?.is_empty(),
            "staged enhancement icon layout is invalid"
        );
        icons.resolve_paths(&staging)?;
        let rebuilt = verify_staging(&ours, &staging, &scratch.join("check"))?;
        (rebuilt, icons)
    };
    let (mut report, paths) = report::report(
        (previous_version.upstream_sha, new_version.upstream_sha),
        outcome,
        events,
        icons,
        &rebuilt,
        (&new.db, &incoming_paths),
        &old_paths,
    )?;
    let sources = report::ReportSources { rebuilt: &paths, original: &old_paths, incoming: &incoming_paths };
    if let Some(state) = trial {
        state.verify(&ours, &rebuilt, &sources)?;
    }
    report.entries.extend(amounts::entries(
        &options.source_dir,
        &new.owners,
        &rebuilt,
        &paths,
        &options.known_amounts,
    )?);
    report.entries.extend(mapping_audits);
    report.entries.extend(retired_sockets.report_entries(&rebuilt)?);
    report.entries.extend(crate::build::hand_ins::entries(&rebuilt, &previous.db, &new.db, &paths)?);
    for cell in blanked_upstream {
        report.entries.push(ImportReportEntry::new(
            old_paths.path(&cell.table, cell.ours_id)?,
            "BLANKED UPSTREAM, OURS KEPT",
            format!("{} {}.{}", cell.table, cell.slug, cell.column),
            sources.original_holders(&cell.table, cell.ours_id),
        ));
    }
    for row in new.replaced_wiki_rows.difference(&previous.replaced_wiki_rows) {
        report.entries.push(ImportReportEntry::new(
            PathBuf::from(&row.file_name),
            "WIKI-ONLY ROW REPLACED",
            format!("{} {:?}", row.row_kind, row.name),
            old_paths.entities_in_file(Path::new(&row.file_name)),
        ));
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authored_database::read_only_authored_database;
    use crate::build::build_database;

    pub(super) fn fixture_database(scratch: &Path) -> Connection {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/import_ddobuilder/ba7e18e/DataFiles");
        let mut original = Connection::open_in_memory().unwrap();
        build_database(
            crate::groupings::fixture_groupings(),
            &source,
            &WikiOverrides::default(),
            &Corrections::default(),
            &mut original,
            &ddo_model::DatasetVersion { upstream_sha: "fixture".into(), built_at: "2026-10-17T00:00:00Z".into() },
        )
        .unwrap();
        build_normalized_database(&original, &source, scratch, tree::DerivedTables::All).unwrap()
    }

    #[test]
    fn verification_fails_when_the_rebuild_differs() {
        let scratch = tempfile::tempdir().unwrap();
        let staging = scratch.path().join("staging");
        let merged = fixture_database(&staging);
        let changed = fixture_database(&scratch.path().join("changed"));
        changed.execute("UPDATE enhancements SET description = 'An authored value lost by the export' WHERE internal_name = 'SDDefenseBoost'", []).unwrap();
        tree::export_database(&changed, &staging).unwrap();
        let error = verify_staging(&merged, &staging, &scratch.path().join("check")).unwrap_err();
        assert!(error.to_string().contains("V2 export does not preserve merged authored rows"), "{error:#}");
    }

    #[test]
    fn verification_reports_both_failed_checks_together() {
        let scratch = tempfile::tempdir().unwrap();
        let staging = scratch.path().join("staging");
        let merged = fixture_database(&staging);
        merged
            .execute("UPDATE enhancements SET description = 'Lost' WHERE internal_name = 'SDDefenseBoost'", [])
            .unwrap();
        let path = crate::input_paths::input_file(&staging, "upstream/commit.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("\n{original}")).unwrap();
        let error = verify_staging(&merged, &staging, &scratch.path().join("check")).unwrap_err().to_string();
        for expected in ["V1 export is not byte-stable", "V2 export does not preserve merged authored rows"] {
            assert!(error.contains(expected), "{expected}: {error}");
        }
    }

    #[test]
    fn verification_rejects_noncanonical_staging_before_writing() {
        let scratch = tempfile::tempdir().unwrap();
        let staging = scratch.path().join("staging");
        let merged = fixture_database(&staging);
        let path = crate::input_paths::input_file(&staging, "upstream/commit.toml");
        let original = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("\n{original}")).unwrap();
        let error = verify_staging(&merged, &staging, &scratch.path().join("check")).unwrap_err();
        assert!(error.to_string().contains("V1 export is not byte-stable"), "{error:#}");
    }

    #[test]
    fn report_paths_cover_exported_entities_without_per_row_queries() {
        use crate::delta::{TableMerge, TABLE_MERGES};
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SELECTS: AtomicUsize = AtomicUsize::new(0);
        fn trace(event: TraceEvent<'_>) {
            if let TraceEvent::Stmt(statement, _) = event {
                if statement.sql().trim_start().to_uppercase().starts_with("SELECT") {
                    SELECTS.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        let scratch = tempfile::tempdir().unwrap();
        let mut counts = Vec::new();
        for full in [false, true] {
            let exported = scratch.path().join(if full { "full" } else { "fixture" });
            let db = if full {
                let db = read_only_authored_database();
                tree::export_database(&db, &exported).unwrap();
                db
            } else {
                fixture_database(&exported)
            };
            db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
            SELECTS.store(0, Ordering::SeqCst);
            let paths = DataFilePaths::from_database(&db).unwrap();
            counts.push(SELECTS.load(Ordering::SeqCst));
            db.trace_v2(TraceEventCodes::empty(), None);
            for (table, rule) in TABLE_MERGES {
                if !matches!(rule, TableMerge::Entity { .. } | TableMerge::Corrections { .. }) {
                    continue;
                }
                let mut statement = db.prepare(&format!("SELECT id FROM \"{table}\"")).unwrap();
                for id in statement.query_map([], |row| row.get::<_, i64>(0)).unwrap() {
                    let id = id.unwrap();
                    let path = paths.path(table, id).unwrap();
                    assert!(exported.join(&path).is_file(), "{table}/{id}: {}", path.display());
                }
            }
        }
        assert_eq!(counts[0], counts[1]);
    }
    #[test]
    fn fill_selects_once_per_table_whatever_the_row_count() {
        use rusqlite::trace::{TraceEvent, TraceEventCodes};
        use std::sync::atomic::{AtomicUsize, Ordering};
        static SELECTS: AtomicUsize = AtomicUsize::new(0);
        fn trace(event: TraceEvent<'_>) {
            if let TraceEvent::Stmt(statement, _) = event {
                if statement.sql().trim_start().to_uppercase().starts_with("SELECT") {
                    SELECTS.fetch_add(1, Ordering::SeqCst);
                }
            }
        }
        let mut counts = Vec::new();
        let mut row_counts = Vec::new();
        let mut fixture = Connection::open_in_memory().unwrap();
        tree::build_from_data(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data"), &mut fixture)
            .unwrap();
        for ours in [fixture, read_only_authored_database()] {
            let copy = tempfile::tempdir().unwrap();
            let copy_path = copy.path().join("his.db");
            ours.execute("VACUUM INTO ?1", [copy_path.to_str().unwrap()]).unwrap();
            let his = Connection::open(&copy_path).unwrap();
            his.execute(
                "UPDATE items SET description = NULL WHERE id = (SELECT MIN(id) FROM items WHERE description <> '')",
                [],
            )
            .unwrap();
            row_counts.push(ours.query_row("SELECT COUNT(*) FROM items", [], |row| row.get::<_, i64>(0)).unwrap());
            for db in [&ours, &his] {
                db.trace_v2(TraceEventCodes::SQLITE_TRACE_STMT, Some(trace));
            }
            SELECTS.store(0, Ordering::SeqCst);
            let filled = blanks::fill_cells_from_ours(&his, &ours).unwrap();
            counts.push(SELECTS.load(Ordering::SeqCst));
            assert_eq!(filled.len(), 1, "{filled:?}");
            assert_eq!((filled[0].table.as_str(), filled[0].column.as_str()), ("items", "description"));
        }
        assert!(row_counts[1] > 10 * row_counts[0], "{row_counts:?}");
        assert_eq!(counts[0], counts[1], "SELECT statements for {row_counts:?} items");
    }

    #[test]
    fn dataset_array_conflicts_name_their_data_file() {
        let scratch = tempfile::tempdir().unwrap();
        let previous = fixture_database(&scratch.path().join("previous"));
        let edited = |folder: &str, reason: &str| {
            let root = scratch.path().join(folder);
            let db = fixture_database(&root);
            db.execute(
                "UPDATE source_aliases SET reason = ?1 WHERE rowid = (SELECT MIN(rowid) FROM source_aliases)",
                [reason],
            )
            .unwrap();
            tree::export_database(&db, &root).unwrap();
            let mut rebuilt = Connection::open_in_memory().unwrap();
            tree::build_from_data(&root, &mut rebuilt).unwrap();
            rebuilt
        };
        let new = edited("new", "His revised alias research");
        let mut ours = edited("ours", "Our revised alias research");
        let paths = DataFilePaths::from_database(&ours).unwrap();
        assert_eq!(paths.path("dataset_version", 0).unwrap(), PathBuf::from("upstream/commit.toml"));
        assert_eq!(paths.path("excluded_items", 0).unwrap(), PathBuf::from("upstream/excluded-items.toml"));
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        tree::rederive_data_build_tables(&ours).unwrap();
        let (report, _) = report::report(
            ("previous".into(), "new".into()),
            outcome,
            Vec::new(),
            icons::IconMerge::default(),
            &ours,
            (&new, &DataFilePaths::from_database(&new).unwrap()),
            &paths,
        )
        .unwrap();
        assert_eq!(report.conflict_count(), 1);
        assert_eq!(report.entries.len(), 1);
        assert!(report.entries[0].entities().is_empty());
        assert_eq!(report.entries[0].path, PathBuf::from("upstream/source-aliases.toml"));
        assert!(report.entries[0].detail.contains("His revised alias research"));
        assert!(report.entries[0].detail.contains("Our revised alias research"));
        assert!(!report.entries[0].detail.contains("integer:"));
        assert!(!report.entries[0].detail.contains("text:"));
        let values = report.entries[0].detail.split("previous=").nth(1).unwrap().split(" new=").next().unwrap();
        let rows: serde_json::Value = serde_json::from_str(values).unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
    }

    #[test]
    fn report_lists_kept_corrections() {
        let scratch = tempfile::tempdir().unwrap();
        let with_note = |folder: &str| {
            let root = scratch.path().join(folder);
            let original = fixture_database(&root);
            original.execute("INSERT INTO corrections (kind, name, field, from_value, to_value, reason, source, read) SELECT 'enhancement', name, 'description', '\"Previous prose\"', json_quote(description), 'Retained research', 'https://ddowiki.com/page/Stalwart_Defender_enhancements', '2026-10-17' FROM enhancements WHERE internal_name = 'SDDefenseBoost'", []).unwrap();
            tree::export_database(&original, &root).unwrap();
            let mut rebuilt = Connection::open_in_memory().unwrap();
            tree::build_from_data(&root, &mut rebuilt).unwrap();
            rebuilt
        };
        let previous = with_note("previous");
        let mut ours = with_note("ours");
        let new = fixture_database(&scratch.path().join("new"));
        let paths = DataFilePaths::from_database(&ours).unwrap();
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        tree::rederive_data_build_tables(&ours).unwrap();
        let (report, _) = report::report(
            ("previous".into(), "new".into()),
            outcome,
            Vec::new(),
            icons::IconMerge::default(),
            &ours,
            (&new, &DataFilePaths::from_database(&new).unwrap()),
            &paths,
        )
        .unwrap();
        assert!(report.to_string().contains("characters/enhancements/stalwart-defender/tree.toml: KEPT CORRECTION enhancement \"Stalwart Defender: Defense Boost\""), "{report}");
    }

    #[test]
    fn pack_exception_conflict_names_owners_once_and_omits_unchanged_rows() {
        let scratch = tempfile::tempdir().unwrap();
        let side = |folder: &str, url: &str| {
            let root = scratch.path().join(folder);
            let original = fixture_database(&root);
            original.execute_batch("INSERT INTO adventure_packs (id, slug, name) VALUES (-1, 'another-pack', 'Another Pack'); INSERT INTO pack_exceptions (pack_name, rule, row_index, entity_kind, entity_name, url) SELECT name, 'patron', 0, 'patron', name, 'https://ddowiki.com/page/Unchanged' FROM adventure_packs").unwrap();
            original.execute("UPDATE pack_exceptions SET url = ?1 WHERE pack_name = 'Another Pack'", [url]).unwrap();
            tree::rederive_data_build_tables(&original).unwrap();
            tree::export_database(&original, &root).unwrap();
            let mut rebuilt = Connection::open_in_memory().unwrap();
            tree::build_from_data(&root, &mut rebuilt).unwrap();
            rebuilt
        };
        let previous = side("previous", "https://ddowiki.com/page/Previous");
        let new = side("new", "https://ddowiki.com/page/New");
        let mut ours = side("ours", "https://ddowiki.com/page/Ours");
        let paths = DataFilePaths::from_database(&ours).unwrap();
        let outcome = merge_delta_into(&mut ours, &previous, &new, &BTreeSet::new()).unwrap();
        tree::rederive_data_build_tables(&ours).unwrap();
        let (report, _) = report::report(
            ("previous".into(), "new".into()),
            outcome,
            Vec::new(),
            icons::IconMerge::default(),
            &ours,
            (&new, &DataFilePaths::from_database(&new).unwrap()),
            &paths,
        )
        .unwrap();
        assert_eq!(report.conflict_count(), 1);
        assert_eq!(report.entries.len(), 1);
        assert_eq!(report.entries[0].path, PathBuf::from("packs/another-pack/exceptions.toml"));
        assert!(!report.entries[0].detail.contains("Unchanged"));
        assert!(!report.entries[0].detail.contains("Terror of Demogorgon"));
        assert_eq!(report.to_string().lines().filter(|line| line.contains(": CONFLICT")).count(), 1);
    }
}
