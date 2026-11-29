// Frischer Datenordner mit den Testgeräten für jeden Lauf (automatische Prüfung aus)
const fs = require("fs");
const path = require("path");
const dir = path.join(__dirname, ".data");
fs.rmSync(dir, { recursive: true, force: true });
fs.mkdirSync(dir, { recursive: true });
fs.copyFileSync(path.join(__dirname, "fixtures", "state.json"), path.join(dir, "state.json"));
