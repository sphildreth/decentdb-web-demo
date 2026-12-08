mod api;
mod db;
mod seed;

use api::AppState;
use std::collections::VecDeque;
use std::error::Error;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn print_help() {
    println!(
        "\
DecentDB Studio - an embedded commerce analytics demo

USAGE:
    cargo run --release -- [OPTIONS]

OPTIONS:
    --reset          Delete the demo database and seed it again
    --port <PORT>    HTTP port (default: 8787, or DDB_PORT)
    --help           Show this help

ENVIRONMENT:
    DDB_PATH         Database path (default: data/studio.ddb)
    DDB_PORT         HTTP port (default: 8787)
"
    );
}

async fn run() -> Result<(), Box<dyn Error>> {
    let mut reset = false;
    let mut port: u16 = std::env::var("DDB_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(8787);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--reset" => reset = true,
            "--port" => {
                let value = args.next().ok_or("--port needs a value")?;
                port = value.parse().map_err(|_| "--port must be a number")?;
            }
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            other => return Err(format!("unknown argument: {other} (try --help)").into()),
        }
    }
    let path =
        PathBuf::from(std::env::var("DDB_PATH").unwrap_or_else(|_| "data/studio.ddb".to_string()));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    println!();
    println!("  ┌─────────────────────────────────────────────┐");
    println!("  │  NORTHSTAR SUPPLY · DecentDB Studio         │");
    println!("  └─────────────────────────────────────────────┘");
    println!("  engine    DecentDB {}", decentdb::version());
    println!("  database  {}", path.display());
    if reset {
        println!("  mode      reset requested");
    }
    println!();

    let seeded = seed::ensure(&path, reset)?;
    if seeded {
        println!("  dataset ready");
    } else {
        println!("  opening existing dataset (use --reset to reseed)");
    }

    let (reader, writer) = db::open_pair(&path)?;
    let tables = reader.list_tables().map_err(|e| e.to_string())?;
    if !tables.iter().any(|table| table.name == "orders") {
        return Err(
            "the database exists but does not contain the demo schema; rerun with --reset".into(),
        );
    }
    println!("  rebuilding search runtime indexes...");
    let index_started = Instant::now();
    db::warm_search_indexes(&reader)?;
    db::warm_search_indexes(&writer)?;
    println!("  search indexes ready in {:?}", index_started.elapsed());

    let max_order = reader
        .execute("SELECT COALESCE(MAX(id), 0) FROM orders")
        .map_err(|e| e.to_string())?;
    let max_item = reader
        .execute("SELECT COALESCE(MAX(id), 0) FROM order_items")
        .map_err(|e| e.to_string())?;
    let max_of = |result: decentdb::QueryResult| -> i64 {
        result
            .rows()
            .first()
            .and_then(|row| row.values().first())
            .map(|value| match value {
                decentdb::Value::Int64(v) => *v,
                decentdb::Value::Float64(v) => *v as i64,
                _ => 0,
            })
            .unwrap_or(0)
    };
    let ids = Arc::new(db::read_ids(&reader)?);

    let state = AppState {
        reader: Arc::new(reader),
        writer: Arc::new(writer),
        write_lock: Arc::new(Mutex::new(())),
        path: Arc::new(path.clone()),
        ids,
        next_order: Arc::new(AtomicI64::new(max_of(max_order) + 1)),
        next_item: Arc::new(AtomicI64::new(max_of(max_item) + 1)),
        overview_cache: Arc::new(Mutex::new(None)),
        activity: Arc::new(Mutex::new(VecDeque::new())),
        started: Instant::now(),
    };

    println!("  warming dashboard queries...");
    let warm_started = Instant::now();
    match db::build_overview(&state.reader, &state.path) {
        Ok(overview) => {
            *state
                .overview_cache
                .lock()
                .map_err(|_| "overview cache poisoned")? = Some((Instant::now(), overview));
            println!("  dashboard warm in {:?}", warm_started.elapsed());
        }
        Err(error) => eprintln!("  note: dashboard warmup failed: {error}"),
    }

    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    println!();
    api::serve(state, addr).await?;
    println!("\n  checkpointed and stopped.");
    Ok(())
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("\n  error: {error}\n");
        std::process::exit(1);
    }
}
