// Preistabelle: Übersicht, Farben, Aufklappen, Aktionen
const { test, expect } = require("@playwright/test");

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await expect(page.locator("#board-body tr.item")).toHaveCount(5);
});

test("zeigt Geräte, Shops und Zusammenfassung", async ({ page }) => {
  await expect(page.locator("#summary")).toHaveText("5 Geräte, 2 davon zum Wunschpreis");
  const head = page.locator("#board-head th");
  await expect(head).toContainText(["Gerät", "Wunschpreis", "Bester Preis", "expert", "Euronics", "Amazon", "MediaMarkt", "Saturn", "idealo", "mydealz"]);
  const s94 = page.locator("tr.item", { hasText: "GQ65S94HAEXZG" });
  await expect(s94.locator("td.best")).toContainText("1.379");
  await expect(s94.locator("td.best")).toContainText("21 € unter Wunsch");
  await expect(s94.locator("td.cell.hit")).toHaveCount(1);
  await expect(s94.locator("td.cell.warn").first()).toContainText("anderes Gerät");
  const s95 = page.locator("tr.item", { hasText: "GQ65S95HFTXZG" });
  await expect(s95.locator("td.cell.top")).toContainText("1.679");
  await expect(s95.locator("td.best")).toContainText("darüber");
});

test("Aufklappen zeigt Preisskala, Details und bleibt nach dem Neuladen offen", async ({ page }) => {
  const row = page.locator("tr.item", { hasText: "GQ65S95HFTXZG" });
  await row.click();
  await expect(row).toHaveAttribute("aria-expanded", "true");
  const detail = page.locator("tr.detail:not([hidden])");
  await expect(detail.locator(".scale .wishline")).toContainText("Wunsch 1.500,00 €");
  await expect(detail.locator(".scale .dot")).toHaveCount(4); // MediaMarkt und Saturn teilen sich einen Punkt
  await expect(detail.locator(".shoplist li")).toHaveCount(7);
  await expect(detail.getByRole("button", { name: /Alle Filialpreise/ })).toHaveCount(2);
  await page.reload();
  await expect(page.locator("tr.detail:not([hidden]) .scale")).toBeVisible();
  // per Tastatur wieder zuklappen
  await page.locator("tr.item", { hasText: "GQ65S95HFTXZG" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("tr.detail:not([hidden])")).toHaveCount(0);
});

test("Händler-Variante wird angeboten, aber nicht als Preis gezählt", async ({ page }) => {
  await page.locator("tr.item", { hasText: "GQ65S94HAEXZG" }).click();
  const detail = page.locator("tr.detail:not([hidden])");
  await expect(detail.getByRole("button", { name: "Als Euronics-Produkt übernehmen" })).toBeVisible();
  await expect(detail.locator(".shoplist li.warn").first()).toContainText("anderen Gerät");
});

test("Pausieren und Fortsetzen", async ({ page }) => {
  const row = page.locator("tr.item", { hasText: "LG OLED65G68LW" });
  await row.click();
  await page.locator("tr.detail:not([hidden])").getByRole("button", { name: "Pausieren" }).click();
  await expect(page.locator("tr.item", { hasText: "LG OLED65G68LW" })).toHaveClass(/paused/);
  await page.locator("tr.detail:not([hidden])").getByRole("button", { name: "Fortsetzen" }).click();
  await expect(page.locator("tr.item", { hasText: "LG OLED65G68LW" })).not.toHaveClass(/paused/);
});

test("lädt nur eigene Dateien, Schriften kommen vom eigenen Server", async ({ page, baseURL }) => {
  const foreign = [];
  page.on("request", (r) => { if (!r.url().startsWith(baseURL)) foreign.push(r.url()); });
  await page.reload();
  await expect(page.locator("#board-body tr.item")).toHaveCount(5);
  await page.evaluate(() => document.fonts.ready);
  expect(await page.evaluate(() => document.fonts.check('600 16px "IBM Plex Sans"'))).toBe(true);
  expect(await page.evaluate(() => [...document.fonts].some((f) => f.family.includes("IBM Plex Sans") && f.status === "loaded"))).toBe(true);
  expect(foreign).toEqual([]);
});

test("Link aus dem Alarm klappt das Gerät auf", async ({ page }) => {
  await page.evaluate(() => localStorage.clear());
  await page.goto("/#geraet=a4");
  const row = page.locator("tr.item", { hasText: "LG OLED65G68LW" });
  await expect(row).toHaveAttribute("aria-expanded", "true");
  await expect(row).toBeFocused();
  await expect(page).toHaveURL(/\/$/);
});

test("Zellen zeigen Varianten-Hinweis und gefilterte Angebote verständlich", async ({ page }) => {
  const lg = page.locator("tr.item", { hasText: "LG OLED65G68LW" });
  await expect(lg.locator("td.cell.warn").filter({ hasText: "andere Variante" })).toHaveCount(2);
  await expect(lg.locator("td.cell").filter({ hasText: "gefiltert" })).toHaveCount(1);
});

test("Mit Modellreihe: alte Varianten-Rückfrage wird als automatisch erklärt", async ({ page }) => {
  const lg = page.locator("tr.item", { hasText: "LG OLED65G68LW" });
  await lg.click();
  const detail = page.locator("tr.detail:not([hidden])");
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
