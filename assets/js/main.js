// Deal-Alarm Oberfläche – Modul „main“
import { $, api } from "./core.js";
import { render } from "./board.js";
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
  if (state.build) {
    const b = state.build;
    $("#brand-version").textContent = `${b.version} (${b.commit})`;
    $("#brand-version").title = `Programmstand ${b.version}, Commit ${b.commit}${b.built ? `, gebaut ${b.built}` : ""}`;
  }
  render();
  clearTimeout(pollTimer);
  pollTimer = setTimeout(load, state.scheduler.running ? 3000 : 30000);
}

// ---------- Allgemein ----------
document.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => b.closest("dialog").close()));
$("#btn-add").addEventListener("click", () => openWatchDialog(null));
$("#btn-check-all").addEventListener("click", async () => {
  try { await api("POST", "/api/check"); await load(); } catch (e) { alert(e.message); }
});

load().catch((e) => { $("#status").textContent = `Fehler: ${e.message}`; });
