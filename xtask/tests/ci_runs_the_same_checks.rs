use std::collections::BTreeSet;
use xtask::changed_checks::Workspace;
use xtask::repository_checks::{LEFT_TO_CI, LEFT_TO_THE_DATASET_BUILD, TEST_PROFILE};
use xtask::workspace_root;

const GATE_JOB: &str = "ci-passed";
const WORKFLOWS: [&str; 5] =
    ["build-dataset.yml", "ci.yml", "deploy.yml", "maetrim-notice.yml", "publish-browser-api.yml"];
const LINES_THAT_CHECK_NOTHING: [&str; 19] = [
    "runs-on: ubuntu-latest",
    "timeout-minutes: *",
    "strategy:",
    "fail-fast: false",
    "matrix:",
    "package: [*",
    "env: &test-profile",
    "env: *test-profile",
    "CARGO_PROFILE_DEV_*",
    "steps:",
    "- uses: actions/checkout@*",
    "- uses: actions/setup-node@*",
    "- uses: dtolnay/rust-toolchain@stable",
    "- uses: Swatinem/rust-cache@*",
    "with:",
    "node-version: *",
    "components: rustfmt, clippy",
    "- id: *",
    "- name: *",
];
const LINES_OF_THE_GATE: [&str; 5] = [
    "needs: [*",
    "if: always()",
    "env:",
    "NEEDS_RESULTS: ${{ toJSON(needs) }}",
    "- name: Require every CI job to succeed",
];
const START_OF_THE_GATES_SCRIPT: &str = "ruby -r yaml -r json -r shellwords <<'RUBY'";
const END_OF_THE_GATES_SCRIPT: &str = "RUBY";
const BEFORE_THE_JOBS: &str =
    "name: CI\non:\n  push:\n    branches: [main]\n  pull_request:\npermissions:\n  contents: read\njobs:\n";
const COMMANDS_LEFT_TO_CI: [(&str, &str); 1] = [(
    "browser-api",
    "cargo run --release -p xtask -- browser-api --db full.db --api-commit $GITHUB_SHA --out target/browser-api",
)];
const CACHE_SETTINGS: [&str; 3] = ["key: *", "shared-key: *", "save-if: *"];
const SETUP_COMMANDS: [&str; 1] = ["rm -f target/fixture.db"];

fn ci_workflow() -> String {
    std::fs::read_to_string(workspace_root().join(".github/workflows/ci.yml")).unwrap()
}

fn indentation(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

fn checks_nothing(line: &str, job: &str) -> bool {
    let lines_of_this_job = if job == GATE_JOB { &LINES_OF_THE_GATE[..] } else { &[] };
    LINES_THAT_CHECK_NOTHING.iter().chain(&CACHE_SETTINGS).chain(lines_of_this_job).any(|known| {
        match known.strip_suffix('*') {
            Some(beginning) => line.starts_with(beginning),
            None => line == *known,
        }
    })
}

fn is_job_name(line: &str) -> bool {
    let name = line.trim_start().strip_suffix(':').unwrap_or_default();
    indentation(line) == 2
        && !name.is_empty()
        && name.chars().all(|letter| letter.is_ascii_lowercase() || letter == '-')
}

fn commands_in(workflow: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut job = "";
    let mut block_indentation = None;
    let mut is_in_the_gates_script = false;
    let mut unfinished = String::new();
    let Some(jobs) = workflow.strip_prefix(BEFORE_THE_JOBS) else {
        return vec!["the lines before the jobs are not the ones this test knows".to_owned()];
    };
    if jobs.matches("package: [").count() != 1 {
        commands.push("more than one job has a list of packages".to_owned());
    }
    for line in jobs.lines().filter(|line| !line.trim().is_empty()) {
        if block_indentation.is_some_and(|start| indentation(line) <= start) {
            block_indentation = None;
        }
        let is_a_new_part = indentation(line) <= 2 && block_indentation.is_none();
        if is_a_new_part && is_job_name(line) {
            job = line.trim().trim_end_matches(':');
            continue;
        }
        if is_in_the_gates_script {
            is_in_the_gates_script = line.trim() != END_OF_THE_GATES_SCRIPT;
            continue;
        }
        if job == GATE_JOB && block_indentation.is_some() && line.trim() == START_OF_THE_GATES_SCRIPT {
            is_in_the_gates_script = true;
            continue;
        }
        let step = line.trim().trim_start_matches("- run:").trim_start_matches("run:");
        let command = match (block_indentation, line.trim() == step) {
            (Some(_), _) => line.trim(),
            (None, false) if step.trim() == "|" => {
                block_indentation = Some(indentation(line));
                continue;
            }
            (None, false) => step.trim(),
            (None, true) => {
                if !checks_nothing(line.trim(), job) {
                    commands.push(format!("a line this test does not know: {}", line.trim()));
                }
                continue;
            }
        };
        unfinished.push_str(command.trim_end_matches('\\'));
        if !command.ends_with('\\') {
            commands.push(std::mem::take(&mut unfinished));
        }
    }
    commands
}

fn arguments(command: &str) -> Vec<String> {
    let mut arguments = vec![String::new()];
    let mut quote = None;
    for letter in command.chars() {
        match (quote, letter) {
            (None, '\'' | '"') => quote = Some(letter),
            (Some(opening), _) if opening == letter => quote = None,
            (None, ' ') => arguments.push(String::new()),
            _ => arguments.last_mut().unwrap().push(letter),
        }
    }
    arguments.retain(|argument| !argument.is_empty());
    arguments
}

fn comparable(arguments: &[String]) -> String {
    let meaningful = arguments.iter().filter(|argument| argument.as_str() != "-q");
    let comparable = meaningful.map(|argument| {
        let file_name = argument.strip_prefix("target/").or_else(|| argument.strip_prefix("{out}/"));
        match file_name {
            Some("trimmed.db" | "fixture.db") => file_name.unwrap(),
            Some(file_name) if file_name.ends_with(".db") => "full.db",
            _ => argument,
        }
    });
    comparable.collect::<Vec<_>>().join(" ")
}

fn matrix_packages(workflow: &str) -> Vec<String> {
    let line = workflow.lines().find_map(|line| line.trim().strip_prefix("package: [")).unwrap();
    line.trim_end_matches(']').split(", ").map(str::to_owned).collect()
}

fn packages_left_out_of_the_workspace(arguments: &[String]) -> Option<Vec<&String>> {
    let [cargo, test, workspace, exclusions @ ..] = arguments else { return None };
    if [cargo.as_str(), test, workspace] != ["cargo", "test", "--workspace"] {
        return None;
    }
    exclusions.chunks(2).map(|pair| matches!(pair, [flag, _] if flag == "--exclude").then(|| &pair[1])).collect()
}

fn ci_checks(workflow: &str, every_package: &[String]) -> BTreeSet<String> {
    let mut checks = BTreeSet::new();
    for command in commands_in(workflow).iter().filter(|command| !SETUP_COMMANDS.contains(&command.as_str())) {
        let arguments = arguments(command);
        if command.contains("${{ matrix.package }}") {
            for package in matrix_packages(workflow) {
                checks.insert(command.replace("${{ matrix.package }}", &package));
            }
        } else if let Some(excluded) = packages_left_out_of_the_workspace(&arguments) {
            let tested = every_package.iter().filter(|package| !excluded.contains(package));
            checks.extend(tested.map(|package| format!("cargo test -p {package}")));
        } else {
            checks.insert(comparable(&arguments));
        }
    }
    checks
}

fn left_to_ci(check: &str) -> bool {
    COMMANDS_LEFT_TO_CI.iter().any(|(_, command)| check == *command)
}

fn local_checks() -> BTreeSet<String> {
    let every_check = Workspace::of_this_repository().unwrap().every_check();
    let run_by_ci = every_check.iter().filter(|check| !["repository-rules", "icons"].contains(&check.name.as_str()));
    run_by_ci.map(|check| comparable(&check.command)).collect()
}

fn every_package() -> Vec<String> {
    let every_check = Workspace::of_this_repository().unwrap().every_check();
    every_check.iter().filter_map(|check| check.name.strip_prefix("tests-").map(str::to_owned)).collect()
}

#[test]
fn ci_and_verify_run_the_same_checks() {
    let ci_checks = ci_checks(&ci_workflow(), &every_package());
    let run_here = ci_checks.iter().filter(|check| !left_to_ci(check)).cloned().collect::<BTreeSet<_>>();
    assert_eq!(
        run_here,
        local_checks(),
        "ci.yml and xtask/src/repository_checks.rs must hold the same checks; one that cannot run here goes in LEFT_TO_CI"
    );
    assert!(COMMANDS_LEFT_TO_CI.iter().all(|(_, command)| ci_checks.contains(*command)), "{ci_checks:?}");
    assert_eq!(
        COMMANDS_LEFT_TO_CI.map(|(name, _)| name).to_vec(),
        LEFT_TO_CI.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
}

#[test]
fn a_new_ci_step_or_a_changed_one_is_noticed() {
    let workflow = ci_workflow();
    let packages = every_package();
    for (written, replacement) in [
        ("      - run: cargo lint\n", "      - run: cargo lint\n      - run: cargo xtask new-check\n"),
        ("      - run: cargo lint\n", "      - run: python3 check.py\n"),
        ("race_feat_slots", "another_table"),
        ("--all-details", "--some-details"),
        ("--exclude ddo-etl", "--exclude ddo-etl --exclude ddo-model"),
        ("      - run: cargo lint\n", "      - run: cargo lint\n      - uses: someone/cargo-audit@v2\n"),
        ("      - run: cargo lint\n", "      - run: cargo lint\n      - { name: New, run: cargo xtask new-check }\n"),
        ("      - run: cargo lint\n", "      - run: cargo lint\n      - \"run\": cargo xtask new-check\n"),
        ("      - run: cargo lint\n", "      - run: cargo lint\n        env:\n          RUSTFLAGS: -D warnings\n"),
        ("      - run: cargo lint\n", "      - run: cargo lint\n        working-directory: crates\n"),
        ("jobs:\n", "jobs:\n  audit:\n    uses: ./.github/workflows/audit.yml\n"),
        ("          RUBY\n", "          RUBY\n      - run: cargo xtask new-check\n"),
        ("          RUBY\n", "          RUBY\n          cargo xtask new-check\n"),
        ("    needs: [", "    continue-on-error: true\n    needs: ["),
        ("  round-trip:\n", "      - run: cargo test --workspace --all-features\n  round-trip:\n"),
        ("  round-trip:\n", "      - run: cargo test --workspace --doc\n  round-trip:\n"),
        ("--out target/browser-api\n", "--out target/browser-api && cargo xtask new-check\n"),
        ("jobs:\n", "jobs:\n  more:\n    strategy:\n      matrix:\n        package: [ddo-model]\n"),
        ("  push:\n    branches: [main]\n", ""),
        ("  pull_request:\n", ""),
        ("          RUBY\n", "          RUBY\n  audit: # new\n    steps:\n      - run: cargo xtask new-check\n"),
        ("          RUBY\n", "          RUBY\n  audit:\n    steps:\n      - run: cargo xtask new-check\n"),
    ] {
        let edited = workflow.replacen(written, replacement, 1);
        assert_ne!(edited, workflow, "{written:?} is no longer in ci.yml");
        let checks = ci_checks(&edited, &packages);
        let run_here = checks.iter().filter(|check| !left_to_ci(check)).cloned().collect::<BTreeSet<_>>();
        assert_ne!(run_here, local_checks(), "{replacement:?} was not noticed");
    }
}

fn test_jobs_without_the_profile(workflow: &str) -> Vec<String> {
    let mut jobs: Vec<(String, bool, bool)> = Vec::new();
    for line in workflow.lines() {
        if is_job_name(line) {
            jobs.push((line.trim().trim_end_matches(':').to_owned(), false, false));
        } else if let Some((_, tests, has_profile)) = jobs.last_mut() {
            *tests |= line.contains("run: cargo test ");
            *has_profile |= matches!(line, "    env: &test-profile" | "    env: *test-profile");
        }
    }
    jobs.into_iter().filter(|(_, tests, has_profile)| *tests && !has_profile).map(|(name, _, _)| name).collect()
}

#[test]
fn ci_and_verify_compile_the_tests_the_same_way() {
    let workflow = ci_workflow();
    let written = workflow
        .lines()
        .filter_map(|line| line.trim().split_once(": "))
        .filter(|(name, _)| name.starts_with("CARGO_PROFILE_"))
        .map(|(name, setting)| (name.to_owned(), setting.to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(written, TEST_PROFILE.map(|(name, setting)| (name.to_owned(), setting.to_owned())));
    assert_eq!(test_jobs_without_the_profile(&workflow), Vec::<String>::new());
    let without_one = workflow.replacen("    env: *test-profile\n", "", 1);
    assert_eq!(test_jobs_without_the_profile(&without_one), ["other-tests"]);
}

#[test]
fn every_program_the_dataset_build_starts_is_checked_here_or_left_to_it() {
    let dataset_build = std::fs::read_to_string(workspace_root().join(".github/workflows/build-dataset.yml")).unwrap();
    let subcommand = |command: &str| {
        let after_program = ["-p xtask -- ", "/ddo-etl ", "-p ddo-etl -- "]
            .iter()
            .find_map(|program| command.split_once(program).map(|(_, rest)| rest.to_owned()))?;
        after_program.split_whitespace().next().map(str::to_owned)
    };
    let every_check = Workspace::of_this_repository().unwrap().every_check();
    let checked_here = every_check.iter().filter_map(|check| subcommand(&check.command.join(" ")));
    let known = checked_here
        .chain(LEFT_TO_THE_DATASET_BUILD.iter().map(|(name, _)| name.split(' ').next().unwrap().to_owned()))
        .collect::<BTreeSet<_>>();
    let started = dataset_build.lines().filter_map(subcommand).collect::<BTreeSet<_>>();
    assert!(started.contains("icons") && started.contains("check-redirects"), "{started:?}");
    assert!(started.is_subset(&known), "the dataset build starts {started:?}, and only {known:?} are known");
}

#[test]
fn a_new_workflow_is_noticed() {
    let mut workflows = std::fs::read_dir(workspace_root().join(".github/workflows"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect::<Vec<_>>();
    workflows.sort();
    assert_eq!(workflows, WORKFLOWS, "a new workflow that checks a push belongs in this comparison");
}
