// Deal-Alarm Oberfläche – Modul „main“
import { $, api } from "./core.js";
import { expanded, render, rowCache, saveExpanded } from "./board.js";
import { buildSourceFields, openWatchDialog } from "./watch.js";
// Module mit eigenen Knöpfen im Kopf: werden für ihre Ereignis-Anbindung geladen
import "./settings.js";
import "./log.js";

export let SOURCES = [];           // aus /api/sources: Quellen mit ihren Optionen
export const SHOP_LABELS = {};
export let state = null;
export let pollTimer = null;

export async function load() {
  if (!SOURCES.length) {
    SOURCES = await api("GET", "/api/sources");
    for (const s of SOURCES) SHOP_LABELS[s.id] = s.label;
    $("#brand-sources").textContent = `Geprüft bei ${SOURCES.map((s) => s.label).join(", ")}`;
    buildSourceFields();
  }
  state = await api("GET", "/api/state");
  // Gespeicherter Stand aus dem Service Worker (Server gerade nicht erreichbar, z. B. unterwegs)
  document.body.classList.toggle("offline", !!state.offline);
  if (state.build) {
    const b = state.build;
    $("#brand-version").textContent = `${b.version} (${b.commit})`;
    $("#brand-version").title = `Programmstand ${b.version}, Commit ${b.commit}${b.built ? `, gebaut ${b.built}` : ""}`;
  }
  render();
  if (state.offline) $("#status").textContent = "Offline – zeige den zuletzt geladenen Stand, Preise können veraltet sein";
  if (location.hash.startsWith("#geraet=")) openFromLink(decodeURIComponent(location.hash.slice(8)));
  clearTimeout(pollTimer);
  // Fehler beim Nachladen (z. B. Neustart des Servers) dürfen das Aktualisieren nicht beenden
  pollTimer = setTimeout(() => load().catch(showLoadError), state.offline ? 15000 : state.scheduler.running ? 3000 : 30000);
}

// Link aus dem Alarm (…/#geraet=<id>): Gerät aufklappen und hinscrollen, danach den Anker entfernen
function openFromLink(id) {
  history.replaceState(null, "", location.pathname + location.search);
  if (!state.watches.some((w) => w.id === id)) return;
  if (!expanded.has(id)) { expanded.add(id); saveExpanded(); render(); }
  const row = rowCache.get(id)?.rows[0];
  if (row) { row.scrollIntoView({ block: "center" }); row.focus({ preventScroll: true }); }
}
window.addEventListener("hashchange", () => { if (location.hash.startsWith("#geraet=")) openFromLink(decodeURIComponent(location.hash.slice(8))); });

// ---------- Allgemein ----------
document.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => b.closest("dialog").close()));
$("#btn-add").addEventListener("click", () => openWatchDialog(null));
$("#btn-check-all").addEventListener("click", async () => {
  try { await api("POST", "/api/check"); await load(); } catch (e) { alert(e.message); }
});

// Bedienleiste unten (Handy): löst die Knöpfe im Kopf aus
document.querySelectorAll("[data-tab]").forEach((b) => b.addEventListener("click", () => $(`#${b.dataset.tab}`).click()));

// iOS hält Timer im Hintergrund an: beim Zurückkehren in die App sofort aktualisieren
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") load().catch(showLoadError);
});
window.addEventListener("pageshow", (e) => { if (e.persisted) load().catch(showLoadError); });

function showLoadError(e) {
  $("#status").textContent = navigator.onLine === false ? "Offline – keine Verbindung zum Deal-Alarm" : `Fehler: ${e.message}`;
  clearTimeout(pollTimer);
  pollTimer = setTimeout(() => load().catch(showLoadError), 15000);
}

// Herunterziehen zum Aktualisieren (in der App vom Home-Bildschirm gibt es das von Safari nicht)
(() => {
  const pull = $("#pull");
  const THRESHOLD = 70;
  let startY = null, dist = 0, busy = false;
  const label = (t) => { pull.firstElementChild.textContent = t; };
  const reset = () => { startY = null; dist = 0; pull.style.height = "0px"; pull.classList.remove("ready"); label("Zum Aktualisieren ziehen"); };
  window.addEventListener("touchstart", (e) => {
    startY = null;
    dist = 0;
    if (busy || window.scrollY > 0 || document.querySelector("dialog[open]") || e.touches.length !== 1) return;
    startY = e.touches[0].clientY;
  }, { passive: true });
  window.addEventListener("touchmove", (e) => {
    if (startY == null) return;
    if (window.scrollY > 0) { reset(); return; }
    dist = Math.max(0, e.touches[0].clientY - startY);
    pull.style.height = `${Math.min(90, dist * 0.5)}px`;
    pull.classList.toggle("ready", dist >= THRESHOLD);
    label(dist >= THRESHOLD ? "Loslassen zum Aktualisieren" : "Zum Aktualisieren ziehen");
  }, { passive: true });
  window.addEventListener("touchend", () => {
    if (startY == null) return;
    const go = dist >= THRESHOLD;
    startY = null;
    dist = 0;
    if (!go) { reset(); return; }
    busy = true;
    label("Aktualisiere …");
    load().catch(showLoadError).finally(() => { busy = false; reset(); });
  });
  // iOS bricht Gesten ab (Systemgeste, Anruf): Anzeige zurücksetzen
  window.addEventListener("touchcancel", () => { if (!busy) reset(); });
})();

// App-Modus: Service Worker für den Offline-Stand (nur über HTTPS bzw. localhost möglich)
if ("serviceWorker" in navigator && window.isSecureContext) {
  navigator.serviceWorker.register("/sw.js").catch(() => { /* ohne Offline-Stand */ });
}

load().catch(showLoadError);
