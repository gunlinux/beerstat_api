use std::sync::Arc;
use std::time::Instant;

use axum::extract::{MatchedPath, Path, Query, State};
use axum::http::header::HOST;
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use axum::{Form, Json, Router};
use chrono::{Duration, Local, Utc};
use minijinja::Environment;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgPool;

use crate::config::Config;
use crate::dates::{format_display, format_input, parse_datetime, py_float_str};
use crate::errors::AppError;
use crate::performance::{Perf, normalize_host, status_name};
use crate::repo::{self, DonateOut, DonatorSummary, WidgetOut};

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
    pub templates: Arc<Environment<'static>>,
    pub perf: Option<Perf>,
}

#[derive(Debug, Deserialize)]
struct DonateCreateIn {
    name: String,
    value: f64,
    date: String,
    #[serde(default)]
    commentary: Option<String>,
}

#[derive(Debug, Deserialize)]
struct WidgetCreateIn {
    name: String,
    timeout: i64,
    #[serde(default)]
    showtime: Option<i64>,
    template: String,
    #[serde(default)]
    order: i64,
}

#[derive(Debug, Serialize)]
struct DonateBalance {
    total: f64,
}

#[derive(Debug, Serialize)]
struct DonationsOut {
    donations: Vec<DonateOut>,
}

#[derive(Debug, Serialize)]
struct TopDonatorOut {
    name: String,
    total: f64,
}

#[derive(Debug, Serialize)]
struct TopDonatorsOut {
    donators: Vec<TopDonatorOut>,
}

impl From<DonatorSummary> for TopDonatorOut {
    fn from(summary: DonatorSummary) -> Self {
        Self {
            name: summary.name,
            total: summary.total,
        }
    }
}

#[derive(Debug, Deserialize)]
struct WidgetForm {
    name: String,
    timeout: i64,
    showtime: i64,
    template: String,
    #[serde(default)]
    order: Option<String>,
}

#[derive(Debug, Deserialize)]
struct DonationForm {
    #[serde(default)]
    name: String,
    value: f64,
    date: String,
    #[serde(default)]
    commentary: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PageQuery {
    #[serde(default)]
    page: Option<String>,
}

fn is_hx(headers: &HeaderMap) -> bool {
    headers
        .get("hx-request")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn render(state: &AppState, template: &str, ctx: impl Serialize) -> Result<Html<String>, AppError> {
    let tpl = state.templates.get_template(template).map_err(|err| {
        tracing::error!("template {template} not found: {err}");
        AppError::Domain("DomainError")
    })?;
    let rendered = tpl.render(ctx).map_err(|err| {
        tracing::error!("template {template} render error: {err}");
        AppError::Domain("DomainError")
    })?;
    Ok(Html(rendered))
}

fn parse_widget_form(form: WidgetForm) -> Result<(String, i64, i64, String, i64), AppError> {
    let order = match form.order.as_deref().map(str::trim) {
        None | Some("") => 0,
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_| AppError::Validation("order must be an integer".into()))?,
    };
    Ok((form.name, form.timeout, form.showtime, form.template, order))
}

async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    let db_ok = sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
        .is_ok();
    Json(json!({
        "status": if db_ok { "ok" } else { "error" },
        "database": db_ok
    }))
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/donate", post(donate))
        .route("/balance", get(balance))
        .route("/donations/last", get(last_donations))
        .route("/donations/top", get(top_donations))
        .route("/donations/top/month", get(top_donations_month))
        .route("/widget/", post(widget_add).get(widgets_get))
        .route("/widget/{widget_id}", get(widget_get))
        .route("/page/", get(page_index))
        .route("/page/donations", get(page_donations))
        .route("/page/{widget_id}", get(page_widget))
        .route("/admin/", get(admin_index))
        .route(
            "/admin/widget/new",
            get(admin_widget_new).post(admin_widget_create),
        )
        .route(
            "/admin/widget/{widget_id}/preview",
            get(admin_widget_preview),
        )
        .route(
            "/admin/widget/{widget_id}/preview/frame",
            get(admin_widget_preview_frame),
        )
        .route(
            "/admin/widget/{widget_id}/edit",
            get(admin_widget_edit).post(admin_widget_update),
        )
        .route("/admin/widget/{widget_id}", delete(admin_widget_delete))
        .route(
            "/admin/donations/new",
            get(admin_donation_new).post(admin_donation_create),
        )
        .route("/admin/donations/", get(admin_donations))
        .route(
            "/admin/donations/{donate_id}/edit",
            get(admin_donation_edit).post(admin_donation_update),
        )
        .route(
            "/admin/donations/{donate_id}",
            delete(admin_donation_delete),
        )
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            perf_middleware,
        ))
        .with_state(state)
}

async fn perf_middleware(
    State(state): State<AppState>,
    req: axum::extract::Request,
    next: Next,
) -> Response {
    let Some(perf) = state.perf.clone() else {
        return next.run(req).await;
    };
    let Some(matched) = req.extensions().get::<MatchedPath>() else {
        return next.run(req).await;
    };
    let path = matched.as_str().to_string();
    let started = Instant::now();
    let method = req.method().to_string();
    let host = normalize_host(req.headers().get(HOST).and_then(|v| v.to_str().ok()));

    let response = next.run(req).await;
    let duration = started.elapsed().as_secs_f64();
    perf.record(
        &format!("{host} {path}"),
        "http.server",
        &method,
        status_name(response.status().as_u16()),
        duration,
    );
    response
}

// --- Donation API ---

async fn donate(
    State(state): State<AppState>,
    Json(input): Json<DonateCreateIn>,
) -> Result<impl IntoResponse, AppError> {
    if !input.value.is_finite() || input.value <= 0.0 {
        return Err(AppError::Validation("value must be greater than 0".into()));
    }
    let date = parse_datetime(&input.date).map_err(AppError::Validation)?;
    let donate =
        repo::create_donate(&state.pool, input.name, input.value, date, input.commentary).await?;
    Ok((StatusCode::CREATED, Json(donate)))
}

async fn balance(State(state): State<AppState>) -> Result<Json<DonateBalance>, AppError> {
    let total = repo::get_balance(&state.pool).await?;
    Ok(Json(DonateBalance { total }))
}

async fn last_donations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let donations = repo::get_last(&state.pool, 10).await?;
    if is_hx(&headers) {
        let rows: Vec<_> = donations
            .iter()
            .map(|d| {
                json!({
                    "name": d.name,
                    "value": py_float_str(d.value),
                })
            })
            .collect();
        Ok(render(&state, "donations.htmx", json!({ "donations": rows }))?.into_response())
    } else {
        Ok(Json(DonationsOut { donations }).into_response())
    }
}

async fn top_donations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    top_response(&state, &headers, None).await
}

async fn top_donations_month(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let since = Utc::now() - Duration::days(30);
    top_response(&state, &headers, Some(since)).await
}

async fn top_response(
    state: &AppState,
    headers: &HeaderMap,
    since: Option<chrono::DateTime<Utc>>,
) -> Result<Response, AppError> {
    let donators = repo::get_top(&state.pool, 5, since).await?;
    if is_hx(headers) {
        let rows: Vec<_> = donators
            .iter()
            .map(|d| {
                json!({
                    "name": d.name,
                    "total": format!("{:.2}", d.total),
                })
            })
            .collect();
        Ok(render(state, "top_donators.htmx", json!({ "donators": rows }))?.into_response())
    } else {
        let out: Vec<TopDonatorOut> = donators.into_iter().map(Into::into).collect();
        Ok(Json(TopDonatorsOut { donators: out }).into_response())
    }
}

// --- Widget API ---

async fn widget_add(
    State(state): State<AppState>,
    Json(input): Json<WidgetCreateIn>,
) -> Result<impl IntoResponse, AppError> {
    if input.timeout <= 0 {
        return Err(AppError::Validation(
            "timeout must be greater than 0".into(),
        ));
    }
    if let Some(showtime) = input.showtime
        && showtime <= 0
    {
        return Err(AppError::Validation(
            "showtime must be greater than 0".into(),
        ));
    }
    let showtime = input.showtime.unwrap_or(state.config.showtime);
    let widget = repo::add_widget(
        &state.pool,
        input.name,
        input.timeout,
        showtime,
        input.template,
        input.order,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(widget)))
}

async fn widgets_get(State(state): State<AppState>) -> Result<Json<Vec<WidgetOut>>, AppError> {
    Ok(Json(repo::get_widgets(&state.pool).await?))
}

async fn widget_output(
    state: &AppState,
    headers: &HeaderMap,
    widget: WidgetOut,
) -> Result<Response, AppError> {
    if is_hx(headers) {
        Ok(render(state, "widget.htmx", json!({ "template": widget.template }))?.into_response())
    } else {
        Ok(Json(widget).into_response())
    }
}

async fn widget_get(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(widget_id): Path<i64>,
) -> Result<Response, AppError> {
    let widget = repo::get_widget(&state.pool, widget_id).await?;
    widget_output(&state, &headers, widget).await
}

// --- Public pages ---

async fn page_index(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    render(&state, "index.html", json!({}))
}

async fn page_donations(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    render(&state, "donations_page.html", json!({}))
}

async fn page_widget(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(widget_id): Path<i64>,
) -> Result<Response, AppError> {
    let widget = repo::get_widget(&state.pool, widget_id).await?;
    widget_output(&state, &headers, widget).await
}

// --- Admin ---

async fn admin_index(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let widgets = repo::get_widgets(&state.pool).await?;
    render(
        &state,
        "admin/index.html",
        json!({ "widgets": widgets, "current_path": "/admin/" }),
    )
}

async fn admin_widget_new(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    render(
        &state,
        "admin/widget_create.html",
        json!({
            "default_showtime": state.config.showtime,
            "current_path": "/admin/widget/new",
        }),
    )
}

async fn admin_widget_create(
    State(state): State<AppState>,
    Form(form): Form<WidgetForm>,
) -> Result<Redirect, AppError> {
    let (name, timeout, showtime, template, order) = parse_widget_form(form)?;
    repo::add_widget(&state.pool, name, timeout, showtime, template, order).await?;
    Ok(Redirect::to("/admin/"))
}

async fn admin_widget_preview(
    State(state): State<AppState>,
    Path(widget_id): Path<i64>,
) -> Result<Html<String>, AppError> {
    let widget = repo::get_widget(&state.pool, widget_id).await?;
    render(
        &state,
        "admin/widget_preview.html",
        json!({
            "widget": widget,
            "current_path": format!("/admin/widget/{widget_id}/preview"),
        }),
    )
}

async fn admin_widget_preview_frame(
    State(state): State<AppState>,
    Path(widget_id): Path<i64>,
) -> Result<Html<String>, AppError> {
    render(
        &state,
        "admin/widget_preview_frame.html",
        json!({ "widget_id": widget_id }),
    )
}

async fn admin_widget_edit(
    State(state): State<AppState>,
    Path(widget_id): Path<i64>,
) -> Result<Html<String>, AppError> {
    let widget = repo::get_widget(&state.pool, widget_id).await?;
    render(
        &state,
        "admin/widget_edit.html",
        json!({
            "widget": widget,
            "current_path": format!("/admin/widget/{widget_id}/edit"),
        }),
    )
}

async fn admin_widget_update(
    State(state): State<AppState>,
    Path(widget_id): Path<i64>,
    Form(form): Form<WidgetForm>,
) -> Result<Redirect, AppError> {
    let (name, timeout, showtime, template, order) = parse_widget_form(form)?;
    repo::update_widget(
        &state.pool,
        widget_id,
        name,
        timeout,
        showtime,
        template,
        order,
    )
    .await?;
    Ok(Redirect::to("/admin/"))
}

async fn admin_widget_delete(
    State(state): State<AppState>,
    Path(widget_id): Path<i64>,
) -> Result<StatusCode, AppError> {
    repo::delete_widget(&state.pool, widget_id).await?;
    Ok(StatusCode::OK)
}

async fn admin_donation_new(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    let now = Local::now().format("%Y-%m-%dT%H:%M").to_string();
    render(
        &state,
        "admin/donation_create.html",
        json!({
            "now": now,
            "current_path": "/admin/donations/new",
        }),
    )
}

async fn admin_donation_create(
    State(state): State<AppState>,
    Form(form): Form<DonationForm>,
) -> Result<Redirect, AppError> {
    let date = parse_datetime(&form.date).map_err(AppError::Validation)?;
    let commentary = form.commentary.filter(|c| !c.is_empty());
    repo::create_donate(&state.pool, form.name, form.value, date, commentary).await?;
    Ok(Redirect::to("/admin/donations/"))
}

async fn admin_donations(
    State(state): State<AppState>,
    Query(query): Query<PageQuery>,
) -> Result<Html<String>, AppError> {
    let page = match query.page.as_deref().map(str::trim) {
        None | Some("") => 1,
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_| AppError::Validation("page must be an integer".into()))?,
    };
    if page < 1 {
        return Err(AppError::Validation("page must be >= 1".into()));
    }
    const PAGE_SIZE: i64 = 20;
    let offset = (page - 1) * PAGE_SIZE;
    let donations = repo::get_page(&state.pool, offset, PAGE_SIZE).await?;
    let total = repo::count_donates(&state.pool).await?;
    let total_pages = std::cmp::max(1, (total + PAGE_SIZE - 1) / PAGE_SIZE);
    let rows: Vec<_> = donations
        .iter()
        .map(|d| {
            let date_display = parse_datetime(&d.date)
                .map(|dt| format_display(&dt))
                .unwrap_or_else(|_| d.date.clone());
            json!({
                "id": d.id,
                "name": d.name,
                "value": format!("{:.2}", d.value),
                "date_display": date_display,
            })
        })
        .collect();
    render(
        &state,
        "admin/donations.html",
        json!({
            "donations": rows,
            "page": page,
            "total_pages": total_pages,
            "total": total,
            "current_path": "/admin/donations/",
        }),
    )
}

async fn admin_donation_edit(
    State(state): State<AppState>,
    Path(donate_id): Path<i64>,
) -> Result<Html<String>, AppError> {
    let donate = repo::get_donate(&state.pool, donate_id).await?;
    let date_input = parse_datetime(&donate.date)
        .map(|dt| format_input(&dt))
        .unwrap_or_else(|_| donate.date.clone());
    render(
        &state,
        "admin/donation_edit.html",
        json!({
            "donate": {
                "id": donate.id,
                "name": donate.name,
                "value": py_float_str(donate.value),
                "date_input": date_input,
                "commentary": donate.commentary,
            },
            "current_path": format!("/admin/donations/{donate_id}/edit"),
        }),
    )
}

async fn admin_donation_update(
    State(state): State<AppState>,
    Path(donate_id): Path<i64>,
    Form(form): Form<DonationForm>,
) -> Result<Redirect, AppError> {
    let date = parse_datetime(&form.date).map_err(AppError::Validation)?;
    let commentary = form.commentary.filter(|c| !c.is_empty());
    repo::update_donate(
        &state.pool,
        donate_id,
        form.name,
        form.value,
        date,
        commentary,
    )
    .await?;
    Ok(Redirect::to("/admin/donations/"))
}

async fn admin_donation_delete(
    State(state): State<AppState>,
    Path(donate_id): Path<i64>,
) -> Result<StatusCode, AppError> {
    repo::delete_donate(&state.pool, donate_id).await?;
    Ok(StatusCode::OK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    struct TestApp {
        router: Router,
        db: crate::test_db::TestDb,
    }

    async fn test_app() -> Option<TestApp> {
        let db = crate::test_db::create().await?;
        repo::init_db(&db.pool).await.unwrap();
        let config = Config {
            database_url: db.url.clone(),
            showtime: 30,
            sentry_dsn: String::new(),
            sentry_traces_sample_rate: 1.0,
            host: "127.0.0.1".into(),
            port: 0,
        };
        let state = AppState {
            pool: db.pool.clone(),
            config: Arc::new(config),
            templates: Arc::new(crate::templates::environment()),
            perf: None,
        };
        Some(TestApp {
            router: router(state),
            db,
        })
    }

    async fn request(
        app: &Router,
        method: &str,
        uri: &str,
        content_type: Option<&str>,
        body: Option<String>,
    ) -> (StatusCode, HeaderMap, String) {
        let mut builder = axum::http::Request::builder().method(method).uri(uri);
        if let Some(ct) = content_type {
            builder = builder.header("content-type", ct);
        }
        let body = body.map(Body::from).unwrap_or_else(Body::empty);
        let response = app
            .clone()
            .oneshot(builder.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&bytes).to_string())
    }

    async fn request_hx(app: &Router, uri: &str) -> (StatusCode, HeaderMap, String) {
        let builder = axum::http::Request::builder()
            .method("GET")
            .uri(uri)
            .header("hx-request", "true");
        let response = app
            .clone()
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, headers, String::from_utf8_lossy(&bytes).to_string())
    }

    async fn post_json(app: &Router, uri: &str, body: serde_json::Value) -> (StatusCode, String) {
        let (status, _, text) = request(
            app,
            "POST",
            uri,
            Some("application/json"),
            Some(body.to_string()),
        )
        .await;
        (status, text)
    }

    #[tokio::test]
    async fn donation_api_flow() {
        let Some(test) = test_app().await else {
            eprintln!("skipping: TEST_DATABASE_URL not set");
            return;
        };
        let app = &test.router;

        let (status, text) = post_json(
            app,
            "/donate",
            json!({
                "name": "Alice",
                "value": 10.0,
                "date": "2024-03-01T10:00:00",
                "commentary": "great stream!"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let created: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(created["name"], "Alice");
        assert_eq!(created["value"], 10.0);
        assert_eq!(created["commentary"], "great stream!");
        assert!(created["id"].as_i64().is_some());

        let (status, text) = post_json(
            app,
            "/donate",
            json!({"name": "Bob", "value": 5.0, "date": "2024-03-02T10:00:00"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let bob: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(bob["commentary"].is_null());

        let (status, _, text) = request(app, "GET", "/balance", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["total"],
            15.0
        );

        let (status, _, text) = request(app, "GET", "/donations/last", None, None).await;
        assert_eq!(status, StatusCode::OK);
        let body: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(body["donations"][0]["name"], "Bob");
        assert_eq!(body["donations"].as_array().unwrap().len(), 2);

        let (status, headers, text) = request_hx(app, "/donations/last").await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            headers
                .get("content-type")
                .unwrap()
                .to_str()
                .unwrap()
                .contains("text/html")
        );
        assert!(text.contains("Alice"));
        assert!(text.contains("10.0"));

        let (status, _) = post_json(
            app,
            "/donate",
            json!({"name": "X", "value": 0.0, "date": "2024-03-01T10:00:00"}),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        test.db.cleanup().await;
    }

    #[tokio::test]
    async fn widget_api_and_error_envelope() {
        let Some(test) = test_app().await else {
            eprintln!("skipping: TEST_DATABASE_URL not set");
            return;
        };
        let app = &test.router;

        let (status, _, text) = request(app, "GET", "/widget/", None, None).await;
        assert_eq!(status, StatusCode::OK);
        let widgets: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(widgets.len(), 4);

        let (status, text) = post_json(
            app,
            "/widget/",
            json!({
                "name": "new_widget",
                "timeout": 5,
                "template": "<div>test</div>"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let created: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(created["showtime"], 30);
        let id = created["id"].as_i64().unwrap();

        let (status, _, text) = request(app, "GET", &format!("/widget/{id}"), None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap()["name"],
            "new_widget"
        );

        let (status, _, text) = request(app, "GET", "/widget/9999", None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let error: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(error["error"], "not_found");
        assert_eq!(error["detail"], "WidgetNotFoundError");

        let (status, _, text) = request(app, "GET", "/page/", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.contains("widget-slot"));
        test.db.cleanup().await;
    }

    #[tokio::test]
    async fn admin_donations_flow() {
        let Some(test) = test_app().await else {
            eprintln!("skipping: TEST_DATABASE_URL not set");
            return;
        };
        let app = &test.router;

        let (status, text) = post_json(
            app,
            "/donate",
            json!({"name": "Carol", "value": 7.0, "date": "2024-03-01T10:00:00"}),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let id = serde_json::from_str::<serde_json::Value>(&text).unwrap()["id"]
            .as_i64()
            .unwrap();

        let (status, _, text) = request(app, "GET", "/admin/donations/", None, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.contains("Carol"));

        let (status, _, text) = request(
            app,
            "GET",
            &format!("/admin/donations/{id}/edit"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.contains("Carol"));

        let (status, headers, _) = request(
            app,
            "POST",
            &format!("/admin/donations/{id}/edit"),
            Some("application/x-www-form-urlencoded"),
            Some("name=Carol+Updated&value=8.0&date=2024-03-01T10:00".into()),
        )
        .await;
        assert_eq!(status, StatusCode::SEE_OTHER);
        assert_eq!(headers.get("location").unwrap(), "/admin/donations/");

        let (status, _, text) = request(
            app,
            "GET",
            &format!("/admin/donations/{id}/edit"),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(text.contains("Carol Updated"));

        let (status, _, _) =
            request(app, "DELETE", &format!("/admin/donations/{id}"), None, None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, _, _) = request(app, "DELETE", "/admin/donations/9999", None, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        test.db.cleanup().await;
    }
}
