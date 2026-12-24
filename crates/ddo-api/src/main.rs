use anyhow::{Context, Result};
use ddo_api::{app, AppState};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

const QUERY_TIME_LIMIT: Duration = Duration::from_secs(10);
const CONCURRENT_READ_LIMIT: usize = 2;
const LONGEST_WAIT_TO_READ: Duration = Duration::from_secs(10);

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();

    let db_path = PathBuf::from(std::env::var("DDO_DB_PATH").unwrap_or_else(|_| "ddo.db".to_string()));
    let port: u16 = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8080);
    let mut state = AppState::open(&db_path)
        .with_context(|| format!("opening {}", db_path.display()))?
        .with_rate_limit()
        .with_query_time_limit(QUERY_TIME_LIMIT)
        .with_read_limit(CONCURRENT_READ_LIMIT, LONGEST_WAIT_TO_READ);
    if let Ok(icons_dir) = std::env::var("ICONS_DIR") {
        state = state.with_icons_dir(std::path::Path::new(&icons_dir));
    }
    let dataset_version = state.dataset_version();
    tracing::info!(dataset = %dataset_version.upstream_sha, built_at = %dataset_version.built_at, "serving {}", db_path.display());

    let listen_address = SocketAddr::from(([0, 0, 0, 0], port));
    let listener = tokio::net::TcpListener::bind(listen_address).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    axum::serve(listener, app(state).into_make_service_with_connect_info::<SocketAddr>())
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
