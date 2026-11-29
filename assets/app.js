"use strict";

const $ = (sel, root = document) => root.querySelector(sel);
let SOURCES = [];           // aus /api/sources: Quellen mit ihren Optionen
const SHOP_LABELS = {};
let state = null;
let pollTimer = null;

const euro = (v) => v == null ? "–" : v.toLocaleString("de-DE", { style: "currency", currency: "EUR" });
const when = (iso) => iso ? new Date(iso).toLocaleString("de-DE", { dateStyle: "short", timeStyle: "short" }) : "–";

async function api(method, url, body) {
  const res = await fetch(url, {
    method,
    headers: body ? { "Content-Type": "application/json" } : {},
    body: body ? JSON.stringify(body) : undefined,
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

async function load() {
  if (!SOURCES.length) {
    SOURCES = await api("GET", "/api/sources");
    for (const s of SOURCES) SHOP_LABELS[s.id] = s.label;
    $("#brand-sources").textContent = `Geprüft bei ${SOURCES.map((s) => s.label).join(", ")}`;
    buildSourceFields();
  }
  state = await api("GET", "/api/state");
  if (state.build) {
    const b = state.build;
    $("#brand-version").textContent = `${b.version} (${b.commit})`;
    $("#brand-version").title = `Programmstand ${b.version}, Commit ${b.commit}${b.built ? `, gebaut ${b.built}` : ""}`;
  }
  render();
  clearTimeout(pollTimer);
  pollTimer = setTimeout(load, state.scheduler.running ? 3000 : 30000);
}

function render() {
  const sch = state.scheduler;
  const status = $("#status");
  const names = Object.fromEntries(state.watches.map((w) => [w.id, w.name || "Gerät"]));
  const busy = Object.values(state.activity || {}).filter((a) => a.current || a.queue.length);
  if (busy.length) {
    status.replaceChildren(Object.assign(document.createElement("span"), { className: "dot" }));
    status.append(busy.map((a) => {
      const p = a.progress || {};
      let text = `${a.label}: `;
      text += a.current ? `${names[a.current] || "…"} ${p.planned ? `${p.done}/${p.planned}` : "startet"}` : "wartet";
      if (a.queue.length) text += ` (+${a.queue.length} in Warteschlange)`;
      return text;
    }).join(" · "));
  } else {
    const next = state.settings.scheduler_enabled ? `nächste: ${when(sch.next_run)}` : "Automatik aus";
    status.textContent = `Letzte Prüfung: ${when(sch.last_end)} · ${next}`;
  }

  status.title = status.textContent;
  renderBoard();
}

// ---------- Preistabelle ----------
// Zeilen = Geräte, Spalten = Shops. Ein Klick auf ein Gerät klappt Preisskala, Details und Aktionen auf.
const rowCache = new Map(); // Geräte-ID -> { key, rows: [tr, tr] }
const EXPANDED_KEY = "deal-alarm.expanded";
let expanded = new Set();
try { expanded = new Set(JSON.parse(localStorage.getItem(EXPANDED_KEY) || "[]")); } catch { /* ohne Speicher */ }
const saveExpanded = () => { try { localStorage.setItem(EXPANDED_KEY, JSON.stringify([...expanded])); } catch { /* egal */ } };

const isActive = (w, shop) => {
  const cfg = (w.sources || {})[shop] || {};
  return cfg.enabled && (cfg.query || w.ean || (w.name || "").length >= 3);
};
const fmtNum = (v) => v == null ? "" : v.toLocaleString("de-DE", { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
const pct = (v) => v.toLocaleString("de-DE", { maximumFractionDigits: 1 });

// Kurzer Grund für Fehler in der Zelle (der volle Text steht beim Aufklappen)
function shortError(text) {
  const t = (text || "").toLowerCase();
  if (t.includes("anderen gerät")) return "anderes Gerät";
  if (t.includes("bot-sperre") || t.includes("blockiert") || t.includes("lehnt") || t.includes("drosselt") || t.includes("prüfseite")) return "gesperrt";
  if (t.includes("nicht gefunden") || t.includes("führt ean") || t.includes("führt dieses")) return "nicht gefunden";
  return "Fehler";
}
// Wo das beste Angebot ist: erster Teil des Detailtexts („expert THEINER Vilshofen, versandfähig, …“)
function whereShort(shop, r) {
  const detail = r.detail || "";
  // Amazon: „Neuware (Drittanbieter) · Best of Electronic“ – der Verkäufer ist die nützliche Angabe
  let t = shop === "amazon" && detail.includes(" · ") ? detail.split(" · ")[1] : detail.split(/,| · | \(/)[0];
  t = t.trim();
  const label = SHOP_LABELS[shop] || "";
  if (t.toLowerCase().startsWith(label.toLowerCase() + " ") && t.length > label.length + 3) t = t.slice(label.length + 1);
  if (/^kein passender deal/i.test(t)) return "";
  return t.length > 20 ? t.slice(0, 19) + "…" : t;
}

// Zustand einer Zelle: { cls, main, sub, price }
function cellState(w, shop) {
  if (!isActive(w, shop)) return { cls: "off", main: "", sub: "" };
  const r = (w.results || {})[shop];
  const act = (state.activity || {})[shop];
  if (act && act.current === w.id) {
    const p = act.progress || {};
    return { cls: "run", main: p.best_price != null ? fmtNum(p.best_price) : "prüft", sub: p.planned ? `${p.done} von ${p.planned}` : "startet", price: null };
  }
  const queued = act && act.queue.includes(w.id);
  if (!r) return { cls: queued ? "wait" : "none", main: "–", sub: queued ? "wartet" : "noch offen" };
  if (r.error) return { cls: "warn", main: shortError(r.error), sub: queued ? "wartet" : "" };
  if (!r.available) return { cls: "none", main: "–", sub: shop === "mydealz" ? "kein Deal" : "nicht verfügbar" };
  return { cls: r.is_deal ? "hit" : "", main: fmtNum(r.price), sub: queued ? "wartet" : whereShort(shop, r), price: r.price };
}

function bestOf(w, shops) {
  let best = null;
  for (const shop of shops) {
    const r = (w.results || {})[shop];
    if (r && !r.error && r.available && r.price != null && isActive(w, shop) && (!best || r.price < best.price)) best = { shop, price: r.price };
  }
  return best;
}

function renderBoard() {
  const columns = SOURCES.map((s) => s.id).filter((id) => state.watches.some((w) => isActive(w, id)));
  const head = $("#board-head");
  const headKey = columns.join(",");
  if (head.dataset.key !== headKey) {
    head.dataset.key = headKey;
    head.replaceChildren(...["Gerät", "Wunschpreis", "Bester Preis", ...columns.map((c) => SHOP_LABELS[c])].map((t, i) => {
      const th = document.createElement("th");
      th.textContent = t;
      if (i === 0) th.className = "dev";
      return th;
    }));
    rowCache.clear();
  }
  const hits = state.watches.filter((w) => w.enabled && Object.values(w.results || {}).some((r) => r.is_deal)).length;
  const n = state.watches.length;
  $("#summary").textContent = n === 0 ? "" : `${n} ${n === 1 ? "Gerät" : "Geräte"}, ${hits === 0 ? "keins" : hits === 1 ? "eins" : hits} davon zum Wunschpreis`;

  const body = $("#board-body");
  const rows = [];
  for (const w of state.watches) {
    const acts = Object.entries(state.activity || {}).filter(([, a]) => a.current === w.id || a.queue.includes(w.id))
      .map(([shop, a]) => [shop, a.current === w.id ? a.progress : null, a.queue.indexOf(w.id)]);
    const key = JSON.stringify([w, acts, headKey, expanded.has(w.id)]);
    let cached = rowCache.get(w.id);
    if (!cached || cached.key !== key) {
      cached = { key, rows: renderRow(w, columns) };
      rowCache.set(w.id, cached);
    }
    rows.push(...cached.rows);
  }
  for (const id of [...rowCache.keys()]) if (!state.watches.some((w) => w.id === id)) rowCache.delete(id);
  if (rows.length !== body.children.length || rows.some((el, i) => body.children[i] !== el)) body.replaceChildren(...rows);
  $("#sheet").classList.toggle("hidden", n === 0);
  $("#legend").classList.toggle("hidden", n === 0);
  $("#empty").classList.toggle("hidden", n > 0);
}

function renderRow(w, columns) {
  const tr = document.createElement("tr");
  tr.className = "item";
  const open = expanded.has(w.id);
  tr.classList.toggle("open", open);
  tr.classList.toggle("paused", !w.enabled);
  tr.tabIndex = 0;
  tr.setAttribute("aria-expanded", String(open));

  const best = bestOf(w, columns);
  const dev = document.createElement("td");
  dev.className = "dev";
  dev.append(Object.assign(document.createElement("span"), { className: "chev", ariaHidden: "true", textContent: "›" }));
  const name = document.createElement("span");
  name.className = "dev-name";
  name.textContent = w.name || "(ohne Name)";
  dev.append(name);
  const sub = w.enabled ? (w.ean ? `EAN ${w.ean}` : "") : "pausiert";
  if (sub) dev.append(Object.assign(document.createElement("span"), { className: "dev-sub", textContent: sub }));
  // auf dem Handy steht der Wunschpreis hier statt in einer eigenen Spalte
  dev.append(Object.assign(document.createElement("span"), { className: "dev-sub dev-wish", textContent: `Wunsch ${euro(w.target_price)}` }));

  const wish = Object.assign(document.createElement("td"), { className: "num wish", textContent: fmtNum(w.target_price) });
  const bestTd = document.createElement("td");
  bestTd.className = "num best";
  if (best) {
    const diff = best.price - w.target_price;
    bestTd.append(Object.assign(document.createElement("span"), { className: "main", textContent: fmtNum(best.price) }));
    const sub = document.createElement("span");
    sub.className = "sub";
    sub.textContent = diff <= 0
      ? `${fmtNum(-diff)} € unter Wunsch`
      : `${fmtNum(Math.round(diff))} € (${pct(diff / w.target_price * 100)} %) darüber`;
    bestTd.append(sub);
    bestTd.classList.toggle("hit", diff <= 0);
  } else {
    bestTd.append(Object.assign(document.createElement("span"), { className: "main muted", textContent: "–" }));
  }
  tr.append(dev, wish, bestTd);

  for (const shop of columns) {
    const c = cellState(w, shop);
    const td = document.createElement("td");
    td.className = `num cell ${c.cls}`;
    if (w.enabled && best && c.price != null && c.price === best.price && c.cls !== "hit") td.classList.add("top");
    if (c.cls !== "off") {
      td.append(Object.assign(document.createElement("span"), { className: "main", textContent: c.main }));
      if (c.sub) td.append(Object.assign(document.createElement("span"), { className: "sub", textContent: c.sub }));
      const r = (w.results || {})[shop];
      td.title = r ? (r.error || r.detail || "") : "";
    }
    tr.append(td);
  }

  const detail = document.createElement("tr");
  detail.className = "detail";
  detail.hidden = !open;
  const cell = document.createElement("td");
  cell.colSpan = 3 + columns.length;
  if (open) cell.append(renderDetail(w, columns, best));
  detail.append(cell);

  const toggle = () => {
    if (expanded.has(w.id)) expanded.delete(w.id); else expanded.add(w.id);
    saveExpanded();
    renderBoard();
  };
  tr.addEventListener("click", (ev) => { if (!ev.target.closest("a, button")) toggle(); });
  tr.addEventListener("keydown", (ev) => { if (ev.key === "Enter" || ev.key === " ") { ev.preventDefault(); toggle(); } });
  return [tr, detail];
}

// Preisskala: alle Shop-Preise und der Wunschpreis auf einer Achse
function renderScale(w, columns) {
  const points = [];
  for (const shop of columns) {
    const r = (w.results || {})[shop];
    if (r && !r.error && r.available && r.price != null) points.push({ shop, price: r.price, hit: !!r.is_deal });
  }
  if (!points.length) return null;
  const values = [...points.map((p) => p.price), w.target_price];
  let lo = Math.min(...values), hi = Math.max(...values);
  const pad = Math.max((hi - lo) * 0.08, hi * 0.02);
  lo -= pad; hi += pad;
  const x = (v) => ((v - lo) / (hi - lo)) * 100;
  // gleiche Preise zu einem Punkt zusammenfassen
  const groups = [];
  for (const p of points.sort((a, b) => a.price - b.price)) {
    const g = groups.find((g) => Math.abs(g.price - p.price) < 0.005);
    if (g) { g.shops.push(SHOP_LABELS[p.shop]); g.hit = g.hit || p.hit; } else groups.push({ price: p.price, shops: [SHOP_LABELS[p.shop]], hit: p.hit });
  }
  const wrap = document.createElement("div");
  wrap.className = "scale";
  wrap.setAttribute("role", "img");
  wrap.setAttribute("aria-label", `Preise: ${groups.map((g) => `${g.shops.join(", ")} ${euro(g.price)}`).join("; ")}; Wunschpreis ${euro(w.target_price)}`);
  const axis = Object.assign(document.createElement("div"), { className: "axis" });
  const wishEl = Object.assign(document.createElement("div"), { className: "wishline" });
  wishEl.style.left = `${x(w.target_price)}%`;
  wishEl.append(Object.assign(document.createElement("span"), { textContent: `Wunsch ${euro(w.target_price)}` }));
  wrap.append(axis, wishEl);
  // Beschriftungen ohne Überlappung: der Reihe nach auf die erste freie Ebene (unten, oben, weiter unten, weiter oben).
  // Breite grob geschätzt (Skala ca. 1000 px breit, 6,6 px je Zeichen).
  const levels = [[], [], [], []];
  for (const g of groups) {
    const px = x(g.price);
    const text = `${g.shops.join(", ")} ${fmtNum(g.price)}`;
    const half = (text.length * 6.6) / 1000 * 50 + 1;
    const span = [px - half, px + half];
    let level = levels.findIndex((taken) => taken.every(([a, b]) => span[1] < a || span[0] > b));
    if (level < 0) level = 0;
    levels[level].push(span);
    const dot = document.createElement("div");
    dot.className = `dot${g.hit ? " hit" : ""} l${level}`;
    dot.style.left = `${px}%`;
    dot.append(Object.assign(document.createElement("span"), { textContent: text }));
    wrap.append(dot);
  }
  return wrap;
}

function renderDetail(w, columns, best) {
  const box = document.createElement("div");
  box.className = "detail-box";
  const scale = renderScale(w, columns);
  if (scale) box.append(scale);

  const list = document.createElement("ul");
  list.className = "shoplist";
  for (const shop of columns) {
    if (!isActive(w, shop)) continue;
    const r = (w.results || {})[shop];
    const c = cellState(w, shop);
    const li = document.createElement("li");
    li.className = c.cls;
    const nameEl = document.createElement("span");
    nameEl.className = "s-name";
    if (r && r.url) {
      const a = Object.assign(document.createElement("a"), { href: r.url, target: "_blank", rel: "noopener", textContent: SHOP_LABELS[shop] });
      nameEl.append(a);
    } else nameEl.textContent = SHOP_LABELS[shop];
    const price = Object.assign(document.createElement("span"), { className: "s-price", textContent: c.price != null ? euro(c.price) : "" });
    const text = document.createElement("span");
    text.className = "s-text";
    let msg;
    if (c.cls === "run") msg = `Prüfung läuft, ${c.sub}`;
    else if (c.cls === "wait") msg = "Wartet auf die Prüfung";
    else if (!r) msg = "Noch nicht geprüft";
    else msg = r.error || r.detail || "";
    if (r && r.checked_at && c.cls !== "run") msg += ` (geprüft ${when(r.checked_at)})`;
    if (r && r.notify_error) msg += `. ntfy-Fehler: ${r.notify_error}`;
    text.textContent = msg;
    li.append(nameEl, price, text);

    const tools = document.createElement("span");
    tools.className = "s-tools";
    if (r && r.suggestion && c.cls !== "run") {
      const btn = Object.assign(document.createElement("button"), { type: "button", className: "small-btn", textContent: `Als ${SHOP_LABELS[shop]}-Produkt übernehmen` });
      btn.title = r.suggestion.url;
      btn.addEventListener("click", async () => {
        try {
          // Übernehmen = bestätigte Händler-Variante (auch wenn die EAN abweicht)
          await api("PUT", `/api/watches/${w.id}`, { sources: { [shop]: { query: r.suggestion.url, confirmed: true } } });
          await api("POST", "/api/check", { watch_id: w.id });
          await load();
        } catch (e) { alert(e.message); }
      });
      tools.append(btn);
    }
    if (r && r.scan) {
      const btn = Object.assign(document.createElement("button"), { type: "button", className: "link-btn" });
      btn.textContent = shop === "mydealz" ? "Alle Deals" : OFFER_SHOPS[shop] ? "Alle Angebote" : `Alle Filialpreise (${r.scan.known} von ${r.scan.total})`;
      btn.addEventListener("click", () => openStores(w, shop));
      tools.append(btn);
    }
    if (tools.children.length) li.append(tools);
    list.append(li);
  }
  box.append(list);

  const actions = document.createElement("div");
  actions.className = "detail-actions";
  const mk = (label, fn, cls) => {
    const b = Object.assign(document.createElement("button"), { type: "button", textContent: label });
    if (cls) b.className = cls;
    b.addEventListener("click", async () => { try { await fn(b); } catch (e) { alert(e.message); } });
    return b;
  };
  actions.append(
    mk("Jetzt prüfen", async (b) => { b.disabled = true; b.textContent = "Wird geprüft …"; await api("POST", "/api/check", { watch_id: w.id }); await load(); }),
    mk(w.enabled ? "Pausieren" : "Fortsetzen", async () => { await api("PUT", `/api/watches/${w.id}`, { enabled: !w.enabled }); await load(); }),
    mk("Bearbeiten", async () => openWatchDialog(w)),
    mk("Löschen", async () => { if (confirm(`„${w.name}“ wirklich löschen?`)) { await api("DELETE", `/api/watches/${w.id}`); expanded.delete(w.id); saveExpanded(); await load(); } }, "danger"),
  );
  box.append(actions);
  return box;
}

// ---------- Filialpreise ----------
const storesDialog = $("#stores-dialog");
let storesData = null;

// Quellen ohne Filialen: Wortwahl für Dialog und Karte
const OFFER_SHOPS = {
  amazon: { title: "bestes Angebot je Angebotsart", name: "Angebotsart", unit: "Angebotsarten" },
  idealo: { title: "Händler laut idealo", name: "Händler", unit: "Händler" },
  mydealz: { title: "passende Deals", name: "Deal", unit: "Deals" },
};
let storesShop = null;

async function openStores(w, shop) {
  const offers = OFFER_SHOPS[shop];
  $("#stores-title").textContent = `${w.name} – ${SHOP_LABELS[shop]}: ${offers ? offers.title : "Preise aller Filialen"}`;
  $("#stores-head-name").textContent = offers ? offers.name : "Filiale";
  $("#stores-head-extra").textContent = offers ? "Details" : "Bestand";
  storesShop = shop;
  $("#stores-body").innerHTML = '<tr><td colspan="7">Lade …</td></tr>';
  storesDialog.showModal();
  try {
    storesData = await api("GET", `/api/watches/${w.id}/stores?shop=${shop}`);
    renderStores();
  } catch (e) { $("#stores-body").innerHTML = ""; $("#stores-summary").textContent = e.message; }
}

function renderStores() {
  const onlyMatch = $("#stores-only-match").checked;
  const rows = storesData.stores.filter((r) => !onlyMatch || r.matches_filter);
  const prices = storesData.stores.map((r) => r.total_price);
  const min = prices.length ? Math.min(...prices) : null, max = prices.length ? Math.max(...prices) : null;
  const unit = (OFFER_SHOPS[storesShop] || {}).unit || "Filialen";
  $("#stores-summary").textContent = `${storesData.stores.length} ${unit} mit Angebot (Spanne ${euro(min)} – ${euro(max)}), `
    + `${storesData.unavailable} ohne Angebot · Wunschpreis ${euro(storesData.target_price)}`;
  const body = $("#stores-body");
  body.replaceChildren();
  rows.forEach((r, i) => {
    const tr = document.createElement("tr");
    if (r.total_price <= storesData.target_price) tr.classList.add("deal");
    if (!r.matches_filter) tr.classList.add("nomatch");
    if (r.stale) tr.classList.add("stale");
    // Bei Angeboten (Amazon, idealo, mydealz) stehen hier Verkäufer bzw. Deal-Infos – ohne die Angebotsart doppelt
    const details = (r.availability || "").startsWith(`${r.store_name} · `) ? r.availability.slice(r.store_name.length + 3) : r.availability;
    const stock = OFFER_SHOPS[storesShop] ? (details || "–")
      : [r.online_stock > 0 ? `online ${r.online_stock}` : "", r.store_stock > 0 ? `Markt ${r.store_stock}` : ""].filter(Boolean).join(", ") || r.availability || "–";
    const name = r.distance_km != null ? `${r.store_name} · ${r.distance_km} km` : r.store_name;
    const cells = [String(i + 1), name, euro(r.price), euro(r.shipping), euro(r.total_price), stock, when(r.checked)];
    cells.forEach((text, idx) => {
      const td = document.createElement("td");
      if (idx === 1) {
        td.className = "name";
        if (r.url) { const a = document.createElement("a"); a.href = r.url; a.target = "_blank"; a.rel = "noopener"; a.textContent = text; td.append(a); }
        else td.textContent = text;
        if (r.on_display) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "Ausstellungsstück" }));
        if (r.stale) td.append(Object.assign(document.createElement("span"), { className: "tag", textContent: "veraltet" }));
      } else td.textContent = text;
      if (idx >= 2 && idx <= 4) td.classList.add("num");
      if (idx === 4) td.classList.add("total");
      tr.append(td);
    });
    body.append(tr);
  });
  if (!rows.length) body.innerHTML = '<tr><td colspan="7">Keine Angebote</td></tr>';
}
$("#stores-only-match").addEventListener("change", () => storesData && renderStores());

// ---------- Formular-Helfer ----------
function fillForm(form, values) {
  for (const el of form.elements) {
    if (!el.name || !(el.name in values)) continue;
    if (el.type === "checkbox") el.checked = !!values[el.name];
    else el.value = values[el.name] ?? "";
  }
}
function readForm(form) {
  const out = {};
  for (const el of form.elements) {
    if (!el.name) continue;
    out[el.name] = el.type === "checkbox" ? el.checked : el.value;
  }
  return out;
}

// ---------- Gerät-Dialog ----------
const watchDialog = $("#watch-dialog");
const watchForm = $("#watch-form");
const WATCH_DEFAULTS = { id: "", name: "", target_price: "", enabled: true, ean: "" };

// Pro Quelle ein Feldblock: aktiv, Produkt-Angabe und die Optionen der Quelle (aus /api/sources)
function buildSourceFields() {
  const host = $("#source-fields");
  host.replaceChildren();
  for (const src of SOURCES) {
    const set = document.createElement("fieldset");
    set.dataset.source = src.id;
    const legend = document.createElement("legend");
    legend.innerHTML = '<label class="inline"><input type="checkbox" data-field="enabled"> <span></span></label>';
    $("span", legend).textContent = src.label;
    set.append(legend);
    const q = document.createElement("label");
    q.append(src.query_label + " ");
    const input = Object.assign(document.createElement("input"), { placeholder: src.query_placeholder });
    input.dataset.field = "query";
    q.append(input);
    set.append(q);
    for (const opt of src.options) {
      const label = document.createElement("label");
      let el;
      if (opt.kind === "bool") {
        label.className = "inline";
        el = Object.assign(document.createElement("input"), { type: "checkbox" });
        label.append(el, " " + opt.label);
      } else if (opt.kind === "select") {
        label.className = "narrow";
        el = document.createElement("select");
        for (const [value, text] of opt.choices) el.append(new Option(text, value));
        label.append(opt.label, el);
      } else {
        label.className = "narrow";
        el = Object.assign(document.createElement("input"), { inputMode: "numeric" });
        label.append(opt.label, el);
      }
      el.dataset.option = opt.key;
      // Entfernungsfilter und „nur lokal verfügbar“ wirken nur mit PLZ (siehe updatePlzHints)
      if (opt.key === "max_distance" || opt.key === "include_local") {
        el.dataset.needsPlz = "1";
        const hint = Object.assign(document.createElement("span"), { className: "plz-hint hint hidden" });
        hint.append("Wirkt nur mit PLZ – ");
        const link = Object.assign(document.createElement("a"), { href: "#", textContent: "PLZ in den Einstellungen eintragen" });
        link.addEventListener("click", (ev) => { ev.preventDefault(); watchDialog.close(); openSettings(); });
        hint.append(link);
        label.append(hint);
      }
      set.append(label);
    }
    host.append(set);
  }
}

// Ohne PLZ sind Entfernungsfilter wirkungslos: ausgrauen und erklären (Testbericht B-18)
function updatePlzHints() {
  const noPlz = !String((state && state.settings && state.settings.plz) || "").trim();
  for (const el of document.querySelectorAll("[data-needs-plz]")) {
    el.disabled = noPlz;
    const hint = $(".plz-hint", el.closest("label"));
    if (hint) hint.classList.toggle("hidden", !noPlz);
  }
}

function fillSourceFields(w) {
  for (const src of SOURCES) {
    const set = $(`fieldset[data-source="${src.id}"]`);
    const cfg = (w && w.sources && w.sources[src.id]) || null;
    // Neue Geräte: Standard der Quelle; vorhandene ohne Eintrag: aus
    $('[data-field="enabled"]', set).checked = cfg ? !!cfg.enabled : (w ? false : src.default_enabled);
    $('[data-field="query"]', set).value = cfg ? cfg.query || "" : "";
    for (const opt of src.options) {
      const el = $(`[data-option="${opt.key}"]`, set);
      const value = cfg && cfg.options && opt.key in cfg.options ? cfg.options[opt.key] : opt.default;
      if (opt.kind === "bool") el.checked = !!value; else el.value = value;
    }
  }
}

// Im Anlege-Dialog per „übernehmen“ bestätigte Händler-Varianten: {Quelle: URL}
let confirmedVariants = {};

function readSourceFields() {
  const out = {};
  for (const src of SOURCES) {
    const set = $(`fieldset[data-source="${src.id}"]`);
    const options = {};
    for (const opt of src.options) {
      const el = $(`[data-option="${opt.key}"]`, set);
      options[opt.key] = opt.kind === "bool" ? el.checked : el.value;
    }
    const query = $('[data-field="query"]', set).value;
    out[src.id] = { enabled: $('[data-field="enabled"]', set).checked, query, options };
    // Im Dialog übernommene Händler-Variante: als bestätigt speichern, solange die URL unverändert ist
    if (query && confirmedVariants[src.id] === query) out[src.id].confirmed = true;
  }
  return out;
}

function openWatchDialog(w) {
  watchForm.reset();
  const values = { ...WATCH_DEFAULTS, ...(w || {}) };
  if (w) values.target_price = Number(w.target_price).toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  fillForm(watchForm, values);
  fillSourceFields(w);
  setReference(bestResultPrice(w));
  updatePlzHints();
  $("#watch-dialog-title").textContent = w ? "Gerät bearbeiten" : "Gerät hinzufügen";
  $("#watch-error").textContent = "";
  $("#article-results").classList.add("hidden");
  $("#article-query").value = "";
  $("#article-status").textContent = "";
  $("#article-locate").classList.add("hidden");
  locateRun++;
  confirmedVariants = {};
  watchDialog.showModal();
}

watchForm.addEventListener("submit", async (ev) => {
  ev.preventDefault();
  const values = { ...readForm(watchForm), sources: readSourceFields() };
  const id = values.id;
  delete values.id;
  // Dasselbe Gerät (gleiche EAN) schon in der Watchlist? Doppelt prüfen kostet die doppelten Anfragen.
  const ean = String(values.ean || "").trim().replace(/^0+/, "");
  const twin = ean && state.watches.find((w) => w.id !== id && String(w.ean || "").trim().replace(/^0+/, "") === ean);
  if (twin && !confirm(`Dieses Gerät wird bereits überwacht („${twin.name}“, Wunschpreis ${euro(twin.target_price)}). Trotzdem speichern?`)) return;
  try {
    if (id) await api("PUT", `/api/watches/${id}`, values);
    else await api("POST", "/api/watches", values);
    watchDialog.close();
    await load();
  } catch (e) { $("#watch-error").textContent = e.message; }
});

// Ein Artikel für alle Shops: Auswahl füllt Name, EAN und die Produkt-Angaben der Quellen
// ---------- Wunschpreis-Regler ----------
// Bezugspreis = aktuell bester bekannter Preis (Ergebnisse des Geräts bzw. Preis aus der Suche)
let referencePrice = null; // { price, shop }
const parsePrice = (text) => {
  let t = String(text || "").replace(/[€\s]/g, "");
  if (!t) return NaN;
  if (t.includes(",")) t = t.replace(/\./g, "").replace(",", ".");
  else if ((t.match(/\./g) || []).length > 1 || /\.\d{3}$/.test(t)) t = t.replace(/\./g, "");
  return Number(t);
};
const roundTarget = (v) => v >= 100 ? Math.round(v) : Math.round(v * 10) / 10;

function bestResultPrice(w) {
  let best = null;
  for (const [shop, r] of Object.entries((w && w.results) || {})) {
    if (r && r.available && r.price != null && !r.error && (!best || r.price < best.price)) best = { price: r.price, shop: SHOP_LABELS[shop] || shop };
  }
  return best;
}

function setReference(ref) {
  referencePrice = ref && ref.price > 0 ? ref : null;
  updateTargetUi("price");
}

// source = "slider": Regler bewegt -> Preis setzen; "price": Preis getippt -> Regler nachziehen
function updateTargetUi(source) {
  const range = $("#target-range"), out = $("#target-discount"), field = watchForm.elements.target_price;
  if (!referencePrice) {
    range.disabled = true;
    out.textContent = "Sobald ein Preis bekannt ist (Suche oder erste Prüfung), lässt sich der Wunschpreis hier als Rabatt einstellen.";
    return;
  }
  range.disabled = false;
  const ref = referencePrice.price;
  if (source === "slider") {
    field.value = roundTarget(ref * (1 - range.value / 100)).toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  }
  const target = parsePrice(field.value);
  if (!(target > 0)) { out.textContent = `Bester Preis zurzeit ${euro(ref)} (${referencePrice.shop})`; return; }
  const diff = ref - target, pct = diff / ref * 100;
  if (source !== "slider") range.value = Math.min(60, Math.max(0, pct));
  out.textContent = diff > 0
    ? `${pct.toLocaleString("de-DE", { maximumFractionDigits: 1 })} % bzw. ${euro(diff)} unter dem besten Preis (${euro(ref)}, ${referencePrice.shop})`
    : `Liegt nicht unter dem besten Preis (${euro(ref)}, ${referencePrice.shop}) – der Alarm käme sofort.`;
}
$("#target-range").addEventListener("input", () => updateTargetUi("slider"));
watchForm.elements.target_price.addEventListener("input", () => updateTargetUi("price"));

function applyArticle(article) {
  const f = watchForm.elements;
  if (article.title) f.name.value = article.title;
  if (article.price > 0) setReference({ price: article.price, shop: "expert" });
  f.ean.value = article.ean || "";
  const status = [];
  for (const src of SOURCES) {
    const set = $(`fieldset[data-source="${src.id}"]`);
    const query = (article.queries || {})[src.id] || "";
    const found = (article.found || {})[src.id];
    $('[data-field="query"]', set).value = query;
    if (query) $('[data-field="enabled"]', set).checked = true;
    if (found) status.push(`${src.label}: gefunden ✔`);
    else if ($('[data-field="enabled"]', set).checked) {
      status.push(`${src.label}: wird über ${article.ean ? "die EAN (sonst den Namen)" : "den Namen"} gesucht`);
    }
  }
  $("#article-status").textContent = status.join(" · ");
  $("#article-results").classList.add("hidden");
  locateOthers(article);
}

// Sucht das Gerät gleichzeitig in den übrigen Shops und zeigt, was gefunden wurde.
// Sichere Treffer (gleiche EAN bzw. Modellnummer) werden als feste Zuordnung eingetragen,
// ähnliche Geräte (Händler-Varianten) nur nach Bestätigung.
let locateRun = 0;
let locateAbort = null;
const CONFIDENCE_TEXT = { ean: "gleiche EAN", name: "Name und Modellnummer passen" };
async function locateOthers(article) {
  const list = $("#article-locate");
  const run = ++locateRun;
  const name = article.title || watchForm.elements.name.value;
  const skip = Object.keys(article.found || {});
  // mydealz sucht Deals bei jeder Prüfung, eine feste Zuordnung gibt es dort nicht
  const pending = SOURCES.filter((s) => !skip.includes(s.id) && s.id !== "mydealz");
  if (!pending.length || (!article.ean && (name || "").trim().length < 3)) {
    list.classList.add("hidden");
    return;
  }
  list.replaceChildren();
  list.classList.remove("hidden");
  locateAbort?.abort();
  locateAbort = new AbortController();
  const signal = locateAbort.signal;
  // Je Shop eine eigene Anfrage – jede Zeile zeigt ihren eigenen Stand
  await Promise.all(pending.map(async (src) => {
    const row = document.createElement("li");
    const label = document.createElement("strong");
    label.textContent = `${src.label}: `;
    row.append(label, "sucht …");
    list.append(row);
    const show = (...parts) => { row.replaceChildren(label, ...parts); };
    let res;
    try {
      const params = new URLSearchParams({ ean: article.ean || "", name: name || "", skip: skip.join(","), only: src.id });
      const r = await fetch(`/api/article/locate?${params}`, { signal });
      res = await r.json();
      if (!r.ok) throw new Error(res.error || `HTTP ${r.status}`);
    } catch (e) {
      if (e.name === "AbortError" || run !== locateRun) return;
      show(`Suche nicht möglich (${e.message}) – wird bei der Prüfung erneut versucht`);
      return;
    }
    if (run !== locateRun) return; // inzwischen anderer Artikel gewählt
    const set = $(`fieldset[data-source="${src.id}"]`);
    const queryField = $('[data-field="query"]', set);
    const hit = res.found[src.id];
    const link = (h) => {
      const a = document.createElement("a");
      a.href = h.query; a.target = "_blank"; a.rel = "noopener";
      a.textContent = h.title || h.query;
      return a;
    };
    if (hit && hit.confidence !== "variant") {
      // Nur anzeigen: die Zuordnung wird bei jeder Prüfung neu gesucht und über die EAN abgesichert,
      // gespeichert werden nur Angaben, die der Nutzer selbst einträgt oder bestätigt
      $('[data-field="enabled"]', set).checked = true;
      show("✔ ", link(hit), ` (${CONFIDENCE_TEXT[hit.confidence]})`);
    } else if (hit) {
      row.classList.add("warn");
      const btn = document.createElement("button");
      btn.type = "button";
      btn.textContent = "übernehmen";
      btn.addEventListener("click", () => {
        queryField.value = hit.query;
        confirmedVariants[src.id] = hit.query;
        $('[data-field="enabled"]', set).checked = true;
        row.classList.remove("warn");
        btn.replaceWith(" ✔ übernommen");
      });
      show("⚠ ähnliches Gerät, evtl. Händler-Variante: ", link(hit), btn);
    } else if (res.errors[src.id]) {
      show(`Suche nicht möglich (${res.errors[src.id]}) – wird bei der Prüfung erneut versucht`);
    } else {
      show("nicht gefunden – wird bei jeder Prüfung erneut gesucht");
    }
  }));
}

async function searchArticle() {
  const q = $("#article-query").value.trim();
  const list = $("#article-results");
  if (!q) return;
  $("#article-status").textContent = "Suche …";
  list.classList.add("hidden");
  try {
    const res = await api("GET", `/api/article/resolve?q=${encodeURIComponent(q)}`);
    $("#article-status").textContent = "";
    if (res.article) return applyArticle(res.article);
    list.replaceChildren();
    list.classList.remove("hidden");
    if (!res.results.length) {
      const li = document.createElement("li");
      li.className = "muted";
      li.textContent = "Keine Treffer bei expert – füge eine Shop-URL oder die EAN ein oder beobachte per Namenssuche:";
      list.append(li);
    }
    for (const hit of res.results) {
      const li = document.createElement("li");
      li.textContent = `${hit.title}${hit.ean ? ` · EAN ${hit.ean}` : ""}`;
      li.addEventListener("click", () => applyArticle({ title: hit.title, ean: hit.ean, price: hit.price,
        queries: { [hit.source]: hit.query }, found: { [hit.source]: true } }));
      list.append(li);
    }
    // Immer möglich: nur über den Namen in allen Shops suchen lassen
    const byName = document.createElement("li");
    byName.textContent = `🔎 „${q}“ per Namenssuche in allen Shops beobachten`;
    byName.addEventListener("click", () => applyArticle({ title: q, ean: "", queries: {}, found: {} }));
    list.append(byName);
  } catch (e) { $("#article-status").textContent = e.message; }
}
$("#btn-article-search").addEventListener("click", searchArticle);
$("#article-query").addEventListener("keydown", (ev) => { if (ev.key === "Enter") { ev.preventDefault(); searchArticle(); } });

// ---------- Einstellungen ----------
const settingsDialog = $("#settings-dialog");
const settingsForm = $("#settings-form");

// Welche IP der Deal-Alarm sieht – zeigt, ob die Reverse-Proxy-Einstellung (TRUSTED_PROXIES) stimmt
async function showWhoami() {
  const out = $("#whoami");
  try {
    const w = await api("GET", "/api/whoami");
    if (w.via_proxy) {
      out.textContent = `Deine IP laut Deal-Alarm: ${w.ip} (über den Proxy ${w.peer}).`;
    } else if (w.header_ignored) {
      out.textContent = `Deine IP laut Deal-Alarm: ${w.ip}. Die Anfrage kam über einen Proxy (X-Forwarded-For), `
        + `${w.peer} ist aber nicht als vertrauenswürdig eingetragen. Für Pangolin & Co. die Variable TRUSTED_PROXIES `
        + `auf ${w.peer} oder „private“ setzen.`;
    } else {
      out.textContent = `Deine IP laut Deal-Alarm: ${w.ip} (direkte Verbindung).`
        + (w.trusted_proxies ? ` Vertrauenswürdige Proxys: ${w.trusted_proxies}` : "");
    }
  } catch (e) { out.textContent = e.message; }
}

$("#btn-settings").addEventListener("click", () => openSettings());
function openSettings() {
  settingsForm.reset();
  fillForm(settingsForm, state.settings);
  $("#limiter-info").textContent = Object.entries(state.limiters || {})
    .map(([n, l]) => `${n}: aktuell ${l.rate_per_min}/min, ${l.requests} Anfragen, ${l.throttled}× gedrosselt${l.paused ? " (Pause)" : ""}`)
    .join(" · ");
  $("#settings-error").textContent = "";
  previewStores();
  showWhoami();
  $("#test-result").textContent = "";
  settingsDialog.showModal();
}

settingsForm.addEventListener("submit", async (ev) => {
  ev.preventDefault();
  try {
    await api("PUT", "/api/settings", readForm(settingsForm));
    settingsDialog.close();
    await load();
  } catch (e) { $("#settings-error").textContent = e.message; }
});

async function previewStores() {
  const out = $("#stores-preview");
  try {
    const f = settingsForm.elements;
    const res = await api("POST", "/api/euronics/stores/preview", { settings: {
      euronics_stores: f.euronics_stores.value, euronics_use_directory: f.euronics_use_directory.checked, plz: f.plz.value } });
    const rate = Number(f.euronics_rate_per_min.value) || 6;
    const parts = [];
    if (res.directory_count) parts.push(`Verzeichnis: ${res.directory_count} Shops (${res.directory_source})`);
    if (res.manual.length) parts.push(`eigene Einträge: ${res.manual.map((s) => s.name).join(", ")}`);
    const minutes = Math.max(0, ...Object.values(res.per_host)) / rate;
    parts.push(res.total
      ? `zusammen ${res.total} Märkte (${Object.entries(res.per_host).map(([h, n]) => `${h}: ${n}`).join(", ")}) – `
        + `ein vollständiger Durchlauf dauert pro Gerät ca. ${Math.ceil(minutes)} Min. bei ${rate} Anfragen/Min.`
      : "keine Märkte – es wird nur der Onlineshop geprüft");
    out.textContent = parts.join(" · ");
  } catch (e) { out.textContent = e.message; }
}
let previewTimer = null;
for (const name of ["euronics_stores", "euronics_use_directory", "euronics_rate_per_min", "plz"]) {
  settingsForm.elements[name].addEventListener("input", () => { clearTimeout(previewTimer); previewTimer = setTimeout(previewStores, 400); });
}

$("#btn-test-notify").addEventListener("click", async () => {
  const out = $("#test-result");
  out.textContent = "Speichere & sende …";
  try {
    await api("PUT", "/api/settings", readForm(settingsForm));
    const res = await api("POST", "/api/test-notify");
    out.textContent = `Von ntfy angenommen ✔ (Nachricht ${res.id} an ${res.target})`;
  } catch (e) { out.textContent = `Fehler: ${e.message}`; }
});

// ---------- Protokoll ----------
const logDialog = $("#log-dialog");
let logAfter = 0, logTimer = null;

$("#log-warn-only").addEventListener("change", (ev) => {
  for (const row of $("#log-lines").children) row.hidden = ev.target.checked && row.classList.contains("info");
});

async function loadLogs() {
  try {
    const lines = await api("GET", `/api/logs?after=${logAfter}`);
    const box = $("#log-lines");
    const atBottom = box.scrollTop + box.clientHeight >= box.scrollHeight - 20;
    for (const line of lines) {
      const row = document.createElement("div");
      row.className = `log-line ${line.level.toLowerCase()}`;
      row.hidden = $("#log-warn-only").checked && line.level === "INFO";
      const time = new Date(line.time).toLocaleTimeString("de-DE");
      row.textContent = `${time}  ${line.message}`;
      box.append(row);
      logAfter = line.id;
    }
    if (lines.length && atBottom) box.scrollTop = box.scrollHeight;
    if (!box.children.length) box.textContent = "Noch keine Einträge.";
  } catch (e) { $("#log-lines").textContent = e.message; }
  if (logDialog.open) logTimer = setTimeout(loadLogs, 3000);
}
$("#btn-log").addEventListener("click", () => {
  $("#log-lines").replaceChildren();
  logAfter = 0;
  logDialog.showModal();
  loadLogs();
});
logDialog.addEventListener("close", () => clearTimeout(logTimer));

// ---------- Allgemein ----------
document.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => b.closest("dialog").close()));
// Dialog zu: laufende Shop-Suchen abbrechen
watchDialog.addEventListener("close", () => { locateRun++; locateAbort?.abort(); });
$("#btn-add").addEventListener("click", () => openWatchDialog(null));
$("#btn-check-all").addEventListener("click", async () => {
  try { await api("POST", "/api/check"); await load(); } catch (e) { alert(e.message); }
});

load().catch((e) => { $("#status").textContent = `Fehler: ${e.message}`; });
