/* DecentDB Studio — vanilla front end. No build step, no external runtime. */
(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => Array.from(root.querySelectorAll(selector));

  const state = {
    overview: null,
    schema: null,
    benchmark: null,
    lastResult: null,
    resultTab: "table",
    chartMetric: null,
    currentExample: 0,
    currentTable: null,
    activity: [],
    loaded: { overview: false, query: false, performance: false, database: false },
    runningQuery: false,
    simulating: false,
    runningBench: false,
    health: true,
  };

  const CURRENCY_RE = /(_cents$)|(^revenue$)|(^price)|(^total)|(^aov$)|(^avg_order_value$)|(^spend$)/i;
  const DECIMAL_RE = /(rank|relevance|rating|avg|ratio|margin|score)/i;

  function esc(value) {
    return String(value ?? "")
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;")
      .replaceAll("'", "&#39;");
  }

  const numberFormat = new Intl.NumberFormat("en-US");
  const compactNumber = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });
  const compactMoney = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", notation: "compact", maximumFractionDigits: 2 });
  const moneyFormat = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 2 });
  const moneyFormatWhole = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD", maximumFractionDigits: 0 });

  const money = (cents, compact = false) => {
    const value = Number(cents || 0) / 100;
    if (compact) return compactMoney.format(value);
    if (Math.abs(value) >= 100000) return moneyFormatWhole.format(value);
    return moneyFormat.format(value);
  };
  const num = (value, compact = false) => {
    if (value === null || value === undefined || value === "") return "—";
    return compact ? compactNumber.format(Number(value)) : numberFormat.format(Number(value));
  };
  const bytes = (value) => {
    const n = Number(value || 0);
    if (n < 1024) return `${n} B`;
    if (n < 1024 ** 2) return `${(n / 1024).toFixed(1)} KB`;
    if (n < 1024 ** 3) return `${(n / 1024 ** 2).toFixed(1)} MB`;
    return `${(n / 1024 ** 3).toFixed(2)} GB`;
  };
  const latency = (ms) => {
    const n = Number(ms);
    if (!Number.isFinite(n)) return "—";
    if (n < 1) return `${(n * 1000).toFixed(n < 0.01 ? 1 : 0)} µs`;
    if (n < 10) return `${n.toFixed(2)} ms`;
    if (n < 1000) return `${n.toFixed(1)} ms`;
    return `${(n / 1000).toFixed(2)} s`;
  };
  const rate = (value) => compactNumber.format(Number(value || 0));
  const timeOnly = (stamp) => String(stamp || "").slice(11, 19);
  const shortDate = (stamp) => String(stamp || "").slice(0, 10);
  const monthLabel = (month) => {
    const [year, mm] = String(month).split("-");
    const names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const index = Number(mm) - 1;
    return `${names[index] || mm} '${String(year).slice(2)}`;
  };

  function toast(title, detail = "", kind = "ok") {
    const root = $("#toast-root");
    const node = document.createElement("div");
    node.className = `toast ${kind === "error" ? "error" : ""}`;
    node.innerHTML = `<div class="toast-mark">${kind === "error" ? "!" : "✓"}</div><div class="toast-body"><strong>${esc(title)}</strong><p>${esc(detail)}</p></div>`;
    root.append(node);
    setTimeout(() => {
      node.classList.add("hide");
      setTimeout(() => node.remove(), 300);
    }, 5200);
  }

  async function api(path, options = {}) {
    const init = { method: options.method || "GET", headers: {} };
    if (options.body !== undefined) {
      init.headers["content-type"] = "application/json";
      init.body = JSON.stringify(options.body);
    }
    const response = await fetch(path, init);
    const payload = await response.json().catch(() => ({}));
    if (!response.ok) throw new Error(payload.error || `Request failed (${response.status})`);
    return payload;
  }

  /* ------------------------------------------------------------------ */
  /* Navigation                                                          */
  /* ------------------------------------------------------------------ */

  const VIEW_LABELS = { overview: "Overview", query: "Query Lab", performance: "Performance", database: "Database" };

  function switchView(name, push = true) {
    if (!VIEW_LABELS[name]) return;
    $$(".view").forEach((view) => view.classList.toggle("active", view.id === `view-${name}`));
    $$(".nav-item").forEach((item) => item.classList.toggle("active", item.dataset.view === name));
    $("#crumb").innerHTML = `Workspace <i>/</i> ${VIEW_LABELS[name]}`;
    if (push && location.hash !== `#${name}`) history.replaceState(null, "", `#${name}`);

    if (name === "overview") loadOverview();
    if (name === "query" && !state.loaded.query) {
      state.loaded.query = true;
      setTimeout(() => runQuery(), 160);
    }
    if (name === "performance" && !state.loaded.performance) {
      state.loaded.performance = true;
      setTimeout(() => runBenchmark(), 220);
    }
    if (name === "database" && !state.loaded.database) {
      state.loaded.database = true;
      loadSchema();
    }
  }

  function setupNavigation() {
    $$(".nav-item").forEach((item) => item.addEventListener("click", () => switchView(item.dataset.view)));
    $$("[data-jump]").forEach((item) => item.addEventListener("click", () => switchView(item.dataset.jump)));
    $(".brand").addEventListener("click", (event) => {
      event.preventDefault();
      switchView("overview");
    });
    const initial = location.hash.replace("#", "");
    if (VIEW_LABELS[initial] && initial !== "overview") switchView(initial, false);
  }

  /* ------------------------------------------------------------------ */
  /* Overview                                                            */
  /* ------------------------------------------------------------------ */

  async function loadOverview() {
    try {
      const data = await api("/api/overview");
      state.overview = data;
      state.loaded.overview = true;
      renderOverview(data);
    } catch (error) {
      toast("Could not load overview", error.message, "error");
    }
  }

  function renderOverview(data) {
    const { kpis, engine, monthly, categories, status_mix: statusMix, recent_orders: recent } = data;
    $("#hero-version").textContent = engine.version;
    $("#hero-file").textContent = bytes(engine.file_bytes);
    $("#hero-rows").textContent = num(kpis.total_rows, true);
    $("#hero-tables").textContent = num(engine.tables);
    $("#hero-indexes").textContent = num(engine.indexes);
    $("#hero-wal").textContent = bytes(engine.wal_bytes);
    $("#db-file-size").textContent = bytes(engine.file_bytes);
    $("#db-file-path").textContent = engine.path;

    const cards = [
      { label: "Gross revenue", value: money(kpis.revenue_cents, true), sub: `${num(kpis.completed_orders)} completed orders`, accent: true },
      { label: "Avg order value", value: money(kpis.avg_order_cents), sub: "across completed revenue" },
      { label: "Customers", value: num(kpis.customers), sub: `${num(kpis.orders)} orders on file` },
      { label: "Rows on file", value: num(kpis.total_rows), sub: `${num(kpis.reviews)} reviews · ${num(kpis.products)} products` },
    ];
    $("#kpi-grid").innerHTML = cards
      .map(
        (card, index) => `<div class="kpi-card ${card.accent ? "kpi-accent" : ""}">
          <div class="kpi-top"><span>${esc(card.label)}</span><span class="kpi-index">0${index + 1}</span></div>
          <div class="kpi-value">${esc(card.value)}</div>
          <div class="kpi-sub">${esc(card.sub)}</div>
        </div>`,
      )
      .join("");

    $("#revenue-note").textContent = `${money(kpis.revenue_cents, true)} total · completed`;
    renderLineChart($("#revenue-chart"), monthly.map((point) => ({ label: monthLabel(point.month), value: point.revenue_cents, tip: `${point.month} · ${money(point.revenue_cents)} · ${num(point.orders)} orders` })), { currency: true });
    renderCategories(categories);
    renderStatusMix(statusMix);
    renderRecentOrders(recent);
    renderEngineFacts(engine);
    loadActivity();
  }

  function renderLineChart(container, points, options = {}) {
    if (!points.length) {
      container.innerHTML = `<div class="empty-inline">No data.</div>`;
      return;
    }
    const W = 880;
    const H = 258;
    const left = 54;
    const right = 16;
    const top = 16;
    const bottom = 30;
    const max = Math.max(...points.map((point) => Number(point.value) || 0), 1) * 1.08;
    const xAt = (index) => left + (points.length === 1 ? (W - left - right) / 2 : (index / (points.length - 1)) * (W - left - right));
    const yAt = (value) => top + (1 - (Number(value) || 0) / max) * (H - top - bottom);
    const grid = [0, 0.25, 0.5, 0.75, 1]
      .map((fraction) => {
        const y = top + fraction * (H - top - bottom);
        const value = max * (1 - fraction);
        return `<line x1="${left}" y1="${y.toFixed(1)}" x2="${W - right}" y2="${y.toFixed(1)}" stroke="rgba(228,241,236,.07)" stroke-dasharray="3 5"/>
          <text x="${left - 10}" y="${(y + 3).toFixed(1)}" text-anchor="end" fill="#5d6b68" font-size="8" font-family="monospace">${options.currency ? compactMoney.format(value / 100) : compactNumber.format(value)}</text>`;
      })
      .join("");
    const linePath = points.map((point, index) => `${index ? "L" : "M"}${xAt(index).toFixed(1)},${yAt(point.value).toFixed(1)}`).join(" ");
    const areaPath = `${linePath} L${xAt(points.length - 1).toFixed(1)},${H - bottom} L${xAt(0).toFixed(1)},${H - bottom} Z`;
    const dots = points
      .map((point, index) => {
        const x = xAt(index);
        const y = yAt(point.value);
        return `<g><circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="10" fill="transparent"><title>${esc(point.tip || point.label)}</title></circle><circle cx="${x.toFixed(1)}" cy="${y.toFixed(1)}" r="2.3" fill="#c6f24e" stroke="#0b1117" stroke-width="1.2"/></g>`;
      })
      .join("");
    const step = Math.max(1, Math.ceil(points.length / 7));
    const xLabels = points
      .map((point, index) => (index % step === 0 || index === points.length - 1
        ? `<text x="${xAt(index).toFixed(1)}" y="${H - 9}" text-anchor="middle" fill="#5d6b68" font-size="8" font-family="monospace">${esc(point.label)}</text>`
        : ""))
      .join("");
    container.innerHTML = `<svg class="chart-svg" viewBox="0 0 ${W} ${H}" role="img" aria-label="Monthly revenue chart">
      <defs>
        <linearGradient id="areaGradient" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="#c6f24e" stop-opacity=".22"/>
          <stop offset="100%" stop-color="#c6f24e" stop-opacity="0"/>
        </linearGradient>
      </defs>
      ${grid}
      <path d="${areaPath}" fill="url(#areaGradient)"/>
      <path d="${linePath}" fill="none" stroke="#c6f24e" stroke-width="1.7" vector-effect="non-scaling-stroke" stroke-linejoin="round"/>
      ${dots}
      ${xLabels}
    </svg>`;
  }

  function renderCategories(categories) {
    const max = Math.max(...categories.map((item) => item.revenue_cents), 1);
    $("#category-bars").innerHTML = categories
      .map(
        (item) => `<div class="category-row">
          <span class="category-name" title="${esc(item.category)}">${esc(item.category)}</span>
          <span class="category-track"><i class="category-fill" style="width:${Math.max(3, (item.revenue_cents / max) * 100).toFixed(1)}%"></i></span>
          <span class="category-value">${esc(money(item.revenue_cents, true))}</span>
        </div>`,
      )
      .join("");
  }

  const STATUS_COLORS = { completed: "#c6f24e", pending: "#ffca6a", refunded: "#63e6c8", cancelled: "#ff8196" };

  function renderStatusMix(items) {
    const total = items.reduce((sum, item) => sum + item.orders, 0);
    $("#mix-total").textContent = `${num(total)} orders`;
    $("#status-mix").innerHTML = items
      .map((item) => `<i class="mix-seg" style="width:${(item.orders / Math.max(total, 1)) * 100}%;background:${STATUS_COLORS[item.status] || "#7aa8ff"}" title="${esc(item.status)} · ${num(item.orders)}"></i>`)
      .join("");
    $("#status-legend").innerHTML = items
      .map((item) => `<span><i style="background:${STATUS_COLORS[item.status] || "#7aa8ff"}"></i>${esc(item.status)} ${num(item.orders)}</span>`)
      .join("");
  }

  function renderRecentOrders(orders) {
    if (!orders.length) {
      $("#recent-orders").innerHTML = `<div class="empty-inline">No orders yet.</div>`;
      return;
    }
    const rows = orders
      .map(
        (order) => `<tr>
          <td class="mono">#${esc(order.id)}</td>
          <td>${esc(order.customer)}<br/><span class="dim">${esc(order.segment)}</span></td>
          <td class="mono dim">${esc(shortDate(order.order_date))}</td>
          <td class="mono dim">${esc(order.channel)}</td>
          <td class="num">${esc(money(order.total_cents))}</td>
          <td><span class="pill ${esc(order.status)}"><i class="status-dot"></i>${esc(order.status)}</span></td>
        </tr>`,
      )
      .join("");
    $("#recent-orders").innerHTML = `<table class="data-table recent-table"><thead><tr><th>Order</th><th>Customer</th><th>Date</th><th>Channel</th><th class="th-num">Total</th><th>Status</th></tr></thead><tbody>${rows}</tbody></table>`;
  }

  function renderEngineFacts(engine) {
    const facts = [
      ["Engine", `DecentDB ${engine.version}`],
      ["Page / cache", `${Math.round(engine.page_size / 1024)} KiB / ${engine.cache_mb} MB`],
      ["File", bytes(engine.file_bytes)],
      ["WAL", bytes(engine.wal_bytes)],
      ["Isolation", "snapshot"],
      ["Format", `v${engine.format_version}`],
      ["Tables / indexes", `${engine.tables} / ${engine.indexes}`],
      ["Durability", "fsync / commit"],
    ];
    $("#engine-facts").innerHTML = facts.map(([key, value]) => `<div><dt>${esc(key)}</dt><dd title="${esc(value)}">${esc(value)}</dd></div>`).join("");
  }

  async function loadActivity() {
    try {
      const items = await api("/api/activity");
      state.activity = items;
      renderActivity(items);
    } catch {
      /* non-critical */
    }
  }

  function renderActivity(items) {
    if (!items.length) {
      $("#activity-feed").innerHTML = `<div class="empty-inline">No live writes yet. Simulate an order to watch a durable transaction commit against the file.</div>`;
      return;
    }
    $("#activity-feed").innerHTML = items
      .slice(0, 8)
      .map(
        (item) => `<div class="activity-row">
          <span class="activity-id">#${esc(item.order_id)}</span>
          <span class="activity-main"><strong>${esc(item.customer_name)}</strong><small>${esc(item.items)} line item${item.items === 1 ? "" : "s"} · LSN ${esc(item.lsn)}</small></span>
          <span class="activity-latency">${esc(latency(item.latency_ms))}<small>commit</small></span>
          <span class="activity-time">${esc(timeOnly(item.created_at))}</span>
        </div>`,
      )
      .join("");
  }

  async function simulateOrder() {
    if (state.simulating) return;
    state.simulating = true;
    $$("#simulate-btn, #simulate-btn-2").forEach((button) => {
      button.disabled = true;
      button.dataset.label = button.innerHTML;
      button.innerHTML = `<span class="spinner"></span> Committing…`;
    });
    try {
      const order = await api("/api/simulate", { method: "POST" });
      toast(`Order #${order.order_id} committed`, `${order.customer_name} · ${money(order.total_cents)} · ${latency(order.latency_ms)} · LSN ${order.lsn}`);
      state.activity.unshift({
        order_id: order.order_id,
        customer_name: order.customer_name,
        total_cents: order.total_cents,
        latency_ms: order.latency_ms,
        lsn: order.lsn,
        created_at: order.order_date,
        items: order.items.length,
      });
      renderActivity(state.activity);
      loadOverview();
    } catch (error) {
      toast("Transaction failed", error.message, "error");
    } finally {
      state.simulating = false;
      $$("#simulate-btn, #simulate-btn-2").forEach((button) => {
        button.disabled = false;
        button.innerHTML = button.dataset.label || "Simulate order";
      });
    }
  }

  async function checkpoint() {
    const button = $("#checkpoint-btn");
    if (button.disabled) return;
    button.disabled = true;
    let stateLabel = "manual";
    button.innerHTML = `<span class="spinner"></span> Checkpointing…`;
    try {
      const result = await api("/api/checkpoint", { method: "POST" });
      stateLabel = `${result.elapsed_ms.toFixed(1)} ms`;
      toast("WAL checkpoint complete", `${result.elapsed_ms.toFixed(1)} ms · WAL ${bytes(result.wal_bytes)} · ${num(result.page_count)} pages`);
      if (state.overview) {
        state.overview.engine.wal_bytes = result.wal_bytes;
        $("#hero-wal").textContent = bytes(result.wal_bytes);
      }
    } catch (error) {
      toast("Checkpoint failed", error.message, "error");
    } finally {
      button.disabled = false;
      button.innerHTML = `Checkpoint WAL <span class="mono" id="checkpoint-state">${esc(stateLabel)}</span>`;
    }
  }

  /* ------------------------------------------------------------------ */
  /* Query Lab                                                           */
  /* ------------------------------------------------------------------ */

  const EXAMPLES = [
    {
      title: "Monthly revenue pulse",
      tag: "CTE · rollup",
      description: "A CTE rolls orders into months, then computes average order value.",
      sql: `WITH monthly AS (
  SELECT STRFTIME('%Y-%m', order_date) AS month,
         COUNT(*) AS orders,
         SUM(total_cents) AS revenue
  FROM orders
  WHERE status = 'completed'
    AND order_date < DATE_TRUNC('month', NOW())
  GROUP BY STRFTIME('%Y-%m', order_date)
)
SELECT month,
       orders,
       revenue,
       ROUND(revenue * 1.0 / orders, 2) AS avg_order_value
FROM monthly
ORDER BY month`,
    },
    {
      title: "Category leaderboard",
      tag: "JOIN · aggregate",
      description: "Join order items to products and rank category revenue.",
      sql: `SELECT category,
       SUM(line_total_cents) AS revenue,
       COUNT(*) AS line_items
FROM order_items
JOIN products ON products.id = order_items.product_id
GROUP BY category
ORDER BY revenue DESC`,
    },
    {
      title: "Best-selling products",
      tag: "JOIN · top-N",
      description: "A two-table join with a grouped top-12 leaderboard.",
      sql: `SELECT name,
       category,
       SUM(line_total_cents) AS revenue,
       COUNT(*) AS line_items
FROM order_items
JOIN products ON products.id = order_items.product_id
GROUP BY name, category
ORDER BY revenue DESC
LIMIT 12`,
    },
    {
      title: "Customer segments",
      tag: "JOIN · group by",
      description: "Revenue and order counts broken out by customer segment.",
      sql: `SELECT segment,
       COUNT(*) AS orders,
       SUM(total_cents) AS revenue
FROM orders
JOIN customers ON customers.id = orders.customer_id
GROUP BY segment
ORDER BY revenue DESC`,
    },
    {
      title: "High-value customers",
      tag: "CTE · join · filter",
      description: "Aggregate customer spend in a CTE, then join back to profiles.",
      sql: `WITH spend AS (
  SELECT customer_id,
         COUNT(*) AS orders,
         SUM(total_cents) AS revenue
  FROM orders
  WHERE status = 'completed'
  GROUP BY customer_id
)
SELECT customers.name,
       customers.segment,
       customers.country,
       spend.orders,
       spend.revenue
FROM spend
JOIN customers ON customers.id = spend.customer_id
WHERE spend.revenue > 1200000
ORDER BY spend.revenue DESC
LIMIT 15`,
    },
    {
      title: "Review intelligence",
      tag: "full-text · BM25",
      description: "A phrase query against the tokenized review index, ranked with BM25.",
      sql: `SELECT id,
       product_id,
       rating,
       title,
       bm25('idx_reviews_fts') AS relevance
FROM reviews
WHERE fulltext_match('idx_reviews_fts', '"battery life" OR "noise cancellation"')
ORDER BY relevance DESC
LIMIT 20`,
    },
    {
      title: "Substring search",
      tag: "trigram index",
      description: "Case-insensitive LIKE with a three-character pattern, served by a trigram index.",
      sql: `SELECT id,
       name,
       category,
       price_cents
FROM products
WHERE name ILIKE '%phone%'
LIMIT 25`,
    },
    {
      title: "JSON attributes",
      tag: "JSON · group by",
      description: "Extract a field from a JSON document and aggregate by it.",
      sql: `SELECT attributes ->> 'color' AS color,
       COUNT(*) AS products
FROM products
GROUP BY attributes ->> 'color'
ORDER BY products DESC`,
    },
    {
      title: "Recursive series",
      tag: "recursive CTE",
      description: "WITH RECURSIVE generates twelve rows without a numbers table.",
      sql: `WITH RECURSIVE months(n) AS (
  SELECT 1
  UNION ALL
  SELECT n + 1 FROM months WHERE n < 12
)
SELECT n AS month_number,
       n * 1000 AS rolling_target
FROM months`,
    },
    {
      title: "Set difference",
      tag: "EXCEPT",
      description: "Customers with completed orders but no cancelled orders.",
      sql: `SELECT DISTINCT customer_id
FROM orders
WHERE status = 'completed'
EXCEPT
SELECT DISTINCT customer_id
FROM orders
WHERE status = 'cancelled'
LIMIT 30`,
    },
  ];

  function renderExamples() {
    $("#example-list").innerHTML = EXAMPLES.map(
      (example, index) => `<button class="example-item ${index === 0 ? "active" : ""}" type="button" data-example="${index}">
        <strong>${esc(example.title)}</strong>
        <span>${esc(example.tag)}</span>
      </button>`,
    ).join("");
    $$(".example-item").forEach((button) =>
      button.addEventListener("click", () => {
        selectExample(Number(button.dataset.example), true);
      }),
    );
    $("#example-count").textContent = String(EXAMPLES.length);
  }

  function selectExample(index, run) {
    const example = EXAMPLES[index];
    if (!example) return;
    state.currentExample = index;
    $("#query-editor").value = example.sql;
    $("#query-title").textContent = example.title;
    $$(".example-item").forEach((button) => button.classList.toggle("active", Number(button.dataset.example) === index));
    if (run) runQuery();
  }

  async function runQuery(mode = "run") {
    if (state.runningQuery) return;
    let sql = $("#query-editor").value.trim().replace(/;+\s*$/, "");
    if (!sql) {
      toast("Nothing to run", "Write a SELECT statement first.", "error");
      return;
    }
    if (mode === "explain" && !/^EXPLAIN\b/i.test(sql)) sql = `EXPLAIN ${sql}`;
    state.runningQuery = true;
    const status = $("#query-status");
    status.className = "editor-status running";
    status.innerHTML = `<span class="spinner"></span> Executing ${mode === "explain" ? "plan" : "query"}…`;
    $("#run-btn").disabled = true;
    $("#explain-btn").disabled = true;
    $("#result-meta").textContent = "Running…";
    $("#result-body").innerHTML = `<div class="empty-state"><span class="spinner"></span><p style="margin-top:12px">Reading a snapshot from the embedded engine…</p></div>`;

    try {
      const result = await api("/api/query", { method: "POST", body: { sql } });
      state.lastResult = result;
      state.chartMetric = null;
      status.className = "editor-status ok";
      status.innerHTML = `${mode === "explain" ? "Plan ready" : "Query complete"} · ${result.elapsed_ms.toFixed(2)} ms`;
      $("#result-meta").textContent = `${num(result.row_count)} row${result.row_count === 1 ? "" : "s"} · ${result.elapsed_ms.toFixed(2)} ms · ${result.columns.length} columns`;
      if (mode === "explain") setResultTab("plan");
      else if (state.resultTab === "plan" && result.plan.length === 0) setResultTab("table");
      else setResultTab(state.resultTab);
    } catch (error) {
      state.lastResult = null;
      status.className = "editor-status error";
      status.textContent = "Query error";
      $("#result-meta").textContent = "Engine returned an error";
      $("#result-body").innerHTML = `<div class="result-error">${esc(error.message)}</div>`;
      setResultTab("table");
      toast("Query failed", error.message, "error");
    } finally {
      state.runningQuery = false;
      $("#run-btn").disabled = false;
      $("#explain-btn").disabled = false;
    }
  }

  function setResultTab(tab) {
    state.resultTab = tab;
    $$(".result-tab").forEach((button) => button.classList.toggle("active", button.dataset.resultTab === tab));
    renderResultTab();
  }

  function renderResultTab() {
    const body = $("#result-body");
    const result = state.lastResult;
    if (!result) return;
    if (state.resultTab === "table") {
      if (!result.rows.length) {
        body.innerHTML = `<div class="empty-state"><div class="empty-glyph">∅</div><h3>Zero rows</h3><p>The query ran successfully but returned no rows.</p></div>`;
      } else {
        body.innerHTML = tableMarkup(result.columns, result.rows) + (result.truncated ? `<div class="truncated-note">Showing first ${num(result.returned)} of ${num(result.row_count)} rows. Refine the query to see more.</div>` : "");
      }
    } else if (state.resultTab === "chart") {
      renderResultChart(result);
    } else {
      if (result.plan.length) {
        body.innerHTML = `<div class="plan-view"><pre>${result.plan.map((line) => esc(line)).join("\n")}</pre></div>`;
      } else {
        body.innerHTML = `<div class="plan-empty">No plan was captured for this statement.<br/><br/><button class="btn btn-ghost btn-sm" id="plan-explain" type="button">Explain this query</button></div>`;
        const button = $("#plan-explain");
        if (button) button.addEventListener("click", () => runQuery("explain"));
      }
    }
  }

  function isNumericColumn(rows, index) {
    for (const row of rows) {
      const value = row[index];
      if (value === null) continue;
      return typeof value === "number";
    }
    return false;
  }

  function formatCell(column, value) {
    if (value === null || value === undefined) return `<td class="null">NULL</td>`;
    if (typeof value === "number") {
      if (CURRENCY_RE.test(column)) return `<td class="num">${esc(money(value))}</td>`;
      if (DECIMAL_RE.test(column)) return `<td class="num">${esc(value.toFixed(3))}</td>`;
      return `<td class="num">${esc(Number.isInteger(value) ? num(value) : value.toFixed(2))}</td>`;
    }
    if (typeof value === "boolean") return `<td class="mono">${value ? "true" : "false"}</td>`;
    return `<td>${esc(value)}</td>`;
  }

  function tableMarkup(columns, rows) {
    const numeric = columns.map((_, index) => isNumericColumn(rows, index));
    const head = columns
      .map((column, index) => `<th class="${numeric[index] ? "th-num" : ""}">${esc(column)}</th>`)
      .join("");
    const body = rows
      .map((row) => `<tr>${columns.map((column, index) => formatCell(column, row[index])).join("")}</tr>`)
      .join("");
    return `<div class="table-wrap"><table class="data-table"><thead><tr>${head}</tr></thead><tbody>${body}</tbody></table></div>`;
  }

  function numericColumns(result) {
    return result.columns
      .map((column, index) => ({ column, index }))
      .filter(({ index }) => isNumericColumn(result.rows, index));
  }

  function pickLabelColumn(result) {
    for (let index = 0; index < result.columns.length; index += 1) {
      if (!isNumericColumn(result.rows, index)) return index;
    }
    return 0;
  }

  function renderResultChart(result) {
    const numeric = numericColumns(result);
    if (!numeric.length || !result.rows.length) {
      $("#result-body").innerHTML = `<div class="empty-state"><div class="empty-glyph">◔</div><h3>Nothing to chart</h3><p>This result has no numeric columns.</p></div>`;
      return;
    }
    let metric = numeric.find(({ index }) => index === state.chartMetric);
    if (!metric) {
      // Prefer measures over identifiers, then choose the column with the
      // largest aggregate so charts default to the most informative series.
      const preferred = numeric.filter(({ column }) => !/(^id$|_id$)/i.test(column));
      const candidates = preferred.length ? preferred : numeric;
      metric = candidates.reduce((best, candidate) => {
        const sum = result.rows.reduce((total, row) => total + Math.abs(Number(row[candidate.index]) || 0), 0);
        const bestSum = result.rows.reduce((total, row) => total + Math.abs(Number(row[best.index]) || 0), 0);
        return sum > bestSum ? candidate : best;
      }, candidates[0]);
      state.chartMetric = metric.index;
    }
    const labelIndex = pickLabelColumn(result);
    const points = result.rows.slice(0, 18).map((row) => ({
      label: String(row[labelIndex] ?? "—"),
      value: Number(row[metric.index]) || 0,
    }));
    const select = numeric
      .map(({ column, index }) => `<option value="${index}" ${index === metric.index ? "selected" : ""}>${esc(column)}</option>`)
      .join("");
    const isMonthly = points.length > 2 && points.every((point) => /^\d{4}-\d{2}/.test(point.label));
    const toolbar = `<div class="chart-toolbar"><label for="chart-metric">PLOT</label><select id="chart-metric">${select}</select></div>`;
    if (isMonthly) {
      $("#result-body").innerHTML = toolbar + `<div class="result-chart" id="result-chart-slot"></div>`;
      renderLineChart($("#result-chart-slot"), points.map((point) => ({ label: monthLabel(point.label), value: point.value, tip: `${point.label} · ${CURRENCY_RE.test(metric.column) ? money(point.value) : num(point.value)}` })), { currency: CURRENCY_RE.test(metric.column) });
    } else {
      const max = Math.max(...points.map((point) => Math.abs(point.value)), 1);
      const bars = points
        .map(
          (point) => `<div class="res-bar-row">
            <span class="res-bar-label" title="${esc(point.label)}">${esc(point.label)}</span>
            <span class="res-bar-track"><i style="width:${Math.max(2, (Math.abs(point.value) / max) * 100).toFixed(1)}%"></i></span>
            <span class="res-bar-value">${esc(CURRENCY_RE.test(metric.column) ? money(point.value, true) : num(point.value))}</span>
          </div>`,
        )
        .join("");
      $("#result-body").innerHTML = toolbar + `<div class="result-chart result-bars">${bars}</div>`;
    }
    $("#chart-metric").addEventListener("change", (event) => {
      state.chartMetric = Number(event.target.value);
      renderResultChart(result);
    });
  }

  /* ------------------------------------------------------------------ */
  /* Performance                                                         */
  /* ------------------------------------------------------------------ */

  async function runBenchmark() {
    if (state.runningBench) return;
    state.runningBench = true;
    const button = $("#run-bench");
    button.disabled = true;
    button.innerHTML = `<span class="spinner"></span> Running suite…`;
    const banner = $("#bench-banner");
    banner.className = "bench-banner running";
    $("#bench-status").textContent = "Benchmark running: reads on the reader handle, durable writes on the writer…";
    $("#bench-stamp").textContent = "LIVE";
    try {
      const report = await api("/api/benchmark", { method: "POST" });
      state.benchmark = report;
      renderBenchmark(report);
      banner.className = "bench-banner done";
      $("#bench-status").textContent = `Suite complete · ${report.items.length} probes · ${(report.total_ms / 1000).toFixed(2)} s total`;
      $("#bench-stamp").textContent = report.generated_at;
      toast("Benchmark complete", `${report.items.length} probes in ${(report.total_ms / 1000).toFixed(2)} s`);
    } catch (error) {
      banner.className = "bench-banner";
      $("#bench-status").textContent = `Benchmark failed: ${error.message}`;
      $("#bench-stamp").textContent = "ERROR";
      toast("Benchmark failed", error.message, "error");
    } finally {
      state.runningBench = false;
      button.disabled = false;
      button.innerHTML = `<span class="run-icon">▶</span> Run live benchmark`;
    }
  }

  function benchItem(report, id) {
    return report.items.find((item) => item.id === id) || {};
  }

  function renderBenchmark(report) {
    const point = benchItem(report, "point");
    const join = benchItem(report, "join");
    const fulltext = benchItem(report, "fulltext");
    const write = benchItem(report, "write");
    const concurrent = benchItem(report, "concurrent");
    const batch = benchItem(report, "batch");
    const cards = [
      { label: "Point lookup", value: latency(point.p50_ms), sub: "prepared · p50" },
      { label: "Join + aggregate", value: latency(join.p50_ms), sub: "250K line items" },
      { label: "Full-text + BM25", value: latency(fulltext.p50_ms), sub: "tokenized index" },
      { label: "Durable commit", value: latency(write.p50_ms), sub: "full WAL sync" },
      { label: "Concurrent reads", value: rate(concurrent.value), sub: "queries / second", accent: true },
      { label: "Batch load", value: rate(batch.value), sub: "rows / second · 2K txn", accent: true },
    ];
    $("#bench-summary").innerHTML = cards
      .map(
        (card) => `<div class="bench-card">
          <span class="bench-label">${esc(card.label)}</span>
          <div class="bench-value ${card.accent ? "bench-accent" : ""}">${esc(card.value)}</div>
          <div class="bench-sub">${esc(card.sub)}</div>
        </div>`,
      )
      .join("");

    const latencyItems = report.items.filter((item) => item.kind === "latency" && Number.isFinite(item.p50_ms));
    const values = latencyItems.map((item) => Math.max(item.p50_ms, 0.0001));
    const logs = values.map((value) => Math.log10(value));
    const minLog = Math.min(...logs);
    const maxLog = Math.max(...logs);
    $("#bench-chart").innerHTML = latencyItems
      .map((item) => {
        const pct = 6 + 94 * ((Math.log10(Math.max(item.p50_ms, 0.0001)) - minLog) / Math.max(maxLog - minLog, 0.2));
        return `<div class="bench-row">
          <span class="bench-row-label" title="${esc(item.label)}">${esc(item.label)}</span>
          <span class="bench-row-track"><i class="bench-row-fill" style="width:${pct.toFixed(1)}%"></i></span>
          <span class="bench-row-value">${esc(latency(item.p50_ms))}</span>
        </div>`;
      })
      .join("");

    const config = [
      ["Engine", `DecentDB ${report.engine.version}`],
      ["Host", `${report.host.os} / ${report.host.arch}`],
      ["Cores", String(report.host.cores)],
      ["Cache", `${report.engine.cache_mb} MB`],
      ["WAL sync", "full"],
      ["Database", bytes(report.engine.file_bytes)],
      ["Dataset", `${num(report.engine.seed?.rows || 0)} rows`],
      ["Seed throughput", report.engine.seed ? `${rate(report.engine.seed.rows_per_sec)} rows/s` : "—"],
      ["Measured at", report.generated_at],
    ];
    $("#bench-config").innerHTML = config
      .map(([label, value]) => `<div class="config-row"><span>${esc(label)}</span><strong title="${esc(value)}">${esc(value)}</strong></div>`)
      .join("");

    const rows = report.items
      .map(
        (item) => `<tr>
          <td><strong>${esc(item.label)}</strong><br/><span class="dim">${esc(item.detail)}</span></td>
          <td class="mono dim">${esc(item.group)}</td>
          <td class="num">${num(item.iterations)}</td>
          <td class="num">${item.p50_ms != null ? esc(latency(item.p50_ms)) : "—"}</td>
          <td class="num">${item.p95_ms != null ? esc(latency(item.p95_ms)) : "—"}</td>
          <td class="num">${item.kind === "throughput" ? `${esc(rate(item.value))} <span class="dim">${esc(item.unit)}</span>` : esc(latency(item.value))}</td>
        </tr>`,
      )
      .join("");
    $("#bench-table").innerHTML = `<table class="data-table"><thead><tr><th>Probe</th><th>Group</th><th class="th-num">Iterations</th><th class="th-num">p50</th><th class="th-num">p95</th><th class="th-num">Result</th></tr></thead><tbody>${rows}</tbody></table>`;
    $("#bench-total").textContent = `${(report.total_ms / 1000).toFixed(2)} s suite`;
  }

  /* ------------------------------------------------------------------ */
  /* Database                                                            */
  /* ------------------------------------------------------------------ */

  async function loadSchema() {
    try {
      const data = await api("/api/schema");
      state.schema = data;
      renderSchema(data);
      const selected = state.currentTable && data.tables.some((table) => table.name === state.currentTable) ? state.currentTable : data.tables[0]?.name;
      if (selected) selectTable(selected);
    } catch (error) {
      toast("Could not load schema", error.message, "error");
    }
  }

  function renderSchema(data) {
    const engine = data.engine;
    $("#db-file-size").textContent = bytes(engine.file_bytes);
    $("#db-file-path").textContent = engine.path;
    $("#table-count").textContent = `${data.tables.length} tables`;
    $("#table-list").innerHTML = data.tables
      .map(
        (table) => `<button class="table-item" type="button" data-table="${esc(table.name)}">
          <span class="table-icon">▦</span>
          <span class="table-item-copy"><span class="table-item-name">${esc(table.name)}</span><small>${num(table.rows)} rows · ${table.indexes.length} idx</small></span>
        </button>`,
      )
      .join("");
    $$(".table-item").forEach((button) => button.addEventListener("click", () => selectTable(button.dataset.table)));

    $("#storage-mini").innerHTML = `<b>${bytes(engine.file_bytes)}</b> database<br/><b>${bytes(engine.wal_bytes)}</b> WAL<br/><b>${num(engine.page_count)}</b> pages · ${Math.round(engine.page_size / 1024)} KiB`;
    const cells = [
      ["Database file", bytes(engine.file_bytes), engine.path],
      ["WAL sidecar", bytes(engine.wal_bytes), "append-only log"],
      ["Page size", `${Math.round(engine.page_size / 1024)} KiB`, `${num(engine.page_count)} pages`],
      ["Cache", `${engine.cache_mb} MB`, "per connection"],
      ["Format", `v${engine.format_version}`, "on-disk version"],
      ["WAL sync", "FULL", "fsync per commit"],
      ["Isolation", "Snapshot", "1 writer / N readers"],
      ["Indexes", num(engine.indexes), `${engine.tables} user tables`],
      ["Seed throughput", engine.seed ? `${rate(engine.seed.rows_per_sec)} rows/s` : "—", engine.seed ? `${num(engine.seed.rows)} rows` : "—"],
      ["Seeded", engine.seed?.finished_at || "—", "deterministic fixture"],
      ["Engine", `DecentDB ${engine.version}`, "embedded"],
      ["Path", engine.path, "single file + WAL"],
    ];
    $("#storage-grid").innerHTML = cells
      .map(([label, value, note]) => `<div class="storage-cell"><span>${esc(label)}</span><strong title="${esc(value)}">${esc(value)}</strong><small>${esc(note)}</small></div>`)
      .join("");
  }

  async function selectTable(name) {
    if (!state.schema) return;
    state.currentTable = name;
    $$(".table-item").forEach((button) => button.classList.toggle("active", button.dataset.table === name));
    const table = state.schema.tables.find((candidate) => candidate.name === name);
    if (!table) return;
    $("#table-detail-title").textContent = table.name;
    $("#table-detail-count").textContent = `${num(table.rows)} rows · ${table.indexes.length} indexes`;
    const columnRows = table.columns
      .map(
        (column) => `<div class="schema-col">
          <span class="col-name">${esc(column.name)}${column.primary_key ? '<span class="pk-chip">PK</span>' : ""}</span>
          <span class="col-type">${esc(column.type)}</span>
          <span class="col-flags">${column.nullable ? "NULL" : "NOT NULL"}${column.primary_key ? " · PK" : ""}</span>
          <span class="col-default" title="${esc(column.default_sql || "")}">${esc(column.default_sql || "—")}</span>
        </div>`,
      )
      .join("");
    const indexChips = table.indexes
      .map(
        (index) => `<span class="index-chip"><b>${esc(index.name)}</b><em>${esc(index.kind)}</em>${index.unique ? "<em>UNIQUE</em>" : ""}</span>`,
      )
      .join("");
    $("#table-detail").innerHTML = `<div class="schema-cols">
      <div class="schema-col head"><span>Column</span><span>Type</span><span>Flags</span><span>Default</span></div>
      ${columnRows}
    </div>
    <div class="index-list">${indexChips || '<span class="dim">No explicit indexes</span>'}</div>`;
    $("#table-preview").innerHTML = `<div class="empty-inline"><span class="spinner"></span></div>`;
    $("#preview-meta").textContent = "LIMIT 10";
    try {
      const preview = await api(`/api/table/${encodeURIComponent(name)}?limit=10`);
      $("#table-preview").innerHTML = tableMarkup(preview.columns, preview.rows);
      $("#preview-meta").textContent = `LIMIT 10 · ${preview.elapsed_ms.toFixed(2)} ms`;
    } catch (error) {
      $("#table-preview").innerHTML = `<div class="result-error">${esc(error.message)}</div>`;
    }
  }

  /* ------------------------------------------------------------------ */
  /* Health / wiring                                                     */
  /* ------------------------------------------------------------------ */

  async function checkHealth() {
    try {
      const health = await api("/api/health");
      state.health = true;
      $("#sidebar-status").textContent = "Embedded session";
      $("#sidebar-engine").textContent = `DecentDB ${health.engine_version} · ${health.uptime_seconds}s uptime`;
      $("#sidebar-dot").classList.remove("offline");
    } catch {
      state.health = false;
      $("#sidebar-status").textContent = "Engine offline";
      $("#sidebar-engine").textContent = "start the Rust server";
      $("#sidebar-dot").classList.add("offline");
    }
  }

  function refreshCurrent() {
    const active = $(".view.active")?.id;
    const button = $("#refresh-btn");
    button.classList.add("spin");
    setTimeout(() => button.classList.remove("spin"), 700);
    if (active === "view-query") runQuery();
    else if (active === "view-performance") runBenchmark();
    else if (active === "view-database") loadSchema();
    else loadOverview();
  }

  function bind() {
    setupNavigation();
    renderExamples();
    selectExample(0, false);
    $$("#simulate-btn, #simulate-btn-2").forEach((button) => button.addEventListener("click", simulateOrder));
    $("#checkpoint-btn").addEventListener("click", checkpoint);
    $("#refresh-btn").addEventListener("click", refreshCurrent);
    $("#run-btn").addEventListener("click", () => runQuery("run"));
    $("#explain-btn").addEventListener("click", () => runQuery("explain"));
    $("#run-bench").addEventListener("click", runBenchmark);
    $("#reindex-btn").addEventListener("click", async () => {
      const button = $("#reindex-btn");
      button.disabled = true;
      const original = button.textContent;
      button.textContent = "Rebuilding…";
      try {
        const result = await api("/api/reindex", { method: "POST" });
        toast("Search indexes rebuilt", `${result.elapsed_ms.toFixed(1)} ms · full-text + trigram runtime indexes`);
      } catch (error) {
        toast("Rebuild failed", error.message, "error");
      } finally {
        button.disabled = false;
        button.textContent = original;
      }
    });
    $$(".result-tab").forEach((button) => button.addEventListener("click", () => setResultTab(button.dataset.resultTab)));
    $("#query-editor").addEventListener("keydown", (event) => {
      if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
        event.preventDefault();
        runQuery("run");
      }
      if (event.key === "Escape") event.currentTarget.blur();
    });
    $("#query-editor").addEventListener("input", () => {
      const example = EXAMPLES[state.currentExample];
      if (example && $("#query-editor").value !== example.sql) $("#query-title").textContent = "Custom SQL";
    });
    window.addEventListener("hashchange", () => {
      const view = location.hash.replace("#", "");
      if (VIEW_LABELS[view]) switchView(view, false);
    });
    checkHealth();
    setInterval(checkHealth, 30000);
    loadOverview();
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", bind);
  else bind();
})();
