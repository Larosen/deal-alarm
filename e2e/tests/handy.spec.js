// Schmale Ansicht: Gerät und bester Preis, Shops beim Aufklappen
const { test, expect } = require("@playwright/test");

test("Handy zeigt kompakte Übersicht und Details beim Aufklappen", async ({ page }) => {
  await page.goto("/");
  const row = page.locator("tr.item", { hasText: "GQ65S95HFTXZG" });
  await expect(row.locator("td.cell").first()).toBeHidden();
  await expect(row.locator(".dev-wish")).toHaveText("Wunsch 1.500,00 €");
  await row.click();
  await expect(page.locator("tr.detail:not([hidden]) .shoplist li").first()).toBeVisible();
  // keine waagerechte Scrollleiste für die ganze Seite
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);
});

test("Handy: Gerätedialog passt in die Breite, Speichern bleibt sichtbar", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Gerät hinzufügen" }).click();
  const dialog = page.locator("#watch-dialog");
  const fits = await dialog.evaluate((d) => d.getBoundingClientRect().right <= window.innerWidth && d.scrollWidth <= d.clientWidth + 1);
  expect(fits).toBe(true);
  await dialog.evaluate((d) => { d.scrollTop = d.scrollHeight / 2; });
  await expect(dialog.getByRole("button", { name: "Speichern" })).toBeInViewport();
});
