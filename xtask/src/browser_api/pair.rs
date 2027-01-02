use super::answer_shapes::answer_shapes;
use super::parity::{answer_differences, Answer, ServerSide};
use super::write_trimmed_database;
use crate::workspace_root;
use anyhow::{ensure, Context, Result};
use ddo_api::AppState;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PAIR_FORMAT: u32 = 1;
const DESCRIPTION_FILE: &str = "latest.json";
const DIFFERENCES_SHOWN: usize = 20;

pub struct ProvenPair {
    description: Value,
    request_count_by_status: BTreeMap<u16, usize>,
}

impl std::fmt::Display for ProvenPair {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let request_count: usize = self.request_count_by_status.values().sum();
        writeln!(formatter, "{request_count} requests answered alike by the server and the browser build")?;
        for (status, count) in &self.request_count_by_status {
            writeln!(formatter, "  {status}: {count}")?;
        }
        write!(formatter, "{:#}", self.description)
    }
}

pub fn write_proven_pair(full_database: &Path, api_commit: &str, output_directory: &Path) -> Result<ProvenPair> {
    remove_earlier_pair(output_directory)?;
    let scratch = tempfile::tempdir()?;
    let trimmed_database = scratch.path().join("trimmed.db");
    write_trimmed_database(full_database, &trimmed_database)?;

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let server = runtime.block_on(ServerSide::over(full_database, api_commit))?;
    let shapes_file = scratch.path().join("answer-shapes.json");
    std::fs::write(&shapes_file, serde_json::to_vec(&answer_shapes(&server.document)?)?)?;

    let packed_files = scratch.path().join("files");
    let packed = packed_pair(&browser_api_module()?, &trimmed_database, &shapes_file, &packed_files)?;
    let description = pair_description(packed, full_database, api_commit)?;

    let browser_answers = browser_answers(&server, &description, &packed_files, scratch.path())?;
    let differences = answer_differences(&server.expected_answers, &browser_answers);
    ensure!(
        differences.is_empty(),
        "the server and the browser build answer {} of {} requests differently, so no pair was written:\n{}",
        differences.len(),
        server.expected_answers.len(),
        differences.iter().take(DIFFERENCES_SHOWN).cloned().collect::<Vec<_>>().join("\n")
    );

    for part in ["api", "database"] {
        let file = description[part]["file"].as_str().context("a packed file has no name")?;
        std::fs::copy(packed_files.join(file), output_directory.join(file))?;
    }
    std::fs::write(output_directory.join(DESCRIPTION_FILE), format!("{description:#}\n"))?;

    let mut request_count_by_status = BTreeMap::new();
    for answer in &browser_answers {
        *request_count_by_status.entry(answer.status).or_default() += 1;
    }
    Ok(ProvenPair { description, request_count_by_status })
}

fn remove_earlier_pair(output_directory: &Path) -> Result<()> {
    std::fs::create_dir_all(output_directory)?;
    let earlier_files =
        std::fs::read_dir(output_directory)?.map(|entry| Ok(entry?.path())).collect::<Result<Vec<_>>>()?;
    for path in &earlier_files {
        ensure!(is_pair_file(path), "{} is no part of a pair; choose another directory", path.display());
    }
    for path in earlier_files {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn is_pair_file(path: &Path) -> bool {
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    file_name == DESCRIPTION_FILE
        || (file_name.ends_with(".bin") && (file_name.starts_with("api-") || file_name.starts_with("database-")))
}

fn browser_api_module() -> Result<PathBuf> {
    let target = "wasm32-unknown-emscripten";
    let build_script = workspace_root().join("crates/ddo-browser/with-emscripten.sh");
    let mut build = Command::new(build_script);
    build.args(["cargo", "build", "--locked", "--profile", "browser", "--target", target, "-p", "ddo-browser"]);
    printed_by(&mut build)?;

    let mut metadata = Command::new("cargo");
    metadata.args(["metadata", "--no-deps", "--format-version", "1"]);
    let metadata: Value = serde_json::from_slice(&printed_by(&mut metadata)?)?;
    let target_directory = metadata["target_directory"].as_str().context("cargo names no target directory")?;
    Ok([target_directory, target, "browser", "ddo-browser.js"].iter().collect())
}

fn packed_pair(api_module: &Path, database: &Path, shapes_file: &Path, packed_files: &Path) -> Result<Value> {
    let mut pack = Command::new("node");
    pack.arg(browser_script("pack.mjs")).arg("--api").arg(api_module).arg("--database").arg(database);
    pack.arg("--answer-shapes").arg(shapes_file).arg("--out").arg(packed_files);
    serde_json::from_slice(&printed_by(&mut pack)?).context("reading what pack.mjs printed")
}

fn pair_description(packed: Value, full_database: &Path, api_commit: &str) -> Result<Value> {
    let state = AppState::open(full_database)?;
    Ok(json!({
        "format": PAIR_FORMAT,
        "api": packed["api"],
        "database": packed["database"],
        "api_commit": api_commit,
        "schema_version": state.schema_version(),
        "dataset": state.dataset_version(),
        "answer_shapes": packed["answer_shapes"],
        "earlier_pairs": [],
        "kept_files": [],
    }))
}

fn browser_answers(
    server: &ServerSide,
    description: &Value,
    packed_files: &Path,
    scratch: &Path,
) -> Result<Vec<Answer>> {
    let description_file = scratch.join("description.json");
    std::fs::write(&description_file, serde_json::to_vec(description)?)?;
    let requests: Vec<&str> = server.expected_answers.iter().map(|expected| expected.request.as_str()).collect();
    let requests_file = scratch.join("requests.json");
    std::fs::write(&requests_file, serde_json::to_vec(&requests)?)?;
    let answers_directory = scratch.join("answers");

    let mut answers = Command::new("node");
    answers.arg(browser_script("answers.mjs")).arg("--description").arg(description_file);
    answers.arg("--files").arg(packed_files).arg("--requests").arg(requests_file);
    answers.arg("--out").arg(&answers_directory);
    printed_by(&mut answers)?;

    let heads: Vec<Value> = serde_json::from_slice(&std::fs::read(answers_directory.join("heads.json"))?)?;
    heads
        .iter()
        .enumerate()
        .map(|(position, head)| {
            Ok(Answer {
                status: head["status"].as_u64().context("an answer has no status")?.try_into()?,
                location: head["location"].as_str().map(str::to_string),
                body: std::fs::read(answers_directory.join(format!("{position}.body")))?,
            })
        })
        .collect()
}

fn browser_script(file_name: &str) -> PathBuf {
    workspace_root().join("crates/ddo-browser/js").join(file_name)
}

fn printed_by(command: &mut Command) -> Result<Vec<u8>> {
    let output = command
        .current_dir(workspace_root())
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {command:?}"))?;
    ensure!(output.status.success(), "{command:?} failed with {}", output.status);
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_names(folder: &Path) -> Vec<String> {
        let entries = std::fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_run_that_fails_leaves_no_earlier_pair_behind() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["latest.json", "api-0123456789abcdef.bin", "database-0123456789abcdef.bin"] {
            std::fs::write(folder.path().join(name), "earlier").unwrap();
        }
        let missing_database = folder.path().join("missing.db");
        assert!(write_proven_pair(&missing_database, "a-commit", folder.path()).is_err());
        assert_eq!(file_names(folder.path()), Vec::<String>::new());
    }

    #[test]
    fn a_directory_holding_anything_else_is_left_as_it_is() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["latest.json", "notes.txt"] {
            std::fs::write(folder.path().join(name), "kept").unwrap();
        }
        let outcome = write_proven_pair(&folder.path().join("missing.db"), "a-commit", folder.path());
        assert!(format!("{:#}", outcome.err().unwrap()).contains("notes.txt is no part of a pair"));
        assert_eq!(file_names(folder.path()), ["latest.json", "notes.txt"]);
    }
}
