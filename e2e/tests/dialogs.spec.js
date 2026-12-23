// Dialoge: Gerät anlegen/bearbeiten mit Rabatt-Regler, Einstellungen, Protokoll
const { test, expect } = require("@playwright/test");

test("Bearbeiten: Regler stellt den Wunschpreis als Rabatt ein", async ({ page }) => {
  await page.goto("/");
  await page.locator(".card-head", { hasText: "LG OLED65G68LW" }).click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
  const dialog = page.locator("#watch-dialog");
  await expect(dialog).toBeVisible();
  const price = dialog.locator("input[name=target_price]");
  await expect(price).toHaveValue("1.200,00");
  // bester Preis ist Euronics 1.677 €
  await expect(dialog.locator("#target-discount")).toContainText("1.677,00 €, Euronics");
  await dialog.locator("#target-range").fill("20");
  await expect(price).toHaveValue("1.342,00");
  await expect(dialog.locator("#target-discount")).toContainText("20 % bzw. 335,00 €");
  await price.fill("1.500,50");
  await expect(dialog.locator("#target-discount")).toContainText("176,50 €");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator(".card-head", { hasText: "LG OLED65G68LW" }).locator(".c-wish-price")).toHaveText("1.500,50 €");
});

test("Anlegen: ohne Preis ist der Regler gesperrt, ungültiger Preis wird erklärt", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Gerät hinzufügen" }).click();
  const dialog = page.locator("#watch-dialog");
  await expect(dialog.locator("#target-range")).toBeDisabled();
  await dialog.locator("input[name=name]").fill("E2E Testgerät XY1234");
  await dialog.locator("input[name=target_price]").fill("abc");
  // Shops abwählen, damit der Test keine echten Shops abfragt
  for (const box of await dialog.locator('#source-fields [data-field="enabled"]').all()) await box.uncheck();
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog.locator("#watch-error")).toHaveText(/gültigen Wunschpreis/);
  await dialog.locator("input[name=target_price]").fill("99,90");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator(".card-head", { hasText: "E2E Testgerät XY1234" })).toBeVisible();
});

test("Einstellungen lehnen ein zu kurzes Intervall ab", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "Prüfen" }).click();
  await dialog.locator("input[name=interval_minutes]").fill("5");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog.locator("#settings-error")).toContainText("mindestens 15 Minuten");
});

test("Protokoll öffnet sich und lässt sich auf Warnungen filtern", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Protokoll" }).click();
  const dialog = page.locator("#log-dialog");
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Nur Warnungen und Fehler").check();
  for (const row of await dialog.locator(".log-line.info").all()) await expect(row).toBeHidden();
});

test("Einstellungen: Adresse der Oberfläche wird gespeichert", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.locator("input[name=public_url]").fill("https://deals.example.org/");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await expect(dialog.locator("input[name=public_url]")).toHaveValue("https://deals.example.org");
});

test("Gerätedialog: Shops als kompakte Zeilen mit Kurzstatus", async ({ page }) => {
  await page.goto("/");
  await page.locator(".card-head", { hasText: "GQ65S95HFTXZG" }).click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
  const dialog = page.locator("#watch-dialog");
  const euronics = dialog.locator('.src-row[data-source="euronics"]');
  await expect(euronics.locator("details")).not.toHaveAttribute("open", "");
  await expect(euronics.locator(".src-status")).toContainText("zuletzt 1.679,00 €");
  // Haken setzen klappt die Zeile nicht auf, ändert aber den Status
  await euronics.getByRole("checkbox").uncheck();
  await expect(euronics.locator("details")).not.toHaveAttribute("open", "");
  await expect(euronics.locator(".src-status")).toHaveText("wird nicht geprüft");
  await euronics.getByRole("checkbox").check();
  // Aufklappen zeigt die Produkt-Angabe; eigener Link erscheint im Status
  await euronics.locator("summary").click({ position: { x: 300, y: 10 } });
  await expect(euronics.locator("details")).toHaveAttribute("open", "");
  await euronics.locator('[data-field="query"]').fill("https://www.euronics.de/tv/samsung-gq65s95h-123");
  await expect(euronics.locator(".src-status")).toContainText("Link: euronics.de/…");
  await dialog.getByRole("button", { name: "keine" }).click();
  await expect(dialog.locator("#source-count")).toHaveText(/^0 von \d+ aktiv$/);
  await dialog.getByRole("button", { name: "alle" }).click();
  await expect(dialog.locator("#source-count")).toHaveText(/^(\d+) von \1 aktiv$/);
});

test("Einstellungen: Home Assistant als zweiter Benachrichtigungsweg, Token bleibt verdeckt", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.locator("input[name=ha_url]").fill("http://192.168.1.10:8123/");
  await dialog.locator("input[name=ha_service]").fill("notify.mobile_app_iphone");
  await dialog.locator("input[name=ha_token]").fill("ha-geheim-123");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await expect(dialog.locator("input[name=ha_url]")).toHaveValue("http://192.168.1.10:8123");
  await expect(dialog.locator("input[name=ha_token]")).toHaveValue("••••");
  expect(await page.content()).not.toContain("ha-geheim-123");
});

test("Weitere Benachrichtigungswege: Telegram und Webhook speichern, Token bleibt verborgen, Test zeigt jeden Weg", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.locator("#ch-telegram summary").click();
  await dialog.locator("input[name=telegram_token]").fill("123456:geheimer-bot-token");
  await dialog.locator("input[name=telegram_chat_id]").fill("4242");
  await dialog.locator("#ch-webhook summary").click();
  await dialog.locator("input[name=webhook_url]").fill("http://127.0.0.1:9/hook");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await expect(dialog.locator("input[name=telegram_token]")).toHaveValue("••••");
  await expect(dialog.locator("input[name=telegram_chat_id]")).toHaveValue("4242");
  expect(await page.content()).not.toContain("geheimer-bot-token");
  await dialog.getByRole("button", { name: "Testnachricht senden" }).click();
  await expect(dialog.locator(".test-line").filter({ hasText: "Webhook" })).toHaveClass(/fail/, { timeout: 30000 });
  await expect(dialog.locator(".test-line").filter({ hasText: "Telegram" })).toHaveCount(1, { timeout: 30000 });
  // zurücksetzen
  await dialog.locator("input[name=telegram_token]").fill("");
  await dialog.locator("input[name=telegram_chat_id]").fill("");
  await dialog.locator("input[name=webhook_url]").fill("");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
});

test("Alle Varianten: Modellreihe wird vorgeschlagen, gespeichert und geprüft", async ({ page }) => {
  await page.goto("/");
  const row = page.locator(".card-head", { hasText: "LG OLED65G68LW" });
  await row.click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
  const dialog = page.locator("#watch-dialog");
  await expect(dialog.locator("#family-fields")).toBeHidden();
  await dialog.getByLabel(/Alle Varianten derselben Modellreihe/).check();
  await expect(dialog.locator("#family")).toHaveValue("OLED65G6");
  await expect(dialog.locator("#family-hint")).toContainText("OLED65G6");
  await expect(dialog.locator('.src-row[data-source="expert"] .src-status')).toContainText("alle OLED65G6-Varianten");
  // zu kurze Reihe wird abgelehnt
  await dialog.locator("#family").fill("G6");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog.locator("#watch-error")).toContainText("zu kurz");
  await dialog.locator("#family").fill("oled65g6");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await expect(row.locator(".c-family")).toHaveText(" alle Varianten OLED65G6");
  // Ausschalten entfernt die Reihe wieder
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
  await expect(dialog.getByLabel(/Alle Varianten derselben Modellreihe/)).toBeChecked();
  await dialog.getByLabel(/Alle Varianten derselben Modellreihe/).uncheck();
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(row.locator(".c-family")).toHaveCount(0);
});

test("Testnachricht zeigt das Ergebnis je Benachrichtigungsweg", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.locator("input[name=ha_url]").fill("http://127.0.0.1:9");
  await dialog.locator("input[name=ha_service]").fill("notify.mobile_app_test");
  await dialog.locator("input[name=ha_token]").fill("x");
  await dialog.getByRole("button", { name: "Testnachricht senden" }).click();
  await expect(dialog.locator(".test-line")).toHaveCount(2, { timeout: 30000 });
  await expect(dialog.locator(".test-line.fail").filter({ hasText: "ntfy" })).toHaveCount(1);
  await expect(dialog.locator(".test-line.fail").filter({ hasText: "Home Assistant" })).toContainText("Verbindung abgelehnt");
  // zurücksetzen
  await dialog.locator("input[name=ha_url]").fill("");
  await dialog.getByRole("button", { name: "Speichern" }).click();
});

test("Quelle ganz aus: idealo verschwindet aus Tabelle und zählt nicht mehr", async ({ page }) => {
  await page.goto("/");
  const lg = page.locator(".card-head", { hasText: "LG OLED65G68LW" });
  await expect(lg.locator(".c-cover")).toContainText("von 7 Shops");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "Quellen" }).click();
  // Zustand je Quelle steht neben dem Schalter
  await expect(dialog.locator(".source-row", { hasText: "expert" }).locator(".source-health")).toContainText("funktioniert");
  await expect(dialog.locator(".source-row", { hasText: "idealo" }).locator(".source-error")).toContainText("HTTP 403");
  await dialog.locator('#source-toggles [data-source-toggle="idealo"]').uncheck();
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await expect(lg.locator(".c-cover")).toContainText("von 6 Shops");
  // im Gerätedialog als „ganz aus“ gekennzeichnet
  await page.locator(".card-head", { hasText: "LG OLED65G68LW" }).click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
  await expect(page.locator('.src-row[data-source="idealo"] .src-status')).toHaveText("in den Einstellungen ganz aus");
  await page.locator("#watch-dialog").getByRole("button", { name: "Abbrechen" }).click();
  // wieder einschalten
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await dialog.locator('#source-toggles [data-source-toggle="idealo"]').check();
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(lg.locator(".c-cover")).toContainText("von 7 Shops");
});

test("Einstellungen: Schnellprüfung und Zusatzprüfung nahe am Wunschpreis", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "Prüfen" }).click();
  await expect(dialog.locator("input[name=full_scan_hours]")).toHaveValue("12");
  await expect(dialog.locator("input[name=near_interval_minutes]")).toHaveValue("60");
  await dialog.locator("input[name=near_interval_minutes]").fill("5");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog.locator("#settings-error")).toContainText("mindestens 15 Minuten");
  await dialog.locator("input[name=near_interval_minutes]").fill("30");
  await dialog.locator("input[name=full_scan_hours]").fill("6");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await expect(dialog.locator("input[name=full_scan_hours]")).toHaveValue("6");
  await expect(dialog.locator("input[name=near_interval_minutes]")).toHaveValue("30");
});

test("Einstellungen warnen, wenn das Intervall die Schnellprüfung abschaltet", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "Prüfen" }).click();
  const box = dialog.locator("#schedule-warnings");
  await expect(box).toBeHidden();
  await dialog.locator("input[name=interval_minutes]").fill("1800");
  await expect(box).toBeVisible();
  await expect(box).toContainText("Schnellprüfung ist bei diesem Intervall aus");
  await expect(box).toContainText("gelten aber nur 24 Stunden");
  await dialog.locator("input[name=interval_minutes]").fill("480");
  await expect(box).toBeHidden();
  await dialog.getByRole("button", { name: "Abbrechen" }).click();
});

test("eBay: ohne Schlüssel nicht eingerichtet, Verbindungstest erklärt, was fehlt", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "Quellen" }).click();
  await expect(dialog.locator(".source-row", { hasText: "eBay" })).toContainText("nicht eingerichtet");
  await dialog.locator("#ebay-setup summary").click();
  await expect(dialog.locator("input[name=ebay_interval_minutes]")).toHaveValue("30");
  await expect(dialog.locator("input[name=ebay_client_secret]")).toHaveAttribute("type", "password");
  await dialog.getByRole("button", { name: "Verbindung testen" }).click();
  await expect(dialog.locator("#ebay-result")).toHaveText("App-ID und Cert-ID eintragen und speichern");
  await expect(dialog.getByRole("button", { name: /Bei allen Geräten einschalten/ })).toBeHidden();
  await dialog.getByRole("button", { name: "Abbrechen" }).click();
});

test("Sicherung herunterladen und wieder einspielen", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await dialog.getByRole("tab", { name: "System" }).click();
  const [download] = await Promise.all([page.waitForEvent("download"), dialog.getByRole("link", { name: "Sicherung herunterladen" }).click()]);
  expect(download.suggestedFilename()).toMatch(/^deal-alarm-sicherung-\d{4}-\d{2}-\d{2}\.json$/);
  const file = await download.path();
  const backup = JSON.parse(require("fs").readFileSync(file, "utf8"));
  expect(backup.watches.length).toBeGreaterThan(0);
  // einspielen (mit Rückfrage)
  page.once("dialog", (d) => d.accept());
  await dialog.locator("#restore-file").setInputFiles(file);
  await expect(dialog.locator("#restore-result")).toHaveText(`Eingespielt ✔ – ${backup.watches.length} Geräte.`);
  // keine Sicherung: abgelehnt
  page.once("dialog", (d) => d.accept());
  await dialog.locator("#restore-file").setInputFiles({ name: "kaputt.json", mimeType: "application/json", buffer: Buffer.from('{"hallo":1}') });
  await expect(dialog.locator("#restore-result")).toContainText("Nicht eingespielt");
});

test("Push direkt aufs Handy: Status und angemeldete Geräte", async ({ page, request }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
  await expect(dialog.locator("#push-status")).toContainText("Noch kein Gerät angemeldet");
  // 127.0.0.1 gilt als sicher: der Knopf zum Aktivieren ist da
  await expect(dialog.getByRole("button", { name: "Push auf diesem Gerät aktivieren" })).toBeVisible();
  await dialog.getByRole("button", { name: "Abbrechen" }).click();
  // ein Gerät meldet sich an (wie die iPhone-App)
  await request.post("/api/push/subscribe", { data: { endpoint: "https://web.push.apple.com/test-e2e", keys: { p256dh: "BPk", auth: "xyz" }, label: "iPhone" } });
  await page.reload();
  await page.getByRole("button", { name: "Einstellungen" }).click();
  await expect(dialog.locator("#push-status")).toContainText("Angemeldet: iPhone.");
  await request.post("/api/push/unsubscribe", { data: { all: true } });
});
