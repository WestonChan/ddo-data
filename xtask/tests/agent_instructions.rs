use std::collections::BTreeSet;
use std::fs;
use std::process::Command;

const ROOT_LISTING_BOTH_FILES: &str = "# ddo-data\n\
- [`data/AGENTS.md`](data/AGENTS.md) — the data files.\n\
- [`crates/ddo-api/AGENTS.md`](crates/ddo-api/AGENTS.md) — the API.";
const REPO_WITH_BOTH_FILES: &[&str] = &["AGENTS.md", "data/AGENTS.md", "crates/ddo-api/AGENTS.md"];

fn is_named(file_name: &str, path: &str) -> bool {
    path == file_name || path.strip_suffix(file_name).is_some_and(|prefix| prefix.ends_with('/'))
}

fn agent_instruction_problems(repo_paths: &[&str], root_instructions: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let existing_paths: BTreeSet<_> = repo_paths.iter().copied().collect();
    if !existing_paths.contains("AGENTS.md") {
        problems.push("AGENTS.md is missing at the repo root".to_owned());
    }
    for path in repo_paths.iter().filter(|path| is_named("CLAUDE.md", path)) {
        problems.push(format!("{path} exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md"));
    }
    let mut linked_paths = BTreeSet::new();
    let mut remaining = root_instructions;
    while let Some((_, after_opening)) = remaining.split_once("](") {
        remaining = after_opening;
        let Some(end) = remaining.find(|character: char| character == ')' || character.is_whitespace()) else {
            continue;
        };
        let target = &remaining[..end];
        if !target.is_empty() && remaining[end..].starts_with(')') {
            if is_named("AGENTS.md", target) {
                linked_paths.insert(target);
            }
            remaining = &remaining[end + 1..];
        }
    }
    for path in repo_paths.iter().filter(|path| **path != "AGENTS.md" && is_named("AGENTS.md", path)) {
        if !linked_paths.contains(path) {
            problems.push(format!("{path} is not linked from the root AGENTS.md"));
        }
    }
    for path in linked_paths.difference(&existing_paths) {
        problems.push(format!("the root AGENTS.md links {path}, which does not exist"));
    }
    problems
}

#[test]
fn accepts_a_root_file_that_links_every_nested_agent_file() {
    assert!(agent_instruction_problems(REPO_WITH_BOTH_FILES, ROOT_LISTING_BOTH_FILES).is_empty());
}

#[test]
fn reports_a_root_claude_file() {
    let paths = [REPO_WITH_BOTH_FILES, &["CLAUDE.md"]].concat();
    assert_eq!(
        agent_instruction_problems(&paths, ROOT_LISTING_BOTH_FILES),
        ["CLAUDE.md exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md"]
    );
}

#[test]
fn reports_a_nested_claude_file() {
    let paths = [REPO_WITH_BOTH_FILES, &["xtask/CLAUDE.md"]].concat();
    assert_eq!(
        agent_instruction_problems(&paths, ROOT_LISTING_BOTH_FILES),
        ["xtask/CLAUDE.md exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md"]
    );
}

#[test]
fn reports_an_unlinked_nested_agent_file() {
    let paths = [REPO_WITH_BOTH_FILES, &["docs/AGENTS.md"]].concat();
    assert_eq!(
        agent_instruction_problems(&paths, ROOT_LISTING_BOTH_FILES),
        ["docs/AGENTS.md is not linked from the root AGENTS.md"]
    );
}

#[test]
fn reports_a_nested_agent_file_named_only_in_prose() {
    let paths = [REPO_WITH_BOTH_FILES, &["docs/AGENTS.md"]].concat();
    let instructions = format!("{ROOT_LISTING_BOTH_FILES}\nSee docs/AGENTS.md.");
    assert_eq!(
        agent_instruction_problems(&paths, &instructions),
        ["docs/AGENTS.md is not linked from the root AGENTS.md"]
    );
}

#[test]
fn reports_a_link_to_a_missing_agent_file() {
    assert_eq!(
        agent_instruction_problems(&["AGENTS.md", "data/AGENTS.md"], ROOT_LISTING_BOTH_FILES),
        ["the root AGENTS.md links crates/ddo-api/AGENTS.md, which does not exist"]
    );
}

#[test]
fn reports_a_missing_root_agent_file() {
    assert_eq!(
        agent_instruction_problems(&REPO_WITH_BOTH_FILES[1..], ROOT_LISTING_BOTH_FILES),
        ["AGENTS.md is missing at the repo root"]
    );
    assert_eq!(agent_instruction_problems(&[], ""), ["AGENTS.md is missing at the repo root"]);
}

#[test]
fn ignores_incomplete_links_and_other_file_names() {
    let paths = ["AGENTS.md", "data/AGENTS.md", "CLAUDE.local.md", "docs/OTHER_AGENTS.md", "docs/OTHER_CLAUDE.md"];
    let instructions = "[empty]() [space]( data/AGENTS.md) [title](data/AGENTS.md \"title\")\n\
        [unicode space](data/AGENTS.md\u{a0}) [other](docs/OTHER_AGENTS.md) [incomplete](data/AGENTS.md";
    assert_eq!(
        agent_instruction_problems(&paths, instructions),
        ["data/AGENTS.md is not linked from the root AGENTS.md"]
    );
    assert!(agent_instruction_problems(
        &paths,
        &format!("{instructions}\n[valid](data/AGENTS.md) [duplicate](data/AGENTS.md) [root](AGENTS.md)")
    )
    .is_empty());
}

#[test]
fn repository_agent_files_are_linked_and_have_no_claude_files() {
    let root = xtask::workspace_root();
    let listing = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard", "--deduplicate"])
        .current_dir(&root)
        .output()
        .expect("git ls-files must run to check agent instructions");
    assert!(listing.status.success(), "git ls-files failed: {}", String::from_utf8_lossy(&listing.stderr));
    let paths = String::from_utf8(listing.stdout).unwrap();
    let instructions = fs::read_to_string(root.join("AGENTS.md")).expect("read the root AGENTS.md");
    let problems =
        agent_instruction_problems(&paths.lines().filter(|path| !path.is_empty()).collect::<Vec<_>>(), &instructions);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
