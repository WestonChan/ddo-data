use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use tempfile::TempDir;
use xtask::changed_checks::{
    commit_without_other_files, paths_changed_since, paths_named_outside, require_every_commit_of, CheckChoice,
    Workspace,
};
use xtask::repository_checks::runnable_checks;

const EVERY_PACKAGE: [&str; 5] = ["ddo-api", "ddo-browser", "ddo-etl", "ddo-model", "xtask"];
const DATA_CHECKS: [&str; 10] = [
    "find",
    "icons",
    "database",
    "integrity",
    "trimmed-database",
    "api",
    "wiki-tooltips",
    "fixture-database",
    "fixture-integrity",
    "round-trip",
];

fn git(repository: &Path, arguments: &[&str]) {
    let mut command = Command::new("git");
    command.args(["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"]);
    command.args(arguments).current_dir(repository);
    for (name, _) in std::env::vars_os().filter(|(name, _)| name.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(name);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
}

fn write(repository: &Path, path: &str, contents: &str) {
    let path = repository.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn repository_with(paths: &[&str]) -> TempDir {
    let repository = tempfile::tempdir().unwrap();
    git(repository.path(), &["init", "-q", "--template=", "-b", "main"]);
    for path in paths {
        write(repository.path(), path, &format!("the first contents of {path}\n"));
    }
    git(repository.path(), &["add", "."]);
    git(repository.path(), &["commit", "-q", "-m", "Start"]);
    git(repository.path(), &["checkout", "-q", "-b", "change"]);
    repository
}

fn choice_after_editing(edited_paths: &[&str]) -> CheckChoice {
    let repository = repository_with(edited_paths);
    for path in edited_paths {
        write(repository.path(), path, "edited\n");
    }
    git(repository.path(), &["commit", "-q", "-a", "-m", "Edit"]);
    let changes = paths_changed_since(repository.path(), "main").unwrap();
    assert_eq!(changes.paths, edited_paths.iter().map(|path| (*path).to_owned()).collect::<BTreeSet<_>>());
    Workspace::of_this_repository().unwrap().checks_for(&changes.paths)
}

fn chosen_names(choice: &CheckChoice) -> BTreeSet<String> {
    choice.chosen.iter().map(|(check, _)| check.name.clone()).collect()
}

fn names(tested_packages: &[&str], more_checks: &[&str]) -> BTreeSet<String> {
    let general_checks = ["repository-rules", "format", "lint"];
    let tests = tested_packages.iter().map(|package| format!("tests-{package}"));
    general_checks.iter().chain(more_checks).map(|name| (*name).to_owned()).chain(tests).collect()
}

#[test]
fn a_change_to_one_crate_nobody_uses_tests_only_that_crate() {
    let choice = choice_after_editing(&["crates/ddo-browser/src/lib.rs"]);
    assert_eq!(chosen_names(&choice), names(&["ddo-browser"], &["browser-scripts"]), "{choice}");
}

#[test]
fn a_change_to_the_api_tests_the_crates_that_use_it_and_checks_the_served_data() {
    let choice = choice_after_editing(&["crates/ddo-api/src/lib.rs"]);
    let mut more_checks = DATA_CHECKS.to_vec();
    more_checks.push("browser-scripts");
    assert_eq!(chosen_names(&choice), names(&["ddo-api", "ddo-browser", "ddo-etl", "xtask"], &more_checks), "{choice}");
}

#[test]
fn a_change_to_shared_code_tests_every_crate_that_depends_on_it() {
    let choice = choice_after_editing(&["crates/ddo-model/src/schema.rs"]);
    let mut more_checks = DATA_CHECKS.to_vec();
    more_checks.push("browser-scripts");
    assert_eq!(chosen_names(&choice), names(&EVERY_PACKAGE, &more_checks), "{choice}");
}

#[test]
fn a_change_to_the_data_runs_the_data_checks_and_every_crate_whose_tests_read_it() {
    let choice = choice_after_editing(&["data/effects/command.toml"]);
    let chosen = chosen_names(&choice);
    for check in DATA_CHECKS.into_iter().chain(["format", "lint", "tests-ddo-etl", "tests-ddo-api", "tests-xtask"]) {
        assert!(chosen.contains(check), "{check} is missing: {choice}");
    }
    assert!(!chosen.contains("tests-ddo-model"), "{choice}");
}

#[test]
fn a_change_to_the_docs_checks_only_the_repositorys_own_rules() {
    for path in ["docs/development.md", "AGENTS.md", "README.md", "LICENSE", "crates/ddo-api/AGENTS.md"] {
        let choice = choice_after_editing(&[path]);
        assert_eq!(chosen_names(&choice), ["repository-rules".to_owned()].into(), "{path}: {choice}");
    }
}

#[test]
fn a_change_nobody_classified_runs_everything() {
    let every_check = Workspace::of_this_repository().unwrap().every_check();
    let every_name = every_check.iter().map(|check| check.name.clone()).collect::<BTreeSet<_>>();
    for path in [
        "Cargo.lock",
        ".cargo/config.toml",
        "fly.toml",
        ".github/workflows/ci.yml",
        "a-new-folder/file.rs",
        "database/a.toml",
    ] {
        let choice = choice_after_editing(&["docs/development.md", path]);
        assert_eq!(chosen_names(&choice), every_name, "{path}: {choice}");
        assert!(choice.to_string().contains(path), "{choice}");
    }
}

#[test]
fn an_agent_file_anywhere_runs_the_test_that_may_refuse_it() {
    for path in ["crates/ddo-browser/CLAUDE.md", "crates/ddo-browser/src/AGENTS.md", "docs/AGENTS.md", "CLAUDE.md"] {
        let choice = choice_after_editing(&[path]);
        assert!(chosen_names(&choice).contains("repository-rules"), "{path}: {choice}");
    }
}

#[test]
fn a_file_one_crate_reads_from_another_tests_both() {
    for (path, readers) in [
        ("xtask/data/source_review.json", &["ddo-etl", "ddo-api", "ddo-browser", "xtask"][..]),
        ("crates/ddo-api/tests/common/mod.rs", &["ddo-etl", "ddo-api", "xtask"]),
        ("crates/ddo-api/tests/fixtures/notes/data/effects/a.toml", &["ddo-etl", "ddo-api"]),
        ("crates/ddo-browser/js/pack.mjs", &["ddo-browser", "xtask"]),
        ("data/icons/items/a.png", &["ddo-etl", "ddo-api", "xtask"]),
    ] {
        let choice = choice_after_editing(&[path]);
        for package in readers {
            assert!(chosen_names(&choice).contains(&format!("tests-{package}")), "{path}, {package}: {choice}");
        }
    }
}

#[test]
fn the_printed_choice_names_every_check_that_runs_and_every_one_that_does_not() {
    let choice = choice_after_editing(&["crates/ddo-browser/src/lib.rs"]);
    let printed = choice.to_string();
    for check in Workspace::of_this_repository().unwrap().every_check() {
        assert!(printed.contains(&check.name), "{} is not named: {printed}", check.name);
    }
    assert!(printed.contains("crates/ddo-browser/src/lib.rs"), "{printed}");
}

#[test]
fn the_full_choice_lists_every_changed_path() {
    let paths = ["a", "b", "c", "d", "e"].map(|name| format!("data/effects/{name}.toml"));
    let choice = choice_after_editing(&paths.each_ref().map(String::as_str));
    assert!(choice.to_string().contains("and 2 more"), "{choice}");
    assert!(paths.iter().all(|path| format!("{choice:#}").contains(path)), "{choice:#}");
}

#[test]
fn only_a_branch_on_top_of_its_base_is_what_lands() {
    let repository = repository_with(&["file", "other"]);
    let root = repository.path();
    write(root, "file", "edited\n");
    git(root, &["commit", "-q", "-a", "-m", "Edit"]);
    require_every_commit_of(root, "main").unwrap();
    git(root, &["checkout", "-q", "main"]);
    write(root, "other", "edited\n");
    git(root, &["commit", "-q", "-a", "-m", "Theirs"]);
    git(root, &["checkout", "-q", "change"]);
    let behind = require_every_commit_of(root, "main").unwrap_err().to_string();
    assert!(behind.contains("rebase onto main"), "{behind}");
}

#[test]
fn a_file_no_commit_holds_is_not_what_a_push_sends() {
    let repository = repository_with(&["crates/one/src/lib.rs"]);
    let root = repository.path();
    write(root, ".gitignore", "*.db\ntarget\n.DS_Store\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "Ignore databases"]);
    write(root, "target/built", "");
    write(root, "ddo.db", "");
    write(root, "crates/.DS_Store", "");
    let first_commit = commit_without_other_files(root).unwrap();
    for path in ["crates/one/tests/new.toml", "crates/one/tests/ignored.db", "crates/one/src/lib.rs"] {
        write(root, path, "forgotten\n");
        let refused = commit_without_other_files(root).unwrap_err().to_string();
        assert!(refused.contains("not committed") && refused.contains(path), "{refused}");
        git(root, &["clean", "-q", "-f", "-x", "crates"]);
        git(root, &["checkout", "-q", "--", "crates"]);
    }
    git(root, &["commit", "-q", "--allow-empty", "-m", "Another"]);
    assert_ne!(commit_without_other_files(root).unwrap(), first_commit);
}

#[test]
fn the_comparison_sees_commits_unsaved_edits_new_files_deletions_and_both_ends_of_a_move() {
    let repository = repository_with(&["committed", "unstaged", "staged", "deleted", "moved-from", "untouched"]);
    let root = repository.path();
    write(root, ".gitignore", "ignored\n");
    write(root, "committed", "edited\n");
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "Edit"]);
    write(root, "staged", "edited\n");
    git(root, &["add", "staged"]);
    write(root, "unstaged", "edited\n");
    fs::remove_file(root.join("deleted")).unwrap();
    fs::rename(root.join("moved-from"), root.join("moved-to")).unwrap();
    write(root, "caf\u{e9} new", "new\n");
    write(root, "ignored", "new\n");
    let expected =
        [".gitignore", "caf\u{e9} new", "committed", "deleted", "moved-from", "moved-to", "staged", "unstaged"];
    assert_eq!(paths_changed_since(root, "main").unwrap().paths, expected.map(str::to_owned).into());
}

#[test]
fn a_commit_undone_only_in_the_working_tree_still_counts() {
    let repository = repository_with(&["file"]);
    write(repository.path(), "file", "edited\n");
    git(repository.path(), &["commit", "-q", "-a", "-m", "Edit"]);
    write(repository.path(), "file", "the first contents of file\n");
    assert_eq!(paths_changed_since(repository.path(), "main").unwrap().paths, ["file".to_owned()].into());
}

#[test]
fn work_that_landed_on_the_base_meanwhile_is_not_this_branchs_change() {
    let repository = repository_with(&["ours", "theirs"]);
    let root = repository.path();
    write(root, "ours", "edited\n");
    git(root, &["commit", "-q", "-a", "-m", "Ours"]);
    git(root, &["checkout", "-q", "main"]);
    write(root, "theirs", "edited\n");
    git(root, &["commit", "-q", "-a", "-m", "Theirs"]);
    git(root, &["checkout", "-q", "change"]);
    assert_eq!(paths_changed_since(root, "main").unwrap().paths, ["ours".to_owned()].into());
}

#[test]
fn a_comparison_that_finds_nothing_or_has_no_base_is_an_error() {
    let repository = repository_with(&["file"]);
    let nothing = paths_changed_since(repository.path(), "main").unwrap_err().to_string();
    assert!(nothing.contains("nothing differs from main"), "{nothing}");
    let no_base = paths_changed_since(repository.path(), "origin/main").unwrap_err().to_string();
    assert!(no_base.contains("origin/main"), "{no_base}");
}

fn named_by(source_code: &str) -> Vec<String> {
    paths_named_outside("crates/first", "crates/first/tests/one/reader.rs", source_code).into_iter().collect()
}

#[test]
fn a_path_out_of_the_crate_is_read_from_its_folder_and_from_the_file() {
    for (source_code, expected) in [
        (r#"Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")"#, vec!["data"]),
        (r#"concat!(env!("CARGO_MANIFEST_DIR"), "/../second/data")"#, vec!["crates/second/data"]),
        (r##"include_str!(r"../../../second/a.toml")"##, vec!["crates/second/a.toml"]),
        (r#"#[path = "../../../second/shared.rs"] mod shared;"#, vec!["crates/second/shared.rs"]),
        (r#"folder.join("..").join("second")"#, vec!["crates"]),
        (r#"format!("../../data/{kind}/{name}.toml")"#, vec!["data"]),
        (r#"folder.join("tests/fixtures")"#, vec![]),
        (r#"matches!(part, "." | "..")"#, vec![]),
    ] {
        assert_eq!(named_by(source_code), expected, "{source_code}");
    }
}

fn commands_after_editing(path: &str) -> Vec<String> {
    let choice = choice_after_editing(&[path]);
    let runnable = runnable_checks(&choice.chosen_checks(), &choice.skipped, "/somewhere");
    runnable.iter().map(|check| check.command.join(" ")).collect()
}

const LINT_FOR_THE_API: &str = "cargo lint --tests-log /somewhere/tests.log --unaffected ddo-model";

#[test]
fn the_chosen_crates_are_tested_in_one_command_before_lint_reads_what_passed() {
    let commands = commands_after_editing("crates/ddo-api/src/lib.rs");
    assert_eq!(commands[0], "cargo xtask test -p ddo-api -p ddo-browser -p ddo-etl -p xtask");
    assert_eq!(commands.iter().filter(|command| command.contains("test -p")).count(), 1, "{commands:?}");
    assert!(commands.iter().any(|command| command == LINT_FOR_THE_API), "{commands:?}");
    assert!(commands.iter().all(|command| !command.contains("{out}")), "{commands:?}");
}

#[test]
fn the_repositorys_rules_have_a_command_of_their_own_only_when_xtask_is_not_tested() {
    let own_command = "cargo test -p xtask --test agent_instructions --test changed_checks --test live_api_mentions";
    for (path, expected) in [
        ("docs/development.md", vec![own_command]),
        ("crates/ddo-browser/src/lib.rs", vec!["cargo xtask test -p ddo-browser", own_command]),
        ("xtask/src/lib.rs", vec!["cargo xtask test -p xtask"]),
    ] {
        let commands = commands_after_editing(path);
        let testing = commands.iter().filter(|command| command.contains("test -p")).collect::<Vec<_>>();
        assert_eq!(testing, expected.iter().collect::<Vec<_>>(), "{path}");
    }
}

#[test]
fn a_file_that_names_the_repository_reads_every_path_it_joins() {
    for source_code in [
        r#"let root = manifest.join("../.."); root.join("data"); root.join("fly.toml")"#,
        r#"workspace_root().join("data"); workspace_root().join("fly.toml")"#,
    ] {
        let named = named_by(source_code);
        assert!(["data", "fly.toml"].iter().all(|path| named.iter().any(|named| named == path)), "{named:?}");
    }
}
