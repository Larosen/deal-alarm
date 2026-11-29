// Deal-Alarm Oberfläche – Modul „log“
import { $, api } from "./core.js";

// ---------- Protokoll ----------
export const logDialog = $("#log-dialog");
export let logAfter = 0, logTimer = null;

$("#log-warn-only").addEventListener("change", (ev) => {
  for (const row of $("#log-lines").children) row.hidden = ev.target.checked && row.classList.contains("info");
});

export async function loadLogs() {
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
