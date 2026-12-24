use std::fs;
use std::path::Path;

fn job_name(line: &str) -> Option<&str> {
    let name = line.strip_prefix("  ")?;
    (!name.starts_with(' ')).then(|| name.split(':').next().unwrap_or(name).trim_matches(['"', '\'']))
}

fn is_time_limit(line: &str) -> bool {
    line.strip_prefix("    timeout-minutes: ")
        .and_then(|value| value.split(" #").next())
        .and_then(|minutes| minutes.trim().parse::<u32>().ok())
        .is_some_and(|minutes| minutes > 0)
}

fn jobs_without_a_time_limit(workflow: &str) -> Vec<String> {
    let mut limit_found_by_job: Vec<(String, bool)> = Vec::new();
    let mut is_in_jobs = false;
    for line in workflow.lines().filter(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#')) {
        if !line.starts_with(' ') {
            is_in_jobs = line.split(" #").next().is_some_and(|key| key.trim_end() == "jobs:");
        } else if is_in_jobs {
            if let Some(name) = job_name(line) {
                limit_found_by_job.push((name.to_owned(), false));
            } else if let Some((_, has_limit)) = limit_found_by_job.last_mut() {
                *has_limit |= is_time_limit(line);
            }
        }
    }
    if limit_found_by_job.is_empty() {
        return vec!["(no jobs found)".to_owned()];
    }
    limit_found_by_job.into_iter().filter(|(_, has_limit)| !has_limit).map(|(name, _)| name).collect()
}

fn workflow_with_lint_job(job_lines: &str) -> String {
    format!("name: CI\non:\n  push:\njobs:\n  lint:\n{job_lines}")
}

#[test]
fn names_a_job_without_its_own_limit() {
    for job_lines in [
        "    steps:\n      - run: cargo lint",
        "    steps:\n      - run: cargo lint\n        timeout-minutes: 10",
        "    # timeout-minutes: 10\n    steps:\n      - run: cargo lint",
        "    timeout-minutes: 0\n    steps:\n      - run: cargo lint",
        "    timeout-minutes: ${{ matrix.minutes }}\n    steps:\n      - run: cargo lint",
    ] {
        assert_eq!(jobs_without_a_time_limit(&workflow_with_lint_job(job_lines)), ["lint"], "{job_lines}");
    }
}

#[test]
fn names_only_the_job_that_lacks_a_limit() {
    let workflow = workflow_with_lint_job("    timeout-minutes: 10\n\n  tests:\n    runs-on: ubuntu-latest");
    assert_eq!(jobs_without_a_time_limit(&workflow), ["tests"]);
}

#[test]
fn accepts_jobs_with_their_own_limits() {
    let workflow = workflow_with_lint_job("    timeout-minutes: 10 # twice\n  tests:\n    timeout-minutes: 30");
    assert_eq!(jobs_without_a_time_limit(&workflow), Vec::<String>::new());
}

#[test]
fn reports_a_workflow_whose_jobs_it_cannot_find() {
    assert_eq!(jobs_without_a_time_limit("name: CI\non:\n  push:\n"), ["(no jobs found)"]);
}

#[test]
fn every_job_in_every_workflow_has_a_time_limit() {
    let workflows_folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../.github/workflows");
    let workflow_paths = fs::read_dir(workflows_folder)
        .expect("read the workflows folder")
        .map(|entry| entry.expect("read a workflows folder entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "yml" || extension == "yaml"))
        .collect::<Vec<_>>();
    assert!(!workflow_paths.is_empty());
    let unlimited_jobs = workflow_paths
        .iter()
        .flat_map(|path| {
            let workflow = fs::read_to_string(path).expect("read a workflow");
            let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
            jobs_without_a_time_limit(&workflow).into_iter().map(move |job| format!("{file_name}: {job}"))
        })
        .collect::<Vec<_>>();
    assert_eq!(unlimited_jobs, Vec::<String>::new(), "every job needs its own timeout-minutes");
}
