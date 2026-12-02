// Filialpreise: Sortieren, Umkreis, Suche, günstigste Filiale in der Nähe
const { test, expect } = require("@playwright/test");

test.beforeEach(async ({ page }) => {
  await page.goto("/");
  await page.evaluate(() => localStorage.clear());
  await page.reload();
  await page.locator(".card-head", { hasText: "GQ65S95HFTXZG" }).click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Alle Filialpreise (6 von 6)" }).click();
});

const names = (dialog) => dialog.locator("#stores-body td.name a, #stores-body td.name").evaluateAll(
  (cells) => [...new Set(cells.map((c) => c.closest("td").firstChild.textContent))]);

test("zeigt Filialen nach Preis, markiert die günstigste und die beste in der Nähe", async ({ page }) => {
  const dialog = page.locator("#stores-dialog");
  await expect(dialog).toBeVisible();
  await expect(dialog.locator("#stores-summary")).toContainText("5 Filialen mit Angebot");
  await expect(dialog.locator("#stores-summary")).toContainText("1 ohne Angebot");
  // Hamburg ist billiger, aber veraltet: günstigste aktuelle Filiale ist Tonhaus Melodie
  expect(await names(dialog)).toEqual([
    "EURONICS Hamburg Altona", "EURONICS Pick & Go Tonhaus Melodie", "EURONICS Gabler Erlangen", "EURONICS XXL Fürth", "EURONICS Bamberg Schmitt",
  ]);
  await expect(dialog.locator("tr.best")).toHaveCount(1);
  await expect(dialog.locator("tr.best")).toContainText("Tonhaus Melodie");
  await expect(dialog.locator("tr.stale")).toContainText("veraltet");
  await expect(dialog.locator("#stores-nearby")).toContainText("Gabler Erlangen (21 km) für 1.689,00 €");
  await expect(dialog.locator("#stores-nearby")).toContainText("10,00 € mehr");
});

test("sortiert nach Entfernung, filtert Umkreis und Suche und merkt sich die Auswahl", async ({ page }) => {
  const dialog = page.locator("#stores-dialog");
  await dialog.getByLabel("Sortieren").selectOption("distance");
  expect((await names(dialog))[0]).toBe("EURONICS XXL Fürth");
  await dialog.getByLabel("Umkreis").selectOption("50");
  expect(await names(dialog)).toEqual(["EURONICS XXL Fürth", "EURONICS Gabler Erlangen"]);
  await expect(dialog.locator("#stores-count")).toHaveText("2 von 5 angezeigt");
  await dialog.getByLabel("Umkreis").selectOption("0");
  await dialog.getByLabel("Suchen").fill("furth");
  expect(await names(dialog)).toEqual(["EURONICS XXL Fürth"]);
  await dialog.getByLabel("Suchen").fill("gibtsnicht");
  await expect(dialog.locator("#stores-body")).toHaveText("Keine Angebote für diese Auswahl");
  // Sortierung bleibt beim nächsten Öffnen erhalten
  await dialog.getByRole("button", { name: "Schließen" }).click();
  await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Alle Filialpreise (6 von 6)" }).click();
  await expect(dialog.getByLabel("Sortieren")).toHaveValue("distance");
  await expect(dialog.getByLabel("Suchen")).toHaveValue("");
});
