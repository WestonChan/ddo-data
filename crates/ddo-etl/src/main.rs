use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "ddo-etl", about = "Build the DDO Tools game database from its data tree")]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(Subcommand)]
enum CliCommand {
    PruneRedirects {
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        today: Option<String>,
    },
    ImportDdobuilder {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        previous: PathBuf,
        #[arg(long, default_value = "crates/ddo-etl/data/known_amounts.toml")]
        known_amounts: PathBuf,
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        sha: Option<String>,
        #[arg(long)]
        previous_sha: Option<String>,
        #[arg(long, value_name = "KIND/SLUG")]
        only: Vec<String>,
    },
    Build {
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Export {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Find {
        text: String,
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
    },
    Icons {
        #[arg(long = "data", default_value = "data")]
        data_dir: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Diff {
        #[arg(long)]
        db: PathBuf,
        #[arg(long)]
        legacy: PathBuf,
        #[arg(long)]
        verbose: bool,
    },
}

fn read_only_database(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .with_context(|| format!("opening {}", path.display()))
}

fn replace_database(pending_database: &Path, database_path: &Path) -> Result<()> {
    let build_dir = pending_database.parent().context("pending database has no parent")?;
    let mut displaced_files = Vec::new();
    let replacement = (|| {
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut side_file = database_path.to_owned();
            side_file.as_mut_os_string().push(suffix);
            let backup = tempfile::NamedTempFile::new_in(build_dir)?.into_temp_path();
            match std::fs::rename(&side_file, &backup) {
                Ok(()) => displaced_files.push((side_file, backup)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error).with_context(|| format!("removing {}", side_file.display())),
            }
        }
        std::fs::rename(pending_database, database_path)
            .with_context(|| format!("moving the completed database to {}", database_path.display()))
    })();
    if replacement.is_err() {
        for (side_file, backup) in displaced_files {
            std::fs::rename(&backup, &side_file).with_context(|| format!("restoring {}", side_file.display()))?;
        }
    }
    replacement
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        CliCommand::PruneRedirects { data_dir, today } => {
            let pruned = ddo_etl::tree::redirects::prune_redirects(&data_dir, today.as_deref())?;
            println!("pruned {pruned} expired redirects");
        }
        CliCommand::ImportDdobuilder { source, previous, known_amounts, data_dir, sha, previous_sha, only } => {
            use ddo_etl::import_ddobuilder::{import_ddobuilder, try_import, DdobuilderImportOptions, TRIAL_NOTICE};
            let options = DdobuilderImportOptions {
                source_dir: source,
                previous_dir: previous,
                known_amounts,
                data_dir,
                sha,
                previous_sha,
            };
            if !only.is_empty() {
                let trial = match try_import(&options, &only) {
                    Ok(trial) => trial,
                    Err(error) => {
                        eprintln!("Error: {error:#}\n{TRIAL_NOTICE}");
                        return Ok(ExitCode::FAILURE);
                    }
                };
                println!("{trial}");
                return Ok(if trial.needs_settlement() { ExitCode::from(2) } else { ExitCode::SUCCESS });
            }
            let report = import_ddobuilder(&options)?;
            println!("{report}");
            return Ok(if report.needs_settlement() { ExitCode::from(2) } else { ExitCode::SUCCESS });
        }
        CliCommand::Build { data_dir, out: database_path } => {
            let parent = database_path.parent().context("database output path has no parent")?;
            let build_dir = tempfile::tempdir_in(parent)
                .with_context(|| format!("creating a build directory beside {}", database_path.display()))?;
            let pending_database = build_dir.path().join("dataset.db");
            let mut db = Connection::open(&pending_database)?;
            let report = ddo_etl::tree::build_from_data(&data_dir, &mut db)?;
            db.close().map_err(|(_, error)| error)?;
            replace_database(&pending_database, &database_path)?;
            println!("{report}");
            println!("dataset written to {}", database_path.display());
        }
        CliCommand::Export { db: database_path, out: data_dir } => {
            let db = read_only_database(&database_path)?;
            let report = ddo_etl::tree::export_database(&db, &data_dir)?;
            println!("{report}");
            anyhow::ensure!(report.icon_actions.is_empty(), "export has HARD image layout failures");
        }
        CliCommand::Find { text, data_dir } => print!("{}", ddo_etl::tree::find(&data_dir, &text)?),
        CliCommand::Icons { data_dir, out: icons_dir } => {
            let report = ddo_etl::icons::copy_data_icons(&data_dir, &icons_dir)?;
            println!("{report:#?}");
        }
        CliCommand::Diff { db: built_db_path, legacy: legacy_db_path, verbose: lists_every_name } => {
            let (built_db, legacy_db) = match (read_only_database(&built_db_path), read_only_database(&legacy_db_path))
            {
                (Ok(built), Ok(legacy)) => (built, legacy),
                (Err(built), Err(legacy)) => anyhow::bail!("2 database open failures:\n{built:#}\n{legacy:#}"),
                (Err(error), _) | (_, Err(error)) => return Err(error),
            };
            let coverage = ddo_etl::diff::item_coverage(&built_db, &legacy_db)?;
            println!(
                "matched {}  only in new {}  only in legacy {}  excluded by design {}  coverage {:.1}%",
                coverage.matched_count,
                coverage.names_only_in_built.len(),
                coverage.names_only_in_legacy.len(),
                coverage.names_excluded_by_design.len(),
                coverage.coverage_ratio() * 100.0
            );
            let listed_name_limit = if lists_every_name { usize::MAX } else { 20 };
            println!("\n-- only in legacy (first {}):", coverage.names_only_in_legacy.len().min(listed_name_limit));
            for name in coverage.names_only_in_legacy.iter().take(listed_name_limit) {
                println!("  {name}");
            }
            println!("\n-- only in new (first {}):", coverage.names_only_in_built.len().min(listed_name_limit));
            for name in coverage.names_only_in_built.iter().take(listed_name_limit) {
                println!("  {name}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
