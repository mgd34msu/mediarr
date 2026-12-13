import { expect, test } from "@playwright/test";
import { expectAccessible, navigate, onPhone, overflow, realtimeSwitch } from "./support";

test("the home page shows the library, health, disk space and activity of the running server", async ({ page, request }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
  const types = (await (await request.get("/api/v1/mediatype")).json()) as { area: string; titlePlural: string }[];
  expect(types.map((type) => type.area)).toEqual(["movies", "tv", "music"]);
  for (const type of types) await expect(page.getByTestId(`area-card-${type.area}`)).toContainText(type.titlePlural);
  await expect(page.getByRole("meter").first()).toBeVisible();
  await expect(page.getByRole("heading", { name: "Recent activity" })).toBeVisible();
  await expect(page).toHaveTitle("Home · Mediarr");
  await expect(page.getByTestId("safe-mode-banner")).toHaveCount(0);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("every area is reached through the navigation of this size", async ({ page }) => {
  await page.goto("/");
  for (const name of ["Movies", "TV", "Music", "System", "Settings", "Home"]) {
    await navigate(page, name);
    await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  }
});

test("the navigation is a bar at the bottom on a phone and a sidebar otherwise", async ({ page }) => {
  await page.goto("/");
  const nav = page.getByRole("navigation", { name: "Main" });
  await expect(nav).toHaveCount(1);
  const box = await nav.boundingBox();
  const window = page.viewportSize();
  if (!box || !window) throw new Error("the navigation is not laid out");
  if (onPhone(page)) {
    expect(Math.abs(box.y + box.height - window.height)).toBeLessThanOrEqual(1);
    expect(Math.abs(box.width - window.width)).toBeLessThanOrEqual(1);
    await expect(nav.getByRole("button", { name: "More" })).toBeVisible();
  } else {
    expect(box.x).toBe(0);
    expect(Math.abs(box.height - window.height)).toBeLessThanOrEqual(1);
    await expect(nav.getByRole("link", { name: /^System/ })).toBeVisible();
  }
  // Every target is large enough for a finger.
  for (const target of await nav.getByRole("link").all()) {
    const size = await target.boundingBox();
    expect(size?.height ?? 0).toBeGreaterThanOrEqual(44);
  }
});

test("a page opened by its address loads, and an address of nothing says so", async ({ page }) => {
  const response = await page.goto("/system/tasks");
  expect(response?.status()).toBe(200);
  await expect(page.getByRole("heading", { name: "System", level: 1 })).toBeVisible();
  await expect(page).toHaveTitle("Tasks · System · Mediarr");

  await page.goto("/system");
  await expect(page).toHaveURL(/\/system\/status$/);
  await page.goto("/settings");
  await expect(page).toHaveURL(/\/settings\/general$/);

  for (const nowhere of ["/no-such-area", "/movies/not-a-number", "/system/nothing", "/a/b/c"]) {
    await page.goto(nowhere);
    await expect(page.getByText("There is nothing at this address"), nowhere).toBeVisible();
    await expect(page.getByRole("link", { name: "Go to the home page" })).toBeVisible();
  }
  await expectAccessible(page);

  await page.goto("/movies/999999");
  await expect(page.getByText("This movie is not in the library")).toBeVisible();
  await page.getByRole("link", { name: "Back to movies" }).click();
  await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
});

test("moving to another page puts the reader at its content, and back returns", async ({ page }) => {
  await page.goto("/");
  await navigate(page, "System");
  await expect(page.getByRole("heading", { name: "System", level: 1 })).toBeVisible();
  await expect(page.getByRole("main")).toBeFocused();
  await page.getByRole("navigation", { name: "System pages" }).getByRole("link", { name: "Health" }).click();
  await expect(page).toHaveURL(/\/system\/health$/);
  await expect(page).toHaveTitle("Health · System · Mediarr");
  await page.goBack();
  await expect(page).toHaveURL(/\/system\/status$/);
  await page.goBack();
  await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
});

test("the theme can be switched and the choice is kept", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const dark = await background();
  await page.getByRole("button", { name: "Switch to the light theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  const light = await background();
  expect(light).not.toBe(dark);
  await expectAccessible(page);

  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(await background()).toBe(light);
  await page.getByRole("button", { name: "Switch to the dark theme" }).click();
  expect(await background()).toBe(dark);
});

test("a person whose system asks for the light theme gets it without choosing", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Switch to the dark theme" })).toBeVisible();
  await expect(page.locator("html")).not.toHaveAttribute("data-theme");
  await expectAccessible(page);
});

test("the page says when the connection to the server is lost, and stops saying it when it is back", async ({ page }) => {
  const realtime = await realtimeSwitch(page);
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
  await expect(page.getByTestId("offline-notice")).toHaveCount(0);
  await realtime.drop();
  await expect(page.getByTestId("offline-notice")).toContainText("The connection to the server was lost");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
  realtime.restore();
  await expect(page.getByTestId("offline-notice")).toHaveCount(0, { timeout: 30_000 });
});

const PAGES = [
  "/",
  "/movies",
  "/tv",
  "/music",
  "/system/status",
  "/system/health",
  "/system/tasks",
  "/system/queue",
  "/system/logs",
  "/system/backups",
  "/settings/general",
  "/settings/root-folders",
  "/settings/tags",
  "/nothing-at-this-address",
];

for (const scheme of ["dark", "light"] as const) {
  test(`every page fits the window and can be read by everyone in the ${scheme} theme`, async ({ page }) => {
    test.setTimeout(120_000);
    await page.emulateMedia({ colorScheme: scheme });
    for (const address of PAGES) {
      await page.goto(address);
      await expect(page.getByRole("heading", { level: 1 }), address).toBeVisible();
      // What the page shows once it has what it asked for, not the moment before.
      await expect(page.getByRole("status").filter({ hasText: /^(Loading|Checking health|Measuring disks)/ }), address).toHaveCount(0);
      expect(await overflow(page), address).toBeLessThanOrEqual(0);
      await expectAccessible(page, `${address} in the ${scheme} theme`);
    }
  });
}
