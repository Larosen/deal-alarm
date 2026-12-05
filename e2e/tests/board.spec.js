// Schnäppchenliste: Gruppen nach Dringlichkeit, Karten, Aufklappen, Aktionen
const { test, expect } = require("@playwright/test");

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".card")).toHaveCount(5);
});

test("gruppiert nach Dringlichkeit und zeigt besten Preis, Abstand und Kauflink", async ({ page }) => {
  await expect(page.locator(".group-title")).toContainText(["Jetzt zuschlagen", "Noch zu teuer", "Pausiert"]);
  const hit = page.locator('section[data-group="hit"]');
  await expect(hit.locator(".group-count")).toHaveText("2");
  const s94 = hit.locator(".card", { hasText: "GQ65S94HAEXZG" });
  await expect(s94.locator(".c-price")).toContainText("1.379");
  await expect(s94.locator(".c-where")).toHaveText("expert, THEINER Vilshofen");
  await expect(s94.locator(".gap-text")).toHaveText("21 € unter Wunsch");
  await expect(s94.locator("a.buy")).toHaveText("Zum Angebot");
  await expect(s94.locator(".c-cover")).toContainText("5 mit Problem");
  const s95 = page.locator('section[data-group="far"] .card', { hasText: "GQ65S95HFTXZG" });
  await expect(s95.locator(".c-price")).toContainText("1.679");
  await expect(s95.locator(".gap-text")).toContainText("darüber");
});

test("Aufklappen zeigt Preisskala, Details und bleibt nach dem Neuladen offen", async ({ page }) => {
  const row = page.locator(".card-head", { hasText: "GQ65S95HFTXZG" });
  await row.click();
  await expect(row.locator(".c-toggle")).toHaveAttribute("aria-expanded", "true");
  const detail = page.locator(".card-detail:not([hidden])");
  await expect(detail.locator(".scale .wishline")).toContainText("Wunsch 1.500,00 €");
  await expect(detail.locator(".scale .dot")).toHaveCount(4); // MediaMarkt und Saturn teilen sich einen Punkt
  await expect(detail.locator(".shoplist li")).toHaveCount(7);
  // günstigster Shop zuerst, Probleme am Ende
  await expect(detail.locator(".shoplist li").first()).toHaveClass(/cheapest/);
  await expect(detail.locator(".shoplist li").first()).toContainText("Euronics");
  await expect(detail.locator(".shoplist li").last()).toHaveClass(/warn/);
  await expect(detail.getByRole("button", { name: /Alle Filialpreise/ })).toHaveCount(2);
  await page.reload();
  await expect(page.locator(".card-detail:not([hidden]) .scale")).toBeVisible();
  // per Tastatur wieder zuklappen
  await page.locator(".card-head", { hasText: "GQ65S95HFTXZG" }).locator(".c-toggle").focus();
  await page.keyboard.press("Enter");
  await expect(page.locator(".card-detail:not([hidden])")).toHaveCount(0);
});

test("Händler-Variante wird angeboten, aber nicht als Preis gezählt", async ({ page }) => {
  await page.locator(".card-head", { hasText: "GQ65S94HAEXZG" }).click();
  const detail = page.locator(".card-detail:not([hidden])");
  await expect(detail.getByRole("button", { name: "Als Euronics-Produkt übernehmen" })).toBeVisible();
  await expect(detail.locator(".shoplist li.warn").first()).toContainText("anderen Gerät");
});

test("Pausieren und Fortsetzen", async ({ page }) => {
  const row = page.locator(".card-head", { hasText: "LG OLED65G68LW" });
  await row.click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Pausieren" }).click();
  await expect(page.locator('section[data-group="paused"] .card', { hasText: "LG OLED65G68LW" })).toHaveCount(1);
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Fortsetzen" }).click();
  await expect(page.locator('section[data-group="paused"] .card', { hasText: "LG OLED65G68LW" })).toHaveCount(0);
});

test("lädt nur eigene Dateien, Schriften kommen vom eigenen Server", async ({ page, baseURL }) => {
  const foreign = [];
  page.on("request", (r) => { if (!r.url().startsWith(baseURL)) foreign.push(r.url()); });
  await page.reload();
  await expect(page.locator(".card")).toHaveCount(5);
  await page.evaluate(() => document.fonts.ready);
  expect(await page.evaluate(() => document.fonts.check('600 16px "IBM Plex Sans"'))).toBe(true);
  expect(await page.evaluate(() => [...document.fonts].some((f) => f.family.includes("IBM Plex Sans") && f.status === "loaded"))).toBe(true);
  expect(foreign).toEqual([]);
});

test("Link aus dem Alarm klappt das Gerät auf", async ({ page }) => {
  await page.evaluate(() => localStorage.clear());
  await page.goto("/#geraet=a4");
  const row = page.locator(".card-head", { hasText: "LG OLED65G68LW" }).locator(".c-toggle");
  await expect(row).toHaveAttribute("aria-expanded", "true");
  await expect(row).toBeFocused();
  await expect(page).toHaveURL(/\/$/);
});

test("Shop-Probleme stehen erst im Detail, die Karte nennt nur die Zahl", async ({ page }) => {
  const lg = page.locator(".card-head", { hasText: "LG OLED65G68LW" });
  await expect(lg.locator(".c-cover")).toContainText("3 mit Problem");
  await lg.click();
  const detail = page.locator(".card-detail:not([hidden])");
  await expect(detail.locator(".shoplist li.warn")).toHaveCount(3);
});

test("Mit Modellreihe: alte Varianten-Rückfrage wird als automatisch erklärt", async ({ page }) => {
  const lg = page.locator(".card-head", { hasText: "LG OLED65G68LW" });
  await lg.click();
  const detail = page.locator(".card-detail:not([hidden])");
  await expect(detail.getByRole("button", { name: "Als MediaMarkt-Produkt übernehmen" })).toBeVisible();
  // Modellreihe eintragen
  await detail.getByRole("button", { name: "Bearbeiten" }).click();
  const dialog = page.locator("#watch-dialog");
  await dialog.getByLabel(/Alle Varianten derselben Modellreihe/).check();
  await expect(dialog.locator("#family")).toHaveValue("OLED65G6");
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(dialog).toBeHidden();
  await expect(detail.getByRole("button", { name: "Als MediaMarkt-Produkt übernehmen" })).toHaveCount(0);
  await expect(detail.locator(".s-note").first()).toContainText("Gehört zur Modellreihe OLED65G6");
  // zurücksetzen (die Testdaten teilen sich alle Tests)
  await detail.getByRole("button", { name: "Bearbeiten" }).click();
  await dialog.getByLabel(/Alle Varianten derselben Modellreihe/).uncheck();
  await dialog.getByRole("button", { name: "Speichern" }).click();
  await expect(detail.getByRole("button", { name: "Als MediaMarkt-Produkt übernehmen" })).toBeVisible();
});

test("Seit dem letzten Besuch: günstiger gewordene Geräte werden hervorgehoben", async ({ page }) => {
  // vor dem Laden setzen (beim Neuladen merkt sich die Seite sonst den aktuellen Stand)
  await page.addInitScript(() => localStorage.setItem("deal-alarm.seen", JSON.stringify({ a2: { price: 1729, at: 0 }, a4: { price: 1677, at: 0 } })));
  await page.reload();
  const s95 = page.locator(".card", { hasText: "GQ65S95HFTXZG" });
  await expect(s95.locator(".gap-since")).toHaveText("↓ 50 € seit deinem letzten Besuch");
  await expect(page.locator(".card", { hasText: "LG OLED65G68LW" }).locator(".gap-since")).toHaveCount(0);
  await expect(page.locator("#since")).toHaveText("1 Gerät ist seit deinem letzten Besuch günstiger geworden.");
  // Beim Verlassen wird der aktuelle Stand gemerkt
  await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  const seen = await page.evaluate(() => JSON.parse(localStorage.getItem("deal-alarm.seen")));
  expect(seen.a2.price).toBe(1679);
});
