use super::*;
use crate::delta::{ArrayChange, TableMerge, TABLE_MERGES};
use crate::icons::IconCompletionReport;
use std::fmt::{self, Display};

pub const TRIAL_NOTICE: &str = "Only the chosen entries were tried. Images were not merged. \
                                Nothing was written. Please run the whole import before landing.";
const SKIPPED: &[&str] =
    &["ICON CONFLICT", "ICON DECLINED", "UNCLASSIFIED BUFF TYPE", "PARTIALLY MAPPED EFFECT", "MAPPING AUDIT ERROR"];
const HOMES: &[&str] = &["NEW STAT HOME", "STAT HOME MAJORITY", "NEW EFFECT HOME"];

fn kinds() -> impl Iterator<Item = &'static str> {
    TABLE_MERGES.iter().filter_map(|(table, rule)| matches!(rule, TableMerge::Entity { .. }).then_some(*table))
}

fn validate(only: &[String]) -> Result<()> {
    ensure!(!only.is_empty(), "choose at least one kind/slug");
    let mut problems = Vec::new();
    for name in only {
        if !name
            .split_once('/')
            .is_some_and(|(kind, slug)| kinds().any(|table| table == kind) && !slug.is_empty() && !slug.contains('/'))
        {
            problems.push(format!(
                "invalid --only {name:?}, expected kind/slug with kind one of {}",
                kinds().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    reject_problems("invalid choices", &problems)
}

#[derive(Default)]
pub(super) struct Images {
    problems: BTreeMap<String, IconCompletionReport>,
}

impl Images {
    fn from_references(source: &Path, texts: &tree::FileTexts, references: &[tree::DataIconReference]) -> Result<Self> {
        let mut images = Images::default();
        let mut records = BTreeMap::new();
        let mut unclaimed = Vec::new();
        for (reference, problem) in crate::icons::unresolved_images(source, references)? {
            let path = &reference.data_file;
            if let std::collections::btree_map::Entry::Vacant(entry) = records.entry(path) {
                entry.insert(tree::image_records(path, &texts[path])?);
            }
            let key = (reference.kind.clone(), reference.icon.clone());
            let owners = records[path].get(&key).filter(|names| !names.is_empty()).with_context(|| {
                format!("no record claims unresolved image {}/{} in {}", reference.kind, reference.icon, path.display())
            });
            if let Some(names) = crate::problems::record_problem(&mut unclaimed, owners) {
                for name in names {
                    images.problems.entry(name.clone()).or_default().extend(&problem);
                }
            }
        }
        unclaimed.sort();
        unclaimed.dedup();
        reject_problems("unclaimed images", &unclaimed)?;
        Ok(images)
    }

    fn check(&self, names: &[String]) -> Result<()> {
        let mut report = IconCompletionReport::default();
        for name in names {
            if let Some(problem) = self.problems.get(name) {
                report.extend(problem);
            }
        }
        report.check()
    }
}

pub(super) fn normalize(db: &Connection, source: &Path) -> Result<(Connection, Images)> {
    let texts = tree::rendered_export(db)?.contents_by_path;
    let mut normalized = Connection::open_in_memory()?;
    let built = tree::build_from_files(Path::new(""), &texts, None, tree::DerivedTables::Import, &mut normalized)?;
    let images = Images::from_references(source, &texts, &built.image_uses)?;
    Ok((normalized, images))
}

#[derive(Default)]
struct Records {
    texts: tree::FileTexts,
    files: BTreeMap<String, PathBuf>,
}

impl Records {
    fn get(&self, name: &str) -> Result<Option<(PathBuf, String)>> {
        let Some(path) = self.files.get(name) else { return Ok(None) };
        Ok(Some((path.clone(), tree::record_text(path, &self.texts[path], name)?)))
    }
}

#[derive(Clone, Copy, Default)]
struct ExportFailures {
    rows: usize,
    files: usize,
}

fn differing_rows(delta: &crate::delta::DatabaseDelta) -> usize {
    let entities = delta.entities.values().chain([&delta.correction_notes]).map(|table| {
        let changed = table.changed.iter().map(|column| &column.identity).collect::<BTreeSet<_>>();
        table.added.len() + table.removed.len() + changed.len()
    });
    entities.chain(delta.arrays.values().map(differing_array_rows)).sum()
}

fn differing_array_rows(array: &ArrayChange) -> usize {
    let mut balance_by_row = BTreeMap::new();
    for row in &array.previous {
        *balance_by_row.entry(row).or_insert(0isize) += 1;
    }
    for row in &array.new {
        *balance_by_row.entry(row).or_insert(0isize) -= 1;
    }
    balance_by_row.into_values().map(isize::unsigned_abs).sum()
}

#[derive(Default)]
pub(super) struct Preparation {
    only: Vec<String>,
    pub(super) effects: bool,
    identities: BTreeMap<String, BTreeSet<String>>,
    images: [Images; 2],
    missing_image_count: usize,
    before: Records,
    after: Records,
    unstable: BTreeSet<PathBuf>,
    differences: Vec<(Vec<String>, String)>,
    export_failures: ExportFailures,
}

impl Preparation {
    pub(super) fn start(
        &mut self,
        texts: tree::FileTexts,
        files: BTreeMap<String, PathBuf>,
        paths: [&DataFilePaths; 3],
        images: [Images; 2],
    ) -> Result<()> {
        self.missing_image_count = images
            .iter()
            .flat_map(|side| side.problems.values())
            .flat_map(|problem| &problem.missing_icon_uses)
            .collect::<BTreeSet<_>>()
            .len();
        self.images = images;
        self.before = Records { texts, files };
        for side in paths {
            for (name, identity) in &side.choices {
                self.identities.entry(name.clone()).or_default().insert(identity.clone());
            }
        }
        self.resolve(&self.only)?;
        Ok(())
    }

    fn resolve(&self, names: &[String]) -> Result<BTreeSet<String>> {
        let mut errors = Vec::new();
        let mut identities = BTreeSet::new();
        for name in names {
            if let Some(found) = self.identities.get(name) {
                identities.extend(found.iter().cloned());
            } else {
                let prefix = name.split_once('/').unwrap().0;
                let nearest = tree::nearest_choices(
                    name,
                    self.identities
                        .keys()
                        .map(String::as_str)
                        .filter(|candidate| candidate.starts_with(&format!("{prefix}/"))),
                );
                let advice = if nearest.is_empty() {
                    format!("no {prefix} entries on any side")
                } else {
                    format!("nearest choices: {}", nearest.join(", "))
                };
                errors.push(format!("unknown --only {name} ({advice})"));
            }
        }
        reject_problems("unknown entries", &errors)?;
        let [previous, new] = self.images.each_ref().map(|side| side.check(names).err());
        reject_failed_builds(previous.as_ref(), new.as_ref())?;
        Ok(identities)
    }

    pub(super) fn rebuild(&mut self, texts: tree::FileTexts) -> Result<Connection> {
        let mut rebuilt = Connection::open_in_memory()?;
        let built = tree::build_from_files(Path::new(""), &texts, None, tree::DerivedTables::Import, &mut rebuilt)?;
        let exported = tree::rendered_export(&rebuilt)?.contents_by_path;
        self.unstable = texts
            .keys()
            .chain(exported.keys())
            .filter(|path| texts.get(*path) != exported.get(*path))
            .cloned()
            .collect();
        self.after = Records { texts, files: built.record_files };
        Ok(rebuilt)
    }

    pub(super) fn verify(
        &mut self,
        merged: &Connection,
        rebuilt: &Connection,
        sources: &report::ReportSources<'_>,
    ) -> Result<()> {
        let delta = database_delta(merged, rebuilt)?;
        self.export_failures = ExportFailures { rows: differing_rows(&delta), files: self.unstable.len() };
        self.differences = verification_differences(&delta)
            .into_iter()
            .map(|(identity, message)| (sources.holders(&identity), message))
            .collect();
        Ok(())
    }

    fn check(&self, only: &[String], identities: &BTreeSet<String>) -> Result<()> {
        let mut problems = Vec::new();
        let files = only
            .iter()
            .filter_map(|name| self.after.files.get(name).or_else(|| self.before.files.get(name)))
            .collect::<BTreeSet<_>>();
        let unstable = self
            .unstable
            .iter()
            .filter(|path| files.contains(*path))
            .take(50)
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>();
        if !unstable.is_empty() {
            problems.push(format!("V1 export is not byte-stable:\n{}", unstable.join("\n")));
        }
        let differences = self
            .differences
            .iter()
            .filter(|(holders, _)| holders.iter().any(|id| identities.contains(id)))
            .take(50)
            .map(|(_, message)| message.as_str())
            .collect::<Vec<_>>();
        if !differences.is_empty() {
            problems.push(format!("V2 export does not preserve merged authored rows:\n{}", differences.join("\n")));
        }
        reject_problems("failed export checks", &problems)
    }
}

pub struct PreparedTrial {
    state: Preparation,
    report: DdobuilderImportReport,
}

pub fn prepare_trial(options: &DdobuilderImportOptions) -> Result<PreparedTrial> {
    PreparedTrial::build(options, &[])
}

pub fn try_import(options: &DdobuilderImportOptions, only: &[String]) -> Result<Trial> {
    validate(only)?;
    PreparedTrial::build(options, only)?.choose(only)
}

impl PreparedTrial {
    fn build(options: &DdobuilderImportOptions, only: &[String]) -> Result<Self> {
        let mut state = Preparation {
            only: only.to_vec(),
            effects: only.is_empty() || only.iter().any(|name| name.starts_with("effects/")),
            ..Default::default()
        };
        let report = prepare(options, Path::new(""), Some(&mut state))?;
        Ok(Self { state, report })
    }

    pub fn choose(&self, only: &[String]) -> Result<Trial> {
        validate(only)?;
        let state = &self.state;
        let identities = state.resolve(only)?;
        state.check(only, &identities)?;
        let mut trial = Trial {
            export_failures: state.export_failures,
            missing_image_count: state.missing_image_count,
            entries: Vec::new(),
            records: BTreeMap::new(),
            hidden: BTreeMap::new(),
            skipped: SKIPPED.to_vec(),
        };
        if !state.effects {
            trial.skipped.extend_from_slice(HOMES);
        }
        for entry in &self.report.entries {
            if entry.entities().iter().any(|id| identities.contains(id)) {
                trial.entries.push(entry.clone());
            } else {
                let (count, settling) = trial.hidden.entry(entry.category).or_default();
                *count += 1;
                *settling += usize::from(entry.needs_settlement());
            }
        }
        trial.entries.sort_by_key(|entry| {
            if audit::is_stat_home(entry) {
                1
            } else if entry.category == "NEW EFFECT HOME" {
                2
            } else {
                0
            }
        });
        for name in only.iter().collect::<BTreeSet<_>>() {
            trial
                .records
                .insert(name.clone(), RecordChange { before: state.before.get(name)?, after: state.after.get(name)? });
        }
        Ok(trial)
    }
}

pub struct RecordChange {
    pub before: Option<(PathBuf, String)>,
    pub after: Option<(PathBuf, String)>,
}

pub struct Trial {
    pub entries: Vec<ImportReportEntry>,
    pub records: BTreeMap<String, RecordChange>,
    hidden: BTreeMap<&'static str, (usize, usize)>,
    export_failures: ExportFailures,
    missing_image_count: usize,
    skipped: Vec<&'static str>,
}

impl Trial {
    pub fn needs_settlement(&self) -> bool {
        self.entries.iter().any(ImportReportEntry::needs_settlement)
    }
}

impl Display for Trial {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for entry in &self.entries {
            writeln!(out, "{}: {} {}", entry.path.display(), entry.category, entry.detail)?;
        }
        for (name, record) in &self.records {
            write!(out, "{name}: ")?;
            if record.before.is_none() && record.after.is_none() {
                writeln!(out, "absent from our data before and after the import")?;
                continue;
            }
            if record.before == record.after {
                writeln!(out, "unchanged")?;
                continue;
            }
            let (old, before) = record
                .before
                .as_ref()
                .map_or(("/dev/null".into(), ""), |(path, text)| (path.display().to_string(), text.as_str()));
            let (new, after) = record
                .after
                .as_ref()
                .map_or(("/dev/null".into(), ""), |(path, text)| (path.display().to_string(), text.as_str()));
            writeln!(out, "\n--- {old}\n+++ {new}")?;
            diff(out, before, after)?;
        }
        let counts = self
            .hidden
            .iter()
            .map(|(category, (count, settling))| {
                let mut line = format!("{count} {category}");
                if *settling > 0 {
                    line.push_str(&format!(" ({settling} would need settling)"));
                }
                line
            })
            .collect::<Vec<_>>();
        writeln!(out, "not shown, about other entries or no single entry: {}", counts.join(", "))?;
        writeln!(out, "not looked for: {}", self.skipped.join(", "))?;
        if self.missing_image_count > 0 {
            writeln!(
                out,
                "Missing images named by unchosen entries: {}. The whole import would stop.",
                self.missing_image_count
            )?;
        }
        let ExportFailures { rows, files } = self.export_failures;
        if rows != 0 || files != 0 {
            writeln!(
                out,
                "Export check failed elsewhere (rows: {rows}, files: {files}). The whole import would stop."
            )?;
        }
        write!(out, "{TRIAL_NOTICE}")
    }
}

fn diff(out: &mut fmt::Formatter<'_>, before: &str, after: &str) -> fmt::Result {
    let old = before.split_inclusive('\n').collect::<Vec<_>>();
    let new = after.split_inclusive('\n').collect::<Vec<_>>();
    let mut lengths = vec![vec![0; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            lengths[i][j] =
                if old[i] == new[j] { 1 + lengths[i + 1][j + 1] } else { lengths[i + 1][j].max(lengths[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        if old.get(i) == new.get(j) {
            i += 1;
            j += 1;
        } else if j == new.len() || (i < old.len() && lengths[i + 1][j] >= lengths[i][j + 1]) {
            writeln!(out, "-{}", old[i].trim_end_matches('\n'))?;
            i += 1;
        } else {
            writeln!(out, "+{}", new[j].trim_end_matches('\n'))?;
            j += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unresolved_images_without_records_name_every_disagreement() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/data");
        let scratch = tempfile::tempdir().unwrap();
        let path = Path::new("characters/feats/other.toml");
        let file = scratch.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::copy(crate::input_paths::input_file(&fixture, path), file).unwrap();

        let mut references = tree::referenced_data_icons(scratch.path()).unwrap();
        for reference in &mut references {
            if reference.icon == "AgentsOfArgonnessen" {
                reference.kind = "items".into();
            }
        }
        let mut texts = tree::file_texts(scratch.path()).unwrap();
        let feats = texts.get_mut(path).unwrap();
        *feats = feats.replace("name = \"Attack\"\n", "");
        let error = Images::from_references(scratch.path(), &texts, &references)
            .err()
            .expect("unclaimed images went unnoticed")
            .to_string();
        for image in ["items/AgentsOfArgonnessen", "feats/Attack"] {
            let message = format!("no record claims unresolved image {image} in {}", path.display());
            assert_eq!(error.matches(&message).count(), 1, "{error}");
        }
    }

    fn trial_with_export_fault(fault: impl FnOnce(&Connection, &Path)) -> (PreparedTrial, String) {
        let scratch = tempfile::tempdir().unwrap();
        let staging = scratch.path().join("staging");
        let merged = super::super::tests::fixture_database(&staging);
        let original = DataFilePaths::from_database(&merged).unwrap();
        fault(&merged, &staging);
        let whole = verify_staging(&merged, &staging, &scratch.path().join("check")).unwrap_err().to_string();
        let mut state = Preparation::default();
        let mut texts = tree::rendered_export(&merged).unwrap().contents_by_path;
        for (path, text) in &mut texts {
            *text = std::fs::read_to_string(staging.join(path)).unwrap();
        }
        let rebuilt = state.rebuild(texts).unwrap();
        state
            .start(
                tree::rendered_export(&merged).unwrap().contents_by_path,
                state.after.files.clone(),
                [&original; 3],
                Default::default(),
            )
            .unwrap();
        let (report, paths) = report::report(
            ("fixture".into(), "fixture".into()),
            Default::default(),
            vec![],
            Default::default(),
            &rebuilt,
            (&merged, &original),
            &original,
        )
        .unwrap();
        state
            .verify(
                &merged,
                &rebuilt,
                &report::ReportSources { rebuilt: &paths, original: &original, incoming: &original },
            )
            .unwrap();
        (PreparedTrial { state, report }, whole)
    }

    fn assert_hidden_failures(trial: &PreparedTrial, rows: usize, files: usize) {
        let other = trial.choose(&["enhancement_trees/ravager-barbarian".into()]).unwrap();
        assert!(!other.needs_settlement());
        let notice =
            format!("Export check failed elsewhere (rows: {rows}, files: {files}). The whole import would stop.");
        assert!(other.to_string().contains(&notice), "{other}");
    }

    #[test]
    fn trial_export_check_counts_only_the_lost_first_row() {
        let (trial, whole) = trial_with_export_fault(|merged, staging| {
            merged
                .execute_batch(
                    "DELETE FROM known_hand_ins;
                 INSERT INTO known_hand_ins(owner,name,count,issue) VALUES
                 ('item','A',1,84),('item','B',1,84),('item','C',1,84),('item','D',1,84);",
                )
                .unwrap();
            tree::export_database(merged, staging).unwrap();
            let file = crate::input_paths::input_file(staging, "upstream/known-hand-ins.toml");
            let contents = std::fs::read_to_string(&file).unwrap();
            let (_, remaining) = contents.split_once("\n\n").unwrap();
            std::fs::write(file, remaining).unwrap();
        });
        assert!(whole.starts_with("V2 export") && whole.contains("known_hand_ins"), "{whole}");
        assert_hidden_failures(&trial, 1, 0);
    }

    #[test]
    fn trial_export_check_counts_repeated_rows_by_multiplicity() {
        let previous = ["a", "a", "b", "c"].map(String::from).to_vec();
        let new = ["c", "b", "b", "a"].map(String::from).to_vec();
        assert_eq!(differing_array_rows(&ArrayChange { previous, new }), 2);
    }

    #[test]
    fn trial_export_check_counts_failures_without_a_holder() {
        let (trial, whole) = trial_with_export_fault(|merged, staging| {
            let file = crate::input_paths::input_file(staging, "upstream/commit.toml");
            let contents = std::fs::read_to_string(&file).unwrap();
            std::fs::write(file, format!("\n{contents}")).unwrap();
            merged.execute(
                "INSERT INTO known_hand_ins(owner,name,count,issue) VALUES ('item','ZZZ1',1,84),('item','ZZZ2',1,84)",
                [],
            ).unwrap();
        });
        assert!(whole.contains("upstream/commit.toml") && whole.contains("known_hand_ins"), "{whole}");
        assert_hidden_failures(&trial, 2, 1);
    }

    fn assert_selected_stop(trial: &PreparedTrial, whole: &str) {
        for name in ["enhancements/sddefenseboost", "enhancement_trees/stalwart-defender"] {
            let error = trial.choose(&[name.into()]).err().unwrap_or_else(|| panic!("{name} missed {whole}"));
            assert_eq!(error.to_string(), whole);
        }
    }

    #[test]
    fn trial_export_check_stops_on_an_unstable_selected_file() {
        let (trial, whole) = trial_with_export_fault(|_, staging| {
            let file = crate::input_paths::input_file(staging, "characters/enhancements/stalwart-defender/tree.toml");
            let contents = std::fs::read_to_string(&file).unwrap();
            std::fs::write(file, format!("\n{contents}")).unwrap();
        });
        assert!(whole.starts_with("V1 export is not byte-stable:"), "{whole}");
        assert_selected_stop(&trial, &whole);
        assert_hidden_failures(&trial, 0, 1);
    }

    #[test]
    fn trial_export_check_stops_on_a_lost_selected_row() {
        let (trial, whole) = trial_with_export_fault(|merged, _| {
            merged
                .execute(
                    "UPDATE enhancements SET description='Lost',min_spent=13 WHERE internal_name='SDDefenseBoost'",
                    [],
                )
                .unwrap();
        });
        assert!(whole.starts_with("V2 export does not preserve merged authored rows:"), "{whole}");
        assert_selected_stop(&trial, &whole);
        assert_hidden_failures(&trial, 1, 0);
    }
}
