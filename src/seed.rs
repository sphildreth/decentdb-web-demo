//! Deterministic synthetic dataset for the Northstar Supply demo.
//!
//! The dataset is intentionally realistic enough to exercise joins, aggregates,
//! full-text search, trigram search, JSON extraction, and set operations without
//! shipping a multi-hundred-megabyte fixture in the repository.

use decentdb::{BulkLoadOptions, Db, DbConfig, Value};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::time::Instant;

const CUSTOMERS: i64 = 20_000;
const PRODUCTS: i64 = 2_000;
const ORDERS: i64 = 100_000;
const REVIEWS: i64 = 25_000;

const FIRST: [&str; 24] = [
    "Ada",
    "Grace",
    "Alan",
    "Linus",
    "Margaret",
    "Dennis",
    "Barbara",
    "Ken",
    "Radia",
    "Vint",
    "Tim",
    "Frances",
    "Donald",
    "Edsger",
    "Anita",
    "Bjarne",
    "Hedy",
    "Guido",
    "Lynn",
    "James",
    "Shafi",
    "Sophie",
    "Niklaus",
    "Katherine",
];
const LAST: [&str; 24] = [
    "Lovelace",
    "Hopper",
    "Turing",
    "Torvalds",
    "Hamilton",
    "Ritchie",
    "Liskov",
    "Thompson",
    "Perlman",
    "Cerf",
    "Berners-Lee",
    "Allen",
    "Knuth",
    "Dijkstra",
    "Borg",
    "Stroustrup",
    "Lamarr",
    "van Rossum",
    "Conway",
    "Gosling",
    "Goldwasser",
    "Wilson",
    "Wirth",
    "Johnson",
];
const COUNTRIES: [&str; 12] = [
    "United States",
    "Germany",
    "United Kingdom",
    "Canada",
    "France",
    "Japan",
    "Australia",
    "Netherlands",
    "Sweden",
    "Brazil",
    "Singapore",
    "India",
];
const SEGMENTS: [&str; 4] = ["Enterprise", "Mid-Market", "SMB", "Startup"];
const CATEGORIES: [&str; 8] = [
    "Audio",
    "Computing",
    "Mobile",
    "Home",
    "Wearables",
    "Gaming",
    "Photography",
    "Accessories",
];
const ADJECTIVES: [&str; 20] = [
    "Aurora", "Nimbus", "Vertex", "Lumen", "Atlas", "Nova", "Echo", "Pulse", "Orbit", "Ember",
    "Flux", "Onyx", "Halo", "Prism", "Zen", "Terra", "Apex", "Drift", "Sonic", "Vista",
];
const NOUNS: [&str; 24] = [
    "Headphones",
    "Keyboard",
    "Speaker",
    "Monitor",
    "Charger",
    "Mouse",
    "Camera",
    "Watch",
    "Tablet",
    "Router",
    "Lamp",
    "Hub",
    "Tracker",
    "Projector",
    "Microphone",
    "Dock",
    "Console",
    "Lens",
    "Earbuds",
    "Stand",
    "Sensor",
    "Drive",
    "Adapter",
    "Controller",
];
const TOPICS: [&str; 10] = [
    "battery life",
    "noise cancellation",
    "build quality",
    "USB-C charging",
    "comfort",
    "soundstage",
    "setup",
    "app support",
    "value",
    "shipping",
];
const COLORS: [&str; 5] = ["black", "white", "silver", "navy", "sand"];
const MATERIALS: [&str; 4] = ["aluminum", "plastic", "steel", "fabric"];

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn usize(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn i64(&mut self, n: i64) -> i64 {
        (self.next() % n as u64) as i64
    }
}

fn days_from_civil(year: i32, month: i32, day: i32) -> i32 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn timestamp_for_day(day: i64, rng: &mut Rng) -> i64 {
    (days_from_civil(2025, 1, 1) as i64 + day) * 86_400_000_000 + rng.i64(86_400) * 1_000_000
}

fn load(db: &Db, table: &str, columns: &[&str], rows: &[Vec<Value>]) -> Result<(), Box<dyn Error>> {
    db.bulk_load_rows(
        table,
        columns,
        rows,
        BulkLoadOptions {
            batch_size: 5_000,
            sync_interval: 10_000,
            disable_indexes: true,
            checkpoint_on_complete: false,
        },
    )?;
    Ok(())
}

/// Removes the database and every sidecar this demo may create.
pub fn reset_files(path: &Path) -> Result<(), Box<dyn Error>> {
    let raw = path.to_string_lossy();
    for suffix in ["", ".wal", ".coord", ".wal-idx", ".wal-idx.coord"] {
        let target = format!("{raw}{suffix}");
        match fs::remove_file(&target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not remove {target}: {error}").into()),
        }
    }
    Ok(())
}

fn create_schema(db: &Db) -> Result<(), Box<dyn Error>> {
    db.execute_batch(
        r#"
        CREATE TABLE customers (
            id          INT64 PRIMARY KEY,
            name        TEXT NOT NULL,
            email       TEXT NOT NULL UNIQUE,
            country     TEXT NOT NULL,
            segment     TEXT NOT NULL,
            signup_date DATE NOT NULL,
            is_active   BOOL NOT NULL
        );

        CREATE TABLE products (
            id          INT64 PRIMARY KEY,
            sku         TEXT NOT NULL UNIQUE,
            name        TEXT NOT NULL,
            category    TEXT NOT NULL,
            price_cents INT64 NOT NULL,
            cost_cents  INT64 NOT NULL,
            rating      FLOAT64 NOT NULL,
            stock       INT64 NOT NULL,
            attributes  TEXT NOT NULL
        );

        CREATE TABLE orders (
            id              INT64 PRIMARY KEY,
            customer_id     INT64 NOT NULL REFERENCES customers(id),
            order_date      TIMESTAMP NOT NULL,
            status          TEXT NOT NULL,
            channel         TEXT NOT NULL,
            total_cents     INT64 NOT NULL,
            discount_cents  INT64 NOT NULL,
            shipping_country TEXT NOT NULL
        );

        CREATE TABLE order_items (
            id               INT64 PRIMARY KEY,
            order_id         INT64 NOT NULL REFERENCES orders(id),
            product_id       INT64 NOT NULL,
            quantity         INT64 NOT NULL,
            unit_price_cents INT64 NOT NULL,
            line_total_cents INT64 NOT NULL
        );

        CREATE TABLE reviews (
            id          INT64 PRIMARY KEY,
            product_id  INT64 NOT NULL REFERENCES products(id),
            customer_id INT64 NOT NULL REFERENCES customers(id),
            rating      INT64 NOT NULL,
            title       TEXT NOT NULL,
            body        TEXT NOT NULL,
            created_at  TIMESTAMP NOT NULL
        );

        CREATE TABLE _demo_meta (
            key   TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

        CREATE TABLE _bench_writes (
            id         INT64 PRIMARY KEY,
            payload    TEXT NOT NULL,
            created_at TIMESTAMP NOT NULL
        );
        "#,
    )?;
    Ok(())
}

fn seed_customers(db: &Db, rng: &mut Rng) -> Result<(), Box<dyn Error>> {
    let mut rows = Vec::with_capacity(CUSTOMERS as usize);
    for id in 1..=CUSTOMERS {
        let name = format!(
            "{} {}",
            FIRST[rng.usize(FIRST.len())],
            LAST[rng.usize(LAST.len())]
        );
        let signup = days_from_civil(
            2023 + rng.i64(3) as i32,
            1 + rng.i64(12) as i32,
            1 + rng.i64(28) as i32,
        );
        rows.push(vec![
            Value::Int64(id),
            Value::Text(name),
            Value::Text(format!("customer{id}@northstar.io")),
            Value::Text(COUNTRIES[rng.usize(COUNTRIES.len())].to_string()),
            Value::Text(SEGMENTS[rng.usize(SEGMENTS.len())].to_string()),
            Value::DateDays(signup),
            Value::Bool(rng.usize(10) > 1),
        ]);
    }
    load(
        db,
        "customers",
        &[
            "id",
            "name",
            "email",
            "country",
            "segment",
            "signup_date",
            "is_active",
        ],
        &rows,
    )
}

fn seed_products(db: &Db, rng: &mut Rng) -> Result<(), Box<dyn Error>> {
    let mut rows = Vec::with_capacity(PRODUCTS as usize);
    for id in 1..=PRODUCTS {
        let category = CATEGORIES[rng.usize(CATEGORIES.len())];
        let name = format!(
            "{} {} {}",
            ADJECTIVES[rng.usize(ADJECTIVES.len())],
            category,
            NOUNS[rng.usize(NOUNS.len())]
        );
        let price = 1_499 + rng.i64(78_500);
        let cost = (price as f64 * (0.42 + rng.usize(200) as f64 / 1000.0)) as i64;
        let rating = 3.2 + rng.usize(180) as f64 / 100.0;
        let attributes = format!(
            "{{\"color\":\"{}\",\"material\":\"{}\",\"wireless\":{}}}",
            COLORS[rng.usize(COLORS.len())],
            MATERIALS[rng.usize(MATERIALS.len())],
            rng.usize(2) == 0
        );
        rows.push(vec![
            Value::Int64(id),
            Value::Text(format!("SKU-{id:05}")),
            Value::Text(name),
            Value::Text(category.to_string()),
            Value::Int64(price),
            Value::Int64(cost),
            Value::Float64(rating),
            Value::Int64(20 + rng.i64(500)),
            Value::Text(attributes),
        ]);
    }
    load(
        db,
        "products",
        &[
            "id",
            "sku",
            "name",
            "category",
            "price_cents",
            "cost_cents",
            "rating",
            "stock",
            "attributes",
        ],
        &rows,
    )
}

fn seed_orders(db: &Db, rng: &mut Rng) -> Result<(usize, usize), Box<dyn Error>> {
    let mut orders = Vec::with_capacity(ORDERS as usize);
    let mut items = Vec::with_capacity((ORDERS * 5 / 2) as usize);
    let mut item_id = 1i64;
    for id in 1..=ORDERS {
        let customer_id = 1 + rng.i64(CUSTOMERS);
        let order_date = timestamp_for_day(rng.i64(699), rng);
        let item_count = 1 + rng.i64(4);
        let mut total = 0i64;
        for _ in 0..item_count {
            let product_id = 1 + rng.i64(PRODUCTS);
            let quantity = 1 + rng.i64(3);
            let unit_price = 1_499 + rng.i64(78_500);
            let line_total = quantity * unit_price;
            total += line_total;
            items.push(vec![
                Value::Int64(item_id),
                Value::Int64(id),
                Value::Int64(product_id),
                Value::Int64(quantity),
                Value::Int64(unit_price),
                Value::Int64(line_total),
            ]);
            item_id += 1;
        }
        let status = match rng.usize(20) {
            0 | 1 => "cancelled",
            2 => "pending",
            3 | 4 => "refunded",
            _ => "completed",
        };
        let channel = ["web", "mobile", "partner", "retail"][rng.usize(4)];
        orders.push(vec![
            Value::Int64(id),
            Value::Int64(customer_id),
            Value::TimestampMicros(order_date),
            Value::Text(status.to_string()),
            Value::Text(channel.to_string()),
            Value::Int64(total),
            Value::Int64(rng.i64(15_000)),
            Value::Text(COUNTRIES[rng.usize(COUNTRIES.len())].to_string()),
        ]);
    }
    load(
        db,
        "orders",
        &[
            "id",
            "customer_id",
            "order_date",
            "status",
            "channel",
            "total_cents",
            "discount_cents",
            "shipping_country",
        ],
        &orders,
    )?;
    load(
        db,
        "order_items",
        &[
            "id",
            "order_id",
            "product_id",
            "quantity",
            "unit_price_cents",
            "line_total_cents",
        ],
        &items,
    )?;
    Ok((orders.len(), items.len()))
}

fn seed_reviews(db: &Db, rng: &mut Rng) -> Result<usize, Box<dyn Error>> {
    let mut rows = Vec::with_capacity(REVIEWS as usize);
    let positive = [
        "excellent",
        "fantastic",
        "surprisingly good",
        "rock solid",
        "well designed",
    ];
    let negative = [
        "underwhelming",
        "frustrating",
        "below expectations",
        "inconsistent",
        "a letdown",
    ];
    let extra = [
        "Battery life matters on long trips and this lasted all day.",
        "Noise cancellation works well in a busy office.",
        "Setup took less than five minutes.",
        "The build quality feels premium for the price.",
        "USB-C charging is fast and convenient.",
        "Comfort is good even after several hours.",
        "Support responded within a day and shipped a replacement.",
        "Would buy again at this price point.",
        "The app support is basic but usable.",
        "Shipping was quick and packaging was recyclable.",
    ];
    for id in 1..=REVIEWS {
        let product_id = 1 + rng.i64(PRODUCTS);
        let customer_id = 1 + rng.i64(CUSTOMERS);
        let rating = 1 + rng.i64(5);
        let topic = TOPICS[rng.usize(TOPICS.len())];
        let tone = if rating >= 4 {
            positive[rng.usize(positive.len())]
        } else {
            negative[rng.usize(negative.len())]
        };
        let title = format!("{} {}", if rating >= 4 { "Great" } else { "Mixed" }, topic);
        let body = format!(
            "After a few weeks the {} is {}. {}. Rating {} out of 5.",
            topic,
            tone,
            extra[rng.usize(extra.len())],
            rating
        );
        rows.push(vec![
            Value::Int64(id),
            Value::Int64(product_id),
            Value::Int64(customer_id),
            Value::Int64(rating),
            Value::Text(title),
            Value::Text(body),
            Value::TimestampMicros(timestamp_for_day(rng.i64(699), rng)),
        ]);
    }
    load(
        db,
        "reviews",
        &[
            "id",
            "product_id",
            "customer_id",
            "rating",
            "title",
            "body",
            "created_at",
        ],
        &rows,
    )?;
    Ok(rows.len())
}

fn insert_meta(db: &Db, key: &str, value: String) -> Result<(), Box<dyn Error>> {
    db.execute_with_params(
        "INSERT INTO _demo_meta (key, value) VALUES ($1, $2)",
        &[Value::Text(key.to_string()), Value::Text(value)],
    )?;
    Ok(())
}

/// Creates and seeds the demo database when it does not exist.
///
/// Returns `true` when a new database was created.
pub fn ensure(path: &Path, reset: bool) -> Result<bool, Box<dyn Error>> {
    if reset {
        reset_files(path)?;
    }
    if path.exists() {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let started = Instant::now();
    let mut config = DbConfig::embedded_fast();
    config.cache_size_mb = 128;
    config.retain_paged_row_sources_after_commit = true;
    let db = Db::create(path, config)?;
    create_schema(&db)?;

    let mut rng = Rng::new(0x4E4F_5254_4853_5441); // "NORTHSTA"
    let t = Instant::now();
    seed_customers(&db, &mut rng)?;
    println!("  customers    {:>8} rows  {:?}", CUSTOMERS, t.elapsed());
    let t = Instant::now();
    seed_products(&db, &mut rng)?;
    println!("  products     {:>8} rows  {:?}", PRODUCTS, t.elapsed());
    let t = Instant::now();
    let (order_rows, item_rows) = seed_orders(&db, &mut rng)?;
    println!("  orders       {:>8} rows  {:?}", order_rows, t.elapsed());
    let t = Instant::now();
    let review_rows = seed_reviews(&db, &mut rng)?;
    println!("  reviews      {:>8} rows  {:?}", review_rows, t.elapsed());

    let t = Instant::now();
    db.execute_batch(
        r#"
        CREATE INDEX idx_orders_date ON orders(order_date);
        CREATE INDEX idx_orders_status ON orders(status);
        CREATE INDEX idx_orders_channel ON orders(channel);
        CREATE INDEX idx_items_product ON order_items(product_id);
        CREATE INDEX idx_customers_segment ON customers(segment);
        CREATE INDEX idx_customers_country ON customers(country);
        CREATE INDEX idx_products_category ON products(category);
        CREATE INDEX idx_products_name_trgm ON products USING trigram(name);
        CREATE INDEX idx_reviews_fts ON reviews USING fulltext(title, body)
            WITH (prefix = '2,3', stopwords = 'none');
        "#,
    )?;
    println!("  indexes built in {:?}", t.elapsed());
    let t = Instant::now();
    db.execute("ANALYZE")?;
    println!("  planner statistics in {:?}", t.elapsed());
    db.checkpoint()?;

    let total_rows =
        CUSTOMERS + PRODUCTS + order_rows as i64 + item_rows as i64 + review_rows as i64;
    let total_ms = started.elapsed().as_millis();
    insert_meta(&db, "seed_ms", total_ms.to_string())?;
    insert_meta(&db, "seed_rows", total_rows.to_string())?;
    insert_meta(
        &db,
        "seed_rows_per_sec",
        format!("{:.0}", total_rows as f64 / (total_ms as f64 / 1000.0)),
    )?;
    insert_meta(&db, "seed_orders", order_rows.to_string())?;
    insert_meta(&db, "seed_items", item_rows.to_string())?;
    insert_meta(&db, "seed_reviews", review_rows.to_string())?;
    insert_meta(&db, "seed_version", "1".to_string())?;
    insert_meta(&db, "seed_finished_at", now_string())?;
    db.checkpoint()?;
    println!(
        "  seeded {total_rows} rows in {:.2}s ({:.0} rows/s)",
        total_ms as f64 / 1000.0,
        total_rows as f64 / (total_ms as f64 / 1000.0)
    );
    Ok(true)
}

pub fn now_string() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days as i32);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

pub fn civil_from_days(days: i32) -> (i32, u32, u32) {
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y } as i32, m as u32, d as u32)
}
