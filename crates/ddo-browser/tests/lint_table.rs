use std::collections::BTreeMap;
use std::path::Path;

const LINTS_THIS_CRATE_SETS_ITSELF: [(&str, &str); 3] = [
    ("clippy.undocumented_unsafe_blocks", "deny"),
    ("rust.unsafe_code", "deny"),
    ("rust.unsafe_op_in_unsafe_fn", "deny"),
];

fn lint_levels(manifest: &str, table_path: &[&str]) -> BTreeMap<String, String> {
    let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest);
    let document: toml::Table = std::fs::read_to_string(manifest_path).unwrap().parse().unwrap();
    let lints = table_path.iter().fold(&toml::Value::Table(document), |table, key| &table[key]).clone();
    let tools = lints.as_table().unwrap();
    tools
        .iter()
        .flat_map(|(tool, levels)| {
            levels
                .as_table()
                .unwrap()
                .iter()
                .map(move |(lint, level)| (format!("{tool}.{lint}"), level.as_str().unwrap().to_string()))
        })
        .collect()
}

#[test]
fn this_crate_holds_the_workspace_lints_and_differs_only_on_unsafe_code() {
    let mut expected = lint_levels("../../Cargo.toml", &["workspace", "lints"]);
    assert_eq!(expected["rust.unsafe_code"], "forbid");
    for (lint, level) in LINTS_THIS_CRATE_SETS_ITSELF {
        expected.insert(lint.to_string(), level.to_string());
    }
    assert_eq!(lint_levels("Cargo.toml", &["lints"]), expected);
}
