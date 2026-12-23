// Deal-Alarm Oberfläche – Modul „watch“
import { $, api, euro, fillForm, readForm } from "./core.js";
import { SHOP_LABELS, SOURCES, load, state } from "./main.js";
import { VOLATILE, pct, sourceOff } from "./board.js";
import { openSettings } from "./settings.js";

// ---------- Gerät-Dialog ----------
export const watchDialog = $("#watch-dialog");
export const watchForm = $("#watch-form");
export const WATCH_DEFAULTS = { id: "", name: "", target_price: "", enabled: true, ean: "" };

// Pro Quelle eine aufklappbare Zeile: Haken „prüfen“, Name, Kurzstatus; aufgeklappt Produkt-Angabe und Optionen
export function buildSourceFields() {
  const host = $("#source-fields");
  host.replaceChildren();
  for (const src of SOURCES) {
    // Zeile: Haken (prüfen ja/nein) neben einer aufklappbaren Zeile mit Name und Kurzstatus – der Haken liegt
    // bewusst nicht in der Aufklapp-Zeile (keine Bedienelemente ineinander)
    const set = Object.assign(document.createElement("div"), { className: "src-row" });
    set.dataset.source = src.id;
    const box = Object.assign(document.createElement("input"), { type: "checkbox", className: "src-check" });
    box.setAttribute("aria-label", `${src.label} prüfen`);
    box.dataset.field = "enabled";
    const more = Object.assign(document.createElement("details"), { className: "src" });
    const summary = document.createElement("summary");
    summary.append(Object.assign(document.createElement("span"), { className: "src-name", textContent: src.label }),
      Object.assign(document.createElement("span"), { className: "src-status" }));
    more.append(summary);
    set.append(box, more);
    const body = Object.assign(document.createElement("div"), { className: "src-body" });
    const q = document.createElement("label");
    q.append(src.query_label + " ");
    const input = Object.assign(document.createElement("input"), { placeholder: src.query_placeholder });
    input.dataset.field = "query";
    q.append(input);
    body.append(q);
    more.append(body);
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
      } else if (opt.kind === "text") {
        el = Object.assign(document.createElement("input"), { autocomplete: "off" });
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
      body.append(label);
    }
    host.append(set);
  }
}

// Kurzstatus je Shop in der zugeklappten Zeile: was geprüft wird und was zuletzt herauskam
let editing = null;
const shorten = (q) => {
  try { const u = new URL(q); return `Link: ${u.hostname.replace(/^www\./, "")}${u.pathname.length > 1 ? "/…" : ""}`; } catch { return `„${q.length > 28 ? q.slice(0, 27) + "…" : q}“`; }
};
export function updateSourceSummaries() {
  const ean = String(watchForm.elements.ean.value || "").trim();
  let active = 0;
  for (const src of SOURCES) {
    const set = $(`#source-fields [data-source="${src.id}"]`);
    if (!set) continue;
    const on = $('[data-field="enabled"]', set).checked;
    const query = $('[data-field="query"]', set).value.trim();
    const changed = src.options.filter((opt) => {
      const el = $(`[data-option="${opt.key}"]`, set);
      return opt.kind === "bool" ? el.checked !== !!opt.default : String(el.value) !== String(opt.default);
    }).length;
    const parts = [];
    if (sourceOff(src.id)) parts.push("in den Einstellungen ganz aus");
    else if (!on) parts.push("wird nicht geprüft");
    else {
      active++;
      const fam = $("#family-on").checked ? $("#family").value.trim().toUpperCase() : "";
      parts.push((query ? shorten(query) : ean ? "sucht über die EAN" : "sucht über den Namen") + (fam && !query ? ` und alle ${fam}-Varianten` : ""));
      if (changed) parts.push(changed === 1 ? "1 Option geändert" : `${changed} Optionen geändert`);
      const r = editing && editing.results && editing.results[src.id];
      if (r && r.price != null && !r.error) parts.push(`zuletzt ${euro(r.price)}`);
      else if (r && r.error) parts.push("zuletzt Problem");
    }
    set.classList.toggle("off", !on || sourceOff(src.id));
    $(".src-status", set).textContent = parts.join(" · ");
  }
  $("#source-count").textContent = `${active} von ${SOURCES.length} aktiv`;
}

// Ohne PLZ sind Entfernungsfilter wirkungslos: ausgrauen und erklären (Testbericht B-18)
export function updatePlzHints() {
  const noPlz = !String((state && state.settings && state.settings.plz) || "").trim();
  for (const el of document.querySelectorAll("[data-needs-plz]")) {
    el.disabled = noPlz;
    const hint = $(".plz-hint", el.closest("label"));
    if (hint) hint.classList.toggle("hidden", !noPlz);
  }
}

export function fillSourceFields(w) {
  for (const src of SOURCES) {
    const set = $(`#source-fields [data-source="${src.id}"]`);
    const cfg = (w && w.sources && w.sources[src.id]) || null;
    // Neue Geräte: Standard der Quelle; vorhandene ohne Eintrag: aus
    $('[data-field="enabled"]', set).checked = cfg ? !!cfg.enabled : (w ? false : src.default_enabled);
    $('[data-field="query"]', set).value = cfg ? cfg.query || "" : "";
    for (const opt of src.options) {
      const el = $(`[data-option="${opt.key}"]`, set);
      const value = cfg && cfg.options && opt.key in cfg.options ? cfg.options[opt.key] : opt.default;
      if (opt.kind === "bool") el.checked = !!value; else el.value = value;
    }
    $("details", set).open = false;
  }
  editing = w;
  updateSourceSummaries();
}

// Im Anlege-Dialog per „übernehmen“ bestätigte Händler-Varianten: {Quelle: URL}
export let confirmedVariants = {};

export function readSourceFields() {
  const out = {};
  for (const src of SOURCES) {
    const set = $(`#source-fields [data-source="${src.id}"]`);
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

export function openWatchDialog(w) {
  watchForm.reset();
  const values = { ...WATCH_DEFAULTS, ...(w || {}) };
  if (w) values.target_price = Number(w.target_price).toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  fillForm(watchForm, values);
  $("#family-on").checked = !!(w && w.family);
  updateFamilyUi();
  fillSourceFields(w);
  setReference(bestResultPrice(w), historyLow(w));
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
  if (!$("#family-on").checked) values.family = "";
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
export let referencePrice = null; // { price, shop }
export const parsePrice = (text) => {
  let t = String(text || "").replace(/[€\s]/g, "");
  if (!t) return NaN;
  if (t.includes(",")) t = t.replace(/\./g, "").replace(",", ".");
  else if ((t.match(/\./g) || []).length > 1 || /\.\d{3}$/.test(t)) t = t.replace(/\./g, "");
  return Number(t);
};
export const roundTarget = (v) => v >= 100 ? Math.round(v) : Math.round(v * 10) / 10;

export function bestResultPrice(w) {
  let best = null;
  for (const [shop, r] of Object.entries((w && w.results) || {})) {
    if (VOLATILE.includes(shop)) continue; // eBay zählt nicht für Bestpreis und Wunschpreis-Regler
    if (r && r.available && r.price != null && !r.error && (!best || r.price < best.price)) best = { price: r.price, shop: SHOP_LABELS[shop] || shop };
  }
  return best;
}

// Tiefstpreis der letzten 3 Monate steht im idealo-Detailtext („… · Tiefstpreis 3 Monate 1.699,00 €“)
export function historyLow(w) {
  const r = w && w.results && w.results.idealo;
  const m = r && /Tiefstpreis 3 Monate ([\d.]+,\d{2})/.exec(r.detail || "");
  return m ? parsePrice(m[1]) : null;
}
let lowPrice = null;

export function setReference(ref, low = null) {
  referencePrice = ref && ref.price > 0 ? ref : null;
  lowPrice = low > 0 ? low : null;
  drawRail();
  updateTargetUi("price");
}

// ---------- Preisschiene ----------
const RANGE_MAX = 40; // Prozent Rabatt am linken Ende (mehr kommt bei Neuware praktisch nicht vor)
const railX = (pct) => `${100 - (pct / RANGE_MAX) * 100}%`; // 0 % = rechts, 60 % = links
const euroShort = (v) => v.toLocaleString("de-DE", { maximumFractionDigits: v >= 100 ? 0 : 2 }) + " €";

// Zonen: was ein Wunschpreis bedeutet. Mit Verlauf: bis zum Tiefstpreis „schon gesehen“, darunter „noch nie so günstig“.
// Ohne Verlauf eine Faustregel für Elektronik: bis 8 % üblich, bis 18 % bei Aktionen, darüber selten.
function zonesFor(ref) {
  if (lowPrice && lowPrice < ref) {
    const lowPct = Math.min(RANGE_MAX, (1 - lowPrice / ref) * 100);
    return [
      { from: 0, to: lowPct, cls: "seen", label: "schon gesehen" },
      { from: lowPct, to: RANGE_MAX, cls: "never", label: "nie so günstig" },
    ];
  }
  return [
    { from: 0, to: 8, cls: "seen", label: "üblich" },
    { from: 8, to: 18, cls: "promo", label: "mit Aktion" },
    { from: 18, to: RANGE_MAX, cls: "never", label: "selten" },
  ];
}

function drawRail() {
  const zonesEl = $("#ts-zones"), marks = $("#ts-marks"), chips = $("#ts-chips");
  zonesEl.replaceChildren(); marks.replaceChildren(); chips.replaceChildren();
  $("#ts-end-low").textContent = ""; $("#ts-end-ref").textContent = "";
  $("#target-slider").classList.toggle("off", !referencePrice);
  if (!referencePrice) return;
  const ref = referencePrice.price;
  for (const z of zonesFor(ref)) {
    const el = document.createElement("span");
    el.className = `ts-zone ${z.cls}`;
    el.style.left = railX(z.to);
    el.style.right = `${(z.from / RANGE_MAX) * 100}%`;
    // zu schmale Zonen ohne Beschriftung, sonst überlappen sich die Wörter
    if ((z.to - z.from) / RANGE_MAX >= 0.16) el.dataset.label = z.label;
    zonesEl.append(el);
  }
  if (lowPrice && lowPrice < ref) {
    const pct = (1 - lowPrice / ref) * 100;
    if (pct <= RANGE_MAX) {
      const m = Object.assign(document.createElement("span"), { className: "ts-mark low" });
      m.style.left = railX(pct);
      m.append(Object.assign(document.createElement("span"), { textContent: `Tief ${euroShort(lowPrice)}` }));
      marks.append(m);
    }
  }
  $("#ts-end-low").textContent = euroShort(ref * (1 - RANGE_MAX / 100));
  $("#ts-end-ref").textContent = `heute ${euroShort(ref)}`;
  const picks = [5, 10, 15, 20].map((p) => ({ pct: p, text: `−${p} %` }));
  if (lowPrice && lowPrice < ref) picks.push({ pct: (1 - lowPrice / ref) * 100, text: "Tiefstpreis", price: lowPrice });
  for (const p of picks) {
    const b = Object.assign(document.createElement("button"), { type: "button", className: "chip", textContent: p.text });
    b.addEventListener("click", () => {
      const field = watchForm.elements.target_price;
      field.value = (p.price ?? roundTarget(ref * (1 - p.pct / 100))).toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
      updateTargetUi("price");
    });
    chips.append(b);
  }
}

// Großer Preis mit kleinen Cent: „1.341“ „,00 €“
export function priceParts(v) {
  const [eur, ct] = v.toLocaleString("de-DE", { minimumFractionDigits: 2, maximumFractionDigits: 2 }).split(",");
  const frag = document.createDocumentFragment();
  frag.append(Object.assign(document.createElement("span"), { className: "eur", textContent: eur }));
  frag.append(Object.assign(document.createElement("span"), { className: "ct", textContent: `,${ct} €` }));
  return frag;
}

// source = "slider": Regler bewegt -> Preis setzen; "price": Preis getippt -> Regler nachziehen
export function updateTargetUi(source) {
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
  const readout = $("#ts-readout"), slider = $("#target-slider");
  if (!(target > 0)) {
    out.textContent = `Bester Preis zurzeit ${euro(ref)} (${referencePrice.shop})`;
    readout.replaceChildren(); slider.dataset.zone = "";
    $("#ts-fill").style.left = "100%";
    return;
  }
  const diff = ref - target, pct = diff / ref * 100;
  if (source !== "slider") range.value = Math.min(RANGE_MAX, Math.max(0, pct));
  // Füllung vom Griff bis „heute“ und Zone unter dem Griff einfärben
  $("#ts-fill").style.left = railX(Math.min(RANGE_MAX, Math.max(0, pct)));
  const zone = diff > 0 ? zonesFor(ref).find((z) => pct >= z.from && pct <= z.to) : null;
  slider.dataset.zone = zone ? zone.cls : "now";
  const big = Object.assign(document.createElement("span"), { className: "ts-price" });
  big.append(priceParts(target));
  readout.replaceChildren(big);
  const note = Object.assign(document.createElement("span"), { className: "ts-note" });
  note.textContent = diff > 0 ? `−${pct.toLocaleString("de-DE", { maximumFractionDigits: 0 })} %, ${zone ? zone.label : ""}` : "sofort erreicht";
  readout.append(note);
  range.setAttribute("aria-valuetext", `${euro(target)}, ${note.textContent}`);
  out.textContent = diff > 0
    ? `${pct.toLocaleString("de-DE", { maximumFractionDigits: 1 })} % bzw. ${euro(diff)} unter dem besten Preis (${euro(ref)}, ${referencePrice.shop})`
    : `Liegt nicht unter dem besten Preis (${euro(ref)}, ${referencePrice.shop}) – der Alarm käme sofort.`;
}
$("#target-range").addEventListener("input", () => updateTargetUi("slider"));
watchForm.elements.target_price.addEventListener("input", () => updateTargetUi("price"));

export function applyArticle(article) {
  const f = watchForm.elements;
  if (article.title) f.name.value = article.title;
  if (article.price > 0) setReference({ price: article.price, shop: "expert" }, lowPrice);
  f.ean.value = article.ean || "";
  const status = [];
  for (const src of SOURCES) {
    const set = $(`#source-fields [data-source="${src.id}"]`);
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
  updateSourceSummaries();
  locateOthers(article);
}

// Sucht das Gerät gleichzeitig in den übrigen Shops und zeigt, was gefunden wurde.
// Sichere Treffer (gleiche EAN bzw. Modellnummer) werden als feste Zuordnung eingetragen,
// ähnliche Geräte (Händler-Varianten) nur nach Bestätigung.
export let locateRun = 0;
export let locateAbort = null;
export const CONFIDENCE_TEXT = { ean: "gleiche EAN", name: "Name und Modellnummer passen" };
export async function locateOthers(article) {
  const list = $("#article-locate");
  const run = ++locateRun;
  const name = article.title || watchForm.elements.name.value;
  const skip = Object.keys(article.found || {});
  // Marktplätze (mydealz, eBay) suchen bei jeder Prüfung, eine feste Zuordnung gibt es dort nicht
  const pending = SOURCES.filter((s) => !skip.includes(s.id) && !s.marketplace);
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
    const set = $(`#source-fields [data-source="${src.id}"]`);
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
      updateSourceSummaries();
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
        updateSourceSummaries();
      });
      show("⚠ ähnliches Gerät, evtl. Händler-Variante: ", link(hit), btn);
    } else if (res.errors[src.id]) {
      show(`Suche nicht möglich (${res.errors[src.id]}) – wird bei der Prüfung erneut versucht`);
    } else {
      show("nicht gefunden – wird bei jeder Prüfung erneut gesucht");
    }
  }));
}

export async function searchArticle() {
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
      li.textContent = "Keine Treffer bei expert (auch nicht in anderer Groß-/Kleinschreibung) – Schreibweise prüfen, eine Shop-URL oder die EAN einfügen oder per Namenssuche beobachten:";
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

// Dialog zu: laufende Shop-Suchen abbrechen
watchDialog.addEventListener("close", () => { locateRun++; locateAbort?.abort(); });

// Kurzstatus aktuell halten, auch wenn Name/EAN/Shop-Angaben geändert werden
watchForm.addEventListener("input", updateSourceSummaries);
watchForm.addEventListener("change", updateSourceSummaries);
$("#sources-all").addEventListener("click", () => setAllSources(true));
$("#sources-none").addEventListener("click", () => setAllSources(false));
function setAllSources(on) {
  for (const box of document.querySelectorAll('#source-fields [data-field="enabled"]')) box.checked = on;
  updateSourceSummaries();
}

// ---------- Modellreihe („alle Varianten“) ----------
const familyInput = $("#family");
function updateFamilyUi() {
  const on = $("#family-on").checked;
  $("#family-fields").classList.toggle("hidden", !on);
  familyInput.required = on;
  const f = familyInput.value.trim().toUpperCase();
  $("#family-hint").textContent = !on ? ""
    : f ? `Zählt jede Variante, deren Modellnummer ${f} enthält – z. B. Fuß- oder Wandversion und Länderkürzel. Andere Größen und Serien zählen nicht.`
    : "Für diesen Namen gibt es keinen Vorschlag. Bitte die Modellreihe mit Größe eintragen, z. B. OLED65G6 oder GQ65S95H.";
  updateSourceSummaries();
}
async function suggestFamily() {
  const text = [watchForm.elements.name.value, ...Object.values(editing?.results || {}).map((r) => r.title || "")].join(" ");
  try {
    const res = await api("GET", `/api/family?text=${encodeURIComponent(text)}`);
    if (res.family && !familyInput.value.trim()) familyInput.value = res.family;
  } catch { /* ohne Vorschlag */ }
  updateFamilyUi();
}
$("#family-on").addEventListener("change", () => { if ($("#family-on").checked && !familyInput.value.trim()) suggestFamily(); else updateFamilyUi(); });
familyInput.addEventListener("input", updateFamilyUi);
