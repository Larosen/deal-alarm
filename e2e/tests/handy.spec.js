// Schmale Ansicht: Karten untereinander, Shops beim Aufklappen
const { test, expect } = require("@playwright/test");

test("Handy zeigt kompakte Übersicht und Details beim Aufklappen", async ({ page }) => {
  await page.goto("/");
  const row = page.locator(".card-head", { hasText: "GQ65S95HFTXZG" });
  await expect(row.locator(".c-wish")).toHaveText("Wunsch 1.500,00 €");
  await row.click();
  await expect(page.locator(".card-detail:not([hidden]) .shoplist li").first()).toBeVisible();
  // keine waagerechte Scrollleiste für die ganze Seite
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(1);
});

test("Handy: Gerätedialog passt in die Breite, Speichern bleibt sichtbar", async ({ page }) => {
  await page.goto("/");
  await page.locator(".tabbar").getByRole("button", { name: "Gerät" }).click();
  const dialog = page.locator("#watch-dialog");
  const fits = await dialog.evaluate((d) => d.getBoundingClientRect().right <= window.innerWidth && d.scrollWidth <= d.clientWidth + 1);
  expect(fits).toBe(true);
  await dialog.evaluate((d) => { d.scrollTop = d.scrollHeight / 2; });
  await expect(dialog.getByRole("button", { name: "Speichern" })).toBeInViewport();
});

test("Handy: Bedienleiste unten statt Knöpfe im Kopf, alle Aktionen erreichbar", async ({ page }) => {
  await page.goto("/");
  const bar = page.locator(".tabbar");
  await expect(bar).toBeVisible();
  await expect(page.locator(".topbar .actions")).toBeHidden();
  // Leiste liegt am unteren Rand
  const box = await bar.boundingBox();
  const vh = page.viewportSize().height;
  expect(Math.round(box.y + box.height)).toBeGreaterThanOrEqual(vh - 1);
  await bar.getByRole("button", { name: "Einstellungen" }).click();
  await expect(page.locator("#settings-dialog")).toBeVisible();
  // Vollbild-Blatt
  const sheet = await page.locator("#settings-dialog").boundingBox();
  expect(Math.round(sheet.width)).toBe(page.viewportSize().width);
  await page.locator("#settings-dialog").getByRole("button", { name: "Abbrechen" }).click();
  await bar.getByRole("button", { name: "Protokoll" }).click();
  await expect(page.locator("#log-dialog")).toBeVisible();
});

test("App für den Home-Bildschirm: Manifest und Icons", async ({ page, request }) => {
  await page.goto("/");
  await expect(page.locator('link[rel="manifest"]')).toHaveAttribute("href", "/manifest.webmanifest");
  const manifest = await (await request.get("/manifest.webmanifest")).json();
  expect(manifest.display).toBe("standalone");
  for (const icon of manifest.icons) {
    const res = await request.get(icon.src);
    expect(res.status()).toBe(200);
    expect(res.headers()["content-type"]).toBe("image/png");
  }
  expect((await request.get("/apple-touch-icon.png")).status()).toBe(200);
  expect((await request.get("/sw.js")).headers()["content-type"]).toContain("javascript");
});

test("Handy: Herunterziehen lädt neu", async ({ page }) => {
  await page.goto("/");
  await expect(page.locator(".card").first()).toBeVisible();
  let reloads = 0;
  page.on("request", (r) => { if (r.url().endsWith("/api/state")) reloads++; });
  // Wischgeste von oben nach unten
  await page.evaluate(() => {
    const t = (y) => new Touch({ identifier: 1, target: document.body, clientX: 100, clientY: y });
    window.dispatchEvent(new TouchEvent("touchstart", { touches: [t(100)] }));
    window.dispatchEvent(new TouchEvent("touchmove", { touches: [t(260)] }));
    window.dispatchEvent(new TouchEvent("touchend", { touches: [] }));
  });
  await expect.poll(() => reloads).toBeGreaterThan(0);
});
