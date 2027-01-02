use crate::repository_checks::{repository_checks, RepositoryCheck, RunsFor, LEFT_TO_CI, LEFT_TO_THE_DATASET_BUILD};
use anyhow::{ensure, Context, Result};
use ra_ap_rustc_lexer::{tokenize, FrontmatterAllowed, LiteralKind, TokenKind};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path};
use std::process::Command;
use walkdir::WalkDir;

const DATA_FOLDER: &str = "data";
const AGENT_INSTRUCTIONS_TEST: &str = "xtask/tests/agent_instructions.rs";
const PROGRAM_BEHIND_THE_DATA_CHECKS: &str = "xtask";

#[derive(Debug)]
pub struct ChangedPaths {
    pub merge_base: String,
    pub paths: BTreeSet<String>,
}

fn printed_by(folder: &Path, program: &str, arguments: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new(program);
    command.args(arguments).current_dir(folder);
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    let output = command.output().with_context(|| format!("running {program} {arguments:?}"))?;
    ensure!(
        output.status.success(),
        "{program} {} failed: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

pub fn paths_changed_since(repository: &Path, base: &str) -> Result<ChangedPaths> {
    let merge_base =
        String::from_utf8(printed_by(repository, "git", &["merge-base", base, "HEAD"])?)?.trim().to_owned();
    let listing = ["diff", "--name-only", "--no-renames", "--no-ext-diff", "-z", merge_base.as_str()];
    let committed = [&listing[..], &["HEAD"]].concat();
    let untracked = ["ls-files", "--others", "--exclude-standard", "-z"];
    let mut paths = BTreeSet::new();
    for arguments in [&committed[..], &listing[..], &untracked[..]] {
        let printed = String::from_utf8(printed_by(repository, "git", arguments)?).context("a path is not UTF-8")?;
        paths.extend(printed.split('\0').filter(|path| !path.is_empty()).map(str::to_owned));
    }
    ensure!(!paths.is_empty(), "nothing differs from {base}, so there is no change to check");
    Ok(ChangedPaths { merge_base, paths })
}

pub fn require_every_commit_of(repository: &Path, base: &str) -> Result<()> {
    let commit = |arguments: &[&str]| printed_by(repository, "git", arguments);
    ensure!(
        commit(&["merge-base", base, "HEAD"])? == commit(&["rev-parse", &format!("{base}^{{commit}}")])?,
        "{base} has commits this branch lacks; rebase onto {base}, so that what is checked is what lands"
    );
    Ok(())
}

pub fn commit_without_other_files(repository: &Path) -> Result<String> {
    let listed = |arguments: &[&str]| anyhow::Ok(String::from_utf8(printed_by(repository, "git", arguments)?)?);
    let ignored = listed(&["ls-files", "--others", "--ignored", "--exclude-standard", "--directory"])?;
    let mut uncommitted = listed(&["status", "--porcelain", "--untracked-files=all"])?;
    let is_beside_the_sources = |path: &&str| path.trim_end_matches('/').contains('/') && !path.ends_with(".DS_Store");
    uncommitted.extend(ignored.lines().filter(is_beside_the_sources).map(|path| format!("{path}\n")));
    ensure!(
        uncommitted.is_empty(),
        "these files are not committed, so a push would leave them out of what was checked:\n{uncommitted}"
    );
    listed(&["rev-parse", "HEAD"])
}

struct OutsideRead {
    path: String,
    reader: String,
}

impl OutsideRead {
    fn covers(&self, changed_path: &str, is_documentation: bool) -> bool {
        is_within(changed_path, &self.path)
            && (!is_documentation || self.path.contains('/') && self.reader != AGENT_INSTRUCTIONS_TEST)
    }
}

struct Package {
    name: String,
    folder: String,
    dependencies: BTreeSet<String>,
    outside_reads: Vec<OutsideRead>,
}

pub struct Workspace {
    packages: Vec<Package>,
}

pub struct CheckChoice {
    changed_paths: BTreeMap<String, Vec<String>>,
    pub chosen: Vec<(RepositoryCheck, String)>,
    pub skipped: Vec<RepositoryCheck>,
}

fn is_within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn path_inside_the_repository(from_folder: &str, written_path: &str) -> Option<String> {
    let mut parts: Vec<&str> = from_folder.split('/').filter(|part| !part.is_empty()).collect();
    for component in Path::new(written_path).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_str()?),
            Component::ParentDir => {
                parts.pop()?;
            }
            Component::CurDir | Component::RootDir => {}
            Component::Prefix(_) => return None,
        }
    }
    Some(parts.join("/"))
}

fn fixed_part(written_path: &str) -> &str {
    match written_path.find('{') {
        Some(placeholder) => written_path[..placeholder].rsplit_once('/').map_or("", |(folder, _)| folder),
        None => written_path,
    }
}

struct WrittenString<'a> {
    contents: &'a str,
    code_before: &'a str,
}

impl WrittenString<'_> {
    fn follows(&self, openings: &[&str]) -> bool {
        openings.iter().any(|opening| self.code_before.ends_with(opening))
    }

    fn may_leave_its_folder(&self) -> bool {
        match self.contents {
            ".." => self.follows(&["join(", "push(", "new(", "from("]),
            contents => contents.contains("..") && !contents.contains('"'),
        }
    }

    fn is_embedded(&self) -> bool {
        self.follows(&["include_str!(", "include_bytes!(", "include!(", "#[path =", "concat!("])
    }

    fn is_opened_at_run_time(&self) -> bool {
        !self.is_embedded() || self.follows(&["concat!("])
    }
}

fn written_strings(source_code: &str) -> (Vec<WrittenString<'_>>, bool) {
    let mut strings = Vec::new();
    let mut names_the_repository = false;
    let mut climbs_from_its_folder = false;
    let mut token_start = 0;
    for token in tokenize(source_code, FrontmatterAllowed::No) {
        let token_end = token_start + token.len as usize;
        let written = &source_code[token_start..token_end];
        match token.kind {
            TokenKind::Ident => {
                names_the_repository |= written == "workspace_root";
                climbs_from_its_folder |= written == "parent";
            }
            TokenKind::Literal { kind: LiteralKind::Str { .. } | LiteralKind::RawStr { .. }, .. } => {
                if let (Some(opening), Some(closing)) = (written.find('"'), written.rfind('"')) {
                    let contents = fixed_part(&written[(opening + 1).min(closing)..closing]);
                    strings.push(WrittenString { contents, code_before: source_code[..token_start].trim_end() });
                }
            }
            _ => {}
        }
        token_start = token_end;
    }
    let starts_at_its_folder = strings.iter().any(|string| string.contents == "CARGO_MANIFEST_DIR");
    (strings, names_the_repository || climbs_from_its_folder && starts_at_its_folder)
}

pub fn paths_named_outside(package_folder: &str, source_path: &str, source_code: &str) -> BTreeSet<String> {
    let source_folder = source_path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let (strings, mut names_the_repository) = written_strings(source_code);
    let mut named_paths = BTreeSet::new();
    for string in strings.iter().filter(|string| string.may_leave_its_folder()) {
        let starting_folders =
            [string.is_embedded().then_some(source_folder), string.is_opened_at_run_time().then_some(package_folder)];
        for folder in starting_folders.into_iter().flatten() {
            match path_inside_the_repository(folder, string.contents) {
                Some(path) if !path.is_empty() => drop(named_paths.insert(path)),
                _ => names_the_repository = true,
            }
        }
    }
    if names_the_repository {
        named_paths.extend(strings.iter().filter_map(|string| path_inside_the_repository("", string.contents)));
    }
    named_paths.retain(|path| !path.is_empty() && !is_within(path, package_folder));
    named_paths
}

fn outside_reads(root: &Path, package_folder: &str) -> Result<Vec<OutsideRead>> {
    let mut reads = Vec::new();
    for entry in WalkDir::new(root.join(package_folder)).sort_by_file_name() {
        let entry = entry?;
        if !entry.file_type().is_file() || entry.path().extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let source_path = entry.path().strip_prefix(root)?.to_str().context("a source path is not UTF-8")?;
        let source_code = std::fs::read_to_string(entry.path())?;
        for path in paths_named_outside(package_folder, source_path, &source_code) {
            reads.push(OutsideRead { path, reader: source_path.to_owned() });
        }
    }
    Ok(reads)
}

fn is_documentation(path: &str, packages: &[Package]) -> bool {
    path == "LICENSE"
        || path.ends_with(".md")
            && (!path.contains('/')
                || is_within(path, "docs")
                || packages.iter().any(|package| path == format!("{}/AGENTS.md", package.folder)))
}

pub fn workspace_metadata(root: &Path) -> Result<Value> {
    let metadata = printed_by(root, "cargo", &["metadata", "--no-deps", "--format-version", "1"])?;
    serde_json::from_slice(&metadata).context("reading what cargo metadata printed")
}

impl Workspace {
    pub fn of_this_repository() -> Result<Self> {
        Self::read(&crate::workspace_root())
    }

    pub fn read(root: &Path) -> Result<Self> {
        let metadata = workspace_metadata(root)?;
        let workspace_folder = metadata["workspace_root"].as_str().context("cargo names no workspace folder")?;
        let folder_of = |path: &Value| -> Option<String> {
            let folder = Path::new(path.as_str()?).strip_prefix(workspace_folder).ok()?;
            Some(folder.to_str()?.to_owned())
        };
        let mut packages = Vec::new();
        for package in metadata["packages"].as_array().context("cargo lists no packages")? {
            let manifest = folder_of(&package["manifest_path"]).context("a package lies outside the workspace")?;
            let folder = manifest.strip_suffix("/Cargo.toml").context("a package has no folder of its own")?;
            packages.push(Package {
                name: package["name"].as_str().context("a package has no name")?.to_owned(),
                folder: folder.to_owned(),
                dependencies: package["dependencies"]
                    .as_array()
                    .context("a package lists no dependencies")?
                    .iter()
                    .filter(|dependency| folder_of(&dependency["path"]).is_some())
                    .filter_map(|dependency| dependency["name"].as_str().map(str::to_owned))
                    .collect(),
                outside_reads: outside_reads(root, folder)?,
            });
        }
        packages.sort_by(|first, second| first.name.cmp(&second.name));
        Ok(Self { packages })
    }

    pub fn every_check(&self) -> Vec<RepositoryCheck> {
        repository_checks(self.packages.iter().map(|package| package.name.as_str()))
    }

    fn affect_with_dependents(&self, package_name: &str, reason: &str, affected: &mut BTreeMap<String, String>) {
        if affected.contains_key(package_name) {
            return;
        }
        affected.insert(package_name.to_owned(), reason.to_owned());
        for dependent in self.packages.iter().filter(|package| package.dependencies.contains(package_name)) {
            self.affect_with_dependents(&dependent.name, &format!("depends on {package_name}"), affected);
        }
    }

    pub fn checks_for(&self, changed_paths: &BTreeSet<String>) -> CheckChoice {
        let mut paths_by_area: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut unclassified = Vec::new();
        let mut affected_by_code = BTreeMap::new();
        let mut only_tests_read = BTreeMap::new();
        let mut has_data = false;
        for path in changed_paths {
            let owner = self.packages.iter().find(|package| is_within(path, &package.folder));
            let area = if is_documentation(path, &self.packages) {
                paths_by_area.entry("documentation".to_owned()).or_default().push(path.clone());
                continue;
            } else if let Some(owner) = owner.filter(|owner| *path != format!("{}/Cargo.toml", owner.folder)) {
                owner.name.clone()
            } else if is_within(path, DATA_FOLDER) {
                has_data = true;
                "the data files".to_owned()
            } else {
                unclassified.push(path.clone());
                "neither a crate's code, the data files nor documentation".to_owned()
            };
            paths_by_area.entry(area).or_default().push(path.clone());
            if let Some(owner) = owner {
                self.affect_with_dependents(&owner.name, "changed", &mut affected_by_code);
            }
        }
        let mut affected = affected_by_code.clone();
        for package in &self.packages {
            for read in &package.outside_reads {
                let Some(path) =
                    changed_paths.iter().find(|path| read.covers(path, is_documentation(path, &self.packages)))
                else {
                    continue;
                };
                let reason = format!("{} reads {path}", read.reader);
                if is_within(&read.reader, &format!("{}/tests", package.folder)) {
                    only_tests_read.entry(package.name.clone()).or_insert(reason);
                } else {
                    self.affect_with_dependents(&package.name, &reason, &mut affected);
                }
            }
        }
        for (package, reason) in only_tests_read {
            affected.entry(package).or_insert(reason);
        }
        let has_code_or_data = !affected_by_code.is_empty() || has_data;
        let reason_to_run = |check: &RepositoryCheck| -> Option<String> {
            if let Some(path) = unclassified.first() {
                return Some(format!("{path} is not classified, so everything runs"));
            }
            match &check.runs_for {
                RunsFor::CodeOrData => has_code_or_data.then(|| "code or data changed".to_owned()),
                RunsFor::AnyChange => Some("always".to_owned()),
                RunsFor::Tests(package) => affected.get(package).map(|reason| format!("{package}: {reason}")),
                RunsFor::CodeOf(package) => affected.get(*package).map(|reason| format!("{package}: {reason}")),
                RunsFor::BuiltData if has_data => Some("the data files changed".to_owned()),
                RunsFor::BuiltData => affected_by_code.get(PROGRAM_BEHIND_THE_DATA_CHECKS).map(|reason| {
                    format!("the data checks run together, and {PROGRAM_BEHIND_THE_DATA_CHECKS} {reason}")
                }),
            }
        };
        let mut chosen = Vec::new();
        let mut skipped = Vec::new();
        for check in self.every_check() {
            match reason_to_run(&check) {
                Some(reason) => chosen.push((check, reason)),
                None => skipped.push(check),
            }
        }
        CheckChoice { changed_paths: paths_by_area, chosen, skipped }
    }
}

impl CheckChoice {
    pub fn chosen_checks(&self) -> Vec<&RepositoryCheck> {
        self.chosen.iter().map(|(check, _)| check).collect()
    }
}

impl fmt::Display for CheckChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "Changed:")?;
        for (area, paths) in &self.changed_paths {
            let listed_count = if formatter.alternate() { paths.len() } else { 3 };
            let more = paths.len().saturating_sub(listed_count);
            let listed = paths.iter().take(listed_count).cloned().collect::<Vec<_>>().join(", ");
            let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
            writeln!(formatter, "  {area}: {listed}{rest}")?;
        }
        writeln!(formatter, "Runs:")?;
        for (check, reason) in &self.chosen {
            writeln!(formatter, "  {} ({reason})", check.name)?;
        }
        if !self.skipped.is_empty() {
            let skipped = self.skipped.iter().map(|check| check.name.as_str()).collect::<Vec<_>>();
            writeln!(formatter, "Skips, because nothing they depend on or read changed: {}", skipped.join(", "))?;
        }
        for (place, checks) in [("CI", LEFT_TO_CI), ("the dataset build", LEFT_TO_THE_DATASET_BUILD)] {
            for (check, reason) in checks {
                writeln!(formatter, "Left to {place}: {check} ({reason})")?;
            }
        }
        Ok(())
    }
}
