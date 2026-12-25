use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use xtask::changed_checks::workspace_metadata;
use xtask::repository_checks::TEST_PROFILE;

const MOST_COMMANDS_AT_ONCE: usize = 4;
const COMPILED_IN_ONE_PIECE: (&str, &str) = ("CARGO_INCREMENTAL", "0");

fn target_selections(metadata: &Value, packages: &[String]) -> Result<Vec<Vec<String>>> {
    let mut source_size_by_selection: BTreeMap<Vec<String>, u64> = BTreeMap::new();
    let mut unknown_packages = packages.to_vec();
    for package in metadata["packages"].as_array().context("cargo lists no packages")? {
        let name = package["name"].as_str().context("a package has no name")?;
        if !packages.iter().any(|selected| selected == name) {
            continue;
        }
        unknown_packages.retain(|unknown| unknown != name);
        for target in package["targets"].as_array().context("a package lists no targets")? {
            let target_name = target["name"].as_str().context("a target has no name")?.to_owned();
            let selection = match target["kind"][0].as_str() {
                Some("lib") => vec!["--lib".to_owned()],
                Some("bin") => vec!["--bins".to_owned()],
                Some("test") => vec!["--test".to_owned(), target_name],
                Some("custom-build") => continue,
                kind => bail!("{name} has a target of a kind this command does not test: {target_name} ({kind:?})"),
            };
            let source_size = fs::metadata(target["src_path"].as_str().context("a target has no source")?)?.len();
            *source_size_by_selection.entry(selection).or_default() += source_size;
            if target["doctest"] == true {
                source_size_by_selection.entry(vec!["--doc".to_owned()]).or_default();
            }
        }
    }
    ensure!(unknown_packages.is_empty(), "no such packages: {}", unknown_packages.join(", "));
    let mut selections = source_size_by_selection.into_iter().collect::<Vec<_>>();
    selections.sort_by_key(|(selection, size)| (selection[0] != "--lib", std::cmp::Reverse(*size)));
    Ok(selections.into_iter().map(|(selection, _)| selection).collect())
}

fn for_each_side_by_side<Job: Sync>(jobs: &[Job], most_at_once: usize, run: impl Fn(&Job) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..most_at_once.min(jobs.len()) {
            scope.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    run(job);
                }
            });
        }
    });
}

fn status_and_output(command: &mut Command) -> Result<(ExitStatus, Vec<u8>)> {
    let output = tempfile::NamedTempFile::new()?;
    let writer: File = output.reopen()?;
    let status = command.stdin(Stdio::null()).stdout(writer.try_clone()?).stderr(writer).status()?;
    Ok((status, fs::read(output.path())?))
}

pub(crate) fn test_packages(packages: &[String]) -> Result<()> {
    let root = xtask::workspace_root();
    let selections = target_selections(&workspace_metadata(&root)?, packages)?;
    let cargo_test = |arguments: &[String]| {
        let mut command = Command::new("cargo");
        command.args(["test", "--no-fail-fast"]);
        command.args(packages.iter().flat_map(|package| ["-p", package.as_str()])).args(arguments);
        command.current_dir(&root).envs(TEST_PROFILE).envs([COMPILED_IN_ONE_PIECE]);
        command
    };
    let compiled = cargo_test(&["--no-run".to_owned(), "--quiet".to_owned()]).status()?;
    ensure!(compiled.success(), "the tests do not compile");
    let failures = Mutex::new(Vec::new());
    for_each_side_by_side(&selections, MOST_COMMANDS_AT_ONCE, |selection| {
        let result = status_and_output(&mut cargo_test(selection));
        let mut failures = failures.lock().unwrap();
        match result.and_then(|(status, output)| Ok((status, std::io::stdout().write_all(&output)?))) {
            Ok((status, ())) if status.success() => {}
            Ok((status, ())) => failures.push(format!("{}: {status}", selection.join(" "))),
            Err(error) => failures.push(format!("{}: {error:#}", selection.join(" "))),
        }
    });
    let failures = failures.into_inner().unwrap();
    ensure!(failures.is_empty(), "tests failed in {}", failures.join(", "));
    println!("every test of {} passed", packages.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{for_each_side_by_side, target_selections};
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use xtask::changed_checks::workspace_metadata;

    #[test]
    fn every_test_file_of_the_chosen_packages_is_run_and_the_libraries_start_first() {
        let root = xtask::workspace_root();
        let packages = ["ddo-etl", "xtask"].map(str::to_owned);
        let selections = target_selections(&workspace_metadata(&root).unwrap(), &packages).unwrap();
        assert_eq!(selections[0], ["--lib"]);
        let run = selections.iter().map(|selection| selection.join(" ")).collect::<BTreeSet<_>>();
        let test_files = ["crates/ddo-etl/tests", "xtask/tests"]
            .iter()
            .flat_map(|folder| std::fs::read_dir(root.join(folder)).unwrap())
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
            .map(|path| format!("--test {}", path.file_stem().unwrap().to_str().unwrap()));
        let expected = test_files.chain(["--lib", "--bins", "--doc"].map(str::to_owned)).collect::<BTreeSet<_>>();
        assert_eq!(run, expected);
    }

    #[test]
    fn a_package_that_does_not_exist_and_a_target_nobody_tests_are_errors() {
        let metadata = serde_json::json!({"packages": [
            {"name": "one", "targets": [{"name": "speed", "kind": ["bench"], "src_path": "/none"}]}
        ]});
        let misspelled = target_selections(&metadata, &["two".to_owned()]).unwrap_err().to_string();
        assert!(misspelled.contains("two"), "{misspelled}");
        let untested = target_selections(&metadata, &["one".to_owned()]).unwrap_err().to_string();
        assert!(untested.contains("speed"), "{untested}");
    }

    #[test]
    fn each_job_runs_once_however_many_run_at_once() {
        for most_at_once in [1, 3, 50] {
            let started = Mutex::new(Vec::new());
            for_each_side_by_side(&(0..20).collect::<Vec<_>>(), most_at_once, |job| started.lock().unwrap().push(*job));
            let mut started = started.into_inner().unwrap();
            started.sort_unstable();
            assert_eq!(started, (0..20).collect::<Vec<_>>());
        }
    }
}
