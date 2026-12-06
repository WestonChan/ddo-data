use anyhow::{Context, Result};
use axum::http::{header, HeaderValue};
use axum::response::Response;
use ddo_api::AppState;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::sync::oneshot;
use walkdir::WalkDir;

type SourceSnapshot = BTreeMap<PathBuf, (u64, SystemTime)>;

fn source_snapshot(source: &Path) -> Result<SourceSnapshot> {
    WalkDir::new(source)
        .into_iter()
        .filter_map(|entry| match entry {
            Ok(entry) if entry.file_type().is_file() => Some(Ok(entry.into_path())),
            Ok(_) => None,
            Err(error) => Some(Err(error.into())),
        })
        .map(|path: Result<PathBuf>| {
            let path = path?;
            let metadata = std::fs::metadata(&path)?;
            Ok((path, (metadata.len(), metadata.modified()?)))
        })
        .collect()
}

pub(crate) fn build_candidate(source: &Path, directory: &Path, generation: usize) -> Result<PathBuf> {
    let pending = tempfile::NamedTempFile::new_in(directory)?;
    let mut db = Connection::open(pending.path())?;
    ddo_etl::tree::build_from_data(source, &mut db)?;
    drop(db);
    AppState::open(pending.path())?;
    let destination = directory.join(format!("generation-{generation}.db"));
    pending.persist(&destination)?;
    Ok(destination)
}

async fn serve_generation(listener: TcpListener, state: AppState, stop: oneshot::Receiver<()>) -> Result<()> {
    let router = ddo_api::app(state).layer(axum::middleware::map_response(|mut response: Response| async move {
        response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        response
    }));
    axum::serve(tokio::net::TcpListener::from_std(listener)?, router)
        .with_graceful_shutdown(async {
            let _ = stop.await;
        })
        .await?;
    Ok(())
}

pub(crate) fn develop_api(source: PathBuf, port: u16) -> Result<()> {
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(async move {
        let root = xtask::workspace_root();
        std::fs::create_dir_all(root.join("target/development"))?;
        let directory = tempfile::Builder::new().prefix("api-").tempdir_in(root.join("target/development"))?;
        let listener = TcpListener::bind(("127.0.0.1", port)).context("reserving the local API port")?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let revision =
            std::process::Command::new("git").args(["rev-parse", "--short", "HEAD"]).current_dir(&root).output()?;
        let revision = String::from_utf8(revision.stdout)?.trim().to_owned();
        let mut attempted = source_snapshot(&source)?;
        let mut previous = attempted.clone();
        let mut generation = 0;
        let mut database = build_candidate(&source, directory.path(), generation)?;
        let mut icons = directory.path().join("icons-0");
        ddo_etl::icons::copy_data_icons(&source, &icons)?;
        let state =
            AppState::open(&database)?.with_api_commit(&format!("{revision}-dev-{generation}")).with_icons_dir(&icons);
        eprintln!("API ready: http://{address} — schema {}, source {}", state.schema_version(), source.display());
        eprintln!("Use VITE_API_URL=http://{address}; watching authored files. Ctrl-C stops the API.");
        let (mut stop, shutdown) = oneshot::channel();
        let mut serving = tokio::spawn(serve_generation(listener.try_clone()?, state, shutdown));
        let interrupt = tokio::signal::ctrl_c();
        tokio::pin!(interrupt);
        loop {
            tokio::select! {
                signal = &mut interrupt => { signal?; break; }
                finished = &mut serving => { finished??; anyhow::bail!("development API stopped unexpectedly"); }
                _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            }
            let current = match source_snapshot(&source) {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    eprintln!("Cannot inspect source; keeping the previous API: {error:#}");
                    continue;
                }
            };
            if current == attempted || current != previous {
                previous = current;
                continue;
            }
            attempted = current;
            generation += 1;
            let build_source = source.clone();
            let build_directory = directory.path().to_path_buf();
            eprintln!("Rebuilding changed data...");
            let built =
                tokio::task::spawn_blocking(move || build_candidate(&build_source, &build_directory, generation))
                    .await?;
            let next_database = match built {
                Ok(database) => database,
                Err(error) => {
                    eprintln!("Build failed; keeping the previous API: {error:#}");
                    continue;
                }
            };
            let next_icons = directory.path().join(format!("icons-{generation}"));
            if let Err(error) = ddo_etl::icons::copy_data_icons(&source, &next_icons) {
                eprintln!("Icon build failed; keeping the previous API: {error:#}");
                std::fs::remove_file(&next_database)?;
                continue;
            }
            let state = AppState::open(&next_database)?
                .with_api_commit(&format!("{revision}-dev-{generation}"))
                .with_icons_dir(&next_icons);
            let _ = stop.send(());
            serving.await??;
            let (next_stop, shutdown) = oneshot::channel();
            stop = next_stop;
            serving = tokio::spawn(serve_generation(listener.try_clone()?, state, shutdown));
            std::fs::remove_file(&database)?;
            database = next_database;
            std::fs::remove_dir_all(&icons)?;
            icons = next_icons;
            eprintln!("API reloaded: http://{address} — generation {generation}");
        }
        let _ = stop.send(());
        serving.await??;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::build_candidate;
    use rusqlite::Connection;

    #[test]
    fn failed_rebuild_leaves_the_last_successful_database_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let fixture = xtask::workspace_root().join("crates/ddo-etl/tests/fixtures/data");
        let database = build_candidate(&fixture, directory.path(), 0).unwrap();
        assert!(database.is_file(), "a successful candidate must contain a built database");
        let before = std::fs::read(&database).unwrap();
        assert!(build_candidate(&directory.path().join("missing-source"), directory.path(), 1).is_err());
        assert_eq!(std::fs::read(&database).unwrap(), before);
        let db = Connection::open(&database).unwrap();
        assert!(db.query_row("SELECT COUNT(*) FROM items", [], |row| row.get::<_, i64>(0)).unwrap() > 0);
    }
}
