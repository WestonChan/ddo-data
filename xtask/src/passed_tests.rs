use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct PassedTests {
    names_by_program: BTreeSet<(String, String)>,
}

fn program_started_by(line: &str) -> Option<String> {
    let (source, program) = line.trim_start().strip_prefix("Running ")?.rsplit_once(" (")?;
    let file_name = program.strip_suffix(')')?.rsplit('/').next()?;
    let (name, _) = file_name.rsplit_once('-')?;
    let kind = match source.strip_prefix("unittests ") {
        Some("src/lib.rs") => "--lib",
        Some(_) => "--bin",
        None => "--test",
    };
    Some(format!("{kind} {name}"))
}

impl PassedTests {
    pub(crate) fn in_log(log: &str) -> Self {
        let mut program = None;
        let mut names_by_program = BTreeSet::new();
        for line in log.lines() {
            if let Some(started) = program_started_by(line) {
                program = Some(started);
            } else if let (Some(program), Some(result)) = (&program, line.strip_prefix("test ")) {
                if let Some((name, outcome)) = result.rsplit_once(" ... ") {
                    let name = name.strip_suffix(" - should panic").unwrap_or(name);
                    let test = (program.clone(), name.to_owned());
                    if outcome == "ok" {
                        names_by_program.insert(test);
                    } else {
                        names_by_program.remove(&test);
                    }
                }
            }
        }
        Self { names_by_program }
    }

    pub(crate) fn contain(&self, crate_name: &str, test_target: &[&str], test_name: &str) -> bool {
        let program = match test_target {
            ["--lib"] => format!("--lib {}", crate_name.replace('-', "_")),
            target => target.join(" "),
        };
        self.names_by_program.contains(&(program, test_name.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::PassedTests;

    const LOG: &str = "
     Running unittests src/lib.rs (target/debug/deps/ddo_etl-0fe51c06dd1bd5ec)

running 4 tests
test groupings::passes ... ok
test groupings::panics - should panic ... ok
test groupings::fails ... FAILED
test groupings::waits ... ignored
     Running unittests src/main.rs (target/debug/deps/xtask-1b0d)
test guards::passes ... ok
     Running tests/api.rs (/elsewhere/target/debug/deps/api-d95d)
test search::passes ... ok
test search::fails_later ... ok
     Running tests/api.rs (/elsewhere/target/debug/deps/api-77aa)
test search::fails_later ... FAILED
";

    #[test]
    fn a_guard_counts_only_where_the_log_shows_it_passed_in_its_own_program() {
        let passed = PassedTests::in_log(LOG);
        for (crate_name, target, test_name, expected) in [
            ("ddo-etl", &["--lib"][..], "groupings::passes", true),
            ("ddo-etl", &["--lib"], "groupings::panics", true),
            ("ddo-etl", &["--lib"], "groupings::fails", false),
            ("ddo-etl", &["--lib"], "groupings::waits", false),
            ("ddo-etl", &["--lib"], "groupings::renamed", false),
            ("ddo-api", &["--lib"], "groupings::passes", false),
            ("xtask", &["--bin", "xtask"], "guards::passes", true),
            ("xtask", &["--lib"], "guards::passes", false),
            ("ddo-api", &["--test", "api"], "search::passes", true),
            ("ddo-api", &["--test", "search"], "search::passes", false),
            ("ddo-api", &["--test", "api"], "search::fails_later", false),
        ] {
            assert_eq!(passed.contain(crate_name, target, test_name), expected, "{crate_name} {target:?} {test_name}");
        }
        assert!(!PassedTests::default().contain("ddo-api", &["--test", "api"], "search::passes"));
    }
}
