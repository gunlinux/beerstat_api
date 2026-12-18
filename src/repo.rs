use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::{FromRow, SqlitePool};

use crate::dates::{format_api, format_db, parse_datetime};
use crate::errors::AppError;

#[derive(Debug, Clone, Serialize)]
pub struct DonateOut {
    pub id: i64,
    pub name: String,
    pub value: f64,
    pub date: String,
    pub commentary: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
struct RawDonate {
    id: i64,
    name: Option<String>,
    date: Option<String>,
    value: Option<f64>,
    commentary: Option<String>,
}

impl RawDonate {
    fn into_out(self) -> Result<DonateOut, AppError> {
        let name = self.name.unwrap_or_default();
        let name = if name.is_empty() {
            "Anonym".to_string()
        } else {
            name
        };
        let date_raw = self.date.unwrap_or_default();
        let date = parse_datetime(&date_raw)
            .map(|dt| format_api(&dt))
            .map_err(|err| {
                tracing::error!("invalid donation date: {err}");
                AppError::Domain("DomainError")
            })?;
        Ok(DonateOut {
            id: self.id,
            name,
            value: self.value.unwrap_or(0.0),
            date,
            commentary: self.commentary,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct WidgetOut {
    pub id: i64,
    pub name: String,
    pub timeout: i64,
    pub showtime: i64,
    pub template: String,
    pub order: i64,
}

#[derive(Debug, Clone, FromRow)]
struct RawWidget {
    id: i64,
    name: Option<String>,
    timeout: Option<i64>,
    showtime: Option<i64>,
    template: Option<String>,
    ord: Option<i64>,
}

impl From<RawWidget> for WidgetOut {
    fn from(raw: RawWidget) -> Self {
        Self {
            id: raw.id,
            name: raw.name.unwrap_or_default(),
            timeout: raw.timeout.unwrap_or(0),
            showtime: raw.showtime.unwrap_or(0),
            template: raw.template.unwrap_or_default(),
            order: raw.ord.unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DonatorSummary {
    pub name: String,
    pub total: f64,
}

pub async fn connect_sqlite(uri: &str) -> Result<SqlitePool, sqlx::Error> {
    let path = uri.strip_prefix("sqlite://").unwrap_or(uri);
    let options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .busy_timeout(Duration::from_secs(5))
        .foreign_keys(true);
    SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
}

pub async fn init_db(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS donations (
            id INTEGER NOT NULL PRIMARY KEY,
            name VARCHAR(30),
            date DATETIME,
            value FLOAT,
            commentary TEXT DEFAULT NULL
        )
        "#,
    )
    .execute(pool)
    .await?;

    sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS widgets (
            id INTEGER NOT NULL PRIMARY KEY,
            name VARCHAR(30),
            timeout INTEGER,
            showtime INTEGER,
            template VARCHAR(2048),
            "order" INTEGER NOT NULL DEFAULT 0
        )
        "#,
    )
    .execute(pool)
    .await?;

    let has_commentary: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('donations') WHERE name = 'commentary'",
    )
    .fetch_one(pool)
    .await?;
    if has_commentary == 0 {
        sqlx::query("ALTER TABLE donations ADD COLUMN commentary TEXT DEFAULT NULL")
            .execute(pool)
            .await?;
    }

    let has_order: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM pragma_table_info('widgets') WHERE name = 'order'",
    )
    .fetch_one(pool)
    .await?;
    if has_order == 0 {
        sqlx::query("ALTER TABLE widgets ADD COLUMN \"order\" INTEGER NOT NULL DEFAULT 0")
            .execute(pool)
            .await?;
    }

    sqlx::query(
        r#"
        INSERT OR IGNORE INTO widgets (id, name, timeout, showtime, template) VALUES
        (7, 'last-donations1', 60, 10,
         '<article class="widget-body terminalize" id="donations-widget">
            <p>Last 10 donations</p>
            <div id="donations-list"
                 hx-get="/donations/last"
                 hx-trigger="load"
                 hx-swap="innerHTML">
                <p>Loading...</p>
            </div>
          </article>'),
        (9, 'topalltime', 60, 10,
         '<article class="widget-body terminalize" id="top-donators-widget">
            <p>Top 5 Donators</p>
            <div id="top-donators-list"
                 hx-get="/donations/top"
                 hx-trigger="load"
                 hx-swap="innerHTML">
                <p>Loading...</p>
            </div>
          </article>'),
        (10, 'topmonth', 60, 10,
         '<article class="widget-body terminalize" id="top-donators-month-widget">
            <p>Top 5 Donators (Last Month)</p>
            <div id="top-donators-month-list"
                 hx-get="/donations/top/month"
                 hx-trigger="load"
                 hx-swap="innerHTML">
                <p>Loading...</p>
            </div>
          </article>'),
        (11, 'пивной балан', 60, 10,
         '<p>Бокал пива на вебке с суммой - это <b class="magenta">Пивной баланс</b></p>
          <p>
            <b class="magenta">Пивной баланс</b> - это сальдо между донатами и тратами
            на <b class="blue">пиво</b> и содержание стрима
          </p>
          <p>
            Поддержите немолодую семью или придется искать нормальную вторую работу
          </p>')
        "#,
    )
    .execute(pool)
    .await?;

    Ok(())
}

fn db_err(err: sqlx::Error) -> AppError {
    tracing::error!("database error: {err}");
    AppError::Domain("DomainError")
}

pub async fn create_donate(
    pool: &SqlitePool,
    name: String,
    value: f64,
    date: DateTime<Utc>,
    commentary: Option<String>,
) -> Result<DonateOut, AppError> {
    let name = if name.is_empty() {
        "Anonym".to_string()
    } else {
        name
    };
    let date_str = format_db(&date);
    let row = sqlx::query_as::<_, RawDonate>(
        "INSERT INTO donations (name, value, date, commentary) VALUES (?, ?, ?, ?) \
         RETURNING id, name, date, value, commentary",
    )
    .bind(name)
    .bind(value)
    .bind(date_str)
    .bind(commentary)
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    row.into_out()
}

pub async fn get_balance(pool: &SqlitePool) -> Result<f64, AppError> {
    let total: Option<f64> = sqlx::query_scalar("SELECT SUM(value) FROM donations")
        .fetch_one(pool)
        .await
        .map_err(db_err)?;
    Ok(total.unwrap_or(0.0))
}

pub async fn get_last(pool: &SqlitePool, limit: i64) -> Result<Vec<DonateOut>, AppError> {
    let rows = sqlx::query_as::<_, RawDonate>(
        "SELECT id, name, date, value, commentary FROM donations \
         WHERE value > 0 ORDER BY date DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter().map(RawDonate::into_out).collect()
}

pub async fn count_donates(pool: &SqlitePool) -> Result<i64, AppError> {
    sqlx::query_scalar("SELECT COUNT(*) FROM donations")
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

pub async fn get_page(
    pool: &SqlitePool,
    offset: i64,
    limit: i64,
) -> Result<Vec<DonateOut>, AppError> {
    let rows = sqlx::query_as::<_, RawDonate>(
        "SELECT id, name, date, value, commentary FROM donations \
         ORDER BY id DESC LIMIT ? OFFSET ?",
    )
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await
    .map_err(db_err)?;
    rows.into_iter().map(RawDonate::into_out).collect()
}

pub async fn get_donate(pool: &SqlitePool, donate_id: i64) -> Result<DonateOut, AppError> {
    let row = sqlx::query_as::<_, RawDonate>(
        "SELECT id, name, date, value, commentary FROM donations WHERE id = ?",
    )
    .bind(donate_id)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    match row {
        Some(row) => row.into_out(),
        None => Err(AppError::NotFound("DonateNotFoundError")),
    }
}

pub async fn update_donate(
    pool: &SqlitePool,
    donate_id: i64,
    name: String,
    value: f64,
    date: DateTime<Utc>,
    commentary: Option<String>,
) -> Result<DonateOut, AppError> {
    let name = if name.is_empty() {
        "Anonym".to_string()
    } else {
        name
    };
    let date_str = format_db(&date);
    let row = sqlx::query_as::<_, RawDonate>(
        "UPDATE donations SET name=?, value=?, date=?, commentary=? WHERE id=? \
         RETURNING id, name, date, value, commentary",
    )
    .bind(name)
    .bind(value)
    .bind(date_str)
    .bind(commentary)
    .bind(donate_id)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    match row {
        Some(row) => row.into_out(),
        None => Err(AppError::NotFound("DonateNotFoundError")),
    }
}

pub async fn delete_donate(pool: &SqlitePool, donate_id: i64) -> Result<(), AppError> {
    let result = sqlx::query("DELETE FROM donations WHERE id=?")
        .bind(donate_id)
        .execute(pool)
        .await
        .map_err(db_err)?;
    if result.rows_affected() == 0 {
        Err(AppError::NotFound("DonateNotFoundError"))
    } else {
        Ok(())
    }
}

pub async fn get_top(
    pool: &SqlitePool,
    limit: i64,
    since: Option<DateTime<Utc>>,
) -> Result<Vec<DonatorSummary>, AppError> {
    let rows: Vec<(Option<String>, Option<f64>)> = if let Some(since) = since {
        let since_str = format_db(&since);
        sqlx::query_as(
            "SELECT name, SUM(value) as total FROM donations \
             WHERE value > 0 AND date >= ? \
             GROUP BY name ORDER BY total DESC LIMIT ?",
        )
        .bind(since_str)
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(db_err)?
    } else {
        sqlx::query_as(
            "SELECT name, SUM(value) as total FROM donations \
             WHERE value > 0 \
             GROUP BY name ORDER BY total DESC LIMIT ?",
        )
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(db_err)?
    };
    Ok(rows
        .into_iter()
        .map(|(name, total)| DonatorSummary {
            name: name.unwrap_or_default(),
            total: total.unwrap_or(0.0),
        })
        .collect())
}

const WIDGET_SELECT: &str =
    "SELECT id, name, timeout, showtime, template, \"order\" AS ord FROM widgets";

pub async fn add_widget(
    pool: &SqlitePool,
    name: String,
    timeout: i64,
    showtime: i64,
    template: String,
    order: i64,
) -> Result<WidgetOut, AppError> {
    let row = sqlx::query_as::<_, RawWidget>(
        "INSERT INTO widgets (name, timeout, showtime, template, \"order\") \
         VALUES (?, ?, ?, ?, ?) \
         RETURNING id, name, timeout, showtime, template, \"order\" AS ord",
    )
    .bind(name)
    .bind(timeout)
    .bind(showtime)
    .bind(template)
    .bind(order)
    .fetch_one(pool)
    .await
    .map_err(db_err)?;
    Ok(row.into())
}

pub async fn get_widget(pool: &SqlitePool, widget_id: i64) -> Result<WidgetOut, AppError> {
    let sql = format!("{WIDGET_SELECT} WHERE id = ?");
    let row = sqlx::query_as::<_, RawWidget>(&sql)
        .bind(widget_id)
        .fetch_optional(pool)
        .await
        .map_err(db_err)?;
    match row {
        Some(row) => Ok(row.into()),
        None => Err(AppError::NotFound("WidgetNotFoundError")),
    }
}

pub async fn get_widgets(pool: &SqlitePool) -> Result<Vec<WidgetOut>, AppError> {
    let sql = format!("{WIDGET_SELECT} ORDER BY \"order\", id");
    let rows = sqlx::query_as::<_, RawWidget>(&sql)
        .fetch_all(pool)
        .await
        .map_err(db_err)?;
    Ok(rows.into_iter().map(WidgetOut::from).collect())
}

pub async fn update_widget(
    pool: &SqlitePool,
    widget_id: i64,
    name: String,
    timeout: i64,
    showtime: i64,
    template: String,
    order: i64,
) -> Result<WidgetOut, AppError> {
    let row = sqlx::query_as::<_, RawWidget>(
        "UPDATE widgets SET name=?, timeout=?, showtime=?, template=?, \"order\"=? \
         WHERE id=? \
         RETURNING id, name, timeout, showtime, template, \"order\" AS ord",
    )
    .bind(name)
    .bind(timeout)
    .bind(showtime)
    .bind(template)
    .bind(order)
    .bind(widget_id)
    .fetch_optional(pool)
    .await
    .map_err(db_err)?;
    match row {
        Some(row) => Ok(row.into()),
        None => Err(AppError::NotFound("WidgetNotFoundError")),
    }
}

pub async fn delete_widget(pool: &SqlitePool, widget_id: i64) -> Result<(), AppError> {
    let result = sqlx::query("DELETE FROM widgets WHERE id=?")
        .bind(widget_id)
        .execute(pool)
        .await
        .map_err(db_err)?;
    if result.rows_affected() == 0 {
        Err(AppError::NotFound("WidgetNotFoundError"))
    } else {
        Ok(())
    }
}
