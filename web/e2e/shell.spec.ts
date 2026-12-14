import { mkdirSync, rmSync } from "node:fs";
import { type APIRequestContext, expect, type Page, test, type TestInfo } from "@playwright/test";
import { addressOf, headingOf, PAGES } from "./pages";
import {
  api,
  backupArchive,
  ended,
  expectAccessible,
  expectFits,
  mediaFolder,
  navigate,
  onPhone,
  overflow,
  type RanCommand,
  realtimeSwitch,
  refused,
  rows,
  said,
  type Seeded,
  unbroken,
  unique,
  uploadBackup,
} from "./support";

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

/** The colour the browser is told the page has, for the frame it draws around it: one answer however many places say it. */
async function frameColour(page: Page): Promise<string[]> {
  return page.evaluate(() => [...new Set([...document.querySelectorAll('meta[name="theme-color"]')].map((meta) => meta.getAttribute("content") ?? ""))]);
}

/** A colour as the style sheet computes it, written the way the page tells it to the browser. */
async function canvas(page: Page): Promise<string> {
  return page.evaluate(() => {
    const [red, green, blue] = (getComputedStyle(document.body).backgroundColor.match(/\d+/g) ?? []).map(Number);
    return `#${[red, green, blue].map((part) => (part ?? 0).toString(16).padStart(2, "0")).join("")}`;
  });
}

test("the theme can be switched and the choice is kept", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  const background = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
  const dark = await background();
  // The browser is told the colour of the page as it is, for the frame it draws around it.
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  await page.getByRole("button", { name: "Switch to the light theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  const light = await background();
  expect(light).not.toBe(dark);
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  await expectAccessible(page);

  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(await background()).toBe(light);
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  await page.getByRole("button", { name: "Switch to the dark theme" }).click();
  expect(await background()).toBe(dark);
  expect(await frameColour(page)).toEqual([await canvas(page)]);
});

test("every control that switches the theme says the same, whichever was used and whatever the size of the window", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/");
  // The page has one of them for each shape of the navigation; one is in sight at a time.
  const names = () => page.locator("button[aria-label^='Switch to the ']").evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label")));
  const before = await names();
  expect(before.length).toBeGreaterThan(1);
  expect(new Set(before)).toEqual(new Set(["Switch to the light theme"]));

  await page.getByRole("button", { name: "Switch to the light theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  expect(new Set(await names())).toEqual(new Set(["Switch to the dark theme"]));

  // At the other shape of the navigation, the control that was out of sight is the one in sight: it offers the way back, and takes it.
  const window = page.viewportSize();
  if (!window) throw new Error("the window has no size");
  await page.setViewportSize(onPhone(page) ? { width: 1280, height: 800 } : { width: 400, height: 800 });
  await expect(page.getByRole("button", { name: "Switch to the dark theme" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Switch to the light theme" })).toHaveCount(0);
  await page.getByRole("button", { name: "Switch to the dark theme" }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  expect(new Set(await names())).toEqual(new Set(["Switch to the light theme"]));
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  await page.setViewportSize(window);
  await expect(page.getByRole("button", { name: "Switch to the light theme" })).toBeVisible();
});

test("a person whose system asks for the light theme gets it without choosing", async ({ page }) => {
  await page.emulateMedia({ colorScheme: "light" });
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Switch to the dark theme" })).toBeVisible();
  await expect(page.locator("html")).not.toHaveAttribute("data-theme");
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  // The system changes its mind while the page is open: the page follows, and so does what the browser is told.
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.getByRole("button", { name: "Switch to the light theme" })).toBeVisible();
  expect(await frameColour(page)).toEqual([await canvas(page)]);
  await page.emulateMedia({ colorScheme: "light" });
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

interface Long {
  movie: Seeded;
  series: Seeded;
  tag: { id: number; label: string };
  folder: { id: number; path: string; name: string };
  backup: { id: number; name: string };
  /** The host name of a request the server refused and wrote down. */
  host: string;
  /** What the health check says about a root folder that is gone. */
  issue: string;
  /** Takes all of it out of the application again. */
  remove: () => Promise<void>;
}

/**
 * Fills the application with things whose names are as long as names get and have nowhere
 * to break: a movie and a series of 120 characters each, with versions, seasons and
 * episodes named alike, a tag, root folders at long paths (one of them gone from the disk,
 * so that health has something long to say), a backup, and a line in the log.
 */
async function longNames(request: APIRequestContext, info: TestInfo): Promise<Long> {
  const server = api(request);
  // As long as the server lets a tag and a version be.
  const tag = await server.post<{ id: number; label: string }>("/tag", { label: unbroken("tag", 100).toLowerCase() });
  const path = mediaFolder(info, `${unbroken("folder")}/${unbroken("inside")}`);
  const folder = await server.post<{ id: number; path: string; name: string }>("/rootfolder", { mediaType: "movie", path, name: unbroken("Name") });
  const shows = await server.post<{ id: number }>("/rootfolder", { mediaType: "series", path: mediaFolder(info, unbroken("shows")), name: unbroken("Shows") });
  const songs = await server.post<{ id: number }>("/rootfolder", { mediaType: "artist", path: mediaFolder(info, unbroken("songs")), name: unbroken("Songs") });
  const movie = await server.post<Seeded>("/title", {
    mediaType: "movie",
    foreignId: unique("id"),
    name: unbroken("Movie"),
    year: 1999,
    tags: [tag.id],
    versions: [
      { name: unbroken("Version", 100), rootFolderId: folder.id },
      { name: unbroken("Other", 100), rootFolderId: folder.id, folder: unbroken("otherfolder") },
    ],
  });
  const series = await server.post<Seeded>("/title", {
    mediaType: "series",
    foreignId: unique("id"),
    name: unbroken("Series"),
    tags: [tag.id],
    versions: [{ name: unbroken("Version", 100), rootFolderId: shows.id }],
    items: [{ kind: "season", number: 1, name: unbroken("Season"), children: [{ kind: "episode", number: 1, name: unbroken("Episode") }] }],
  });
  const backup = await uploadBackup(request, `${unbroken("backup", 196)}.zip`, await backupArchive(request));

  // A root folder that is gone: health names its whole path.
  const gonePath = mediaFolder(info, `${unbroken("gone")}/${unbroken("inside")}`);
  const gone = await server.post<{ id: number }>("/rootfolder", { mediaType: "movie", path: gonePath });
  rmSync(gonePath, { recursive: true });
  const issue = `Root folder ${gonePath} is missing or cannot be read`;
  const check = async () => expect((await ended(request, (await server.post<RanCommand>("/command", { name: "CheckHealth" })).id)).status).toBe("completed");
  await check();
  expect((await server.get<{ message: string }[]>("/health")).map((found) => found.message)).toContain(issue);

  return {
    movie,
    series,
    tag,
    folder,
    backup,
    host: `${unbroken("host")}.example`,
    issue,
    remove: async () => {
      await server.delete(`/title/${movie.id}`);
      await server.delete(`/title/${series.id}`);
      await server.delete(`/tag/${tag.id}`);
      await server.delete(`/backup/${backup.id}`);
      mkdirSync(gonePath, { recursive: true });
      for (const made of [folder, shows, songs, gone]) await server.delete(`/rootfolder/${made.id}`);
      await check();
    },
  };
}

/** Makes the server write a line with a long name into its log, and opens the log with that line on the page. */
async function logWithLongLine(page: Page, request: APIRequestContext, host: string): Promise<void> {
  // Another test clears the log while these run; the line is written again until it is on the page.
  await expect(async () => {
    expect((await request.get("/api/v1/ping", { headers: { Host: host } })).status()).toBe(421);
    await page.goto("/system/logs");
    await expect(page.getByTestId("log-record").filter({ hasText: host }).first()).toBeVisible({ timeout: 5000 });
  }).toPass({ timeout: 40_000 });
}

for (const scheme of ["dark", "light"] as const) {
  test(`every page fits the window and can be read by everyone in the ${scheme} theme, with names as long as names get`, async ({ page, request }, info) => {
    test.setTimeout(240_000);
    await page.emulateMedia({ colorScheme: scheme });
    const long = await longNames(request, info);
    try {
      // Every page of the list, and the pages of the long series, which the list has no address for.
      const visits = [
        ...PAGES.map((entry) => ({ address: addressOf(entry, long.movie), heading: headingOf(entry, { name: `${long.movie.name} (1999)` }), shows: [] as string[] })),
        { address: `/tv/${long.series.id}`, heading: long.series.name, shows: [long.series.items.find((item) => item.kind === "season")?.name ?? "no season"] },
        { address: `/movies?q=${long.movie.name}`, heading: "Movies", shows: [long.movie.name] },
        { address: `/tv?q=${unbroken("nothing")}`, heading: "TV", shows: ["Nothing matches"] },
        { address: `/system/logs?q=${unbroken("nothing")}`, heading: "System", shows: ["Nothing in the log matches"] },
      ];
      // What must be on a page for it to have been looked at with the long names on it.
      const shows: Record<string, string[]> = {
        [`/movies/${long.movie.id}`]: [long.movie.name, long.tag.label, long.movie.versions[0]?.name ?? "no version", long.folder.path],
        "/system/health": [long.issue],
        "/system/backups": [long.backup.name],
        "/settings/root-folders": [long.folder.path, long.folder.name],
        "/settings/tags": [long.tag.label],
      };
      for (const visit of visits) {
        const where = `${visit.address} in the ${scheme} theme`;
        if (visit.address === "/system/logs") await logWithLongLine(page, request, long.host);
        else await page.goto(visit.address);
        await expect(page.getByRole("heading", { name: visit.heading, level: 1 }), where).toBeVisible();
        // What the page shows once it has what it asked for, not the moment before.
        await expect(page.locator("[data-loading]"), where).toHaveCount(0);
        for (const text of [...visit.shows, ...(shows[visit.address] ?? [])]) await expect(page.getByText(text, { exact: false }).filter({ visible: true }).first(), `${where} shows ${text}`).toBeVisible();
        // Each thing that does not fit, by name, before the sum of it.
        await expectFits(page, where);
        expect(await overflow(page), where).toBeLessThanOrEqual(0);
        await expectAccessible(page, where);
      }
    } finally {
      await long.remove();
    }
  });
}

test("dialogs and messages about things with long names fit the window", async ({ page, request }, info) => {
  test.setTimeout(240_000);
  const long = await longNames(request, info);
  const fits = async (what: string) => {
    expect(await overflow(page), what).toBeLessThanOrEqual(0);
    await expectFits(page, what);
    await expectAccessible(page, what);
  };
  /** Opens a dialog, looks at it, and leaves it with Escape. */
  const look = async (opener: string | RegExp, name: string | RegExp, shows: string[]) => {
    await page.getByRole("button", { name: opener }).first().click();
    const dialog = page.getByRole("dialog", { name });
    await expect(dialog).toBeVisible();
    for (const text of shows) await expect(dialog.getByText(text, { exact: false }).filter({ visible: true }).first(), `${String(name)} shows ${text}`).toBeVisible();
    await fits(`the dialog ${String(name)}`);
    // All of it is inside the window: its title, what it says, and its buttons.
    const box = await dialog.boundingBox();
    const window = page.viewportSize();
    expect(box && window && box.x >= 0 && box.y >= 0 && box.x + box.width <= window.width + 1 && box.y + box.height <= window.height + 1, `the dialog ${String(name)} is inside the window`).toBe(true);
    for (const button of await dialog.getByRole("button").all()) await expect(button, `a button of ${String(name)}`).toBeInViewport({ ratio: 1 });
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
  };
  const [first, second] = long.movie.versions.map((version) => version.name);
  if (!first || !second) throw new Error("the movie has two versions");

  try {
    await page.goto(`/movies/${long.movie.id}`);
    await expect(page.getByRole("heading", { name: `${long.movie.name} (1999)`, level: 1 })).toBeVisible();
    await look("Edit tags", `Tags of ${long.movie.name}`, [long.tag.label]);
    await look("Add version", `Add a version of ${long.movie.name}`, []);
    await look(`Rename ${first}`, `Rename ${first}`, []);
    await look(`Remove ${second}`, `Remove ${second}?`, [second]);
    await look(/^Remove$/, `Remove ${long.movie.name}?`, [long.movie.name]);

    // A version is added through the form, whose list of root folders has long names in it too.
    await page.getByRole("button", { name: "Add version" }).click();
    const adding = page.getByRole("dialog", { name: `Add a version of ${long.movie.name}` });
    const third = unbroken("Third", 100);
    await adding.getByLabel("Name").fill(third);
    await adding.getByLabel("Root folder").selectOption(String(long.folder.id));
    await fits("the form for a version, filled in");
    await adding.getByRole("button", { name: "Add version" }).click();
    await expect(adding).toBeHidden();
    await expect(page.getByTestId(`version-${third}`)).toBeVisible();
    await fits("the page of a title with three versions");

    // A message that something worked, with a long name in it.
    await page.getByRole("button", { name: `Remove ${third}` }).click();
    await page.getByRole("dialog", { name: `Remove ${third}?` }).getByRole("button", { name: "Remove version" }).click();
    await expect(said(page, `${third} was removed`)).toBeVisible();
    await fits("the message that a version was removed");
    await expect(said(page, `${third} was removed`)).toBeInViewport({ ratio: 1 });

    await page.goto("/settings/tags");
    await look(`Rename ${long.tag.label}`, `Rename ${long.tag.label}`, []);
    await look(`Delete ${long.tag.label}`, `${long.tag.label} is in use`, ["2 titles"]);

    await page.goto("/system/backups");
    await expect(rows(page, "Backups").filter({ hasText: long.backup.name })).toHaveCount(1);
    await look(`Restore ${long.backup.name}`, "Restore this backup?", [long.backup.name]);
    await look(`Delete ${long.backup.name}`, "Delete this backup?", [long.backup.name]);

    await page.goto("/settings/root-folders");
    await look(`Remove ${long.folder.path}`, "Remove this root folder?", [long.folder.path]);
    // A folder that is not there is refused, with its whole path in the refusal, while the form is still open.
    const missing = `${long.folder.path}/${unbroken("missing")}`;
    await page.getByTestId("folders-movies").getByRole("button", { name: "Add folder for movies" }).click();
    const form = page.getByRole("dialog", { name: "Add a root folder" });
    await form.getByLabel("Path").fill(missing);
    await form.getByLabel("Name").fill(unbroken("Name"));
    await form.getByRole("button", { name: "Add folder" }).click();
    await expect(refused(page, missing)).toBeVisible();
    await fits("the refusal of a folder that is not there");
    await expect(refused(page, missing)).toBeInViewport({ ratio: 1 });
    await form.getByRole("button", { name: "Cancel" }).click();

    // And one that is there is added, and said to have been.
    const added = mediaFolder(info, `${unbroken("added")}/${unbroken("inside")}`);
    await page.getByTestId("folders-movies").getByRole("button", { name: "Add folder for movies" }).click();
    await form.getByLabel("Path").fill(added);
    await form.getByRole("button", { name: "Add folder" }).click();
    await expect(form).toBeHidden();
    await expect(said(page, `${added} was added`)).toBeVisible();
    await fits("the message that a folder was added");
    await expect(said(page, `${added} was added`)).toBeInViewport({ ratio: 1 });
    const stored = (await api(request).get<{ id: number; path: string }[]>("/rootfolder")).find((candidate) => candidate.path === added);
    await api(request).delete(`/rootfolder/${stored?.id}`);
  } finally {
    await long.remove();
  }
});
