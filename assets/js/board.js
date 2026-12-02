// Deal-Alarm Oberfläche – Modul „board“
import { $, api, euro, when } from "./core.js";
import { SHOP_LABELS, SOURCES, load, state } from "./main.js";
import { OFFER_SHOPS, openStores } from "./stores.js";
import { historyLow, openWatchDialog, priceParts } from "./watch.js";

export function render() {
  const sch = state.scheduler;
  const status = $("#status");
  const names = Object.fromEntries(state.watches.map((w) => [w.id, w.name || "Gerät"]));
  const busy = Object.values(state.activity || {}).filter((a) => a.current || a.queue.length);
  if (busy.length) {
    status.replaceChildren(Object.assign(document.createElement("span"), { className: "dot" }));
    status.append(busy.map((a) => {
      const p = a.progress || {};
      let text = `${a.label}: `;
      const name = names[a.current] || "…";
      const short = name.length > 26 ? name.slice(0, 25) + "…" : name;
      text += a.current ? `${short} ${p.planned ? `${p.done}/${p.planned}` : "startet"}` : "wartet";
      if (a.queue.length) text += ` (+${a.queue.length})`;
      return text;
    }).map((t) => Object.assign(document.createElement("span"), { className: "st", textContent: t })));
  } else {
    const next = state.settings.scheduler_enabled ? `nächste ${when(sch.next_run)}` : "Automatik aus";
    status.replaceChildren(...[`Zuletzt geprüft ${when(sch.last_end)}`, next].map((t) => Object.assign(document.createElement("span"), { className: "st", textContent: t })));
  }

  status.title = status.textContent;
  renderBoard();
}

// ---------- Preistabelle ----------
// Zeilen = Geräte, Spalten = Shops. Ein Klick auf ein Gerät klappt Preisskala, Details und Aktionen auf.
export const rowCache = new Map(); // Geräte-ID -> { key, rows: [tr, tr] }
export const EXPANDED_KEY = "deal-alarm.expanded";
export let expanded = new Set();
try { expanded = new Set(JSON.parse(localStorage.getItem(EXPANDED_KEY) || "[]")); } catch { /* ohne Speicher */ }
export const saveExpanded = () => { try { localStorage.setItem(EXPANDED_KEY, JSON.stringify([...expanded])); } catch { /* egal */ } };

// Quelle in den Einstellungen ganz ausgeschaltet?
export const sourceOff = (shop) => ((state && state.settings && state.settings.disabled_sources) || []).includes(shop);
export const isActive = (w, shop) => {
  if (sourceOff(shop)) return false;
  const cfg = (w.sources || {})[shop] || {};
  return cfg.enabled && (cfg.query || w.ean || (w.name || "").length >= 3);
};
export const fmtNum = (v) => v == null ? "" : v.toLocaleString("de-DE", { minimumFractionDigits: v % 1 ? 2 : 0, maximumFractionDigits: 2 });
export const pct = (v) => v.toLocaleString("de-DE", { maximumFractionDigits: 1 });

// Gehört ein Titel zur Modellreihe des Geräts? (wie shops/family.rs: Reihe steckt in der Modellnummer; GQ = QE = TQ)
export function familyFits(family, text) {
  const norm = (t) => (t || "").toLowerCase().replace(/[^a-z0-9]/g, "");
  const f = norm(family);
  if (f.length < 5) return false;
  const m = f.match(/^(gq|qe|tq)(\d.*)$/);
  const aliases = m ? ["gq", "qe", "tq"].map((p) => p + m[2]) : [f];
  return (text || "").split(/[\s,()/"„“;]+/).some((w) => aliases.some((a) => norm(w).includes(a)));
}

// Kurzer Grund für Fehler in der Zelle (der volle Text steht beim Aufklappen)
export function shortError(text) {
  const t = (text || "").toLowerCase();
  if (t.includes("anderen gerät")) return "anderes Gerät";
  // Shop führt die EAN nicht, hat aber ein ähnliches Gerät (Händler-Variante) – Bestätigung beim Aufklappen
  if (t.includes("gefunden wurde")) return "andere Variante";
  if (t.includes("bot-sperre") || t.includes("blockiert") || t.includes("lehnt") || t.includes("drosselt") || t.includes("prüfseite")) return "gesperrt";
  if (t.includes("nicht gefunden") || t.includes("führt ean") || t.includes("führt dieses")) return "nicht gefunden";
  return "Fehler";
}
// Wo das beste Angebot ist: erster Teil des Detailtexts („expert THEINER Vilshofen, versandfähig, …“)
export function whereShort(shop, r) {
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
export function cellState(w, shop) {
  if (!isActive(w, shop)) return { cls: "off", main: "", sub: "" };
  const r = (w.results || {})[shop];
  const act = (state.activity || {})[shop];
  if (act && act.current === w.id) {
    const p = act.progress || {};
    return { cls: "run", main: p.best_price != null ? fmtNum(p.best_price) : "prüft", sub: p.planned ? `${p.done} von ${p.planned}` : "startet", price: null };
  }
  // Wartet die Zelle auf ihre Prüfung, bleibt der letzte Stand sichtbar – nur ein kleiner Ring zeigt die Warteschlange
  const queued = !!(act && act.queue.includes(w.id));
  if (!r) return { cls: queued ? "wait" : "none", main: "–", sub: queued ? "wartet" : "noch offen", queued: false };
  if (r.error) return { cls: "warn", main: shortError(r.error), sub: "", queued };
  if (!r.available) {
    const filtered = /passt zu den filtern|keine passt/i.test(r.detail || "");
    return { cls: "none", main: "–", sub: shop === "mydealz" ? "kein Deal" : filtered ? "gefiltert" : "nicht verfügbar", queued };
  }
  return { cls: r.is_deal ? "hit" : "", main: fmtNum(r.price), sub: whereShort(shop, r), price: r.price, queued };
}

export function bestOf(w, shops) {
  let best = null;
  for (const shop of shops) {
    const r = (w.results || {})[shop];
    if (r && !r.error && r.available && r.price != null && isActive(w, shop) && (!best || r.price < best.price)) best = { shop, price: r.price };
  }
  return best;
}

export function renderBoard() {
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

export function renderRow(w, columns) {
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
  const sub = !w.enabled ? "pausiert" : w.family ? `alle Varianten ${w.family}` : (w.ean ? `EAN ${w.ean}` : "");
  if (sub) dev.append(Object.assign(document.createElement("span"), { className: "dev-sub", textContent: sub }));
  // auf dem Handy steht der Wunschpreis hier statt in einer eigenen Spalte
  dev.append(Object.assign(document.createElement("span"), { className: "dev-sub dev-wish", textContent: `Wunsch ${euro(w.target_price)}` }));

  const wish = Object.assign(document.createElement("td"), { className: "num wish", textContent: fmtNum(w.target_price) });
  const bestTd = document.createElement("td");
  bestTd.className = "num best";
  if (best) {
    const diff = best.price - w.target_price;
    const main = Object.assign(document.createElement("span"), { className: "main price" });
    main.append(priceParts(best.price));
    bestTd.append(main);
    // Abstand zum Wunschpreis als Balken: voll = 25 % oder mehr darüber, grün = erreicht
    const gap = Object.assign(document.createElement("span"), { className: "gap" });
    gap.setAttribute("aria-hidden", "true");
    const bar = document.createElement("i");
    bar.style.width = diff <= 0 ? "100%" : `${Math.max(4, Math.min(100, diff / w.target_price * 400))}%`;
    gap.append(bar);
    bestTd.append(gap);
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
    const isTop = w.enabled && best && c.price != null && c.price === best.price && c.cls !== "hit";
    if (isTop) td.classList.add("top");
    // Teurere Shops: Aufschlag zum besten Preis statt Händlername, je teurer desto blasser
    let sub = c.sub;
    if (best && c.price != null && c.price > best.price && c.cls !== "hit" && c.cls !== "run") {
      const markup = (c.price - best.price) / best.price;
      sub = `+${pct(markup * 100)} %`;
      td.classList.add(markup <= 0.03 ? "near" : markup > 0.1 ? "dear" : "mid");
    }
    if (c.cls !== "off") {
      td.append(Object.assign(document.createElement("span"), { className: "main", textContent: c.main }));
      if (sub) td.append(Object.assign(document.createElement("span"), { className: "sub", textContent: sub }));
      const r = (w.results || {})[shop];
      td.title = r ? (r.error || r.detail || "") : "";
      if (c.queued) {
        td.classList.add("queued");
        td.append(Object.assign(document.createElement("span"), { className: "queue-mark", title: "wartet auf die nächste Prüfung", ariaLabel: "wartet auf Prüfung" }));
      }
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
export function renderScale(w, columns) {
  const points = [];
  for (const shop of columns) {
    const r = (w.results || {})[shop];
    if (r && !r.error && r.available && r.price != null) points.push({ shop, price: r.price, hit: !!r.is_deal });
  }
  if (!points.length) return null;
  const low = historyLow(w);
  const values = [...points.map((p) => p.price), w.target_price, ...(low ? [low] : [])];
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
  // Alarm-Zone: alles links vom Wunschpreis löst den Alarm aus
  const zone = Object.assign(document.createElement("div"), { className: "alarmzone" });
  zone.style.width = `${x(w.target_price)}%`;
  wrap.append(zone, axis, wishEl);
  if (low) {
    const lowEl = Object.assign(document.createElement("div"), { className: "lowline", title: "Tiefstpreis der letzten 3 Monate (idealo)" });
    lowEl.style.left = `${x(low)}%`;
    lowEl.append(Object.assign(document.createElement("span"), { textContent: `3-Monats-Tief ${fmtNum(low)}` }));
    wrap.append(lowEl);
  }
  const cheapest = groups.length ? groups[0].price : 0;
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
    const dear = !g.hit && cheapest && (g.price - cheapest) / cheapest > 0.1;
    dot.className = `dot${g.hit ? " hit" : ""}${g.price === cheapest && !g.hit ? " cheapest" : ""}${dear ? " dear" : ""} l${level}`;
    dot.style.left = `${px}%`;
    dot.append(Object.assign(document.createElement("span"), { textContent: text }));
    wrap.append(dot);
  }
  return wrap;
}

export function renderDetail(w, columns, best) {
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
    if (r && r.notify_error) msg += `. Benachrichtigung fehlgeschlagen: ${r.notify_error}`;
    text.textContent = msg;
    li.append(nameEl, price, text);

    const tools = document.createElement("span");
    tools.className = "s-tools";
    if (r && r.suggestion && c.cls !== "run" && familyFits(w.family, `${r.suggestion.title} ${r.suggestion.url}`)) {
      // Ergebnis stammt von vor dem Eintragen der Modellreihe: die Variante zählt ab der nächsten Prüfung von selbst
      const note = Object.assign(document.createElement("span"), { className: "s-note", textContent: `Gehört zur Modellreihe ${w.family} und zählt ab der nächsten Prüfung automatisch.` });
      const btn = Object.assign(document.createElement("button"), { type: "button", className: "small-btn", textContent: "Jetzt prüfen" });
      btn.addEventListener("click", async () => {
        try { await api("POST", "/api/check", { watch_id: w.id }); await load(); } catch (e) { alert(e.message); }
      });
      tools.append(note, btn);
    } else if (r && r.suggestion && c.cls !== "run") {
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
