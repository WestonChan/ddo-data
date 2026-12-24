use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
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

fn invoke_git(repository_folder: &Path, arguments: &[&str]) -> Vec<u8> {
    let mut command = Command::new("git");
    command.args(arguments).current_dir(repository_folder);
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    let output = command.output().expect("git must run to check agent instructions");
    assert!(output.status.success(), "git {arguments:?} failed: {}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

fn listed_paths(repository_folder: &Path, selection: &[&str]) -> String {
    let arguments = [&["ls-files", "-z", "--exclude-standard"], selection].concat();
    String::from_utf8(invoke_git(repository_folder, &arguments)).unwrap()
}

fn ignored_claude_paths(repository_folder: &Path) -> String {
    listed_paths(repository_folder, &["--others", "--ignored", "--", ":(glob)**/CLAUDE.md", ":(exclude)target"])
}

fn repository_agent_instruction_problems(repository_folder: &Path) -> Vec<String> {
    let unignored_paths = listed_paths(repository_folder, &["--cached", "--others", "--deduplicate"]);
    let ignored_claude_paths = ignored_claude_paths(repository_folder);
    let instructions = fs::read_to_string(repository_folder.join("AGENTS.md")).expect("read the root AGENTS.md");
    let repo_paths = unignored_paths
        .split('\0')
        .chain(ignored_claude_paths.split('\0'))
        .filter(|path| !path.is_empty())
        .filter(|path| fs::symlink_metadata(repository_folder.join(path)).is_ok())
        .collect::<Vec<_>>();
    agent_instruction_problems(&repo_paths, &instructions)
}

fn create_repository(files: &[(&str, &str)]) -> tempfile::TempDir {
    let repository = tempfile::tempdir().unwrap();
    for (path, contents) in files {
        let absolute_path = repository.path().join(path);
        fs::create_dir_all(absolute_path.parent().unwrap()).unwrap();
        fs::write(absolute_path, contents).unwrap();
    }
    invoke_git(repository.path(), &["init", "-q", "--template="]);
    invoke_git(repository.path(), &["-c", "core.excludesFile=/dev/null", "add", "."]);
    repository
}

#[test]
fn accepts_a_repository_whose_nested_agents_md_is_linked() {
    let repository =
        create_repository(&[("AGENTS.md", "[docs](docs/AGENTS.md)"), ("docs/AGENTS.md", "Documentation instructions")]);
    assert_eq!(repository_agent_instruction_problems(repository.path()), Vec::<String>::new());
}

#[test]
fn reports_a_linked_agents_md_deleted_without_staging() {
    let repository =
        create_repository(&[("AGENTS.md", "[docs](docs/AGENTS.md)"), ("docs/AGENTS.md", "Documentation instructions")]);
    fs::remove_file(repository.path().join("docs/AGENTS.md")).unwrap();
    assert_eq!(
        repository_agent_instruction_problems(repository.path()),
        ["the root AGENTS.md links docs/AGENTS.md, which does not exist"]
    );
}

#[test]
fn ignores_a_tracked_claude_md_deleted_without_staging() {
    let repository =
        create_repository(&[("AGENTS.md", "Root instructions"), ("docs/CLAUDE.md", "Documentation instructions")]);
    fs::remove_file(repository.path().join("docs/CLAUDE.md")).unwrap();
    assert_eq!(repository_agent_instruction_problems(repository.path()), Vec::<String>::new());
}

#[test]
fn reports_claude_md_under_a_non_ascii_folder_with_its_plain_path() {
    let claude_path = "docs/caf\u{e9}/CLAUDE.md";
    let repository =
        create_repository(&[("AGENTS.md", "Root instructions"), (claude_path, "Documentation instructions")]);
    assert_eq!(
        repository_agent_instruction_problems(repository.path()),
        [format!("{claude_path} exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md")]
    );
}

#[test]
fn reports_a_linked_agents_md_whose_folder_was_replaced_by_a_file() {
    let repository =
        create_repository(&[("AGENTS.md", "[docs](docs/AGENTS.md)"), ("docs/AGENTS.md", "Documentation instructions")]);
    fs::remove_dir_all(repository.path().join("docs")).unwrap();
    fs::write(repository.path().join("docs"), "A file replaced the folder").unwrap();
    assert_eq!(
        repository_agent_instruction_problems(repository.path()),
        ["the root AGENTS.md links docs/AGENTS.md, which does not exist"]
    );
}

#[test]
fn reports_a_dangling_claude_md_symlink() {
    let repository =
        create_repository(&[("AGENTS.md", "Root instructions"), ("docs/CLAUDE.md", "Documentation instructions")]);
    let claude_path = repository.path().join("docs/CLAUDE.md");
    fs::remove_file(&claude_path).unwrap();
    symlink("missing.md", claude_path).unwrap();
    invoke_git(repository.path(), &["-c", "core.excludesFile=/dev/null", "add", "."]);
    assert_eq!(
        repository_agent_instruction_problems(repository.path()),
        ["docs/CLAUDE.md exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md"]
    );
}

#[test]
fn reports_an_ignored_claude_md() {
    for (ignore_pattern, claude_path) in [
        ("/CLAUDE.md", "CLAUDE.md"),
        ("CLAUDE.md", "docs/CLAUDE.md"),
        (".claude/", ".claude/CLAUDE.md"),
        ("CLAUDE.md", "crates/ddo-etl/src/target/CLAUDE.md"),
    ] {
        let repository = create_repository(&[
            (".gitignore", ignore_pattern),
            ("AGENTS.md", "Root instructions"),
            (claude_path, "Ignored instructions"),
        ]);
        assert_eq!(
            repository_agent_instruction_problems(repository.path()),
            [format!("{claude_path} exists; with a CLAUDE.md present, Claude Code stops reading AGENTS.md")]
        );
    }
}

#[test]
fn accepts_a_claude_md_in_the_ignored_target_folder() {
    let repository = create_repository(&[
        (".gitignore", "/target"),
        ("AGENTS.md", "Root instructions"),
        ("target/package/CLAUDE.md", "Instructions of a dependency"),
    ]);
    assert_eq!(repository_agent_instruction_problems(repository.path()), Vec::<String>::new());
}

#[test]
fn repository_agent_files_are_linked_and_have_no_claude_files() {
    let problems = repository_agent_instruction_problems(&xtask::workspace_root());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
