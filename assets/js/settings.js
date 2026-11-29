// Deal-Alarm Oberfläche – Modul „settings“
import { $, api, fillForm, readForm } from "./core.js";
import { SOURCES, load, state } from "./main.js";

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

// „Quelle ganz aus“: ein Schalter je Quelle; nicht angehakt = für alle Geräte aus
function buildSourceToggles() {
  const off = new Set(state.settings.disabled_sources || []);
  $("#source-toggles").replaceChildren(...SOURCES.map((s) => {
    const label = Object.assign(document.createElement("label"), { className: "inline" });
    const box = Object.assign(document.createElement("input"), { type: "checkbox", checked: !off.has(s.id) });
    box.dataset.sourceToggle = s.id;
    label.append(box, ` ${s.label}`);
    return label;
  }));
}
export function readSettings() {
  const disabled = [...document.querySelectorAll("[data-source-toggle]")].filter((b) => !b.checked).map((b) => b.dataset.sourceToggle);
  return { ...readForm(settingsForm), disabled_sources: disabled };
}

$("#btn-settings").addEventListener("click", () => openSettings());
export function openSettings() {
  settingsForm.reset();
  fillForm(settingsForm, state.settings);
  buildSourceToggles();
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
export let previewTimer = null;
for (const name of ["euronics_stores", "euronics_use_directory", "euronics_rate_per_min", "plz"]) {
  settingsForm.elements[name].addEventListener("input", () => { clearTimeout(previewTimer); previewTimer = setTimeout(previewStores, 400); });
}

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
