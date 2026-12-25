use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fmt::Write;

pub const ISSUE_BODY_LIMIT: usize = 60_000;

const MAETRIM_REPOSITORY: &str = "https://github.com/Maetrim/DDOBuilderV2";
const IMPORT_STEPS: &str = "https://github.com/WestonChan/ddo-data/blob/main/docs/update-from-maetrim.md";
const DATA_FOLDER: &str = "Output/DataFiles/";
const NOTICE_AUTHOR: &str = "github-actions[bot]";
const NOTICE_MARKER: &str = "<!-- maetrim-notice ";

pub struct PublishedFiles<'a> {
    pub imported_commit: &'a str,
    pub published_commit: &'a str,
    pub published_on: &'a str,
    pub build_info: &'a [u8],
    pub changed_file_listing: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum NoticeAction {
    NothingNew,
    AlreadyReported { issue: u64 },
    Open { title: String, body: String },
    Revise { issue: u64, title: String, body: String },
}

impl NoticeAction {
    pub fn to_json(&self) -> Value {
        match self {
            Self::NothingNew => json!({ "action": "nothing-new" }),
            Self::AlreadyReported { issue } => json!({ "action": "already-reported", "issue": issue }),
            Self::Open { title, body } => json!({ "action": "open", "content": { "title": title, "body": body } }),
            Self::Revise { issue, title, body } => {
                json!({ "action": "revise", "issue": issue, "content": { "title": title, "body": body } })
            }
        }
    }
}

#[derive(Clone, Copy)]
enum FileChange {
    Added,
    Changed,
    Removed,
}

struct ChangedFile<'a> {
    change: FileChange,
    path: &'a str,
}

#[derive(Default)]
struct ChangeCounts {
    added: usize,
    changed: usize,
    removed: usize,
}

impl ChangeCounts {
    fn count(&mut self, change: FileChange) {
        match change {
            FileChange::Added => self.added += 1,
            FileChange::Changed => self.changed += 1,
            FileChange::Removed => self.removed += 1,
        }
    }
}

struct WrittenNotice<'a> {
    issue: u64,
    is_open: bool,
    body: &'a str,
}

pub fn notice_action(files: &PublishedFiles, issues: &Value) -> Result<NoticeAction> {
    for commit in [files.imported_commit, files.published_commit] {
        ensure!(is_commit_sha(commit), "{commit:?} is not a full commit sha");
    }
    let changed_files = changed_files(files.changed_file_listing)?;
    if changed_files.is_empty() {
        return Ok(NoticeAction::NothingNew);
    }
    let marker = notice_marker(files);
    let notices = written_notices(issues)?;
    if let Some(notice) = notices.iter().find(|notice| notice.body.contains(&marker)) {
        return Ok(NoticeAction::AlreadyReported { issue: notice.issue });
    }
    let build = build_number(files.build_info);
    let title = notice_title(files, build.as_deref());
    let body = notice_body(files, build.as_deref(), &changed_files, &marker);
    Ok(match notices.iter().find(|notice| notice.is_open) {
        Some(notice) => NoticeAction::Revise { issue: notice.issue, title, body },
        None => NoticeAction::Open { title, body },
    })
}

fn is_commit_sha(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn notice_marker(files: &PublishedFiles) -> String {
    format!("{NOTICE_MARKER}imported={} published={} -->", files.imported_commit, files.published_commit)
}

fn changed_files(listing: &str) -> Result<Vec<ChangedFile<'_>>> {
    listing
        .lines()
        .map(|line| {
            let (status, path) = line.split_once('\t').with_context(|| format!("no status in {line:?}"))?;
            let change = match status {
                "A" => FileChange::Added,
                "M" | "T" => FileChange::Changed,
                "D" => FileChange::Removed,
                _ => bail!("unknown status in {line:?}"),
            };
            let path = path.strip_prefix(DATA_FOLDER).with_context(|| format!("{path:?} is not a data file"))?;
            Ok(ChangedFile { change, path })
        })
        .collect()
}

fn written_notices(issues: &Value) -> Result<Vec<WrittenNotice<'_>>> {
    let mut notices = Vec::new();
    for page in issues.as_array().context("the issue listing is not a list of pages")? {
        for issue in page.as_array().context("a page of the issue listing is not a list")? {
            let body = issue["body"].as_str().unwrap_or_default();
            let is_notice = issue["user"]["login"] == NOTICE_AUTHOR
                && issue.get("pull_request").is_none()
                && body.contains(NOTICE_MARKER);
            if is_notice {
                notices.push(WrittenNotice {
                    issue: issue["number"].as_u64().context("an issue has no number")?,
                    is_open: issue["state"] == "open",
                    body,
                });
            }
        }
    }
    Ok(notices)
}

fn build_number(build_info: &[u8]) -> Option<String> {
    let build_info = String::from_utf8_lossy(build_info);
    let parts = ["MAJOR", "MINOR", "MODIF", "BUILD"].map(|part| {
        let name = format!("BUILDINFO_VERSION_{part}");
        build_info.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            let is_definition = words.next() == Some("#define") && words.next() == Some(&name);
            is_definition.then(|| words.next()?.parse::<u32>().ok()).flatten()
        })
    });
    let parts = parts.into_iter().collect::<Option<Vec<_>>>()?;
    Some(parts.iter().map(u32::to_string).collect::<Vec<_>>().join("."))
}

fn notice_title(files: &PublishedFiles, build: Option<&str>) -> String {
    let build = build.map(|build| format!(": build {build}")).unwrap_or_default();
    format!("Maetrim published new data files{build} ({})", &files.published_commit[..8])
}

fn notice_body(files: &PublishedFiles, build: Option<&str>, changed_files: &[ChangedFile], marker: &str) -> String {
    let PublishedFiles { imported_commit, published_commit, published_on, .. } = files;
    let build = build.map(|build| format!(", build {build}")).unwrap_or_default();
    let mut totals = ChangeCounts::default();
    let mut counts_by_folder = BTreeMap::<&str, ChangeCounts>::new();
    for file in changed_files {
        totals.count(file.change);
        let folder = file.path.find('/').map_or("(no folder)", |end| &file.path[..=end]);
        counts_by_folder.entry(folder).or_default().count(file.change);
    }
    let folder_width = counts_by_folder.keys().map(|folder| folder.chars().count()).max().unwrap_or_default();
    let folder_lines = counts_by_folder
        .iter()
        .map(|(folder, counts)| {
            let ChangeCounts { added, changed, removed } = counts;
            format!("{folder:folder_width$} {added:>6} added {changed:>6} changed {removed:>6} removed\n")
        })
        .collect::<String>();
    let mut body = format!(
        "Maetrim's data files differ from the ones ours were last merged with. Nothing was imported.\n\n\
         - Published: {MAETRIM_REPOSITORY}/commit/{published_commit} ({published_on}{build})\n\
         - Imported so far: {MAETRIM_REPOSITORY}/commit/{imported_commit}\n\
         - His changes: {MAETRIM_REPOSITORY}/compare/{imported_commit}...{published_commit} \
         (GitHub shows the first 300 files)\n\n\
         To bring them in, follow [Updating from Maetrim's DDOBuilderV2]({IMPORT_STEPS}). When he publishes again \
         while this issue is open, the check rewrites its title and text, so put notes in a comment.\n\n\
         {} data files changed: {} added, {} changed, {} removed.\n\n\
         ```text\n{folder_lines}```\n\n",
        changed_files.len(),
        totals.added,
        totals.changed,
        totals.removed,
    );
    body.push_str(&named_files(changed_files, ISSUE_BODY_LIMIT.saturating_sub(body.len() + marker.len() + 1)));
    writeln!(body, "{marker}").expect("write to a string");
    body
}

fn named_files(changed_files: &[ChangedFile], byte_limit: usize) -> String {
    const HEADING: &str = "The files that are not images (A added, M changed, D removed):\n\n```text\n";
    const CLOSING: &str = "```\n\n";
    const LEFT_OUT_LINE_ROOM: usize = 40;
    let file_lines = changed_files
        .iter()
        .filter(|file| !file.path.to_ascii_lowercase().ends_with(".png"))
        .map(|file| {
            let status = match file.change {
                FileChange::Added => 'A',
                FileChange::Changed => 'M',
                FileChange::Removed => 'D',
            };
            format!("{status} {}\n", file.path)
        })
        .collect::<Vec<_>>();
    if file_lines.is_empty() {
        return "Only images changed.\n\n".to_owned();
    }
    let line_limit = byte_limit.saturating_sub(HEADING.len() + CLOSING.len() + LEFT_OUT_LINE_ROOM);
    let mut listed = String::new();
    let mut listed_count = 0;
    for line in &file_lines {
        if listed.len() + line.len() > line_limit {
            break;
        }
        listed.push_str(line);
        listed_count += 1;
    }
    if listed_count < file_lines.len() {
        writeln!(listed, "and {} more", file_lines.len() - listed_count).expect("write to a string");
    }
    format!("{HEADING}{listed}{CLOSING}")
}
