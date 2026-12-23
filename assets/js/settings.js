// Deal-Alarm Oberfläche – Modul „settings“
import { $, api, fillForm, readForm } from "./core.js";
import { SOURCES, load, state } from "./main.js";
import { shortError } from "./board.js";

// ---------- Einstellungen ----------
export const settingsDialog = $("#settings-dialog");
export const settingsForm = $("#settings-form");

// Welche IP der Deal-Alarm sieht – zeigt, ob die Reverse-Proxy-Einstellung (TRUSTED_PROXIES) stimmt
export async function showWhoami() {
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

// Zustand einer Quelle über alle Geräte: wann zuletzt erfolgreich, wie viele Geräte ok bzw. mit Problem
export function sourceHealth(id) {
  const results = state.watches.filter((w) => w.enabled && ((w.sources || {})[id] || {}).enabled).map((w) => (w.results || {})[id]).filter(Boolean);
  // „nicht gefunden“ oder eine Händler-Variante ist kein Problem des Shops, sondern des Geräts
  const kind = (r) => (!r.error ? "ok" : ["gesperrt", "Fehler"].includes(shortError(r.error)) ? "failed" : "missing");
  const ok = results.filter((r) => kind(r) === "ok");
  const failed = results.filter((r) => kind(r) === "failed");
  const missing = results.filter((r) => kind(r) === "missing");
  const last = ok.concat(missing).map((r) => r.checked_at).filter(Boolean).sort().pop();
  return { total: results.length, ok: ok.length, failed: failed.length, missing: missing.length, last, error: failed.map((r) => r.error).pop() || "" };
}

function healthText(h) {
  if (!h.total) return "noch nicht geprüft";
  const parts = [h.failed ? `${h.failed} von ${h.total} Geräten mit Störung` : "funktioniert"];
  if (h.missing) parts.push(`${h.missing}× nicht im Sortiment`);
  if (h.last) parts.push(`zuletzt erreicht ${new Date(h.last).toLocaleString("de-DE", { dateStyle: "short", timeStyle: "short" })}`);
  return parts.join(" · ");
}

// „Quelle ganz aus“: ein Schalter je Quelle (nicht angehakt = für alle Geräte aus), daneben ihr Zustand
function buildSourceToggles() {
  const off = new Set(state.settings.disabled_sources || []);
  $("#source-toggles").replaceChildren(...SOURCES.map((s) => {
    const row = Object.assign(document.createElement("div"), { className: "source-row" });
    const label = Object.assign(document.createElement("label"), { className: "inline" });
    const box = Object.assign(document.createElement("input"), { type: "checkbox", checked: !off.has(s.id) });
    box.dataset.sourceToggle = s.id;
    label.append(box, ` ${s.label}`);
    const h = sourceHealth(s.id);
    const info = Object.assign(document.createElement("span"), {
      className: `source-health ${h.failed ? (h.ok + h.missing ? "some" : "bad") : h.total ? "good" : ""}`,
      textContent: off.has(s.id) ? "ganz aus" : !(state.sources_ready || []).includes(s.id) ? "nicht eingerichtet" : healthText(h),
      title: h.error,
    });
    row.append(label, info);
    if (h.failed && !off.has(s.id)) {
      row.append(Object.assign(document.createElement("span"), { className: "source-error", textContent: h.error.length > 140 ? h.error.slice(0, 139) + "…" : h.error }));
    }
    return row;
  }));
}

// ---------- Web-Push direkt vom Deal-Alarm ----------
const isIos = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
const standalone = window.matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
function pushBlocker() {
  if (!window.isSecureContext) return "Push braucht HTTPS. Über die Heimnetz-Adresse (http://…) erlauben Browser das nicht – den Deal-Alarm über HTTPS öffnen, z. B. über deinen Reverse-Proxy.";
  if (isIos && !standalone) return "Auf dem iPhone geht Push nur in der App vom Home-Bildschirm: in Safari Teilen → „Zum Home-Bildschirm“, die App öffnen und hier aktivieren.";
  if (!("serviceWorker" in navigator) || !("PushManager" in window) || !("Notification" in window)) return "Dieser Browser unterstützt kein Web-Push.";
  return "";
}
function deviceLabel() {
  const ua = navigator.userAgent;
  return /iPhone/.test(ua) ? "iPhone" : /iPad/.test(ua) || isIos ? "iPad" : /Android/.test(ua) ? "Android" : /Mac/.test(ua) ? "Mac" : /Windows/.test(ua) ? "Windows-PC" : "Browser";
}
const b64ToBytes = (b64) => {
  const s = atob((b64 + "=".repeat((4 - (b64.length % 4)) % 4)).replace(/-/g, "+").replace(/_/g, "/"));
  return Uint8Array.from(s, (c) => c.charCodeAt(0));
};
async function currentSubscription() {
  if (pushBlocker()) return null;
  const reg = await navigator.serviceWorker.getRegistration();
  return reg ? reg.pushManager.getSubscription() : null;
}
// Der Browser hat eine Anmeldung, der Server kennt sie aber nicht (mehr): still neu anmelden,
// sonst stimmt die Anzeige nicht und es kommen keine Nachrichten an
async function ensureRegistered(sub) {
  try {
    const info = await api("GET", `/api/push?endpoint=${encodeURIComponent(sub.endpoint)}`);
    if (info.registered) return sub;
    const key = sub.options && sub.options.applicationServerKey ? new Uint8Array(sub.options.applicationServerKey) : null;
    const serverKey = b64ToBytes(info.public_key);
    if (key && (key.length !== serverKey.length || key.some((b, i) => b !== serverKey[i]))) {
      await sub.unsubscribe(); // mit altem Server-Schlüssel angemeldet: gilt nicht mehr
      return null;
    }
    await api("POST", "/api/push/subscribe", { ...sub.toJSON(), label: deviceLabel() });
    await load();
    return sub;
  } catch { return sub; }
}

export async function updatePushUi() {
  const blocker = pushBlocker();
  let sub = blocker ? null : await currentSubscription().catch(() => null);
  if (sub) sub = await ensureRegistered(sub);
  const devices = state.settings.push_subscriptions || [];
  const list = devices.length ? `Angemeldet: ${devices.map((d) => d.label).join(", ")}.` : "Noch kein Gerät angemeldet.";
  $("#push-status").textContent = blocker ? `${list} ${blocker}` : sub ? `${list} Dieses Gerät bekommt Push-Nachrichten.` : `${list} Ohne ntfy oder Home Assistant: Alarme kommen direkt als Mitteilung aufs Gerät.`;
  $("#btn-push-on").classList.toggle("hidden", !!blocker || !!sub);
  $("#btn-push-off").classList.toggle("hidden", !sub);
}
$("#btn-push-on").addEventListener("click", async () => {
  const out = $("#push-status");
  try {
    const permission = await Notification.requestPermission();
    if (permission !== "granted") throw new Error("Mitteilungen wurden nicht erlaubt – in den Einstellungen des Geräts für Deal-Alarm erlauben");
    const reg = await navigator.serviceWorker.register("/sw.js").then(() => navigator.serviceWorker.ready);
    const { public_key } = await api("GET", "/api/push");
    // Eine alte Anmeldung mit anderem Server-Schlüssel blockiert sonst das neue Anmelden
    const old = await reg.pushManager.getSubscription();
    if (old) await old.unsubscribe();
    const sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64ToBytes(public_key) });
    await api("POST", "/api/push/subscribe", { ...sub.toJSON(), label: deviceLabel() });
    await load();
    await updatePushUi();
  } catch (e) { out.textContent = `Push nicht aktiviert: ${e.message}`; }
});
$("#btn-push-off").addEventListener("click", async () => {
  try {
    const sub = await currentSubscription();
    if (sub) {
      await api("POST", "/api/push/unsubscribe", { endpoint: sub.endpoint });
      await sub.unsubscribe();
    }
    await load();
    await updatePushUi();
  } catch (e) { $("#push-status").textContent = `Abmelden fehlgeschlagen: ${e.message}`; }
});

// Reiter: die lange Einstellungsseite in Themen aufteilen (Fieldsets nach Überschrift)
const TABS = [
  { label: "Benachrichtigungen", legends: ["Benachrichtigungen"] },
  { label: "Prüfen", legends: ["Zeitplan"] },
  { label: "Quellen", legends: ["Quellen"] },
  { label: "Tempo & Märkte", legends: ["Abfragetempo & Filialen", "Euronics- & media@home-Märkte"] },
  { label: "System", legends: ["Zugriff", "Sicherung"] },
];
let activeTab = 0;
function buildTabs() {
  if ($("#settings-tabs")) return;
  const sets = [...settingsForm.querySelectorAll(":scope > fieldset")];
  const nav = Object.assign(document.createElement("div"), { id: "settings-tabs", className: "tabs" });
  nav.setAttribute("role", "tablist");
  TABS.forEach((t, i) => {
    const b = Object.assign(document.createElement("button"), { type: "button", textContent: t.label });
    b.setAttribute("role", "tab");
    b.dataset.tab = String(i);
    b.addEventListener("click", () => showTab(i));
    nav.append(b);
    for (const f of sets) if (t.legends.includes(f.querySelector("legend")?.textContent.trim())) f.dataset.tab = String(i);
  });
  // Unbekannte Abschnitte landen im letzten Reiter
  for (const f of sets) if (f.dataset.tab == null) f.dataset.tab = String(TABS.length - 1);
  settingsForm.querySelector("h2").after(nav);
}
function showTab(i) {
  activeTab = i;
  for (const b of document.querySelectorAll("#settings-tabs [role=tab]")) b.setAttribute("aria-selected", String(b.dataset.tab === String(i)));
  for (const f of settingsForm.querySelectorAll(":scope > fieldset")) f.hidden = f.dataset.tab !== String(i);
}
export function readSettings() {
  const disabled = [...document.querySelectorAll("[data-source-toggle]")].filter((b) => !b.checked).map((b) => b.dataset.sourceToggle);
  return { ...readForm(settingsForm), disabled_sources: disabled };
}

// Sicherung einspielen: ersetzt alle Geräte und Einstellungen (nach Rückfrage)
$("#restore-file").addEventListener("change", async (ev) => {
  const file = ev.target.files[0];
  ev.target.value = "";
  if (!file) return;
  const out = $("#restore-result");
  if (!confirm(`„${file.name}“ einspielen? Alle aktuellen Geräte und Einstellungen werden dadurch ersetzt.`)) return;
  try {
    const res = await fetch("/api/backup", { method: "POST", headers: { "Content-Type": "application/json" }, body: await file.text() });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
    out.textContent = `Eingespielt ✔ – ${data.watches} Geräte.`;
    await load();
    fillForm(settingsForm, state.settings);
    buildSourceToggles();
  } catch (e) { out.textContent = `Nicht eingespielt: ${e.message}`; }
});

$("#btn-settings").addEventListener("click", () => openSettings());
export function openSettings() {
  settingsForm.reset();
  fillForm(settingsForm, state.settings);
  buildTabs();
  showTab(activeTab);
  buildSourceToggles();
  updatePushUi();
  $("#limiter-info").textContent = Object.entries(state.limiters || {})
    .map(([n, l]) => `${n}: aktuell ${l.rate_per_min}/min, ${l.requests} Anfragen, ${l.throttled}× gedrosselt${l.paused ? " (Pause)" : ""}`)
    .join(" · ");
  $("#settings-error").textContent = "";
  previewStores();
  checkSchedule();
  showWhoami();
  $("#test-result").textContent = "";
  settingsDialog.showModal();
}

settingsForm.addEventListener("submit", async (ev) => {
  ev.preventDefault();
  try {
    await api("PUT", "/api/settings", readSettings());
    settingsDialog.close();
    await load();
  } catch (e) { $("#settings-error").textContent = e.message; }
});

export async function previewStores() {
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
// Zeitplan prüfen: Intervall länger als Preisgültigkeit, Schnellprüfung ungewollt aus (Prüfbericht B2)
export async function checkSchedule() {
  const box = $("#schedule-warnings");
  try {
    const f = settingsForm.elements;
    const res = await api("POST", "/api/settings/check", { settings: Object.fromEntries(
      ["interval_minutes", "jitter_minutes", "price_max_age_hours", "full_scan_hours"].map((k) => [k, f[k].value])) });
    box.replaceChildren(...res.warnings.map((w) => Object.assign(document.createElement("p"), { textContent: w })));
    box.hidden = res.warnings.length === 0;
  } catch { box.hidden = true; }
}
let scheduleTimer = null;
for (const name of ["interval_minutes", "jitter_minutes", "price_max_age_hours", "full_scan_hours"]) {
  settingsForm.elements[name].addEventListener("input", () => { clearTimeout(scheduleTimer); scheduleTimer = setTimeout(checkSchedule, 400); });
}
export let previewTimer = null;
for (const name of ["euronics_stores", "euronics_use_directory", "euronics_rate_per_min", "plz"]) {
  settingsForm.elements[name].addEventListener("input", () => { clearTimeout(previewTimer); previewTimer = setTimeout(previewStores, 400); });
}

$("#btn-test-ebay").addEventListener("click", async () => {
  const out = $("#ebay-result");
  out.className = "muted";
  out.textContent = "Speichere & teste …";
  try {
    await api("PUT", "/api/settings", readSettings());
    const res = await api("POST", "/api/sources/ebay/test");
    out.className = `test-line ${res.ok ? "ok" : "fail"}`;
    out.textContent = res.ok ? `${res.info} ✔` : res.info;
    const off = state.watches.filter((w) => !((w.sources || {}).ebay || {}).enabled).length;
    $("#btn-enable-ebay").classList.toggle("hidden", !res.ok || !off);
    if (res.ok && off) $("#btn-enable-ebay").textContent = `Bei allen Geräten einschalten (${off})`;
    await load();
  } catch (e) { out.className = "test-line fail"; out.textContent = `Fehler: ${e.message}`; }
});
$("#btn-enable-ebay").addEventListener("click", async () => {
  const out = $("#ebay-result");
  try {
    const res = await api("POST", "/api/sources/ebay/enable");
    out.className = "test-line ok";
    out.textContent = `eBay bei ${res.changed} Geräten eingeschaltet – die erste Abfrage läuft.`;
    $("#btn-enable-ebay").classList.add("hidden");
    await load();
  } catch (e) { out.className = "test-line fail"; out.textContent = `Fehler: ${e.message}`; }
});

$("#btn-test-notify").addEventListener("click", async () => {
  const out = $("#test-result");
  out.textContent = "Speichere & sende …";
  try {
    await api("PUT", "/api/settings", readSettings());
    const res = await api("POST", "/api/test-notify");
    // Ergebnis je Weg, damit ein kaputter Weg nicht hinter einem funktionierenden verschwindet
    out.replaceChildren(...res.channels.map((c) => Object.assign(document.createElement("span"), {
      className: `test-line ${c.ok ? "ok" : "fail"}`,
      textContent: `${c.channel}: ${c.ok ? `angenommen ✔ (${c.info})` : `fehlgeschlagen – ${c.info}`}`,
    })));
  } catch (e) { out.textContent = `Fehler: ${e.message}`; }
});
