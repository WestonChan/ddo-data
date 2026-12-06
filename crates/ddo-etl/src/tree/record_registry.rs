macro_rules! declared_records {
    ($($record:ty,)+ $(; test_only { $($test_record:ty,)+ })?) => {
        mod registered {
            pub(crate) trait Registered {}
        }

        $(
            impl registered::Registered for $record {}
        )+

        $($(
            #[cfg(test)]
            impl registered::Registered for $test_record {}
        )+)?

        pub(crate) trait DeclaredRecord: registered::Registered {
            fn declared_columns() -> Vec<(&'static str, Vec<&'static str>)>;
        }

        pub(crate) fn declared_record_columns() -> std::collections::BTreeMap<String, std::collections::BTreeSet<String>> {
            let mut declared: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> = std::collections::BTreeMap::new();
            $(
                for (table, columns) in <$record as DeclaredRecord>::declared_columns() {
                    declared.entry(table.to_string()).or_default().extend(columns.into_iter().map(str::to_string));
                }
            )+
            declared
        }
    };
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[test]
    fn record_registration_is_enforced_by_the_compiler() {
        let registry = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tree/record_registry.rs");
        let registry_source = std::fs::read_to_string(registry).unwrap();
        let registry_source = registry_source.split("\n#[cfg(test)]\nmod tests").next().unwrap();
        for (name, extra, expected_error) in [
            ("registered", "", None),
            ("unlisted", "struct Forgotten; impl registry::DeclaredRecord for Forgotten { fn declared_columns() -> Vec<(&'static str, Vec<&'static str>)> { vec![(\"things\", vec![\"name\"])] } }", Some("E0277")),
            ("forge_registration", "struct Forgotten; impl registry::registered::Registered for Forgotten {}", Some("E0603")),
            ("duplicate_alias", "", Some("E0119")),
            ("attributed_record", "", Some("no rules expected")),
        ] {
            let registration = match name {
                "duplicate_alias" => "super::Listed, super::Alias,",
                "attributed_record" => "#[cfg(test)] super::Listed,",
                _ => "super::Listed,",
            };
            let source = format!("mod registry {{ {registry_source} declared_records! {{ {registration} }} }} struct Listed; type Alias = Listed; impl registry::DeclaredRecord for Listed {{ fn declared_columns() -> Vec<(&'static str, Vec<&'static str>)> {{ vec![(\"things\", vec![\"name\"])] }} }} {extra} fn main() {{ assert_eq!(registry::declared_record_columns()[\"things\"].iter().cloned().collect::<Vec<_>>(), [\"name\"]); }}");
            let output = tempfile::tempdir().unwrap();
            let mut compiler = Command::new("rustc")
                .args(["--edition=2021", "--cfg", "test", "--error-format=json", "--crate-name", name, "--out-dir"])
                .arg(output.path()).arg("-")
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            compiler.stdin.take().unwrap().write_all(source.as_bytes()).unwrap();
            let result = compiler.wait_with_output().unwrap();
            let errors = String::from_utf8(result.stderr).unwrap();
            if let Some(expected) = expected_error {
                assert!(!result.status.success(), "{name}: unregistered record compiled");
                let diagnostics = errors.lines().filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok()).collect::<Vec<_>>();
                if name == "attributed_record" {
                    assert!(diagnostics.iter().all(|error| !matches!(error["code"]["code"].as_str(), Some("E0277" | "E0603" | "E0119"))), "{name}: unexpected registration error: {errors}");
                    assert!(diagnostics.iter().any(|error| error["message"].as_str().is_some_and(|message| message.starts_with(expected))), "{name}: expected macro rejection, got {errors}");
                } else {
                    assert!(diagnostics.iter().any(|error| error["code"]["code"] == expected), "{name}: expected {expected}, got {errors}");
                }
            } else {
                assert!(result.status.success(), "{name}: {errors}");
                assert!(Command::new(output.path().join(name)).status().unwrap().success());
            }
        }
    }
}
