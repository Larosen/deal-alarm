// Frischer Datenordner mit den Testgeräten für jeden Lauf (automatische Prüfung aus).
// Zeitangaben wie "@-3h" in den Testdaten werden relativ zu jetzt eingesetzt, damit „veraltet“ stabil bleibt.
const fs = require("fs");
const path = require("path");
const dir = path.join(__dirname, ".data");
fs.rmSync(dir, { recursive: true, force: true });
fs.mkdirSync(dir, { recursive: true });
const raw = fs.readFileSync(path.join(__dirname, "fixtures", "state.json"), "utf8");
const now = Date.now();
const data = raw.replace(/"@-(\d+)h"/g, (_, h) => JSON.stringify(new Date(now - Number(h) * 3600e3).toISOString()));
fs.writeFileSync(path.join(dir, "state.json"), data);
