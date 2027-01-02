pub const OUTPUT_FOLDER: &str = "{out}";
const TESTS: &str = "tests";
const LINT: &str = "lint";

pub const TEST_PROFILE: [(&str, &str); 2] = [("CARGO_PROFILE_DEV_OPT_LEVEL", "2"), ("CARGO_PROFILE_DEV_DEBUG", "0")];

pub const LEFT_TO_CI: &[(&str, &str)] = &[("browser-api", "it needs Emscripten, a download of 1.7 GB unpacked")];

pub const LEFT_TO_THE_DATASET_BUILD: &[(&str, &str)] = &[
    ("the least number of rows and icons", "build-dataset.yml counts them"),
    ("check-redirects --deployed", "it compares with the published database"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunsFor {
    CodeOrData,
    AnyChange,
    Tests(String),
    CodeOf(&'static str),
    BuiltData,
}

#[derive(Clone, Debug)]
pub struct RepositoryCheck {
    pub name: String,
    pub command: Vec<String>,
    pub needs: Option<&'static str>,
    pub runs_for: RunsFor,
}

fn check(name: &str, runs_for: RunsFor, needs: Option<&'static str>, command: &[&str]) -> RepositoryCheck {
    let command = command.iter().map(|argument| (*argument).to_owned()).collect();
    RepositoryCheck { name: name.to_owned(), command, needs, runs_for }
}

fn data_check(name: &str, needs: Option<&'static str>, package: &str, arguments: &[&str]) -> RepositoryCheck {
    let command = [&["cargo", "run", "--release", "-q", "-p", package, "--"], arguments].concat();
    check(name, RunsFor::BuiltData, needs, &command)
}

pub fn repository_checks<'a>(packages: impl Iterator<Item = &'a str>) -> Vec<RepositoryCheck> {
    let rules = [
        "cargo",
        "test",
        "-p",
        "xtask",
        "--test",
        "agent_instructions",
        "--test",
        "changed_checks",
        "--test",
        "live_api_mentions",
    ];
    let mut checks = vec![
        check("repository-rules", RunsFor::AnyChange, None, &rules),
        check("format", RunsFor::CodeOrData, None, &["cargo", "fmt", "--all", "--check"]),
        check(LINT, RunsFor::CodeOrData, None, &["cargo", "lint"]),
    ];
    checks.extend(packages.map(|name| {
        check(&format!("tests-{name}"), RunsFor::Tests(name.to_owned()), None, &["cargo", "test", "-p", name])
    }));
    checks.push(check(
        "browser-scripts",
        RunsFor::CodeOf("ddo-browser"),
        None,
        &["node", "--test", "crates/ddo-browser/js/*.test.mjs"],
    ));
    let database = "{out}/dataset.db";
    let trimmed_database = "{out}/trimmed.db";
    let fixture_database = "{out}/fixture.db";
    let fixture_data = "crates/ddo-etl/tests/fixtures/data";
    let empty_in_the_fixture = [
        "--allow-empty-table",
        "effect_damage",
        "--allow-empty-table",
        "race_feat_slots",
        "--allow-empty-table",
        "removed_entities",
    ];
    let fixture_integrity = [&["check-db", fixture_database], &empty_in_the_fixture[..]].concat();
    let trim = ["trim-db", "--db", database, "--out", trimmed_database];
    checks.extend([
        data_check("find", None, "ddo-etl", &["find", "Death House", "--data", "data"]),
        data_check("icons", None, "ddo-etl", &["icons", "--data", "data", "--out", "{out}/icons"]),
        data_check("database", None, "ddo-etl", &["build", "--data", "data", "--out", database]),
        data_check("integrity", Some("database"), "xtask", &["check-db", database]),
        data_check("trimmed-database", Some("database"), "xtask", &trim),
        data_check(
            "api",
            Some("trimmed-database"),
            "xtask",
            &["validate-api", "--db", trimmed_database, "--all-details"],
        ),
        data_check("wiki-tooltips", Some("database"), "xtask", &["wiki-tooltips", "--db", database]),
        data_check("fixture-database", None, "ddo-etl", &["build", "--data", fixture_data, "--out", fixture_database]),
        data_check("fixture-integrity", Some("fixture-database"), "xtask", &fixture_integrity),
        data_check("round-trip", None, "xtask", &["round-trip", "--data", "data"]),
    ]);
    checks
}

pub struct RunnableCheck {
    pub name: String,
    pub command: Vec<String>,
    pub needs: Option<&'static str>,
}

fn tests_side_by_side(packages: &[&String]) -> RunnableCheck {
    let selection = packages.iter().flat_map(|package| ["-p".to_owned(), (*package).clone()]);
    let command = ["cargo", "xtask", "test"].map(str::to_owned).into_iter().chain(selection).collect();
    RunnableCheck { name: TESTS.to_owned(), command, needs: None }
}

fn is_among_the_tests_of(check: &RepositoryCheck, tested_packages: &[&String]) -> bool {
    matches!(check.command.as_slice(), [cargo, test, flag, package, ..]
        if [cargo, test, flag] == ["cargo", "test", "-p"] && tested_packages.contains(&package))
}

fn tested_package(check: &RepositoryCheck) -> Option<&String> {
    match &check.runs_for {
        RunsFor::Tests(package) => Some(package),
        _ => None,
    }
}

pub fn runnable_checks(
    chosen: &[&RepositoryCheck],
    skipped: &[RepositoryCheck],
    out_folder: &str,
) -> Vec<RunnableCheck> {
    let (tests, others): (Vec<_>, Vec<_>) = chosen.iter().partition(|check| tested_package(check).is_some());
    let tested_packages = tests.into_iter().filter_map(tested_package).collect::<Vec<_>>();
    let mut runnable = Vec::new();
    if !tested_packages.is_empty() {
        runnable.push(tests_side_by_side(&tested_packages));
    }
    for check in others.into_iter().filter(|check| !is_among_the_tests_of(check, &tested_packages)) {
        let mut command: Vec<_> =
            check.command.iter().map(|argument| argument.replace(OUTPUT_FOLDER, out_folder)).collect();
        if check.name == LINT && !tested_packages.is_empty() {
            command.extend(["--tests-log".to_owned(), format!("{out_folder}/{TESTS}.log")]);
            let unaffected = skipped.iter().filter_map(tested_package);
            command.extend(unaffected.flat_map(|package| ["--unaffected".to_owned(), package.clone()]));
        }
        runnable.push(RunnableCheck { name: check.name.clone(), command, needs: check.needs });
    }
    runnable
}
