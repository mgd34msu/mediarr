import { expect, type Page, type Request, test } from "@playwright/test";
import { api, expectAccessible, expectFits, mediaFolder, navigate, onPhone, rows, said, type Seeded, unique } from "./support";

// The application as it lives behind a reverse proxy, below a URL base: a server started
// with one, used through the browser at each size. Every address here is written without a
// slash in front, so that it is below the base the project's address ends in.

/** The URL base of the server these tests run against, as the project names it. */
function base(): string {
  const path = new URL(test.info().project.use.baseURL ?? "").pathname.replace(/\/$/, "");
  expect(path, "these tests need a server with a URL base").not.toBe("");
  return path;
}

/** Collects every request the page makes, to its end. */
function requestsOf(page: Page): Request[] {
  const made: Request[] = [];
  page.on("request", (request) => made.push(request));
  return made;
}

/** The requests that left the URL base; there must be none. */
const outside = (made: Request[], under: string) => made.map((request) => new URL(request.url()).pathname).filter((path) => !path.startsWith(`${under}/`));

test("the page and everything it loads come from below the base, and nothing is asked for outside it", async ({ page, request }) => {
  const under = base();
  const made = requestsOf(page);
  const answers: { path: string; status: number; type: string }[] = [];
  page.on("response", (response) => answers.push({ path: new URL(response.url()).pathname, status: response.status(), type: response.request().resourceType() }));

  const loaded = await page.goto("");
  expect(loaded?.status()).toBe(200);
  await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
  await expect(page.locator('meta[name="mediarr-url-base"]')).toHaveAttribute("content", under);
  await expect(page.locator("[data-loading]")).toHaveCount(0);

  // The script and the style sheet were served, from below the base, and the page is styled by them.
  const assets = answers.filter((answer) => answer.type === "script" || answer.type === "stylesheet");
  expect(assets.map((asset) => asset.type).sort()).toEqual(["script", "stylesheet"]);
  for (const asset of assets) {
    expect(asset.status, asset.path).toBe(200);
    expect(asset.path, asset.path).toMatch(new RegExp(`^${under}/assets/`));
  }
  expect(await page.evaluate(() => getComputedStyle(document.body).fontFamily)).not.toBe("");
  expect(await page.evaluate(() => getComputedStyle(document.querySelector("h1") ?? document.body).fontWeight)).not.toBe("400");
  const icon = await page.locator('link[rel="icon"]').getAttribute("href");
  expect(icon).toBe(`${under}/favicon.svg`);
  const served = await request.get(icon ?? "");
  expect(served.status()).toBe(200);
  expect(served.headers()["content-type"]).toContain("image/svg+xml");

  // What the page asked the API for, it asked below the base, and was answered.
  const asked = answers.filter((answer) => answer.path.includes("/api/v1/"));
  expect(asked.length).toBeGreaterThanOrEqual(4);
  expect(asked.filter((answer) => answer.status !== 200)).toEqual([]);
  expect(outside(made, under)).toEqual([]);

  // Outside the base the server has nothing but the way to it.
  const origin = new URL(page.url()).origin;
  expect((await request.get(`${origin}/api/v1/ping`)).status()).toBe(404);
  expect((await request.get(`${origin}/assets/nothing.js`)).status()).toBe(404);
  const root = await request.get(`${origin}/`, { maxRedirects: 0 });
  expect(root.status()).toBeGreaterThanOrEqual(300);
  expect(root.status()).toBeLessThan(400);
  expect(root.headers().location).toMatch(new RegExp(`^${under}/?$`));
  await expectFits(page);
  await expectAccessible(page);
});

test("the navigation leads to addresses below the base, and back and forward keep to them", async ({ page }) => {
  const under = base();
  const made = requestsOf(page);
  await page.goto("");
  for (const [name, path] of [
    ["Movies", "/movies"],
    ["System", "/system/status"],
    ["Settings", "/settings/general"],
    ["Home", "/"],
  ] as const) {
    await navigate(page, name);
    await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(`${under}${path}`);
  }
  // The links say where they lead, for someone who opens one in a new tab.
  await navigate(page, "System");
  const tabs = page.getByRole("navigation", { name: "System pages" });
  await expect(tabs.getByRole("link", { name: "Tasks", exact: true })).toHaveAttribute("href", `${under}/system/tasks`);
  await tabs.getByRole("link", { name: "Tasks", exact: true }).click();
  await expect(page).toHaveTitle("Tasks · System · Mediarr");
  expect(new URL(page.url()).pathname).toBe(`${under}/system/tasks`);
  await page.goBack();
  await expect(page).toHaveTitle("Status · System · Mediarr");
  expect(new URL(page.url()).pathname).toBe(`${under}/system/status`);
  await page.goForward();
  expect(new URL(page.url()).pathname).toBe(`${under}/system/tasks`);
  if (!onPhone(page)) await expect(page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: /^Settings/ })).toHaveAttribute("href", `${under}/settings`);
  expect(outside(made, under)).toEqual([]);
});

test("a page deep inside opens by its address, and is the same page after loading it again", async ({ page, request }, info) => {
  const under = base();
  const made = requestsOf(page);
  const folder = await api(request, under).post<{ id: number }>("/rootfolder", { mediaType: "movie", path: mediaFolder(info, unique("based")) });
  const name = unique("Deep Link");
  const movie = await api(request, under).post<Seeded>("/title", { mediaType: "movie", foreignId: unique("id"), name, versions: [{ name: "Standard", rootFolderId: folder.id }] });

  for (const [address, title, shown] of [
    ["system/tasks", "Tasks · System · Mediarr", page.getByRole("button", { name: "Run Housekeeping now" })],
    ["settings/root-folders", "Root folders · Settings · Mediarr", page.getByTestId("folders-movies")],
    [`movies/${movie.id}`, `${name} · Movies · Mediarr`, page.getByTestId("version-Standard")],
    ["system/logs?q=listening", "Logs · System · Mediarr", page.getByTestId("log-record").first()],
  ] as const) {
    const loaded = await page.goto(address);
    expect(loaded?.status(), address).toBe(200);
    await expect(shown, address).toBeVisible();
    await expect(page, address).toHaveTitle(title);
    const opened = page.url();
    expect(new URL(opened).pathname, address).toBe(`${under}/${address.split("?")[0]}`);

    await page.reload();
    await expect(shown, `${address} after loading it again`).toBeVisible();
    await expect(page, address).toHaveTitle(title);
    expect(page.url(), address).toBe(opened);
    await expectFits(page, address);
  }

  // Sections lead on to their first page, and an address of nothing says so: below the base, both.
  await page.goto("system");
  await expect(page).toHaveURL(new RegExp(`${under}/system/status$`));
  await page.goto("nothing/at/this/address");
  await expect(page.getByText("There is nothing at this address")).toBeVisible();
  await page.getByRole("link", { name: "Go to the home page" }).click();
  await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
  expect(new URL(page.url()).pathname).toBe(`${under}/`);
  expect(outside(made, under)).toEqual([]);
});

test("what changes on the server shows without reloading: the realtime channel is found below the base", async ({ page, request }) => {
  const under = base();
  const sockets: string[] = [];
  page.on("websocket", (socket) => sockets.push(new URL(socket.url()).pathname));
  await page.goto("settings/tags");
  await expect(page.getByRole("button", { name: "Add tag" })).toBeVisible();
  await expect.poll(() => sockets).toEqual([`${under}/api/v1/events`]);
  await expect(page.getByTestId("offline-notice")).toHaveCount(0);

  const label = unique("based");
  const tag = await api(request, under).post<{ id: number }>("/tag", { label });
  await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(1);
  await api(request, under).delete(`/tag/${tag.id}`);
  await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(0);
  // One connection did all of it: it was not lost and made again in between.
  expect(sockets).toHaveLength(1);
});

test("a form is filled in and saved with the keyboard, and what it saved is stored", async ({ page, request }) => {
  const under = base();
  const made = requestsOf(page);
  // No other test on this server touches the settings.
  const before = await api(request, under).get<{ commandHistoryDays: number }>("/settings/history");
  const days = before.commandHistoryDays === 45 ? 46 : 45;
  try {
    await page.goto("settings/general");
    const section = page.getByRole("region", { name: "History" });
    const field = section.getByLabel("Days finished commands are kept");
    await expect(field).toHaveValue(String(before.commandHistoryDays));
    const save = section.getByRole("button", { name: "Save" });
    await expect(save).toBeDisabled();

    // With Tab to the field, the number written, with Tab to the button, and Enter.
    for (let press = 0; press < 200 && !(await field.evaluate((element) => element === document.activeElement)); press += 1) await page.keyboard.press("Tab");
    await expect(field).toBeFocused();
    await page.keyboard.press("ControlOrMeta+A");
    await page.keyboard.type(String(days));
    await expect(save).toBeEnabled();
    for (let press = 0; press < 200 && !(await save.evaluate((element) => element === document.activeElement)); press += 1) await page.keyboard.press("Tab");
    await expect(save).toBeFocused();
    const put = page.waitForResponse((response) => response.request().method() === "PUT");
    await page.keyboard.press("Enter");
    const answer = await put;
    expect(new URL(answer.url()).pathname).toBe(`${under}/api/v1/settings/history`);
    expect(answer.status()).toBe(200);
    await expect(said(page, "History settings were saved")).toBeVisible();
    await expect(save).toBeDisabled();
    expect(await api(request, under).get("/settings/history")).toEqual({ commandHistoryDays: days });

    // It is what the page shows after loading it again, too.
    await page.reload();
    await expect(field).toHaveValue(String(days));
    expect(outside(made, under)).toEqual([]);
  } finally {
    await api(request, under).put("/settings/history", before);
  }
});

test("the files the server hands out are linked below the base", async ({ page, request }) => {
  const under = base();
  await page.goto("system/logs");
  const files = await api(request, under).get<{ name: string }[]>("/log/file");
  const newest = files[0]?.name ?? "";
  expect(newest).not.toBe("");
  const link = page.getByRole("region", { name: "Log files" }).getByRole("link", { name: newest, exact: true });
  await expect(link).toHaveAttribute("href", `${under}/api/v1/log/file/${newest}`);
  const opening = page.waitForEvent("popup");
  await link.click();
  const opened = await opening;
  await expect(opened.locator("body")).toContainText("mediarr listening");
  expect(new URL(opened.url()).pathname).toBe(`${under}/api/v1/log/file/${newest}`);
  await opened.close();
});
