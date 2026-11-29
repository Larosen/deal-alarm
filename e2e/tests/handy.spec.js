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
