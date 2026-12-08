//! HTTP surface for the studio.

use crate::db::{
    self, BenchReport, CheckpointResult, IdRange, Overview, QueryOutcome, SchemaResponse,
    SimulatedOrder,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use decentdb::Db;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const OVERVIEW_TTL: Duration = Duration::from_secs(45);
const MAX_ACTIVITY: usize = 12;

#[derive(Clone)]
pub struct AppState {
    pub reader: Arc<Db>,
    pub writer: Arc<Db>,
    pub write_lock: Arc<Mutex<()>>,
    pub path: Arc<PathBuf>,
    pub ids: Arc<IdRange>,
    pub next_order: Arc<AtomicI64>,
    pub next_item: Arc<AtomicI64>,
    pub overview_cache: Arc<Mutex<Option<(Instant, Overview)>>>,
    pub activity: Arc<Mutex<VecDeque<ActivityItem>>>,
    pub started: Instant,
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl From<String> for ApiError {
    fn from(value: String) -> Self {
        Self::internal(value)
    }
}

impl From<tokio::task::JoinError> for ApiError {
    fn from(value: tokio::task::JoinError) -> Self {
        Self::internal(format!("background task failed: {value}"))
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}

#[derive(Serialize, Clone)]
pub struct ActivityItem {
    pub order_id: i64,
    pub customer_name: String,
    pub total_cents: i64,
    pub latency_ms: f64,
    pub lsn: u64,
    pub created_at: String,
    pub items: usize,
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
    engine_version: String,
    uptime_seconds: u64,
}

#[derive(Deserialize)]
struct QueryRequest {
    sql: String,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct PreviewParams {
    limit: Option<usize>,
}

fn overview(state: &AppState) -> Result<Overview, ApiError> {
    let mut cache = state
        .overview_cache
        .lock()
        .map_err(|_| ApiError::internal("overview cache poisoned"))?;
    if let Some((at, data)) = cache.as_ref()
        && at.elapsed() < OVERVIEW_TTL
    {
        return Ok(data.clone());
    }
    let data = db::build_overview(&state.reader, &state.path)?;
    *cache = Some((Instant::now(), data.clone()));
    Ok(data)
}

fn invalidate_overview(state: &AppState) {
    if let Ok(mut cache) = state.overview_cache.lock() {
        *cache = None;
    }
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}

async fn styles() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../web/styles.css"),
    )
        .into_response()
}

async fn script() -> Response {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("../web/app.js"),
    )
        .into_response()
}

async fn health(State(state): State<AppState>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        engine_version: decentdb::version().to_string(),
        uptime_seconds: state.started.elapsed().as_secs(),
    })
}

async fn get_overview(State(state): State<AppState>) -> Result<Json<Overview>, ApiError> {
    let state_for_task = state.clone();
    let data = tokio::task::spawn_blocking(move || overview(&state_for_task)).await??;
    Ok(Json(data))
}

async fn run_sql(
    State(state): State<AppState>,
    Json(request): Json<QueryRequest>,
) -> Result<Json<QueryOutcome>, ApiError> {
    let sql = request.sql.trim().trim_end_matches(';').trim().to_string();
    if sql.is_empty() {
        return Err(ApiError::bad_request("SQL is empty"));
    }
    let first = sql
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if !matches!(first.as_str(), "SELECT" | "WITH" | "EXPLAIN") {
        return Err(ApiError::bad_request(
            "The query lab is read-only. Run SELECT, WITH, or EXPLAIN statements.",
        ));
    }
    let limit = request.limit.unwrap_or(db::QUERY_ROW_LIMIT).clamp(1, 500);
    let reader = Arc::clone(&state.reader);
    let sql_for_task = sql.clone();
    let joined = tokio::time::timeout(
        Duration::from_secs(30),
        tokio::task::spawn_blocking(move || db::run_query(&reader, &sql_for_task, limit)),
    )
    .await
    .map_err(|_| ApiError::bad_request("Query exceeded the 30 second safety limit."))??;
    let outcome = joined?;
    Ok(Json(outcome))
}

async fn schema(State(state): State<AppState>) -> Result<Json<SchemaResponse>, ApiError> {
    let reader = Arc::clone(&state.reader);
    let path = Arc::clone(&state.path);
    let data = tokio::task::spawn_blocking(move || db::schema(&reader, &path)).await??;
    Ok(Json(data))
}

async fn preview(
    State(state): State<AppState>,
    Path(table): Path<String>,
    Query(params): Query<PreviewParams>,
) -> Result<Json<QueryOutcome>, ApiError> {
    let limit = params.limit.unwrap_or(10).clamp(1, 100);
    let reader = Arc::clone(&state.reader);
    let data =
        tokio::task::spawn_blocking(move || db::preview_table(&reader, &table, limit)).await??;
    Ok(Json(data))
}

async fn benchmark(State(state): State<AppState>) -> Result<Json<BenchReport>, ApiError> {
    let reader = Arc::clone(&state.reader);
    let writer = Arc::clone(&state.writer);
    let write_lock = Arc::clone(&state.write_lock);
    let path = Arc::clone(&state.path);
    let joined = tokio::time::timeout(
        Duration::from_secs(180),
        tokio::task::spawn_blocking(move || {
            db::run_benchmarks(&reader, &writer, &write_lock, &path)
        }),
    )
    .await
    .map_err(|_| ApiError::internal("Benchmark suite timed out."))??;
    let report = joined?;
    refresh_search_in_background(&state);
    Ok(Json(report))
}

async fn checkpoint(State(state): State<AppState>) -> Result<Json<CheckpointResult>, ApiError> {
    let writer = Arc::clone(&state.writer);
    let write_lock = Arc::clone(&state.write_lock);
    let path = Arc::clone(&state.path);
    let data =
        tokio::task::spawn_blocking(move || db::checkpoint(&writer, &write_lock, &path)).await??;
    refresh_search_in_background(&state);
    Ok(Json(data))
}

async fn simulate(State(state): State<AppState>) -> Result<Json<SimulatedOrder>, ApiError> {
    let reader = Arc::clone(&state.reader);
    let writer = Arc::clone(&state.writer);
    let write_lock = Arc::clone(&state.write_lock);
    let ids = Arc::clone(&state.ids);
    let next_order = Arc::clone(&state.next_order);
    let next_item = Arc::clone(&state.next_item);
    let order = tokio::task::spawn_blocking(move || {
        db::simulate_order(&reader, &writer, &write_lock, &next_order, &next_item, &ids)
    })
    .await??;
    invalidate_overview(&state);
    refresh_search_in_background(&state);
    if let Ok(mut activity) = state.activity.lock() {
        activity.push_front(ActivityItem {
            order_id: order.order_id,
            customer_name: order.customer_name.clone(),
            total_cents: order.total_cents,
            latency_ms: order.latency_ms,
            lsn: order.lsn,
            created_at: order.order_date.clone(),
            items: order.items.len(),
        });
        activity.truncate(MAX_ACTIVITY);
    }
    Ok(Json(order))
}

async fn activity(State(state): State<AppState>) -> Json<Vec<ActivityItem>> {
    let items = state
        .activity
        .lock()
        .map(|activity| activity.iter().cloned().collect())
        .unwrap_or_default();
    Json(items)
}

#[derive(Serialize)]
struct ReindexResponse {
    elapsed_ms: f64,
}

async fn reindex(State(state): State<AppState>) -> Result<Json<ReindexResponse>, ApiError> {
    let reader = Arc::clone(&state.reader);
    let write_lock = Arc::clone(&state.write_lock);
    let started = Instant::now();
    tokio::task::spawn_blocking(move || {
        let _guard = write_lock
            .lock()
            .map_err(|_| "write lock poisoned".to_string())?;
        db::warm_search_indexes(&reader)
    })
    .await??;
    Ok(Json(ReindexResponse {
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
    }))
}

fn refresh_search_in_background(state: &AppState) {
    let reader = Arc::clone(&state.reader);
    let write_lock = Arc::clone(&state.write_lock);
    tokio::task::spawn_blocking(move || {
        if let Ok(_guard) = write_lock.lock() {
            let _ = db::warm_search_indexes(&reader);
        }
    });
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/static/styles.css", get(styles))
        .route("/static/app.js", get(script))
        .route("/api/health", get(health))
        .route("/api/overview", get(get_overview))
        .route("/api/query", post(run_sql))
        .route("/api/schema", get(schema))
        .route("/api/table/{table}", get(preview))
        .route("/api/benchmark", post(benchmark))
        .route("/api/checkpoint", post(checkpoint))
        .route("/api/reindex", post(reindex))
        .route("/api/simulate", post(simulate))
        .route("/api/activity", get(activity))
        .with_state(state)
}

pub async fn serve(state: AppState, addr: SocketAddr) -> std::io::Result<()> {
    let app = router(state.clone());
    let listener = tokio::net::TcpListener::bind(addr).await?;
    println!("  studio ready at http://{addr}");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    let _ = state.writer.execute("PRAGMA wal_checkpoint(TRUNCATE)");
    Ok(())
}
