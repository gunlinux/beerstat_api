use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

pub struct TestDb {
    pub admin_url: String,
    pub url: String,
    pub name: String,
    pub pool: PgPool,
}

fn with_db(base: &str, db: &str) -> String {
    let mut url = url::Url::parse(base).expect("parse TEST_DATABASE_URL");
    url.set_path(&format!("/{db}"));
    url.to_string()
}

/// Creates a fresh scratch PostgreSQL database from TEST_DATABASE_URL.
/// Returns None when TEST_DATABASE_URL is not set (tests skip).
pub async fn create() -> Option<TestDb> {
    let base = std::env::var("TEST_DATABASE_URL").ok()?;
    let admin = PgPoolOptions::new()
        .max_connections(1)
        .connect(&base)
        .await
        .expect("connect admin database");
    let name = format!("beerstat_test_{}", Uuid::new_v4().simple());
    sqlx::query(&format!("CREATE DATABASE \"{name}\""))
        .execute(&admin)
        .await
        .expect("create scratch database");
    admin.close().await;

    let url = with_db(&base, &name);
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect scratch database");
    Some(TestDb {
        admin_url: base,
        url,
        name,
        pool,
    })
}

impl TestDb {
    pub async fn cleanup(self) {
        let TestDb {
            admin_url,
            name,
            pool,
            ..
        } = self;
        pool.close().await;
        if let Ok(admin) = PgPoolOptions::new()
            .max_connections(1)
            .connect(&admin_url)
            .await
        {
            let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE)"))
                .execute(&admin)
                .await;
            admin.close().await;
        }
    }
}
