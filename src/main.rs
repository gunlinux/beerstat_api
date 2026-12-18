mod api;
mod config;
mod dates;
mod errors;
mod performance;
mod repo;
mod templates;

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
    let pool = repo::connect_sqlite(&config.sqlite_uri).await?;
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
