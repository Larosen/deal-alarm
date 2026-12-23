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
    status.append(...busy.map((a) => {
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
  if (sch.warnings?.length) {
    status.append(Object.assign(document.createElement("span"), { className: "st warn", textContent: "Zeitplan prüfen (Einstellungen)", title: sch.warnings.join("\n") }));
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

const marketplace = (shop) => SOURCES.some((s) => s.id === shop && s.marketplace);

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
    return { cls: "none", main: "–", sub: shop === "mydealz" ? "kein Deal" : marketplace(shop) ? "kein Angebot" : filtered ? "gefiltert" : "nicht verfügbar", queued };
  }
  // Zuletzt gesperrt: letzter gültiger Preis mit seinem Stand (Prüfbericht B7)
  if (r.blocked) return { cls: "stale", main: fmtNum(r.price), sub: `gesperrt · Stand ${when(r.checked_at)}`, price: r.price, queued };
  return { cls: r.is_deal ? "hit" : "", main: fmtNum(r.price), sub: whereShort(shop, r), price: r.price, queued };
}

// Marktplatz-Angebote nur aus dem Arbeitsspeicher (eBay): eigener Bereich, zählen nicht für den Bestpreis
export const VOLATILE = ["ebay"];

export function bestOf(w, shops) {
  let best = null;
  for (const shop of shops) {
    if (VOLATILE.includes(shop)) continue;
    const r = (w.results || {})[shop];
    if (r && !r.error && r.available && r.price != null && isActive(w, shop) && (!best || r.price < best.price)) best = { shop, price: r.price };
  }
  return best;
}

// ---------- Übersicht ----------
// Wer ein Schnäppchen sucht, will wissen: Wo ist es heute am günstigsten, wie weit ist das vom Wunschpreis weg,
// und wo kann ich kaufen. Darum Karten statt Shop-Matrix, sortiert nach Dringlichkeit:
// erst was den Wunschpreis erreicht hat, dann was knapp dran ist, dann der Rest. Shop-Probleme stehen erst im Detail.
export const NEAR = 0.05; // bis 5 % über Wunsch = „knapp dran“

// ---------- Seit dem letzten Besuch ----------
// Beim Öffnen wird der zuletzt gesehene beste Preis je Gerät gelesen (Stand beim Verlassen der Seite);
// Karten zeigen, was sich seitdem geändert hat. Beim Verlassen wird der aktuelle Stand gemerkt.
const SEEN_KEY = "deal-alarm.seen";
let seenBefore = {};
try { seenBefore = JSON.parse(localStorage.getItem(SEEN_KEY) || "{}"); } catch { /* ohne Speicher */ }
let seenNow = {};
export function rememberSeen() {
  if (!Object.keys(seenNow).length) return;
  try { localStorage.setItem(SEEN_KEY, JSON.stringify({ ...seenBefore, ...seenNow })); } catch { /* egal */ }
}
document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") rememberSeen(); });
window.addEventListener("pagehide", rememberSeen);

/** Änderung des besten Preises seit dem letzten Besuch in Euro (negativ = günstiger), sonst null. */
export function sinceLastVisit(w, best) {
  const before = seenBefore[w.id];
  if (!best || !before || before.price == null) return null;
  const diff = Math.round((best.price - before.price) * 100) / 100;
  return Math.abs(diff) >= 1 ? diff : null;
}

export function statusOf(w, best) {
  if (!w.enabled) return "paused";
  if (!best) return "none";
  const over = (best.price - w.target_price) / w.target_price;
  return over <= 0 ? "hit" : over <= NEAR ? "near" : "far";
}

const GROUPS = [
  { id: "hit", title: "Jetzt zuschlagen", note: "Wunschpreis erreicht" },
  { id: "near", title: "Knapp dran", note: "höchstens 5 % über dem Wunschpreis" },
  { id: "far", title: "Noch zu teuer", note: "" },
  { id: "none", title: "Noch ohne Preis", note: "kein Shop hat gerade ein passendes Angebot" },
  { id: "paused", title: "Pausiert", note: "" },
];

const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};

export function renderBoard() {
  const columns = SOURCES.map((s) => s.id).filter((id) => state.watches.some((w) => isActive(w, id)));
  const colKey = columns.join(",");
  const n = state.watches.length;
  const board = $("#board");
  const byGroup = Object.fromEntries(GROUPS.map((g) => [g.id, []]));
  let cheaper = 0;
  for (const w of state.watches) {
    const best = bestOf(w, columns);
    const st = statusOf(w, best);
    if (best) seenNow[w.id] = { price: best.price, at: Date.now() };
    const since = w.enabled ? sinceLastVisit(w, best) : null;
    if (since != null && since < 0) cheaper++;
    const acts = Object.entries(state.activity || {}).filter(([, a]) => a.current === w.id || a.queue.includes(w.id))
      .map(([shop, a]) => [shop, a.current === w.id ? a.progress : null, a.queue.indexOf(w.id)]);
    const key = JSON.stringify([w, acts, colKey, expanded.has(w.id)]);
    let cached = rowCache.get(w.id);
    if (!cached || cached.key !== key) {
      cached = { key, rows: renderCard(w, columns, best, st, acts) };
      rowCache.set(w.id, cached);
    }
    // innerhalb der Gruppe: am nächsten am Wunschpreis zuerst
    byGroup[st].push({ card: cached.rows[1], gap: best ? (best.price - w.target_price) / w.target_price : 9 });
  }
  for (const id of [...rowCache.keys()]) if (!state.watches.some((w) => w.id === id)) rowCache.delete(id);

  const sections = [];
  for (const g of GROUPS) {
    const items = byGroup[g.id].sort((a, b) => a.gap - b.gap);
    if (!items.length) continue;
    let sec = board.querySelector(`section[data-group="${g.id}"]`);
    if (!sec) {
      sec = el("section", `group g-${g.id}`);
      sec.dataset.group = g.id;
      const h = el("h2", "group-title", g.title);
      h.append(el("span", "group-count"));
      sec.append(h);
      if (g.note) sec.append(el("p", "group-note", g.note));
      sec.append(el("div", "cards"));
    }
    sec.querySelector(".group-count").textContent = items.length;
    const list = sec.querySelector(".cards");
    const cards = items.map((i) => i.card);
    if (cards.length !== list.children.length || cards.some((c, i) => list.children[i] !== c)) list.replaceChildren(...cards);
    sections.push(sec);
  }
  if (sections.length !== board.children.length || sections.some((s, i) => board.children[i] !== s)) board.replaceChildren(...sections);
  $("#empty").classList.toggle("hidden", n > 0);
  $("#board-foot").classList.toggle("hidden", n === 0);
  const since = $("#since");
  since.classList.toggle("hidden", cheaper === 0);
  since.textContent = cheaper === 1 ? "1 Gerät ist seit deinem letzten Besuch günstiger geworden." : `${cheaper} Geräte sind seit deinem letzten Besuch günstiger geworden.`;
}

// Wo das beste Angebot herkommt, lesbar: „expert, THEINER Vilshofen“
function whereLong(shop, r) {
  const seller = whereShort(shop, r);
  return seller && seller.toLowerCase() !== SHOP_LABELS[shop].toLowerCase() ? `${SHOP_LABELS[shop]}, ${seller}` : SHOP_LABELS[shop];
}

// Gibt [Kopf, Karte] zurück; der Kopf ist der fokussierbare Knopf (für den Link aus dem Alarm)
export function renderCard(w, columns, best, st, acts) {
  const open = expanded.has(w.id);
  const card = el("article", `card s-${st}`);
  card.dataset.id = w.id;
  card.classList.toggle("open", open);

  // Die ganze Karte lässt sich antippen; für Tastatur und Screenreader ist der Gerätename der Knopf
  // (keine Links oder Knöpfe in einem Knopf)
  const head = el("div", "card-head");
  const toggleBtn = el("button", "c-toggle", w.name || "(ohne Name)");
  toggleBtn.type = "button";
  toggleBtn.setAttribute("aria-expanded", String(open));
  toggleBtn.setAttribute("aria-controls", `detail-${w.id}`);

  const nameBox = el("div", "c-name");
  const h3 = el("h3");
  h3.append(toggleBtn);
  nameBox.append(h3);
  const wishLine = el("p", "c-wish");
  wishLine.append(el("span", "c-wish-label", "Wunsch "), el("strong", "c-wish-price", euro(w.target_price)));
  if (w.family) wishLine.append(el("span", "c-family", ` alle Varianten ${w.family}`));
  nameBox.append(wishLine);

  const priceBox = el("div", "c-price");
  if (best) {
    const r = w.results[best.shop];
    const p = el("span", "price");
    p.append(priceParts(best.price));
    priceBox.append(p, el("span", "c-where", whereLong(best.shop, r)));
  } else {
    priceBox.append(el("span", "price none", "kein Preis"));
  }
  // eBay als eigener Bereich: günstigstes passendes Festpreis-Angebot (höchstens 6 Std. alt)
  for (const shop of VOLATILE) {
    const r = (w.results || {})[shop];
    if (!isActive(w, shop) || !r || r.error || !r.available || r.price == null) continue;
    priceBox.append(el("span", `c-market${r.is_deal ? " hit" : ""}`, `${SHOP_LABELS[shop]} ${euro(r.price)}${r.is_deal ? " · unter Wunsch" : ""}`));
  }

  // Abstand zum Wunschpreis: eine Leiste, die mit dem Abstand wächst; erreicht = grün und voll
  const gapBox = el("div", "c-gap");
  if (best) {
    const diff = best.price - w.target_price;
    const over = diff / w.target_price;
    const bar = el("div", "gap-bar");
    bar.setAttribute("aria-hidden", "true");
    const fill = el("i");
    fill.style.width = diff <= 0 ? "100%" : `${Math.max(3, Math.min(100, over * 400))}%`;
    bar.append(fill);
    const low = historyLow(w);
    gapBox.append(bar, el("p", "gap-text", diff <= 0
      ? `${fmtNum(-diff)} € unter Wunsch`
      : `noch ${fmtNum(Math.round(diff))} € (${pct(over * 100)} %) darüber`));
    const since = sinceLastVisit(w, best);
    if (since != null) {
      gapBox.append(el("p", `gap-since ${since < 0 ? "down" : "up"}`, `${since < 0 ? "↓" : "↑"} ${fmtNum(Math.abs(since))} € seit deinem letzten Besuch`));
    }
    if (low) gapBox.append(el("p", `gap-low${best.price <= low ? " record" : ""}`, best.price <= low ? "so günstig wie seit 3 Monaten nicht" : `3-Monats-Tief ${euro(low)}`));
  }

  const foot = el("div", "c-foot");
  const active = columns.filter((c) => isActive(w, c));
  const found = active.filter((c) => { const r = (w.results || {})[c]; return r && !r.error && r.available && r.price != null; }).length;
  const problems = active.filter((c) => { const r = (w.results || {})[c]; return r && r.error; }).length;
  const running = acts.find(([, prog]) => prog);
  const info = el("span", "c-cover");
  if (running) {
    const prog = running[1] || {};
    info.classList.add("running");
    info.textContent = `${SHOP_LABELS[running[0]]} wird geprüft${prog.planned ? `, ${prog.done} von ${prog.planned}` : ""}`;
  } else {
    info.textContent = `${found} von ${active.length} Shops mit Preis${problems ? `, ${problems} mit Problem` : ""}`;
  }
  foot.append(info);
  if (best && w.results[best.shop].url) {
    const a = el("a", "buy", st === "hit" ? "Zum Angebot" : "Ansehen");
    a.href = w.results[best.shop].url; a.target = "_blank"; a.rel = "noopener";
    foot.append(a);
  }

  head.append(nameBox, priceBox, gapBox, foot);
  const detail = el("div", "card-detail");
  detail.id = `detail-${w.id}`;
  detail.hidden = !open;
  if (open) detail.append(renderDetail(w, columns, best));
  card.append(head, detail);

  const toggle = () => {
    if (expanded.has(w.id)) expanded.delete(w.id); else expanded.add(w.id);
    saveExpanded();
    renderBoard();
    rowCache.get(w.id)?.rows[0].focus({ preventScroll: true });
  };
  toggleBtn.addEventListener("click", toggle);
  head.addEventListener("click", (ev) => { if (!ev.target.closest("a, button")) toggle(); });
  return [toggleBtn, card];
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
  // günstigste zuerst, dann ohne Preis, Probleme am Ende
  const rank = (shop) => { const c = cellState(w, shop); return c.price != null ? c.price : c.cls === "warn" ? 1e12 : 1e11; };
  for (const shop of columns.filter((s) => isActive(w, s)).sort((a, b) => rank(a) - rank(b))) {
    const r = (w.results || {})[shop];
    const c = cellState(w, shop);
    const li = document.createElement("li");
    li.className = c.cls;
    if (best && c.price != null && c.price > best.price) li.classList.add((c.price - best.price) / best.price > 0.1 ? "dear" : "mid");
    if (best && c.price === best.price) li.classList.add("cheapest");
    const nameEl = document.createElement("span");
    nameEl.className = "s-name";
    if (r && r.url) {
      const a = Object.assign(document.createElement("a"), { href: r.url, target: "_blank", rel: "noopener", textContent: SHOP_LABELS[shop] });
      nameEl.append(a);
    } else nameEl.textContent = SHOP_LABELS[shop];
    const price = Object.assign(document.createElement("span"), { className: "s-price", textContent: c.price != null ? euro(c.price) : "" });
    if (best && c.price != null && c.price > best.price) price.append(el("small", "s-markup", `+${pct((c.price - best.price) / best.price * 100)} %`));
    else if (best && c.price === best.price) price.append(el("small", "s-markup best", "am günstigsten"));
    const text = document.createElement("span");
    text.className = "s-text";
    let msg;
    if (c.cls === "run") msg = `Prüfung läuft, ${c.sub}`;
    else if (c.cls === "wait") msg = "Wartet auf die Prüfung";
    else if (!r) msg = "Noch nicht geprüft";
    else msg = r.error || r.detail || "";
    if (r && r.checked_at && c.cls !== "run") msg += ` (geprüft ${when(r.checked_at)})`;
    if (r && r.blocked && !r.error) msg += `. Letzte Prüfung gesperrt (${r.blocked}), Preis vom letzten gültigen Stand`;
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
