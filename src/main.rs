mod api;
mod config;
mod dates;
mod errors;
mod migrate;
mod performance;
mod repo;
mod templates;
#[cfg(test)]
mod test_db;

use std::sync::Arc;

use anyhow::Result;
use tracing::info;

use crate::config::Config;
use crate::performance::Perf;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();

    let filter = std::env::var("RUST_LOG")
        .or_else(|_| std::env::var("LOG_LEVEL"))
        .unwrap_or_else(|_| "info".to_string());
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_new(&filter)
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init()
        .ok();

    let config = Arc::new(Config::from_env().map_err(anyhow::Error::msg)?);

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--migrate-from-sqlite") {
        let sqlite_path = args.get(2).ok_or_else(|| {
            anyhow::anyhow!("usage: beerstat-api --migrate-from-sqlite <sqlite.db>")
        })?;
        let pool = repo::connect_postgres(&config.database_url).await?;
        repo::init_db(&pool).await?;
        let stats = migrate::migrate_sqlite_to_postgres(sqlite_path, &pool).await?;
        info!(
            donations = stats.donations,
            widgets = stats.widgets,
            "SQLite migration complete"
        );
        return Ok(());
    }

    let _sentry_guard = if config.sentry_dsn.is_empty() {
        None
    } else {
        Some(sentry::init((
            config.sentry_dsn.clone(),
            sentry::ClientOptions {
                environment: Some("production".into()),
                ..Default::default()
            },
        )))
    };

    info!("Starting beerstat_api (Rust)...");
    let pool = repo::connect_postgres(&config.database_url).await?;
    repo::init_db(&pool).await?;

    let perf = Perf::start(&config.sentry_dsn, config.sentry_traces_sample_rate);
    let state = api::AppState {
        pool,
        config: config.clone(),
        templates: Arc::new(templates::environment()),
        perf,
    };
    let app = api::router(state);

    let addr = format!("{}:{}", config.host, config.port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!("Listening on {addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
