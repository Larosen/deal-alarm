// Dialoge: Gerät anlegen/bearbeiten mit Rabatt-Regler, Einstellungen, Protokoll
const { test, expect } = require("@playwright/test");

test("Bearbeiten: Regler stellt den Wunschpreis als Rabatt ein", async ({ page }) => {
  await page.goto("/");
  await page.locator("tr.item", { hasText: "LG OLED65G68LW" }).click();
  await page.locator("tr.detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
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
  await expect(page.locator("tr.item", { hasText: "LG OLED65G68LW" }).locator("td.wish")).toHaveText("1.500,50");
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
  await expect(page.locator("tr.item", { hasText: "E2E Testgerät XY1234" })).toBeVisible();
});

test("Einstellungen lehnen ein zu kurzes Intervall ab", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Einstellungen" }).click();
  const dialog = page.locator("#settings-dialog");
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
