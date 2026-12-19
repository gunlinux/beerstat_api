use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{PgPool, Row};

#[derive(Debug, Default, PartialEq, Eq)]
pub struct MigrationStats {
    pub donations: u64,
    pub widgets: u64,
}

pub async fn migrate_sqlite_to_postgres(sqlite_path: &str, pg: &PgPool) -> Result<MigrationStats> {
    let path = sqlite_path.strip_prefix("sqlite://").unwrap_or(sqlite_path);
    let options = SqliteConnectOptions::new().filename(path).read_only(true);
    let sqlite = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;

    let donations = sqlx::query("SELECT id, name, date, value, commentary FROM donations")
        .fetch_all(&sqlite)
        .await?;
    for row in &donations {
        let id: i64 = row.try_get("id")?;
        let name: Option<String> = row.try_get("name")?;
        let date: Option<String> = row.try_get("date")?;
        let value: Option<f64> = row.try_get("value")?;
        let commentary: Option<String> = row.try_get("commentary")?;
        sqlx::query(
            "INSERT INTO donations (id, name, date, value, commentary) \
             VALUES ($1, $2, $3, $4, $5) \
             ON CONFLICT (id) DO UPDATE SET \
               name = EXCLUDED.name, date = EXCLUDED.date, \
               value = EXCLUDED.value, commentary = EXCLUDED.commentary",
        )
        .bind(id)
        .bind(name)
        .bind(date)
        .bind(value)
        .bind(commentary)
        .execute(pg)
        .await?;
    }

    let widgets =
        sqlx::query("SELECT id, name, timeout, showtime, template, \"order\" AS ord FROM widgets")
            .fetch_all(&sqlite)
            .await?;
    for row in &widgets {
        let id: i64 = row.try_get("id")?;
        let name: Option<String> = row.try_get("name")?;
        let timeout: Option<i64> = row.try_get("timeout")?;
        let showtime: Option<i64> = row.try_get("showtime")?;
        let template: Option<String> = row.try_get("template")?;
        let order: Option<i64> = row.try_get("ord")?;
        sqlx::query(
            "INSERT INTO widgets (id, name, timeout, showtime, template, \"order\") \
             VALUES ($1, $2, $3, $4, $5, $6) \
             ON CONFLICT (id) DO UPDATE SET \
               name = EXCLUDED.name, timeout = EXCLUDED.timeout, \
               showtime = EXCLUDED.showtime, template = EXCLUDED.template, \
               \"order\" = EXCLUDED.\"order\"",
        )
        .bind(id)
        .bind(name)
        .bind(timeout)
        .bind(showtime)
        .bind(template)
        .bind(order.unwrap_or(0))
        .execute(pg)
        .await?;
    }

    sqlite.close().await;
    crate::repo::sync_sequences(pg).await?;

    Ok(MigrationStats {
        donations: donations.len() as u64,
        widgets: widgets.len() as u64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_db;
    use chrono::Utc;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn migrates_sqlite_data_preserving_ids_and_sequences() {
        let Some(db) = test_db::create().await else {
            eprintln!("skipping: TEST_DATABASE_URL not set");
            return;
        };
        crate::repo::init_db(&db.pool).await.unwrap();

        let dir = tempfile::tempdir().unwrap();
        let sqlite_path = dir.path().join("old.db");
        let sqlite = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&sqlite_path)
                    .create_if_missing(true),
            )
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE donations (
                id INTEGER NOT NULL PRIMARY KEY,
                name VARCHAR(30),
                date DATETIME,
                value FLOAT,
                commentary TEXT DEFAULT NULL
            )",
        )
        .execute(&sqlite)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE widgets (
                id INTEGER NOT NULL PRIMARY KEY,
                name VARCHAR(30),
                timeout INTEGER,
                showtime INTEGER,
                template VARCHAR(2048),
                \"order\" INTEGER NOT NULL DEFAULT 0
            )",
        )
        .execute(&sqlite)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO donations (id, name, date, value, commentary) VALUES \
             (3, 'Alice', '2024-03-01 10:00:00', 10.5, 'great'), \
             (8, 'Bob', '2024-03-02 11:30:00', 5.0, NULL)",
        )
        .execute(&sqlite)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO widgets (id, name, timeout, showtime, template, \"order\") VALUES \
             (20, 'custom', 15, 7, '<p>hi</p>', 2)",
        )
        .execute(&sqlite)
        .await
        .unwrap();
        sqlite.close().await;

        let stats = migrate_sqlite_to_postgres(sqlite_path.to_str().unwrap(), &db.pool)
            .await
            .unwrap();
        assert_eq!(
            stats,
            MigrationStats {
                donations: 2,
                widgets: 1
            }
        );

        let total: f64 = sqlx::query_scalar("SELECT SUM(value) FROM donations")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(total, 15.5);
        let commentary: Option<String> =
            sqlx::query_scalar("SELECT commentary FROM donations WHERE id = 3")
                .fetch_one(&db.pool)
                .await
                .unwrap();
        assert_eq!(commentary.as_deref(), Some("great"));
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM widgets")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(count, 5);

        let created = crate::repo::create_donate(&db.pool, "Carol".into(), 7.0, Utc::now(), None)
            .await
            .unwrap();
        assert_eq!(created.id, 9);
        let widget = crate::repo::add_widget(&db.pool, "w".into(), 5, 30, "<b>x</b>".into(), 0)
            .await
            .unwrap();
        assert_eq!(widget.id, 21);

        db.cleanup().await;
    }
}
