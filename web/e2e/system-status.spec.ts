import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

test("system status page shows live server data", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "System status" })).toBeVisible();
  await expect(page.getByText("Mediarr", { exact: true })).toBeVisible();
  // The end-to-end server is started in safe mode.
  await expect(page.getByTestId("safe-mode-banner")).toBeVisible();
  const api = await page.request.get("/api/v1/system/status");
  const status = (await api.json()) as { version: string };
  await expect(page.getByText(status.version, { exact: true })).toBeVisible();
});

test("page fits the viewport without horizontal scrolling", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "System status" })).toBeVisible();
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  expect(overflow).toBeLessThanOrEqual(0);
});

test("client-side routes load the app when opened directly", async ({ page }) => {
  const response = await page.goto("/some/deep/route");
  expect(response?.status()).toBe(200);
  await expect(page.locator("#root")).not.toBeEmpty();
});

test("system status page has no accessibility violations", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByTestId("safe-mode-banner")).toBeVisible();
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((v) => `${v.id}: ${v.help}`)).toEqual([]);
});
