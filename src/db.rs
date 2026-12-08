//! Read/query/benchmark helpers around the embedded DecentDB handles.

use crate::seed::{civil_from_days, now_string};
use decentdb::{Db, DbConfig, Value};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Instant;

pub const QUERY_ROW_LIMIT: usize = 300;

#[derive(Clone)]
pub struct IdRange {
    pub customers: i64,
    pub products: i64,
}

#[derive(Clone)]
pub struct SeedMeta {
    pub seed_ms: u64,
    pub rows: u64,
    pub rows_per_sec: f64,
    pub finished_at: String,
}

#[derive(Serialize, Clone)]
pub struct TableSummary {
    pub name: String,
    pub rows: u64,
    pub columns: usize,
    pub indexes: usize,
}

#[derive(Serialize, Clone)]
pub struct EngineView {
    pub version: String,
    pub format_version: u32,
    pub page_size: u32,
    pub cache_mb: usize,
    pub page_count: u32,
    pub file_bytes: u64,
    pub wal_bytes: u64,
    pub wal_sync: String,
    pub isolation: String,
    pub path: String,
    pub tables: usize,
    pub indexes: usize,
    pub seed: Option<SeedMetaView>,
}

#[derive(Serialize, Clone)]
pub struct SeedMetaView {
    pub seed_ms: u64,
    pub rows: u64,
    pub rows_per_sec: f64,
    pub finished_at: String,
}

#[derive(Serialize, Clone)]
pub struct Kpis {
    pub total_rows: u64,
    pub revenue_cents: i64,
    pub completed_orders: i64,
    pub avg_order_cents: f64,
    pub customers: u64,
    pub products: u64,
    pub orders: u64,
    pub reviews: u64,
}

#[derive(Serialize, Clone)]
pub struct MonthlyPoint {
    pub month: String,
    pub orders: i64,
    pub revenue_cents: i64,
}

#[derive(Serialize, Clone)]
pub struct CategorySlice {
    pub category: String,
    pub revenue_cents: i64,
    pub line_items: i64,
}

#[derive(Serialize, Clone)]
pub struct StatusSlice {
    pub status: String,
    pub orders: i64,
    pub revenue_cents: i64,
}

#[derive(Serialize, Clone)]
pub struct RecentOrder {
    pub id: i64,
    pub customer: String,
    pub segment: String,
    pub order_date: String,
    pub total_cents: i64,
    pub status: String,
    pub channel: String,
}

#[derive(Serialize, Clone)]
pub struct Overview {
    pub built_at: String,
    pub kpis: Kpis,
    pub monthly: Vec<MonthlyPoint>,
    pub categories: Vec<CategorySlice>,
    pub status_mix: Vec<StatusSlice>,
    pub recent_orders: Vec<RecentOrder>,
    pub engine: EngineView,
    pub tables: Vec<TableSummary>,
}

#[derive(Serialize, Clone)]
pub struct QueryOutcome {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<serde_json::Value>>,
    pub row_count: usize,
    pub returned: usize,
    pub truncated: bool,
    pub elapsed_ms: f64,
    pub plan: Vec<String>,
}

#[derive(Serialize, Clone)]
pub struct ColumnView {
    pub name: String,
    #[serde(rename = "type")]
    pub column_type: String,
    pub nullable: bool,
    pub primary_key: bool,
    pub default_sql: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct IndexView {
    pub name: String,
    pub kind: String,
    pub unique: bool,
    pub columns: Vec<String>,
    pub predicate_sql: Option<String>,
    pub options: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct TableSchema {
    pub name: String,
    pub rows: u64,
    pub columns: Vec<ColumnView>,
    pub indexes: Vec<IndexView>,
}

#[derive(Serialize, Clone)]
pub struct SchemaResponse {
    pub tables: Vec<TableSchema>,
    pub engine: EngineView,
}

#[derive(Serialize, Clone)]
pub struct CheckpointResult {
    pub elapsed_ms: f64,
    pub file_bytes: u64,
    pub wal_bytes: u64,
    pub page_count: u32,
}

#[derive(Serialize, Clone)]
pub struct OrderLine {
    pub product_id: i64,
    pub name: String,
    pub quantity: i64,
    pub unit_price_cents: i64,
    pub line_total_cents: i64,
}

#[derive(Serialize, Clone)]
pub struct SimulatedOrder {
    pub order_id: i64,
    pub customer_id: i64,
    pub customer_name: String,
    pub segment: String,
    pub country: String,
    pub status: String,
    pub channel: String,
    pub order_date: String,
    pub total_cents: i64,
    pub latency_ms: f64,
    pub lsn: u64,
    pub items: Vec<OrderLine>,
}

#[derive(Serialize, Clone)]
pub struct BenchItem {
    pub id: String,
    pub group: String,
    pub label: String,
    pub detail: String,
    pub kind: String,
    pub p50_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub iterations: usize,
    pub rows: Option<usize>,
    pub value: f64,
    pub unit: String,
    pub sql: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct HostInfo {
    pub os: String,
    pub arch: String,
    pub cores: usize,
}

#[derive(Serialize, Clone)]
pub struct BenchReport {
    pub items: Vec<BenchItem>,
    pub total_ms: f64,
    pub generated_at: String,
    pub host: HostInfo,
    pub engine: EngineView,
}

pub fn base_config() -> DbConfig {
    let mut config = DbConfig::embedded_fast();
    config.cache_size_mb = 128;
    config.retain_paged_row_sources_after_commit = true;
    config
}

pub fn open_pair(path: &Path) -> Result<(Db, Db), String> {
    let reader = Db::open(path, base_config()).map_err(|e| e.to_string())?;
    let writer = Db::open(path, base_config()).map_err(|e| e.to_string())?;
    Ok((reader, writer))
}

/// Full-text and trigram indexes keep a per-connection runtime structure. Rebuild
/// it on startup so the first search is not charged the whole indexing cost.
pub fn warm_search_indexes(writer: &Db) -> Result<(), String> {
    for index in ["idx_reviews_fts", "idx_products_name_trgm"] {
        let sql = format!("ALTER INDEX {index} REBUILD");
        if let Err(error) = writer.execute(&sql) {
            eprintln!("  note: could not rebuild {index}: {error}");
        }
    }
    // Rebuilding installs the runtime index, but the first search still pays
    // some one-time setup. Prime it here instead of charging the first visitor.
    let _ = writer.execute(
        "SELECT id, bm25('idx_reviews_fts') AS rank FROM reviews \
         WHERE fulltext_match('idx_reviews_fts', 'battery') ORDER BY rank DESC LIMIT 1",
    );
    let _ = writer.execute("SELECT id FROM products WHERE name ILIKE '%phone%' LIMIT 1");
    // Materialize the write path's row sources before the first transaction.
    for table in ["orders", "order_items", "customers", "products"] {
        let _ = writer.execute(&format!("SELECT COUNT(*) FROM {table}"));
    }
    Ok(())
}

fn value_i64(value: &Value) -> i64 {
    match value {
        Value::Int64(v) => *v,
        Value::Float64(v) => *v as i64,
        Value::Bool(v) => i64::from(*v),
        _ => 0,
    }
}

fn value_f64(value: &Value) -> f64 {
    match value {
        Value::Int64(v) => *v as f64,
        Value::Float64(v) => *v,
        Value::Decimal { scaled, scale } => *scaled as f64 / 10f64.powi(*scale as i32),
        _ => 0.0,
    }
}

fn value_text(value: &Value) -> String {
    match value {
        Value::Text(v) => v.clone(),
        Value::Null => "NULL".to_string(),
        other => format!("{other:?}"),
    }
}

fn value_date(value: &Value) -> String {
    match value {
        Value::DateDays(days) => {
            let (y, m, d) = civil_from_days(*days);
            format!("{y:04}-{m:02}-{d:02}")
        }
        Value::TimestampMicros(micros) | Value::TimestampTzMicros(micros) => {
            let days = micros.div_euclid(86_400_000_000);
            let rem = micros.rem_euclid(86_400_000_000);
            let (y, m, d) = civil_from_days(days as i32);
            let secs = rem / 1_000_000;
            format!(
                "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}",
                secs / 3600,
                (secs % 3600) / 60,
                secs % 60
            )
        }
        other => value_text(other),
    }
}

fn json_value(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Int64(v) => serde_json::json!(v),
        Value::Float64(v) if v.is_finite() => serde_json::json!(v),
        Value::Float64(v) => serde_json::json!(v.to_string()),
        Value::Bool(v) => serde_json::json!(v),
        Value::Text(v) => serde_json::json!(v),
        Value::Blob(v) => serde_json::json!(format!("<blob {} bytes>", v.len())),
        Value::Decimal { scaled, scale } => {
            let sign = if *scaled < 0 { "-" } else { "" };
            let magnitude = scaled.unsigned_abs();
            let divisor = 10u64.pow(*scale as u32);
            let whole = magnitude / divisor;
            let fraction = magnitude % divisor;
            if *scale == 0 {
                serde_json::json!(format!("{sign}{whole}"))
            } else {
                serde_json::json!(format!(
                    "{sign}{whole}.{fraction:0width$}",
                    width = *scale as usize
                ))
            }
        }
        Value::Uuid(bytes) => {
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            serde_json::json!(format!(
                "{}-{}-{}-{}-{}",
                &hex[0..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            ))
        }
        Value::TimestampMicros(_) | Value::TimestampTzMicros(_) | Value::DateDays(_) => {
            serde_json::json!(value_date(value))
        }
        Value::TimeMicros(v) => serde_json::json!(format!(
            "{:02}:{:02}:{:02}",
            v / 3_600_000_000,
            (v % 3_600_000_000) / 60_000_000,
            (v % 60_000_000) / 1_000_000
        )),
        other => serde_json::json!(format!("{other:?}")),
    }
}

pub fn run_query(db: &Db, sql: &str, limit: usize) -> Result<QueryOutcome, String> {
    let started = Instant::now();
    let result = db.execute(sql).map_err(|e| e.to_string())?;
    let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
    let columns = result.columns().to_vec();
    let row_count = result.rows().len();
    let returned = row_count.min(limit);
    let rows = result
        .rows()
        .iter()
        .take(returned)
        .map(|row| row.values().iter().map(json_value).collect())
        .collect();
    Ok(QueryOutcome {
        columns,
        rows,
        row_count,
        returned,
        truncated: row_count > returned,
        elapsed_ms,
        plan: result.explain_lines().to_vec(),
    })
}

pub fn list_tables(db: &Db) -> Result<Vec<TableSummary>, String> {
    let indexes = db.list_indexes().map_err(|e| e.to_string())?;
    let tables = db.list_tables().map_err(|e| e.to_string())?;
    Ok(tables
        .into_iter()
        .filter(|table| !table.name.starts_with('_'))
        .map(|table| TableSummary {
            indexes: indexes
                .iter()
                .filter(|index| index.table_name == table.name)
                .count(),
            name: table.name,
            rows: table.row_count as u64,
            columns: table.columns.len(),
        })
        .collect())
}

fn read_seed_meta(db: &Db) -> Option<SeedMeta> {
    let result = db.execute("SELECT key, value FROM _demo_meta").ok()?;
    let mut map = HashMap::new();
    for row in result.rows() {
        let values = row.values();
        if let (Some(key), Some(value)) = (
            values.first().and_then(Value::as_text),
            values.get(1).and_then(Value::as_text),
        ) {
            map.insert(key.to_string(), value.to_string());
        }
    }
    Some(SeedMeta {
        seed_ms: map.get("seed_ms")?.parse().ok()?,
        rows: map.get("seed_rows")?.parse().ok()?,
        rows_per_sec: map.get("seed_rows_per_sec")?.parse().ok()?,
        finished_at: map.get("seed_finished_at").cloned().unwrap_or_default(),
    })
}

fn engine_view(db: &Db, path: &Path) -> Result<EngineView, String> {
    let info = db.storage_info().map_err(|e| e.to_string())?;
    let tables = list_tables(db)?;
    let indexes = db.list_indexes().map_err(|e| e.to_string())?;
    let seed = read_seed_meta(db).map(|meta| SeedMetaView {
        seed_ms: meta.seed_ms,
        rows: meta.rows,
        rows_per_sec: meta.rows_per_sec,
        finished_at: meta.finished_at,
    });
    Ok(EngineView {
        version: decentdb::version().to_string(),
        format_version: info.format_version,
        page_size: info.page_size,
        cache_mb: info.cache_size_mb,
        page_count: info.page_count,
        file_bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        wal_bytes: fs::metadata(&info.wal_path)
            .map(|m| m.len())
            .unwrap_or(info.wal_file_size),
        wal_sync: "FULL · fsync per commit".to_string(),
        isolation: "Snapshot isolation · 1 writer / N readers".to_string(),
        path: path.to_string_lossy().to_string(),
        tables: tables.len(),
        indexes: indexes.len(),
        seed,
    })
}

pub fn build_overview(db: &Db, path: &Path) -> Result<Overview, String> {
    let kpi_result = db
        .execute(
            "SELECT COUNT(*) AS orders, SUM(total_cents) AS revenue, AVG(total_cents) AS aov \
             FROM orders WHERE status = 'completed'",
        )
        .map_err(|e| e.to_string())?;
    let kpi = kpi_result
        .rows()
        .first()
        .map(|row| row.values().to_vec())
        .unwrap_or_default();
    let completed_orders = kpi.first().map(value_i64).unwrap_or(0);
    let revenue_cents = kpi.get(1).map(value_i64).unwrap_or(0);
    let avg_order_cents = kpi.get(2).map(value_f64).unwrap_or(0.0);

    let monthly_rows = db
        .execute(
            "SELECT STRFTIME('%Y-%m', order_date) AS month, COUNT(*) AS orders, SUM(total_cents) AS revenue \
             FROM orders WHERE status = 'completed' AND order_date < DATE_TRUNC('month', NOW()) \
             GROUP BY STRFTIME('%Y-%m', order_date) ORDER BY month",
        )
        .map_err(|e| e.to_string())?;
    let monthly = monthly_rows
        .rows()
        .iter()
        .map(|row| {
            let v = row.values();
            MonthlyPoint {
                month: v.first().map(value_text).unwrap_or_default(),
                orders: v.get(1).map(value_i64).unwrap_or(0),
                revenue_cents: v.get(2).map(value_i64).unwrap_or(0),
            }
        })
        .collect();

    let category_rows = db
        .execute(
            "SELECT category, SUM(line_total_cents) AS revenue, COUNT(*) AS line_items \
             FROM order_items JOIN products ON products.id = order_items.product_id \
             GROUP BY category ORDER BY revenue DESC",
        )
        .map_err(|e| e.to_string())?;
    let categories = category_rows
        .rows()
        .iter()
        .map(|row| {
            let v = row.values();
            CategorySlice {
                category: v.first().map(value_text).unwrap_or_default(),
                revenue_cents: v.get(1).map(value_i64).unwrap_or(0),
                line_items: v.get(2).map(value_i64).unwrap_or(0),
            }
        })
        .collect();

    let status_rows = db
        .execute(
            "SELECT status, COUNT(*) AS orders, SUM(total_cents) AS revenue \
             FROM orders GROUP BY status ORDER BY revenue DESC",
        )
        .map_err(|e| e.to_string())?;
    let status_mix = status_rows
        .rows()
        .iter()
        .map(|row| {
            let v = row.values();
            StatusSlice {
                status: v.first().map(value_text).unwrap_or_default(),
                orders: v.get(1).map(value_i64).unwrap_or(0),
                revenue_cents: v.get(2).map(value_i64).unwrap_or(0),
            }
        })
        .collect();

    let recent_rows = db
        .execute(
            "SELECT orders.id, customers.name, customers.segment, orders.order_date, \
                    orders.total_cents, orders.status, orders.channel \
             FROM orders JOIN customers ON customers.id = orders.customer_id \
             ORDER BY orders.order_date DESC LIMIT 6",
        )
        .map_err(|e| e.to_string())?;
    let recent_orders = recent_rows
        .rows()
        .iter()
        .map(|row| {
            let v = row.values();
            RecentOrder {
                id: v.first().map(value_i64).unwrap_or(0),
                customer: v.get(1).map(value_text).unwrap_or_default(),
                segment: v.get(2).map(value_text).unwrap_or_default(),
                order_date: v.get(3).map(value_date).unwrap_or_default(),
                total_cents: v.get(4).map(value_i64).unwrap_or(0),
                status: v.get(5).map(value_text).unwrap_or_default(),
                channel: v.get(6).map(value_text).unwrap_or_default(),
            }
        })
        .collect();

    let tables = list_tables(db)?;
    let total_rows = tables.iter().map(|table| table.rows).sum();
    let find_rows = |name: &str| {
        tables
            .iter()
            .find(|t| t.name == name)
            .map(|t| t.rows)
            .unwrap_or(0)
    };
    Ok(Overview {
        built_at: now_string(),
        kpis: Kpis {
            total_rows,
            revenue_cents,
            completed_orders,
            avg_order_cents,
            customers: find_rows("customers"),
            products: find_rows("products"),
            orders: find_rows("orders"),
            reviews: find_rows("reviews"),
        },
        monthly,
        categories,
        status_mix,
        recent_orders,
        engine: engine_view(db, path)?,
        tables,
    })
}

pub fn schema(db: &Db, path: &Path) -> Result<SchemaResponse, String> {
    let indexes = db.list_indexes().map_err(|e| e.to_string())?;
    let tables = db.list_tables().map_err(|e| e.to_string())?;
    let tables = tables
        .into_iter()
        .filter(|table| !table.name.starts_with('_'))
        .map(|table| TableSchema {
            name: table.name.clone(),
            rows: table.row_count as u64,
            columns: table
                .columns
                .iter()
                .map(|column| ColumnView {
                    name: column.name.clone(),
                    column_type: column.column_type.clone(),
                    nullable: column.nullable,
                    primary_key: column.primary_key,
                    default_sql: column.default_sql.clone(),
                })
                .collect(),
            indexes: indexes
                .iter()
                .filter(|index| index.table_name == table.name)
                .map(|index| IndexView {
                    name: index.name.clone(),
                    kind: index.kind.clone(),
                    unique: index.unique,
                    columns: index.columns.clone(),
                    predicate_sql: index.predicate_sql.clone(),
                    options: index.full_text_options_json.clone(),
                })
                .collect(),
        })
        .collect();
    Ok(SchemaResponse {
        tables,
        engine: engine_view(db, path)?,
    })
}

pub fn preview_table(db: &Db, table: &str, limit: usize) -> Result<QueryOutcome, String> {
    let exists = db
        .list_tables()
        .map_err(|e| e.to_string())?
        .into_iter()
        .any(|candidate| candidate.name == table);
    if !exists {
        return Err(format!("unknown table: {table}"));
    }
    if !table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("invalid table name".to_string());
    }
    run_query(
        db,
        &format!("SELECT * FROM \"{table}\" LIMIT {limit}"),
        limit,
    )
}

pub fn checkpoint(
    writer: &Db,
    write_lock: &Mutex<()>,
    path: &Path,
) -> Result<CheckpointResult, String> {
    let _guard = write_lock
        .lock()
        .map_err(|_| "write lock poisoned".to_string())?;
    let started = Instant::now();
    writer.checkpoint().map_err(|e| e.to_string())?;
    let info = writer.storage_info().map_err(|e| e.to_string())?;
    Ok(CheckpointResult {
        elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        file_bytes: fs::metadata(path).map(|m| m.len()).unwrap_or(0),
        wal_bytes: fs::metadata(&info.wal_path)
            .map(|m| m.len())
            .unwrap_or(info.wal_file_size),
        page_count: info.page_count,
    })
}

pub fn read_ids(reader: &Db) -> Result<IdRange, String> {
    let customers = reader
        .execute("SELECT MAX(id) FROM customers")
        .map_err(|e| e.to_string())?;
    let products = reader
        .execute("SELECT MAX(id) FROM products")
        .map_err(|e| e.to_string())?;
    let max_of = |result: decentdb::QueryResult| -> i64 {
        result
            .rows()
            .first()
            .and_then(|row| row.values().first())
            .map(value_i64)
            .unwrap_or(0)
    };
    Ok(IdRange {
        customers: max_of(customers),
        products: max_of(products),
    })
}

fn xorshift(mut state: u64) -> u64 {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    state
}

pub fn simulate_order(
    reader: &Db,
    writer: &Db,
    write_lock: &Mutex<()>,
    next_order: &AtomicI64,
    next_item: &AtomicI64,
    ids: &IdRange,
) -> Result<SimulatedOrder, String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos() as u64)
        .unwrap_or(0x1234_5678);
    let mut rand = xorshift(nanos ^ 0xA5A5_5A5A_1234_9876);
    let next = |rand: &mut u64| {
        *rand = xorshift(*rand);
        *rand
    };

    let customer_id = 1 + (next(&mut rand) % ids.customers.max(1) as u64) as i64;
    let customer = reader
        .execute_with_params(
            "SELECT name, segment, country FROM customers WHERE id = $1",
            &[Value::Int64(customer_id)],
        )
        .map_err(|e| e.to_string())?;
    let customer_values = customer
        .rows()
        .first()
        .map(|row| row.values().to_vec())
        .ok_or_else(|| "customer not found".to_string())?;
    let customer_name = value_text(customer_values.first().unwrap_or(&Value::Null));
    let segment = value_text(customer_values.get(1).unwrap_or(&Value::Null));
    let country = value_text(customer_values.get(2).unwrap_or(&Value::Null));

    let item_count = 1 + (next(&mut rand) % 3) as i64;
    let mut lines = Vec::with_capacity(item_count as usize);
    let mut total_cents = 0i64;
    for _ in 0..item_count {
        let product_id = 1 + (next(&mut rand) % ids.products.max(1) as u64) as i64;
        let product = reader
            .execute_with_params(
                "SELECT name, price_cents FROM products WHERE id = $1",
                &[Value::Int64(product_id)],
            )
            .map_err(|e| e.to_string())?;
        let values = product
            .rows()
            .first()
            .map(|row| row.values().to_vec())
            .ok_or_else(|| "product not found".to_string())?;
        let name = value_text(values.first().unwrap_or(&Value::Null));
        let price = values.get(1).map(value_i64).unwrap_or(0);
        let quantity = 1 + (next(&mut rand) % 3) as i64;
        let line_total = price * quantity;
        total_cents += line_total;
        lines.push(OrderLine {
            product_id,
            name,
            quantity,
            unit_price_cents: price,
            line_total_cents: line_total,
        });
    }
    let channel = ["web", "mobile", "partner"][(next(&mut rand) % 3) as usize].to_string();
    let order_id = next_order.fetch_add(1, Ordering::SeqCst);

    let _guard = write_lock
        .lock()
        .map_err(|_| "write lock poisoned".to_string())?;
    let started = Instant::now();
    let mut txn = writer.transaction().map_err(|e| e.to_string())?;
    let mut item_id = next_item.fetch_add(lines.len() as i64, Ordering::SeqCst);
    let result = (|| -> Result<(), decentdb::DbError> {
        let order_stmt = txn.prepare(
            "INSERT INTO orders \
             (id, customer_id, order_date, status, channel, total_cents, discount_cents, shipping_country) \
             VALUES ($1, $2, NOW(), 'completed', $3, $4, 0, $5)",
        )?;
        order_stmt.execute_in(
            &mut txn,
            &[
                Value::Int64(order_id),
                Value::Int64(customer_id),
                Value::Text(channel.clone()),
                Value::Int64(total_cents),
                Value::Text(country.clone()),
            ],
        )?;
        let item_stmt = txn.prepare(
            "INSERT INTO order_items \
             (id, order_id, product_id, quantity, unit_price_cents, line_total_cents) \
             VALUES ($1, $2, $3, $4, $5, $6)",
        )?;
        for line in &lines {
            item_stmt.execute_in(
                &mut txn,
                &[
                    Value::Int64(item_id),
                    Value::Int64(order_id),
                    Value::Int64(line.product_id),
                    Value::Int64(line.quantity),
                    Value::Int64(line.unit_price_cents),
                    Value::Int64(line.line_total_cents),
                ],
            )?;
            item_id += 1;
        }
        Ok(())
    })();
    let lsn = match result {
        Ok(()) => txn.commit().map_err(|e| e.to_string())?,
        Err(error) => {
            let _ = txn.rollback();
            return Err(error.to_string());
        }
    };
    let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(SimulatedOrder {
        order_id,
        customer_id,
        customer_name,
        segment,
        country,
        status: "completed".to_string(),
        channel,
        order_date: now_string(),
        total_cents,
        latency_ms,
        lsn,
        items: lines,
    })
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

fn latency_item(
    id: &str,
    group: &str,
    label: &str,
    detail: &str,
    times: &[f64],
    rows: Option<usize>,
    sql: Option<String>,
) -> BenchItem {
    let mut sorted = times.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50 = percentile(&sorted, 0.50);
    BenchItem {
        id: id.to_string(),
        group: group.to_string(),
        label: label.to_string(),
        detail: detail.to_string(),
        kind: "latency".to_string(),
        p50_ms: Some(p50),
        p95_ms: Some(percentile(&sorted, 0.95)),
        min_ms: sorted.first().copied(),
        max_ms: sorted.last().copied(),
        iterations: times.len(),
        rows,
        value: p50,
        unit: "ms".to_string(),
        sql,
    }
}

pub fn run_benchmarks(
    db: &Db,
    writer: &Db,
    write_lock: &Mutex<()>,
    path: &Path,
) -> Result<BenchReport, String> {
    let started = Instant::now();
    let mut items = Vec::new();

    let point_sql = "SELECT id, name, price_cents, rating FROM products WHERE id = $1";
    let point_stmt = db.prepare(point_sql).map_err(|e| e.to_string())?;
    let mut times = Vec::with_capacity(240);
    let mut point_rows = 0;
    for i in 0..240 {
        let id = 1 + (i * 97 % 2000) as i64;
        let t = Instant::now();
        let result = point_stmt
            .execute(&[Value::Int64(id)])
            .map_err(|e| e.to_string())?;
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        point_rows = result.rows().len();
    }
    items.push(latency_item(
        "point",
        "read",
        "Prepared point lookup",
        "Primary-key lookup on products through a reusable prepared statement.",
        &times,
        Some(point_rows),
        Some(point_sql.to_string()),
    ));

    let scan_sql = "SELECT status, COUNT(*) AS orders, SUM(total_cents) AS revenue FROM orders GROUP BY status ORDER BY revenue DESC";
    let mut times = Vec::new();
    let mut rows = 0;
    for _ in 0..4 {
        let t = Instant::now();
        rows = db
            .execute(scan_sql)
            .map_err(|e| e.to_string())?
            .rows()
            .len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    items.push(latency_item(
        "scan",
        "read",
        "Grouped scan",
        "Four-bucket aggregation over every order, with no result cache.",
        &times,
        Some(rows),
        Some(scan_sql.to_string()),
    ));

    let join_sql = "SELECT category, SUM(line_total_cents) AS revenue, COUNT(*) AS line_items \
                    FROM order_items JOIN products ON products.id = order_items.product_id \
                    GROUP BY category ORDER BY revenue DESC";
    let mut times = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        rows = db
            .execute(join_sql)
            .map_err(|e| e.to_string())?
            .rows()
            .len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    items.push(latency_item(
        "join",
        "read",
        "Join + aggregate",
        "Product category revenue across the order-item table.",
        &times,
        Some(rows),
        Some(join_sql.to_string()),
    ));

    let fts_sql = "SELECT id, product_id, rating, title, bm25('idx_reviews_fts') AS relevance \
                   FROM reviews \
                   WHERE fulltext_match('idx_reviews_fts', '\"battery life\" OR \"noise cancellation\"') \
                   ORDER BY relevance DESC LIMIT 20";
    let mut times = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        rows = db.execute(fts_sql).map_err(|e| e.to_string())?.rows().len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    items.push(latency_item(
        "fulltext",
        "search",
        "Full-text + BM25",
        "Phrase query against the tokenized review index, ranked with BM25.",
        &times,
        Some(rows),
        Some(fts_sql.to_string()),
    ));

    let trigram_sql =
        "SELECT id, name, category, price_cents FROM products WHERE name ILIKE '%phone%' LIMIT 50";
    let mut times = Vec::new();
    for _ in 0..40 {
        let t = Instant::now();
        rows = db
            .execute(trigram_sql)
            .map_err(|e| e.to_string())?
            .rows()
            .len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    items.push(latency_item(
        "trigram",
        "search",
        "Trigram substring",
        "Case-insensitive `%phone%` search served by a trigram index.",
        &times,
        Some(rows),
        Some(trigram_sql.to_string()),
    ));

    // Durable autocommit writes.
    {
        let _guard = write_lock
            .lock()
            .map_err(|_| "write lock poisoned".to_string())?;
        writer
            .execute("DELETE FROM _bench_writes WHERE id >= 9000000")
            .map_err(|e| e.to_string())?;
        let stmt = writer
            .prepare("INSERT INTO _bench_writes (id, payload, created_at) VALUES ($1, $2, NOW())")
            .map_err(|e| e.to_string())?;
        let mut times = Vec::new();
        for i in 0..16 {
            let t = Instant::now();
            stmt.execute(&[
                Value::Int64(9_000_000 + i),
                Value::Text(format!("durable-write-{i}")),
            ])
            .map_err(|e| e.to_string())?;
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        items.push(latency_item(
            "write",
            "write",
            "Durable single-row commit",
            "Autocommit INSERT with full WAL sync; each commit is durable when it returns.",
            &times,
            Some(1),
            Some(
                "INSERT INTO _bench_writes (id, payload, created_at) VALUES ($1, $2, NOW())"
                    .to_string(),
            ),
        ));

        let t = Instant::now();
        let mut txn = writer.transaction().map_err(|e| e.to_string())?;
        let stmt = txn
            .prepare("INSERT INTO _bench_writes (id, payload, created_at) VALUES ($1, $2, NOW())")
            .map_err(|e| e.to_string())?;
        for i in 0..2_000 {
            stmt.execute_in(
                &mut txn,
                &[
                    Value::Int64(9_100_000 + i),
                    Value::Text(format!("batch-write-{i}")),
                ],
            )
            .map_err(|e| e.to_string())?;
        }
        txn.commit().map_err(|e| e.to_string())?;
        let elapsed = t.elapsed();
        items.push(BenchItem {
            id: "batch".to_string(),
            group: "write".to_string(),
            label: "Transactional batch".to_string(),
            detail: "2,000 prepared inserts in one ACID transaction, then commit.".to_string(),
            kind: "throughput".to_string(),
            p50_ms: Some(elapsed.as_secs_f64() * 1000.0),
            p95_ms: None,
            min_ms: None,
            max_ms: None,
            iterations: 1,
            rows: Some(2_000),
            value: 2_000.0 / elapsed.as_secs_f64(),
            unit: "rows/s".to_string(),
            sql: None,
        });
        writer
            .execute("DELETE FROM _bench_writes WHERE id >= 9000000")
            .map_err(|e| e.to_string())?;
        let _ = writer.checkpoint();
    }

    // Concurrent readers.
    {
        let threads = 8usize;
        let per_thread = 80usize;
        let barrier = Arc::new(Barrier::new(threads));
        let started_reads = Instant::now();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                let barrier = Arc::clone(&barrier);
                scope.spawn(move || {
                    let stmt = db
                        .prepare("SELECT id, name, price_cents FROM products WHERE id = $1")
                        .expect("prepare concurrent lookup");
                    barrier.wait();
                    for i in 0..per_thread {
                        let id = 1 + (i * 31 % 2000) as i64;
                        let _ = stmt
                            .execute(&[Value::Int64(id)])
                            .expect("concurrent lookup");
                    }
                });
            }
        });
        let elapsed = started_reads.elapsed().as_secs_f64();
        let total = threads * per_thread;
        items.push(BenchItem {
            id: "concurrent".to_string(),
            group: "concurrency".to_string(),
            label: "Concurrent point reads".to_string(),
            detail: format!(
                "{threads} reader threads × {per_thread} prepared lookups, started by a barrier."
            ),
            kind: "throughput".to_string(),
            p50_ms: Some(elapsed * 1000.0 / total as f64),
            p95_ms: None,
            min_ms: None,
            max_ms: None,
            iterations: total,
            rows: Some(total),
            value: total as f64 / elapsed,
            unit: "queries/s".to_string(),
            sql: Some("SELECT id, name, price_cents FROM products WHERE id = $1".to_string()),
        });
    }

    let engine = schema(writer, path)
        .map(|response| response.engine)
        .unwrap_or_else(|_| EngineView {
            version: decentdb::version().to_string(),
            format_version: 0,
            page_size: 0,
            cache_mb: 0,
            page_count: 0,
            file_bytes: 0,
            wal_bytes: 0,
            wal_sync: "FULL".to_string(),
            isolation: "snapshot".to_string(),
            path: path.to_string_lossy().to_string(),
            tables: 0,
            indexes: 0,
            seed: None,
        });

    Ok(BenchReport {
        items,
        total_ms: started.elapsed().as_secs_f64() * 1000.0,
        generated_at: now_string(),
        host: HostInfo {
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            cores: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
        },
        engine,
    })
}
