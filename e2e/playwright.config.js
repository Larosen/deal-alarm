// Startet das gebaute Programm (cargo build) mit Testdaten und prüft die Oberfläche im Browser.
const { defineConfig, devices } = require("@playwright/test");
const path = require("path");

const PORT = 8091;
const binary = process.env.DEAL_ALARM_BIN || path.join(__dirname, "..", "target", "debug", "deal-alarm");

module.exports = defineConfig({
  testDir: "tests",
  timeout: 30_000,
  workers: 1, // ein gemeinsamer Server mit Zustand
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${PORT}`, trace: "off", locale: "de-DE",
    // Optional eigener Chromium (z. B. vorinstalliert in einer anderen Version): PW_CHROMIUM=/pfad/zu/chrome
    ...(process.env.PW_CHROMIUM ? { launchOptions: { executablePath: process.env.PW_CHROMIUM } } : {}),
  },
  projects: [
    { name: "desktop", use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 900 } }, testIgnore: /handy\.spec\.js/ },
    { name: "handy", use: { ...devices["Pixel 7"] }, testMatch: /handy\.spec\.js/ },
  ],
  webServer: {
    command: `node prepare-data.js && "${binary}"`,
    url: `http://127.0.0.1:${PORT}/healthz`,
    env: { DATA_DIR: path.join(__dirname, ".data"), PORT: String(PORT), HOST: "127.0.0.1" },
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
