mod comments;
mod development;
mod passed_tests;
mod side_by_side_tests;
mod verification;

use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, Subcommand};
use comments::{comments_in, without_comments};
use passed_tests::PassedTests;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;
use walkdir::WalkDir;
use xtask::api_validation::validate_api;
use xtask::browser_api::{write_proven_pair, write_trimmed_database};
use xtask::golden_refresh::{golden_merge_changes, golden_sample, merge_golden, SampleRequest};
use xtask::integrity::{integrity_report, IntegrityOptions};
use xtask::maetrim_notice::{notice_action, PublishedFiles};
use xtask::response_examples::{write_response_examples, write_v1_detail_snapshot, EXAMPLE_REQUESTS};
use xtask::wiki_tooltips::check_wiki_tooltips;
use xtask::workspace_root;

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    Lint {
        #[arg(long, help = "What cargo test printed for this code; a guard it shows as passed is not run again")]
        tests_log: Option<PathBuf>,
        #[arg(long = "unaffected", help = "A crate the change cannot affect, whose guards need not run; repeatable")]
        unaffected_crates: Vec<String>,
    },
    #[command(about = "Build and serve a local API, rebuilding authored data after edits")]
    Dev {
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
        #[arg(long, default_value_t = 0)]
        port: u16,
    },
    #[command(about = "Run verification checks and save their logs and timing report")]
    Verify {
        #[arg(long, default_value = "target/verification")]
        out: PathBuf,
        #[arg(
            long,
            conflicts_with_all = ["full_data", "baseline", "allowed_empty_tables"],
            help = "Run only the checks that the difference from --base can affect, and say why"
        )]
        changed: bool,
        #[arg(long, requires = "changed", default_value = "origin/main")]
        base: String,
        #[arg(long, requires = "changed", help = "Print the choice without running it")]
        list: bool,
        #[arg(long)]
        full_data: bool,
        #[arg(long, requires = "full_data")]
        baseline: Option<PathBuf>,
        #[arg(long = "allow-empty-table", requires = "full_data")]
        allowed_empty_tables: Vec<String>,
    },
    #[command(about = "Test packages compiled as CI compiles them, a few test programs side by side")]
    Test {
        #[arg(short, long = "package", required = true)]
        packages: Vec<String>,
    },
    NoComments {
        #[arg(long)]
        fix: bool,
    },
    RefreshExamples {
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    SnapshotV1Details {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    ValidateApi {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        all_details: bool,
    },
    CheckRedirects {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        deployed: Option<PathBuf>,
        #[arg(long)]
        today: Option<String>,
    },
    DiffDb {
        first: PathBuf,
        second: PathBuf,
        #[arg(long)]
        by_slug: bool,
        #[arg(
            long,
            help = "Crawl this API using its /v1/dump.sqlite identities (fetched and cached under target/ by dataset SHA); the first database remains the table baseline"
        )]
        against_api: Option<String>,
    },
    RoundTrip {
        #[arg(long = "data")]
        data_dir: PathBuf,
    },
    UpstreamParity {
        #[arg(long)]
        source: PathBuf,
        #[arg(long = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        write_db: Option<PathBuf>,
    },
    WikiTooltips {
        #[arg(long)]
        db: PathBuf,
    },
    #[command(
        about = "Write a browser reading list of served effect lines",
        long_about = "Choose modern owners that add missing or stale golden coverage, or name owners and effects for a targeted browser re-read. The command reads a built database and writes target/tooltip_sample.json by default; it never fetches the wiki."
    )]
    GoldenSample {
        #[arg(long, help = "Built database to sample")]
        db: PathBuf,
        #[arg(long, default_value_t = 20, help = "Maximum number of automatically selected owners")]
        count: usize,
        #[arg(long, default_value_t = 90, help = "Skip ordinary samples read within this many days")]
        fresh_days: i64,
        #[arg(long = "item", help = "Include an exact item name; repeatable")]
        items: Vec<String>,
        #[arg(long = "augment", help = "Include an exact augment name; repeatable")]
        augments: Vec<String>,
        #[arg(long = "set", help = "Include an exact set name; repeatable")]
        sets: Vec<String>,
        #[arg(long = "effect", help = "Sample modern owners carrying an exact effect name; repeatable")]
        effects: Vec<String>,
        #[arg(
            long = "effect-like",
            help = "Sample modern owners carrying an effect matching a SQL LIKE pattern; repeatable"
        )]
        effect_likes: Vec<String>,
        #[arg(long, help = "Write the reading list to this JSON path")]
        out: Option<PathBuf>,
    },
    #[command(
        about = "Merge a browser reader's golden entries",
        long_about = "Validate browser-read golden entries and replace matching owners in xtask/data/tooltip_golden.json. A re-read replaces its entire owner entry, so old recorded differences are dropped unless the input still records them."
    )]
    GoldenMerge {
        #[arg(help = "JSON file containing items, augments or sets in golden entry shape")]
        file: PathBuf,
    },
    #[command(
        about = "Build the browser's API and database, compare their answers with the server's, and describe the pair"
    )]
    BrowserApi {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        api_commit: String,
        #[arg(long, help = "Directory for the two files and latest.json; earlier ones in it are removed first")]
        out: PathBuf,
    },
    #[command(about = "Write the database the browser downloads: the served tables, without build times")]
    TrimDb {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    #[command(about = "Decide whether Maetrim's new data files need an issue, and write its title and text")]
    MaetrimNotice {
        #[arg(long, help = "The commit in data/upstream/commit.toml")]
        imported: String,
        #[arg(long, help = "His newest commit that changes Output/DataFiles")]
        published: String,
        #[arg(long)]
        published_on: String,
        #[arg(long, help = "His BuildInfo.h at the published commit; may be empty")]
        build_info: PathBuf,
        #[arg(long, help = "git diff --name-status --no-renames between the two commits")]
        changed_files: PathBuf,
        #[arg(long, help = "Every issue of this repository, as pages from gh api --paginate --slurp")]
        issues: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    #[command(about = "Move complete hand-ins to vendor offers in a built database")]
    MoveHandIns {
        #[arg(long)]
        db: PathBuf,
    },
    #[command(about = "Check database integrity")]
    CheckDb {
        db: PathBuf,
        #[arg(long = "allow-empty-table")]
        allowed_empty_tables: Vec<String>,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Task::Verify { out, changed: true, base, list, .. } => verification::verify_changes(&out, &base, list),
        Task::Verify { out, full_data, baseline, allowed_empty_tables, .. } => {
            verification::verify_workspace(&out, full_data, baseline.as_deref(), &allowed_empty_tables)
        }
        Task::Test { packages } => side_by_side_tests::test_packages(&packages),
        Task::Dev { data_dir, port } => development::develop_api(data_dir, port),
        Task::Lint { tests_log, unaffected_crates } => {
            xtask::data_file_lints::deny_retired_mapper_identifiers(&workspace_root().join("crates/ddo-etl/src/tree"))?;
            deny_clippy_warnings()?;
            ddo_etl::tree::schemas::validate_source_fields(&workspace_root().join("data"))?;
            ddo_etl::tree::schemas::validate_column_coverage()?;
            deny_invalid_data_files()?;
            deny_data_schema_drift()?;
            let passed_tests = match tests_log {
                Some(path) => PassedTests::in_log(&std::fs::read_to_string(&path)?),
                None => PassedTests::default(),
            };
            deny_contract_or_scale_regressions(&passed_tests, &unaffected_crates)?;
            deny_comments()
        }
        Task::NoComments { fix: false } => deny_comments(),
        Task::NoComments { fix: true } => strip_workspace_comments(),
        Task::RefreshExamples { db: db_path, out: examples_dir } => {
            refresh_response_examples(db_path.as_deref(), examples_dir)
        }
        Task::SnapshotV1Details { db, out } => {
            println!("wrote {} v1 details to {}", write_v1_detail_snapshot(&db, &out)?, out.display());
            Ok(())
        }
        Task::ValidateApi { db, all_details } => {
            let (routes, responses) = validate_api(&db, all_details)?;
            println!("validated {responses} real responses across {routes} JSON routes");
            Ok(())
        }
        Task::CheckRedirects { db, deployed, today } => {
            let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY;
            let db = rusqlite::Connection::open_with_flags(db, flags)?;
            let deployed = deployed.map(|path| rusqlite::Connection::open_with_flags(path, flags)).transpose()?;
            let violations =
                xtask::redirect_checks::redirect_check_violations(&db, deployed.as_ref(), today.as_deref())?;
            ensure!(violations.is_empty(), "{}", violations.join("\n"));
            println!("redirect dates and deployed slugs: ok");
            Ok(())
        }
        Task::DiffDb { first, second, by_slug, against_api } => {
            let report = if by_slug {
                xtask::diff_db::diff_databases_by_slug_against_api(&first, &second, against_api.as_deref())?
            } else {
                xtask::diff_db::diff_databases_against_api(&first, &second, against_api.as_deref())?
            };
            println!("{report}");
            ensure!(report.is_equal(), "database differences found");
            Ok(())
        }
        Task::RoundTrip { data_dir } => xtask::round_trip::verify_round_trip(&data_dir),
        Task::UpstreamParity { source, data_dir, write_db } => {
            let differences = xtask::upstream_parity::upstream_parity(&source, &data_dir, write_db.as_deref())?;
            for difference in &differences {
                println!("{difference}");
            }
            println!("{} upstream parity differences", differences.len());
            ensure!(differences.is_empty(), "upstream parity differences found");
            Ok(())
        }
        Task::WikiTooltips { db } => {
            let report = check_wiki_tooltips(&db)?;
            println!("{report}");
            Ok(())
        }
        Task::GoldenSample { db, count, fresh_days, items, augments, sets, effects, effect_likes, out } => {
            let sample =
                golden_sample(&db, &SampleRequest { count, fresh_days, items, augments, sets, effects, effect_likes })?;
            let out = out.unwrap_or_else(|| workspace_root().join("target/tooltip_sample.json"));
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&out, format!("{}\n", serde_json::to_string_pretty(&sample)?))?;
            println!(
                "wrote {} items, {} augments and {} sets to {}",
                sample["items"].as_array().unwrap().len(),
                sample["augments"].as_array().unwrap().len(),
                sample["sets"].as_array().unwrap().len(),
                out.display()
            );
            Ok(())
        }
        Task::GoldenMerge { file } => {
            let golden_path = workspace_root().join("xtask/data/tooltip_golden.json");
            let old: serde_json::Value = serde_json::from_slice(&std::fs::read(&golden_path)?)?;
            let incoming: serde_json::Value = serde_json::from_slice(&std::fs::read(&file)?)?;
            let changes = golden_merge_changes(&old, &incoming)?;
            let merged = merge_golden(old.clone(), incoming)?;
            std::fs::write(&golden_path, format!("{}\n", serde_json::to_string_pretty(&merged)?))?;
            println!("merged {} into {}\n{}", file.display(), golden_path.display(), changes.join("\n"));
            Ok(())
        }
        Task::BrowserApi { db, api_commit, out } => {
            println!("{}", write_proven_pair(&db, &api_commit, &out)?);
            Ok(())
        }
        Task::TrimDb { db, out } => write_trimmed_database(&db, &out),
        Task::MaetrimNotice { imported, published, published_on, build_info, changed_files, issues, out } => {
            let action = notice_action(
                &PublishedFiles {
                    imported_commit: &imported,
                    published_commit: &published,
                    published_on: &published_on,
                    build_info: &std::fs::read(build_info)?,
                    changed_file_listing: &std::fs::read_to_string(changed_files)?,
                },
                &serde_json::from_slice(&std::fs::read(issues)?)?,
            )?;
            std::fs::write(out, action.to_json().to_string())?;
            Ok(())
        }
        Task::MoveHandIns { db } => {
            let mut db = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            let moved = ddo_etl::build::hand_ins::move_hand_ins(&mut db)?;
            for entry in &moved {
                println!("{entry}");
            }
            println!("Moved {} hand-ins", moved.len());
            Ok(())
        }
        Task::CheckDb { db: db_path, allowed_empty_tables } => check_database_integrity(&db_path, allowed_empty_tables),
    }
}

fn deny_invalid_data_files() -> Result<()> {
    let data_root = workspace_root().join("data");
    for entry in WalkDir::new(&data_root) {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|extension| extension != "toml") {
            continue;
        }
        for (index, line) in std::fs::read_to_string(path)?.lines().enumerate() {
            if let Some((field, _)) = line.split_once(" = ") {
                let field = field.trim();
                ensure!(
                    !field.ends_with("_id")
                        && !matches!(
                            field,
                            "id" | "sort_order" | "owner_kind" | "source_kind" | "table" | "provenance"
                        ),
                    "{}:{}: data field {field} belongs in a name relation or folder",
                    path.display(),
                    index + 1
                );
            }
        }
    }
    let mut db = rusqlite::Connection::open_in_memory()?;
    ddo_etl::tree::build_from_data(&data_root, &mut db)?;
    let violations = xtask::home_types::stat_home_violations(&db, ddo_model::bonus_type_wording::STAT_HOME_TYPES)?;
    ensure!(violations.is_empty(), "{}", violations.join("\n"));
    let violations = xtask::redirect_checks::redirect_check_violations(&db, None, None)?;
    ensure!(violations.is_empty(), "{}", violations.join("\n"));
    ddo_etl::tree::schemas::validate_unpopulated_columns(&db)
}

fn deny_data_schema_drift() -> Result<()> {
    for (folder, expected_files) in ddo_etl::tree::schemas::generated_folder_contents()? {
        let folder_root = workspace_root().join("data").join(folder);
        for entry in std::fs::read_dir(&folder_root).with_context(|| format!("reading {}", folder_root.display()))? {
            let path = entry?.path();
            let file_name = path.file_name().and_then(|name| name.to_str()).context("generated name is not UTF-8")?;
            ensure!(expected_files.contains_key(file_name), "{} is obsolete; run ddo-etl export", path.display());
        }
        for (file_name, expected) in expected_files {
            let path = folder_root.join(file_name);
            let actual = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
            ensure!(actual == expected, "{} is stale; run ddo-etl export", path.display());
        }
    }
    ddo_etl::tree::schemas::validate_taplo_config(&workspace_root())?;
    Ok(())
}

fn refresh_response_examples(db_path: Option<&Path>, examples_dir: Option<PathBuf>) -> Result<()> {
    let examples_dir = examples_dir.unwrap_or_else(|| workspace_root().join("crates/ddo-api/docs/examples/v1"));
    let built_db_file;
    let db_path = match db_path {
        Some(db_path) => db_path,
        None => {
            built_db_file = tempfile::NamedTempFile::new()?;
            let data_dir = workspace_root().join("data");
            println!("building {} into {}", data_dir.display(), built_db_file.path().display());
            let mut db = rusqlite::Connection::open(built_db_file.path())?;
            ddo_etl::tree::build_from_data(&data_dir, &mut db)?;
            built_db_file.path()
        }
    };
    for written_example in write_response_examples(db_path, EXAMPLE_REQUESTS, &examples_dir)? {
        println!("{:<28} {:>6} bytes", written_example.file_name, written_example.size_bytes);
    }
    Ok(())
}

fn check_database_integrity(db_path: &Path, allowed_empty_tables: Vec<String>) -> Result<()> {
    let db = rusqlite::Connection::open_with_flags(db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("opening {}", db_path.display()))?;
    let options = IntegrityOptions { allowed_empty_tables };
    let report = integrity_report(&db, &options)?;
    println!("{report}");
    let failed_check_names = report.failed_hard_check_names();
    if !failed_check_names.is_empty() {
        bail!("{} HARD integrity check(s) failed: {}", failed_check_names.len(), failed_check_names.join(", "));
    }
    Ok(())
}

fn deny_clippy_warnings() -> Result<()> {
    let whole_workspace = ["--workspace", "--all-targets"].as_slice();
    let browser_shape = ["-p", "ddo-api", "-p", "ddo-browser", "--lib", "--no-default-features"].as_slice();
    for checked_code in [whole_workspace, browser_shape] {
        let clippy_status = Command::new("cargo")
            .arg("clippy")
            .args(checked_code)
            .args(["--", "-D", "warnings"])
            .status()
            .context("running cargo clippy")?;
        ensure!(clippy_status.success(), "clippy failed on {}", checked_code.join(" "));
    }
    Ok(())
}

fn deny_contract_or_scale_regressions(passed_tests: &PassedTests, unaffected_crates: &[String]) -> Result<()> {
    let mut failures = Vec::new();
    let mut guards_by_target: BTreeMap<(&str, &[&str]), Vec<&str>> = BTreeMap::new();
    for (crate_name, test_target, test_name) in [
        ("xtask", &["--bin", "xtask"][..], "contract_guard_tests::contract_guard_requires_a_passing_test"),
        ("xtask", &["--bin", "xtask"][..], "contract_guard_tests::contract_guard_requires_every_named_test"),
        ("xtask", &["--bin", "xtask"][..], "contract_guard_tests::contract_guard_rejects_a_failed_process"),
        (
            "xtask",
            &["--lib"][..],
            "integrity::served_amount_tests::text_checks_use_fixed_query_counts_for_one_and_fifty_effects_and_owners",
        ),
        (
            "xtask",
            &["--test", "integrity"][..],
            "digit_warnings_classify_unmodelled_numbers_without_duplicate_literal_findings",
        ),
        ("xtask", &["--test", "integrity"][..], "fixed_template_types_share_the_served_hidden_type_rule"),
        ("xtask", &["--lib"][..], "integrity::weapon_ability_tests::weapon_ability_rejoin_orders_the_aggregate"),
        ("ddo-etl", &["--test", "build"][..], "held_member_lines_keep_their_targeted_family_names"),
        ("ddo-etl", &["--lib"][..], "groupings::tests::index_uses_two_queries_for_one_and_fifty_effects"),
        (
            "ddo-etl",
            &["--lib"][..],
            "build::corrections::tests::pending_line_bonuses_match_stored_lines_and_owner_bonuses_in_one_query",
        ),
        ("ddo-etl", &["--lib"][..], "tree::build::file_name_tests::pseudo_pack_names_cannot_be_real_packs"),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::build::file_name_tests::pack_release_prefixes_preserve_identity_and_reject_mismatched_folders",
        ),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::layout::tests::filigree_sets_keep_all_members_together_and_resolve_existing_aliases",
        ),
        ("ddo-etl", &["--lib"][..], "tree::layout::tests::source_records_and_rewards_share_their_resolved_folders"),
        ("ddo-api", &["--test", "api"][..], "list_parameter_docs_share_descriptions_and_match_runtime_sort_fields"),
        ("ddo-api", &["--lib"][..], "request_paths::tests::nested_routes_require_an_explicit_enumerator"),
        ("ddo-api", &["--test", "api"][..], "search::a_name_with_its_words_reversed_finds_the_same_rows_on_every_list"),
        ("ddo-api", &["--test", "api"][..], "search::fixture_card_text_agrees_with_every_served_record_in_both_directions"),
        ("ddo-api", &["--test", "api"][..], "search::matching_filters::matching_filters_agree_with_every_menu"),
        ("ddo-api", &["--test", "api"][..], "matching_filters_query_count_does_not_grow_with_values"),
        ("ddo-api", &["--lib"][..], "query_plans::each_card_search_reads_the_stored_texts_once_whatever_is_typed"),
        ("ddo-api", &["--lib"][..], "query_plans::a_long_typed_word_costs_no_more_than_a_short_one"),
        ("ddo-api", &["--lib"][..], "query_plans::matching_a_bonus_or_words_does_work_in_proportion_to_the_items"),
        ("ddo-api", &["--test", "api"][..], "item_match_query_count_is_fixed_for_summary_and_full_pages"),
        ("ddo-api", &["--test", "api"][..], "each_socket_choice_path_matches_without_the_other_paths"),
        ("ddo-api", &["--test", "api"][..], "item_match_pages_and_fallbacks_agree_for_every_fixture_item_and_slot_kind"),
        ("ddo-api", &["--lib"][..], "routes::v1::items::slot_choices::tests::each_kind_matches_the_list_and_counts_distinct_choices_for_every_fixture_item"),
        ("ddo-api", &["--lib"][..], "routes::v1::items::slot_choices::tests::reachable_slot_types_agree_with_choice_paths_for_every_fixture_item"),
        ("ddo-api", &["--lib"][..], "routes::v1::items::slot_choices::tests::reachable_slot_types_agree_with_choice_paths_for_every_authored_item"),
        ("ddo-api", &["--test", "api"][..], "introduction_names_served_routes_and_match_parameters"),
        (
            "ddo-api",
            &["--test", "vocabulary_filters"][..],
            "every_vocabulary_filter_rejects_an_unknown_value_naming_its_accepted_values",
        ),
        ("ddo-api", &["--lib"][..], "routes::v1::matching_filters::tests::every_filter_accepts_every_value_its_menu_offers"),
        ("ddo-api", &["--test", "vocabulary_filters"][..], "every_string_filter_on_a_list_declares_its_menu"),
        ("ddo-api", &["--test", "api"][..], "effect_name_flags_cover_filters_and_exempt_declared_match_controls"),
        ("ddo-api", &["--test", "api"][..], "every_declared_effect_name_parameter_resolves_aliases"),
        ("ddo-api", &["--test", "api"][..], "augment_socket_lists_agree_with_item_matches"),
        ("ddo-api", &["--test", "api"][..], "augment_match_filters_apply_to_each_row"),
        ("ddo-api", &["--test", "api"][..], "crafting_slot_lists_agree_with_item_matches"),
        ("ddo-api", &["--test", "api"][..], "random_effect_lists_agree_with_item_matches"),
        ("ddo-etl", &["--test", "data_rejections"][..], "stat_aliases_read_one_amount_without_a_canonical_template"),
        ("ddo-api", &["--test", "api"][..], "item_pack_query_count_does_not_grow_with_rows_or_sources"),
        ("ddo-api", &["--test", "api"][..], "item_full_page_query_count_does_not_grow_with_rows"),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::every_value_vocabulary_avoids_correlated_table_scans",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::every_value_vocabulary_validates_without_counting",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::membership_validation_lists_on_failure_and_batches_repeated_values",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::nullable_vocabulary_columns_never_break_validation",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::unresolved_entity_vocabulary_values_are_bad_requests",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::static_vocabularies_preserve_quoted_names_and_allow_empty_lists",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "routes::v1::vocabularies::vocabulary_tests::membership_preserves_exact_case_with_case_insensitive_columns",
        ),
        ("ddo-api", &["--lib"][..], "query::vocabulary_filter_tests::both_extractors_limit_distinct_search_words"),
        (
            "ddo-api",
            &["--lib"][..],
            "query::vocabulary_filter_tests::declared_vocabulary_filters_validate_repeated_and_optional_values",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "query::vocabulary_filter_tests::both_query_extractors_require_vocabulary_validation",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "query::vocabulary_filter_tests::entity_filters_resolve_current_redirected_and_numeric_addresses",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "query::vocabulary_filter_tests::vocabulary_declarations_reject_mismatched_entity_fields",
        ),
        (
            "ddo-api",
            &["--lib"][..],
            "query::vocabulary_filter_tests::vocabulary_parameters_derive_repeatability_and_serving_routes",
        ),
        ("ddo-api", &["--test", "api"][..], "crafting_detail_query_count_does_not_grow_with_recipes"),
        ("ddo-api", &["--test", "api"][..], "augment_slot_type_detail_query_count_does_not_grow_with_candidates"),
        ("ddo-api", &["--test", "api"][..], "note_queries_do_not_grow_from_one_to_fifty_owners"),
        ("ddo-api", &["--test", "api"][..], "loot_source_references_match_entity_routes"),
        ("ddo-api", &["--test", "api"][..], "loot_source_schemas_share_required_nullable_references"),
        ("ddo-api", &["--test", "api"][..], "vendor_price_schemas_share_entries_without_display_cost"),
        ("ddo-api", &["--test", "api"][..], "every_cost_line_uses_the_shared_reference_shape"),
        ("ddo-api", &["--test", "api"][..], "crafting_and_vendor_lines_share_the_cost_line_schema"),
        ("ddo-api", &["--test", "api"][..], "cost_definitions_describe_fixture_lists_and_rules_once"),
        ("ddo-api", &["--test", "api"][..], "cost_definitions_share_schemas_on_both_details"),
        ("ddo-api", &["--test", "api"][..], "cost_definitions_include_inherited_costs"),
        ("ddo-api", &["--test", "api"][..], "cost_definitions_on_crafting_details_use_fixed_query_counts"),
        ("ddo-api", &["--test", "api"][..], "cost_definitions_on_vendor_details_use_fixed_query_counts"),
        ("ddo-model", &["--test", "schema"][..], "every_cost_table_takes_the_same_kinds"),
        ("ddo-api", &["--test", "api"][..], "feat_bonus_references_match_the_granting_effect"),
        ("ddo-api", &["--test", "api"][..], "typed_response_schemas_resolve_every_reference_and_describe_fields"),
        ("ddo-api", &["--test", "api"][..], "every_json_route_response_matches_its_openapi_schema"),
        ("ddo-etl", &["--lib"][..], "tree::tests::complete_export_query_count_does_not_grow_with_entities"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::every_entity_record_declares_citations"),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::kinds::enhancement_tree::tests::every_enhancement_column_except_identity_is_correctable",
        ),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "every_declared_enhancement_field_agrees_between_builders"),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "augment_family_rename_preserves_the_upstream_correction_name",
        ),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "annotation_sources_and_correction_kinds_are_typed"),
        ("ddo-model", &["--test", "schema"][..], "annotations_require_exactly_one_page_or_in_game_source"),
        (
            "ddo-etl",
            &["--test", "corrections"][..],
            "correctable_fields_pin_each_kinds_names_columns_shapes_and_nullability",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "every_entity_preserves_citations_with_notes_through_the_data_tree",
        ),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::item_and_augment_sources_use_singular_tables"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::pack_local_entity_names_do_not_override_folder_kinds"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::effect_names_cannot_take_reserved_vocabulary_filenames"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::catalog::tests::catalog_names_and_slugs_match_the_real_export"),
        ("ddo-etl", &["--test", "data_find"][..], "find_reads_names_slugs_and_variants_without_a_database"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::data_paths_share_reader_editor_and_icon_kinds"),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::build::file_name_tests::reserved_record_names_always_use_the_parent_identity",
        ),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::build::file_name_tests::pack_local_file_names_cannot_borrow_the_kind_folder_identity",
        ),
        ("ddo-etl", &["--lib"][..], "tree::pack_layout::tests::every_member_must_resolve_to_one_pack"),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::pack_layout::tests::pack_derivation_uses_real_sources_without_following_derived_owners",
        ),
        ("ddo-etl", &["--lib"][..], "tree::pack_layout::tests::unsourced_versions_use_only_unanimous_sourced_siblings"),
        ("ddo-etl", &["--lib"][..], "tree::pack_layout::tests::crafting_recipe_outputs_participate_in_pack_derivation"),
        (
            "ddo-etl",
            &["--lib"][..],
            "icons::icon_index_tests::copied_icons_preserve_upstream_case_and_report_mismatched_references",
        ),
        ("ddo-etl", &["--lib"][..], "delta::tests::every_table_has_one_merge_rule"),
        ("ddo-etl", &["--lib"][..], "delta::merge_tests::unique_positions_follow_entity_or_array_merge_policy"),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "exported_ddobuilder_tree_builds_with_dc_icons_from_other_kinds",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "canonical_fixture_reproduces_all_tables_with_xml_citations_a_subset_of_ours",
        ),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "source_citations_do_not_change_drop_provenance"),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "overlay_references_follow_only_renames_active_in_each_xml_build",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "merged_socket_labels_follow_the_writer_and_have_no_import_delta",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "separate_corrections_with_one_target_fail_naming_both_on_every_kind",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "database_overlay_preserves_authored_array_order_and_effect_titles",
        ),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "wiki_item_fixtures_cover_every_nested_record_array"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "wiki_item_arrays_survive_both_xml_builds"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "socket_links_stay_out_of_both_xml_builds_and_survive_import"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "overlay_comparisons_exclude_only_merge_owned_socket_links"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "wiki_clickies_do_not_infer_a_spell_from_their_name"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "upstream_clickies_still_infer_a_spell_from_their_name"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "overlay_catalog_identity_survives_insertion_order"),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::xml_slugs::overlay_identity_tests::overlay_identity_uses_catalog_slugs_including_variants",
        ),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::xml_slugs::overlay_identity_tests::overlay_identity_catalog_matches_data_rows",
        ),
        (
            "ddo-etl",
            &["--lib"][..],
            "tree::xml_slugs::overlay_identity_tests::overlay_identity_provisional_slug_checks_exempt_placed_augments",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "previous_xml_skips_later_named_wiki_facts_but_new_xml_stays_strict",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "canonical_wiki_rows_do_not_appear_in_an_unrelated_import_delta",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "import_reports_mapping_audits_without_changing_success_status",
        ),
        ("xtask", &["--test", "integrity"][..], "database_checks_need_no_xml_or_data_files"),
        ("ddo-etl", &["--test", "upstream"][..], "served_dataset_commands_expose_only_canonical_inputs"),
        ("xtask", &["--test", "diff_db"][..], "database_comparison_exposes_no_difference_allowance"),
        (
            "ddo-etl",
            &["--test", "data_rejections"][..],
            "structural_rejections_fail_the_data_build_naming_their_file_once",
        ),
        ("ddo-etl", &["--test", "data_rejections"][..], "a_citation_field_must_be_empty_or_a_field_of_its_record"),
        ("ddo-etl", &["--test", "templates"][..], "every_template_builds_under_its_placement_and_exports_byte_equal"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "import_keeps_the_generated_templates"),
        (
            "ddo-etl",
            &["--test", "data_rejections"][..],
            "a_file_named_off_its_slug_fails_the_build_naming_the_expected_slug",
        ),
        ("ddo-etl", &["--test", "data_rejections"][..], "an_unresolved_reference_fails_the_build_naming_its_file"),
        ("ddo-etl", &["--lib"][..], "tree::schemas::tests::a_ddl_column_no_declaration_writes_is_reported"),
        ("ddo-etl", &["--lib"][..], "tree::records::tests::an_undeclared_use_of_a_parameterized_record_is_rejected"),
        ("ddo-etl", &["--test", "import_ddobuilder"][..], "his_blank_never_erases_ours_and_the_import_says_so"),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "his_added_description_applies_where_ours_had_filled_a_blank",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "merged_socket_labels_resolve_when_his_files_adopt_the_name_for_every_spelling",
        ),
        (
            "ddo-etl",
            &["--test", "import_ddobuilder"][..],
            "a_merge_is_not_resolved_while_one_listed_spelling_remains_in_his_files",
        ),
        ("ddo-etl", &["--test", "corrections"][..], "a_socket_label_merge_renames_every_listed_spelling_into_one_row"),
    ] {
        let is_unaffected = unaffected_crates.iter().any(|unaffected| unaffected == crate_name);
        if !is_unaffected && !passed_tests.contain(crate_name, test_target, test_name) {
            guards_by_target.entry((crate_name, test_target)).or_default().push(test_name);
        }
    }
    for ((crate_name, test_target), test_names) in guards_by_target {
        let started = Instant::now();
        eprintln!("Checking {} contract or scale guards: {crate_name} {}", test_names.len(), test_target.join(" "));
        let output = Command::new("cargo")
            .args(["test", "-p", crate_name])
            .args(test_target)
            .args(["--", "--exact", "--format=pretty", "--color=never"])
            .args(&test_names)
            .stderr(Stdio::inherit())
            .output()
            .with_context(|| format!("checking contract or scale guards: {crate_name}"))?;
        eprintln!("Guard batch finished in {:.2}s", started.elapsed().as_secs_f64());
        if let Err(error) = contract_guard_result(&test_names, &output) {
            eprint!("{}", String::from_utf8_lossy(&output.stdout));
            failures.push(error.to_string());
        }
    }
    ensure!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

fn contract_guard_result(test_names: &[&str], output: &Output) -> Result<()> {
    let test_name = test_names.join(", ");
    ensure!(output.status.success(), "contract or scale guard failed: {test_name}");
    ensure!(!test_names.is_empty(), "contract guard batch has no checks");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let missing: Vec<_> = test_names
        .iter()
        .filter(|name| {
            let passed = format!("test {name} ... ok");
            let panicked_as_expected = format!("test {name} - should panic ... ok");
            !stdout.lines().any(|line| line == passed || line == panicked_as_expected)
        })
        .collect();
    ensure!(missing.is_empty(), "contract or scale guards ran no passing tests: {missing:?}");
    Ok(())
}

fn deny_comments() -> Result<()> {
    let mut comment_count = 0;
    for path in rust_source_paths(workspace_root()) {
        let source_code = std::fs::read_to_string(&path)?;
        for comment in comments_in(&source_code) {
            println!("{}:{}: comment not allowed", path.display(), comment.line_number);
            comment_count += 1;
        }
    }
    if comment_count > 0 {
        bail!("{comment_count} comment(s) found; run `cargo xtask no-comments --fix`");
    }
    Ok(())
}

fn strip_workspace_comments() -> Result<()> {
    for path in rust_source_paths(workspace_root()) {
        let source_code = std::fs::read_to_string(&path)?;
        let comment_count = comments_in(&source_code).len();
        if comment_count == 0 {
            continue;
        }
        std::fs::write(&path, without_comments(&source_code))?;
        println!("stripped {comment_count} comment(s) from {}", path.display());
    }
    Ok(())
}

fn rust_source_paths(search_root: PathBuf) -> impl Iterator<Item = PathBuf> {
    WalkDir::new(search_root)
        .into_iter()
        .filter_entry(|entry| !matches!(entry.file_name().to_str(), Some("target" | "upstream" | ".git")))
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|extension| extension == "rs"))
        .map(|entry| entry.into_path())
}

#[cfg(test)]
mod contract_guard_tests {
    use super::contract_guard_result;
    use std::process::Command;

    #[test]
    fn contract_guard_requires_a_passing_test() {
        let passing_test = "contract_guard_tests::passing_guard";
        for (test_name, should_pass) in [(passing_test, true), ("missing_contract_guard", false)] {
            let output = Command::new(std::env::current_exe().unwrap()).args([test_name, "--exact"]).output().unwrap();
            assert_eq!(
                contract_guard_result(&[test_name], &output).is_ok(),
                should_pass,
                "{test_name}: {}",
                String::from_utf8_lossy(&output.stdout)
            );
        }
    }

    #[test]
    fn contract_guard_requires_every_named_test() {
        let passing_test = "contract_guard_tests::passing_guard";
        let output = Command::new(std::env::current_exe().unwrap()).args([passing_test, "--exact"]).output().unwrap();
        assert!(
            contract_guard_result(&[passing_test, "missing_guard"], &output).is_err(),
            "a passing sibling must not hide a missing guard"
        );
        assert!(contract_guard_result(&[], &output).is_err(), "an empty guard batch must fail");
    }

    #[test]
    fn passing_guard() {}

    #[test]
    fn contract_guard_rejects_a_failed_process() {
        let test_name = "contract_guard_tests::passing_guard";
        let output = Command::new(std::env::current_exe().unwrap())
            .args([test_name, "--exact", "--invalid-contract-guard-option"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "an invalid harness argument must fail the child process");
        assert_eq!(
            contract_guard_result(&[test_name], &output).unwrap_err().to_string(),
            format!("contract or scale guard failed: {test_name}")
        );
    }
}
