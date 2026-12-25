use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;
use xtask::changed_checks::{commit_without_other_files, paths_changed_since, require_every_commit_of, Workspace};
use xtask::repository_checks::runnable_checks;

type CheckCommand<'a> = (&'a str, Vec<String>, Option<&'a str>);

fn validate_baseline(baseline: &Path, database: &Path) -> Result<()> {
    let baseline = baseline.canonicalize().context("opening the comparison baseline")?;
    if database.exists() {
        ensure!(baseline != database.canonicalize()?, "the comparison baseline must not be the database output");
    }
    Ok(())
}

fn write_report(out: &Path, report: &Value) -> Result<()> {
    let pending = out.join("report.json.tmp");
    fs::write(&pending, serde_json::to_vec_pretty(report)?)?;
    fs::rename(pending, out.join("report.json"))?;
    Ok(())
}

pub(crate) fn verify_commands(root: &Path, out: &Path, checks: &[CheckCommand<'_>]) -> Result<Value> {
    ensure!(!checks.is_empty(), "no verification checks selected");
    fs::create_dir_all(out)?;
    let git = |arguments: &[&str]| -> Result<String> {
        let output = Command::new("git").args(arguments).current_dir(root).output()?;
        ensure!(output.status.success(), "git failed: {arguments:?}");
        Ok(String::from_utf8(output.stdout)?.trim().to_owned())
    };
    let revision = git(&["rev-parse", "HEAD"])?;
    let working_tree = git(&["status", "--short"])?;
    let mut report = json!({"revision": revision, "working_tree": working_tree, "status": "running", "checks": []});
    write_report(out, &report)?;
    for (name, arguments, dependency) in checks {
        ensure!(
            !arguments.is_empty() && name.chars().all(|letter| letter.is_ascii_alphanumeric() || letter == '-'),
            "invalid check: {name}"
        );
        let is_blocked = dependency.is_some_and(|required| {
            !report["checks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|check| check["name"] == required && check["status"] == "passed")
        });
        let started = Instant::now();
        let mut check = json!({"name": name, "command": arguments, "status": if is_blocked {"blocked"} else {"running"}, "seconds": 0.0, "exit_code": null});
        report["checks"].as_array_mut().unwrap().push(check.clone());
        write_report(out, &report)?;
        if !is_blocked {
            let mut log = File::create(out.join(format!("{name}.log")))?;
            eprintln!("Checking {name}; log: {}", out.join(format!("{name}.log")).display());
            match Command::new(&arguments[0])
                .args(&arguments[1..])
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log.try_clone()?)
                .status()
            {
                Ok(status) => {
                    check["status"] = json!(if status.success() { "passed" } else { "failed" });
                    check["exit_code"] = json!(status.code());
                }
                Err(error) => {
                    writeln!(log, "{error}")?;
                    check["status"] = json!("failed");
                }
            }
            check["seconds"] = json!(started.elapsed().as_secs_f64());
        }
        eprintln!("{name}: {} ({:.2}s)", check["status"], started.elapsed().as_secs_f64());
        *report["checks"].as_array_mut().unwrap().last_mut().unwrap() = check;
        write_report(out, &report)?;
    }
    report["status"] = json!(if report["checks"].as_array().unwrap().iter().all(|check| check["status"] == "passed") {
        "passed"
    } else {
        "failed"
    });
    write_report(out, &report)?;
    Ok(report)
}

pub(crate) fn verify_workspace(
    out: &Path,
    full_data: bool,
    baseline: Option<&Path>,
    allowed_empty_tables: &[String],
) -> Result<()> {
    let root = xtask::workspace_root();
    let out = if out.is_absolute() { out.to_path_buf() } else { root.join(out) };
    let baseline = baseline.map(|path| if path.is_absolute() { path.to_path_buf() } else { root.join(path) });
    if let Some(baseline) = &baseline {
        ensure!(full_data, "--baseline requires --full-data");
        validate_baseline(baseline, &out.join("dataset.db"))?;
    }
    let command = |arguments: &[&str]| arguments.iter().map(|argument| (*argument).to_owned()).collect::<Vec<_>>();
    let mut checks = vec![
        ("format", command(&["cargo", "fmt", "--all", "--check"]), None),
        ("lint", command(&["cargo", "lint"]), None),
        ("tests", command(&["cargo", "test", "--workspace", "--no-fail-fast"]), None),
        ("build", command(&["cargo", "build", "--workspace", "--release"]), None),
    ];
    if full_data {
        let database = out.join("dataset.db");
        let database = database.to_str().context("verification output path is not UTF-8")?;
        checks.push((
            "database",
            command(&[
                "cargo",
                "run",
                "--release",
                "-p",
                "ddo-etl",
                "--",
                "build",
                "--data",
                "data",
                "--out",
                database,
            ]),
            Some("build"),
        ));
        let mut integrity = command(&["cargo", "xtask", "check-db", database]);
        for table in allowed_empty_tables {
            integrity.extend(["--allow-empty-table".to_owned(), table.clone()]);
        }
        checks.push(("integrity", integrity, Some("database")));
        checks.push((
            "api",
            command(&["cargo", "xtask", "validate-api", "--db", database, "--all-details"]),
            Some("database"),
        ));
        checks.push((
            "round-trip",
            command(&["cargo", "run", "--release", "-p", "xtask", "--", "round-trip", "--data", "data"]),
            Some("build"),
        ));
        if let Some(baseline) = &baseline {
            checks.push((
                "comparison",
                command(&[
                    "cargo",
                    "xtask",
                    "diff-db",
                    "--by-slug",
                    baseline.to_str().context("baseline path is not UTF-8")?,
                    database,
                ]),
                Some("database"),
            ));
        }
    } else {
        ensure!(baseline.is_none(), "--baseline requires --full-data");
    }
    eprintln!("Verification report: {}", out.join("report.json").display());
    let report = verify_commands(&root, &out, &checks)?;
    require_passed(&report, &out)
}

fn require_passed(report: &Value, out: &Path) -> Result<()> {
    ensure!(report["status"] == "passed", "verification failed; see {}", out.join("report.json").display());
    Ok(())
}

pub(crate) fn verify_changes(out: &Path, base: &str, only_list: bool) -> Result<()> {
    let root = xtask::workspace_root();
    let out = if out.is_absolute() { out.to_path_buf() } else { root.join(out) };
    let out_folder = out.to_str().context("verification output path is not UTF-8")?;
    let changes = paths_changed_since(&root, base)?;
    let choice = Workspace::of_this_repository()?.checks_for(&changes.paths);
    let comparison = format!("Compared with {base}, from {}.", changes.merge_base);
    eprintln!("{comparison}\n{choice}");
    if only_list {
        return Ok(());
    }
    require_every_commit_of(&root, base)?;
    let checked_commit = commit_without_other_files(&root)?;
    fs::create_dir_all(&out)?;
    fs::write(out.join("choice.txt"), format!("{comparison}\n{choice:#}"))?;
    let checks = runnable_checks(&choice.chosen_checks(), &choice.skipped, out_folder);
    let commands = checks.iter().map(|check| (check.name.as_str(), check.command.clone(), check.needs));
    eprintln!("Verification report: {}", out.join("report.json").display());
    let report = verify_commands(&root, &out, &commands.collect::<Vec<_>>())?;
    require_passed(&report, &out)?;
    ensure!(
        commit_without_other_files(&root)? == checked_commit,
        "the branch changed during the checks; run them again"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{validate_baseline, verify_commands};
    use serde_json::json;

    #[test]
    fn failed_checks_keep_logs_block_dependents_and_preserve_independent_results() {
        let directory = tempfile::tempdir().unwrap();
        let checks = vec![
            ("failed", vec!["sh".into(), "-c".into(), "echo specific-failure >&2; exit 3".into()], None),
            ("blocked", vec!["sh".into(), "-c".into(), "exit 0".into()], Some("failed")),
            ("passed", vec!["sh".into(), "-c".into(), "echo success".into()], None),
        ];
        let report = verify_commands(&xtask::workspace_root(), directory.path(), &checks).unwrap();
        assert_eq!(report["status"], "failed", "a failed command must fail verification");
        assert_eq!(report["checks"][0]["exit_code"], 3);
        assert_eq!(report["checks"][1]["status"], "blocked");
        assert_eq!(report["checks"][2]["status"], "passed");
        assert!(std::fs::read_to_string(directory.path().join("failed.log")).unwrap().contains("specific-failure"));
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(directory.path().join("report.json")).unwrap()).unwrap();
        assert_eq!(saved, report);
        assert_eq!(report["checks"].as_array().unwrap().len(), 3);
        assert_ne!(report["revision"], json!(null));
    }

    #[test]
    fn missing_commands_are_reported_without_losing_the_report() {
        let directory = tempfile::tempdir().unwrap();
        let report = verify_commands(
            &xtask::workspace_root(),
            directory.path(),
            &[("missing", vec!["/no/such/ddo-tool".into()], None)],
        )
        .unwrap();
        assert_eq!(report["status"], "failed");
        assert!(std::fs::read_to_string(directory.path().join("missing.log")).unwrap().contains("No such file"));
    }

    #[test]
    fn the_database_build_cannot_overwrite_its_comparison_baseline() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("dataset.db");
        std::fs::write(&database, "baseline evidence").unwrap();
        assert!(validate_baseline(&database, &database).is_err(), "the comparison baseline must be preserved");
        assert!(validate_baseline(&directory.path().join("./dataset.db"), &database).is_err());
        assert!(validate_baseline(&database, &directory.path().join("new.db")).is_ok());
        assert_eq!(std::fs::read_to_string(&database).unwrap(), "baseline evidence");
    }
}
