// Barrierefreiheit (axe-core): keine schweren Verstöße in Übersicht und Dialogen, hell und dunkel
const { test, expect } = require("@playwright/test");
const AxeBuilder = require("@axe-core/playwright").default;

async function check(page, include) {
  let builder = new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"]);
  if (include) builder = builder.include(include);
  const result = await builder.analyze();
  const serious = result.violations.filter((v) => ["serious", "critical"].includes(v.impact));
  const report = serious.map((v) => `${v.id}: ${v.help}\n  ${v.nodes.slice(0, 3).map((n) => n.target.join(" ")).join("\n  ")}`).join("\n");
  expect(serious, report).toEqual([]);
}

for (const scheme of ["light", "dark"]) {
  test.describe(`Farbschema ${scheme}`, () => {
    test.use({ colorScheme: scheme });

    test("Übersicht und aufgeklappte Karte", async ({ page }) => {
      await page.goto("/");
      await expect(page.locator(".card").first()).toBeVisible();
      await page.locator(".card-head").first().click();
      await check(page);
    });

    test("Gerätedialog und Einstellungen", async ({ page }) => {
      await page.goto("/");
      await page.locator(".card-head", { hasText: "LG OLED65G68LW" }).click();
      await page.locator(".card-detail:not([hidden])").getByRole("button", { name: "Bearbeiten" }).click();
      await check(page, "#watch-dialog");
      await page.locator("#watch-dialog").getByRole("button", { name: "Abbrechen" }).click();
      await page.getByRole("button", { name: "Einstellungen" }).click();
      for (const tab of ["Benachrichtigungen", "Prüfen", "Quellen", "Tempo & Märkte", "System"]) {
        await page.locator("#settings-dialog").getByRole("tab", { name: tab }).click();
        await check(page, "#settings-dialog");
      }
    });
  });
}
