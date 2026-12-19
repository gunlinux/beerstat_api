use std::env;

#[derive(Clone, Debug)]
pub struct Config {
    pub database_url: String,
    pub showtime: i64,
    pub sentry_dsn: String,
    pub sentry_traces_sample_rate: f64,
    pub host: String,
    pub port: u16,
}

fn env_or(name: &str, default: &str) -> String {
    env::var(name)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            database_url: env_or(
                "DATABASE_URL",
                "postgresql://postgres:postgres@localhost:5432/beerstat_api",
            ),
            showtime: env_or("SHOWTIME", "30")
                .parse::<i64>()
                .map_err(|e| format!("invalid SHOWTIME: {e}"))?,
            sentry_dsn: env::var("SENTRY_DSN").unwrap_or_default(),
            sentry_traces_sample_rate: env_or("SENTRY_TRACES_SAMPLE_RATE", "1.0")
                .parse::<f64>()
                .unwrap_or(1.0),
            host: env_or("HOST", "127.0.0.1"),
            port: env_or("PORT", "6016")
                .parse::<u16>()
                .map_err(|e| format!("invalid PORT: {e}"))?,
        })
    }
}
