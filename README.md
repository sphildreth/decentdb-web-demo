# DecentDB Studio

**A live commerce intelligence app built entirely on [DecentDB](https://crates.io/crates/decentdb) — the durable, embeddable, Rust-native SQL database.**

No Postgres. No SQLite sidecar. No external database process. One Rust binary embeds the storage engine, opens a single `.ddb` file (plus its WAL sidecar), and serves a polished analytics workspace with real SQL, real full-text search, real writes, and live benchmarks.

![Overview](assets/overview.png)

## What it showcases

- **Relational querying** — multi-table schemas, joins, CTEs, grouped aggregates, `EXCEPT`, recursive CTEs, JSON extraction, `LIKE` with trigram indexes, and native `DATE` / `TIMESTAMP` values.
- **Full-text search** — a `USING fulltext` index over 25,000 reviews with phrase queries and BM25 ranking.
- **Durable writes** — every simulated order is an ACID transaction with full WAL sync; the app shows commit latency and the resulting LSN.
- **One writer, many readers** — two native handles share the same file. Queries keep serving snapshots while the writer commits.
- **Performance under measurement** — point lookups with prepared statements, grouped scans, joins, search, durable commits, transactional batches, and eight-thread concurrent reads.
- **Operational visibility** — schema inspection, index inventory, page counts, WAL size, cache configuration, planner `EXPLAIN`, and manual WAL checkpoints.
- **Zero frontend build step** — the UI is vanilla HTML, CSS, and JavaScript embedded into the Rust binary.

![Query Lab](assets/query-lab.png)

## Quick start

```bash
cargo run --release
```

Open **http://127.0.0.1:8787**.

On the first run the app creates `data/studio.ddb`, seeds **397,188 rows** across five tables, builds the indexes, runs `ANALYZE`, and warms the dashboard. There is nothing else to install or start.

### Useful flags

```bash
cargo run --release -- --reset          # wipe and reseed the demo database
cargo run --release -- --port 9000      # serve on another port
DDB_PATH=/tmp/demo.ddb cargo run --release
```

`--help` lists the rest.

### Requirements

- Rust **1.100.1+** (DecentDB's MSRV)
- A C/C++ toolchain and **libclang**, which DecentDB's `pg_query` dependency needs at build time

The app builds DecentDB with `default-features = false` (no Lua extensions).

## The dataset

| Table | Rows | What it holds |
| --- | ---: | --- |
| `customers` | 20,000 | Segments, countries, signup dates, active flag |
| `products` | 2,000 | SKUs, categories, pricing, ratings, JSON attributes |
| `orders` | 100,000 | Customers, timestamps, statuses, channels, totals |
| `order_items` | 250,188 | Line items with quantity and pricing |
| `reviews` | 25,000 | Ratings, titles, bodies, timestamps |
| **Total** | **397,188** | **22 MB database file** |

Everything is synthetic and deterministic. Orders and reviews span **January 2025 through November 2026**; the dashboard deliberately plots only completed months.

## Screens

### Query Lab

A read-only SQL editor with ten curated queries, result tables, automatic charts, elapsed time, and one-click `EXPLAIN`.

![Query chart](assets/query-chart.png)

### Performance Lab

Runs a fresh suite every time. Reads use the reader handle and a warm cache; writes use the writer handle and full WAL sync. No mocks or pre-baked timings.

![Performance Lab](assets/performance.png)

One local run on a 24-core Linux host (NVMe/btrfs):

| Probe | Result |
| --- | ---: |
| Prepared primary-key lookup | **0.7 µs** p50 |
| Grouped scan over 100,000 orders | **17 ms** p50 |
| Join + aggregate over 250,188 line items | **292 ms** p50 |
| Full-text phrase search + BM25 | **11.8 ms** p50 |
| Durable single-row commit | **3.03 ms** p50 |
| 2,000-row transactional batch | **181K rows/s** |
| 8 concurrent readers, 640 lookups | **8.5K queries/s** |

These numbers are hardware- and cache-dependent. The point is the workflow: every figure is measured live and shown with its p50/p95 and iteration count.

### Database

Inspect columns, indexes, table previews, storage pages, WAL size, and cache settings.

![Database](assets/database.png)

## How it works

```
┌──────────────────────────────────────────────────────────────┐
│  Rust binary (Axum)                                          │
│                                                              │
│  worker / API ──► reader Db handle ──┐                       │
│                                      ├── data/studio.ddb     │
│  writes ───────► writer Db handle ───┘   data/studio.ddb.wal │
│                  + write mutex                              │
└──────────────────────────────────────────────────────────────┘
```

- **Two handles, one file.** The reader serves `/api/query`, the dashboard, and benchmarks; the writer handles simulated orders, checkpoints, and maintenance. This makes the one-writer/many-reader isolation model visible instead of hiding it behind a pool.
- **Read-only SQL surface.** The query endpoint accepts `SELECT`, `WITH`, and `EXPLAIN` only. Result sets are capped and timestamped.
- **Prepared statements** are used for point-lookup and write benchmarks, plus the live order transaction.
- **Search indexes are connection-local.** The startup path runs `ALTER INDEX ... REBUILD` for the full-text and trigram indexes on both handles, primes the first search, and refreshes the reader's runtime indexes after writes/checkpoints.
- **Dashboard caching.** The overview is cached for 45 seconds and invalidated by a committed write.
- **Bulk seeding** uses `Db::bulk_load_rows`, then builds indexes and runs `ANALYZE`.

### API

| Method | Path | Purpose |
| --- | --- | --- |
| `GET` | `/api/overview` | KPIs, monthly revenue, categories, status mix, recent orders, engine facts |
| `POST` | `/api/query` | Read-only SQL with `{ "sql": "..." }` |
| `GET` | `/api/schema` | Tables, columns, indexes, storage facts |
| `GET` | `/api/table/{name}` | Table preview (`?limit=10`) |
| `POST` | `/api/simulate` | Commit a random 1–3 line order in a transaction |
| `POST` | `/api/benchmark` | Run the eight-probe performance suite |
| `POST` | `/api/checkpoint` | Checkpoint the WAL and return timings/sizes |
| `POST` | `/api/reindex` | Rebuild full-text + trigram runtime indexes |
| `GET` | `/api/activity` | In-memory feed of simulated orders |
| `GET` | `/api/health` | Engine version and uptime |

## Layout

```
src/
  main.rs      startup, CLI, two-handle setup, dashboard warmup
  seed.rs      deterministic 397K-row dataset and schema
  db.rs        query helpers, overview, schema, benchmarks, live writes
  api.rs       Axum routes and static asset serving
web/
  index.html   application shell
  styles.css   visual system
  app.js       query lab, charts, benchmarks, schema browser
assets/        README screenshots
```

## Notes and limitations

- The demo is intentionally local-only and binds to `127.0.0.1`.
- The SQL editor is read-only by design; writes happen through the simulated-order transaction.
- DecentDB is a single-process embedded engine. The demo opens both handles in one process and serializes writers with a mutex.
- Full-text and trigram runtime indexes are rebuilt per connection on startup; the seed schema and index definitions live in [`src/seed.rs`](src/seed.rs).
- Dataset files under `data/` are ignored by git. The app recreates them on demand.

Built with Rust, Axum, and **DecentDB 3.0.0**. No telemetry; nothing leaves the process.
