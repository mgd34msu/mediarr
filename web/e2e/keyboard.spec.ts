import { type APIRequestContext, expect, type Locator, type Page, test, type TestInfo } from "@playwright/test";
import { addressOf, headingOf, PAGES } from "./pages";
import { api, ended, mediaFolder, onPhone, queuedBy, rows, said, seedTitle, type Seeded, unique } from "./support";

// The whole application with the keyboard alone, at each size: every page is reached from
// another one with Tab and Enter, and what the page is for is done with Tab, Shift+Tab,
// Enter, Space and Escape (and, where something has to be written, by writing it). At every
// stop on the way the thing that has the keyboard is shown to have it, inside the window
// and with nothing over it.

/** What is wrong with how the thing that has the keyboard is shown; nothing when it is shown well. `nowhere` when the browser itself has the keyboard. */
async function focusProblems(page: Page): Promise<string[] | "nowhere"> {
  return page.evaluate(() => {
    const active = document.activeElement;
    if (!active || active === document.body) return "nowhere";
    const name = (element: Element) => `<${element.tagName.toLowerCase()}> ${(element.getAttribute("aria-label") ?? element.textContent ?? "").trim().slice(0, 40)}`;
    const problems: string[] = [];
    if (!active.matches(":focus-visible")) problems.push(`${name(active)} is not marked as having the keyboard`);
    // The box that shows it: the thing itself, or what stands for it on screen where the thing
    // is kept out of sight (the track of a switch).
    const shown = [active, active.nextElementSibling, active.closest("label")].find((candidate) => {
      if (!candidate) return false;
      const style = getComputedStyle(candidate);
      const box = candidate.getBoundingClientRect();
      return style.outlineStyle !== "none" && Number.parseFloat(style.outlineWidth) >= 2 && box.width >= 8 && box.height >= 8;
    });
    if (!shown) return [...problems, `${name(active)} has no outline that shows it`];
    const box = shown.getBoundingClientRect();
    if (box.top < -1 || box.left < -1 || box.bottom > window.innerHeight + 1 || box.right > window.innerWidth + 1) {
      return [...problems, `${name(active)} is not inside the window (${Math.round(box.left)},${Math.round(box.top)} to ${Math.round(box.right)},${Math.round(box.bottom)} of ${window.innerWidth},${window.innerHeight})`];
    }
    const over = document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2);
    const label = shown.closest("label");
    if (!over || !(shown.contains(over) || (label !== null && label.contains(over)))) problems.push(`${name(active)} is under ${over ? name(over) : "nothing that can be pressed"}`);
    return problems;
  });
}

/**
 * Fails, saying why, unless the thing that has the keyboard is shown to have it. Returns
 * whether the browser itself has the keyboard, which the page cannot show.
 */
async function shownWell(page: Page): Promise<boolean> {
  let found: string[] | "nowhere" = [];
  const look = async () => {
    found = await focusProblems(page);
    return found === "nowhere" ? [] : found;
  };
  // A stop may still be moving into view when it is first looked at.
  await expect.poll(look, { timeout: 3000 }).toEqual([]).catch(() => undefined);
  const outside = (found as string[] | "nowhere") !== "nowhere" && (found as string[]).some((problem) => problem.includes("is not inside the window"));
  if (outside) {
    // What other tests add to the server shows on this page as it happens and can push a
    // stop out of sight after it was reached. The keyboard reaches it again; this time it
    // must be brought into sight.
    await page.keyboard.press("Shift+Tab");
    await page.keyboard.press("Tab");
  }
  await expect.poll(look).toEqual([]);
  return (found as string[] | "nowhere") === "nowhere";
}

/** Presses Tab (or Shift+Tab) until `target` has the keyboard, checking at every stop that the stop is shown. */
async function tabTo(page: Page, target: Locator, back = false): Promise<void> {
  let nowhere = 0;
  for (let press = 0; press < 400; press += 1) {
    if ((await target.count()) === 1 && (await target.evaluate((element) => element === document.activeElement))) return;
    await page.keyboard.press(back ? "Shift+Tab" : "Tab");
    const lost = await shownWell(page);
    // Past the last thing on the page the browser's own controls have their turn, once.
    nowhere = lost ? nowhere + 1 : 0;
    expect(nowhere, "the keyboard is lost: Tab leads nowhere").toBeLessThan(3);
  }
  throw new Error(`Tab did not reach ${String(target)}`);
}

/** Goes past everything on the page that Tab stops at, once round, checking each stop. Returns how many there were. */
async function tabThrough(page: Page): Promise<number> {
  // To the end of the page first, past which the browser has the keyboard: the next Tab
  // from there goes to the first thing on the page.
  for (let press = 0; ; press += 1) {
    if (press >= 400) throw new Error("Tab never reached the end of the page");
    await page.keyboard.press("Tab");
    if (await shownWell(page)) break;
  }
  const seen = new Set<string>();
  for (let press = 0; press < 400; press += 1) {
    await page.keyboard.press("Tab");
    const lost = await shownWell(page);
    if (lost) {
      if (seen.size > 0) return seen.size;
      continue;
    }
    // Each stop is told apart by a mark of its own, not by its place on the page: what other
    // tests change on the server shows here too, and moves everything after it.
    const stop = await page.evaluate(() => {
      const active = document.activeElement;
      if (!(active instanceof HTMLElement || active instanceof SVGElement)) return "something without a mark";
      active.dataset.stop ??= String(document.querySelectorAll("[data-stop]").length + 1);
      return active.dataset.stop;
    });
    if (seen.has(stop)) return seen.size;
    seen.add(stop);
  }
  throw new Error("Tab never came round");
}

/** Follows a link of the main navigation with the keyboard, the way this size has it. */
async function follow(page: Page, name: string): Promise<void> {
  const main = page.getByRole("navigation", { name: "Main" });
  if (!onPhone(page)) {
    await tabTo(page, main.getByRole("link", { name: new RegExp(`^${name}`) }));
    await page.keyboard.press("Enter");
    return;
  }
  const inBar = main.getByRole("link", { name, exact: true });
  if ((await inBar.count()) > 0) {
    await tabTo(page, inBar);
    await page.keyboard.press("Enter");
    return;
  }
  await tabTo(page, main.getByRole("button", { name: "More" }));
  await page.keyboard.press("Enter");
  const more = page.getByRole("dialog", { name: "More" });
  await expect(more).toBeVisible();
  await tabTo(page, more.getByRole("link", { name: new RegExp(`^${name}`) }));
  await page.keyboard.press("Enter");
  await expect(more).toBeHidden();
}

/** Follows one of the tabs of a section with the keyboard. */
async function tab(page: Page, section: string, name: string): Promise<void> {
  await expect(page.getByRole("heading", { name: section, level: 1 })).toBeVisible();
  await tabTo(page, page.getByRole("navigation", { name: `${section} pages` }).getByRole("link", { name, exact: true }));
  await page.keyboard.press("Enter");
}

/** Writes into the field that has the keyboard, in place of what it holds. */
async function write(page: Page, text: string): Promise<void> {
  await page.keyboard.press("ControlOrMeta+A");
  await page.keyboard.type(text);
}

interface Given {
  page: Page;
  request: APIRequestContext;
  info: TestInfo;
  movie: Seeded;
}

/** For every address in the list of pages: how it is reached from another page, and what is done there. */
const WAYS: Record<(typeof PAGES)[number]["address"], { from: string; reach: (given: Given) => Promise<void>; use: (given: Given) => Promise<void> }> = {
  "/": {
    from: "/settings/tags",
    reach: ({ page }) => follow(page, "Home"),
    use: async ({ page }) => {
      // A part of the library is opened from its card.
      await tabTo(page, page.getByTestId("area-card-movies"));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
      await expect(page.getByRole("main")).toBeFocused();
    },
  },
  "/movies": {
    from: "/",
    reach: ({ page }) => follow(page, "Movies"),
    use: async ({ page, movie }) => {
      // A title is searched for.
      await tabTo(page, page.getByRole("searchbox", { name: "Search movies" }));
      await write(page, movie.name);
      await page.keyboard.press("Enter");
      await expect(rows(page, "Movies")).toHaveCount(1);
      await expect(rows(page, "Movies")).toContainText(movie.name);
    },
  },
  "/tv": {
    from: "/",
    reach: ({ page }) => follow(page, "TV"),
    use: async ({ page }) => {
      const nothing = unique("nothing");
      await tabTo(page, page.getByRole("searchbox", { name: "Search tv" }));
      await write(page, nothing);
      await page.keyboard.press("Enter");
      await expect(page.getByText(`Nothing matches “${nothing}”`)).toBeVisible();
    },
  },
  "/music": {
    from: "/",
    reach: ({ page }) => follow(page, "Music"),
    use: async ({ page }) => {
      const nothing = unique("nothing");
      await tabTo(page, page.getByRole("searchbox", { name: "Search music" }));
      await write(page, nothing);
      await page.keyboard.press("Enter");
      await expect(page.getByText(`Nothing matches “${nothing}”`)).toBeVisible();
    },
  },
  "/movies/$movie": {
    from: "/",
    reach: async ({ page, movie }) => {
      await follow(page, "Movies");
      await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
      await tabTo(page, page.getByRole("searchbox", { name: "Search movies" }));
      await write(page, movie.name);
      await page.keyboard.press("Enter");
      await expect(rows(page, "Movies")).toHaveCount(1);
      await tabTo(page, rows(page, "Movies").getByRole("link", { name: movie.name }));
      await page.keyboard.press("Enter");
    },
    use: async ({ page, request, movie }) => {
      // A tag is put on the title: a dialog opened, a box ticked, the change saved.
      const label = unique("keyboard");
      const tag = await api(request).post<{ id: number }>("/tag", { label });
      const edit = page.getByRole("button", { name: "Edit tags" });
      await tabTo(page, edit);
      await page.keyboard.press("Enter");
      const dialog = page.getByRole("dialog", { name: `Tags of ${movie.name}` });
      await expect(dialog).toBeVisible();
      const box = dialog.getByRole("checkbox", { name: label, exact: true });
      await tabTo(page, box);
      await page.keyboard.press("Space");
      await expect(box).toBeChecked();
      await tabTo(page, dialog.getByRole("button", { name: "Save" }));
      await page.keyboard.press("Enter");
      await expect(dialog).toBeHidden();
      await expect(edit).toBeFocused();
      await expect(page.getByRole("region", { name: "Tags" })).toContainText(label);
      expect((await api(request).get<Seeded>(`/title/${movie.id}`)).tags).toEqual([tag.id]);

      // The version is set aside with its switch, and taken up again.
      const monitored = page.getByTestId("version-Standard").getByRole("switch", { name: "Monitored" });
      await tabTo(page, monitored);
      await page.keyboard.press("Space");
      await expect(monitored).not.toBeChecked();
      await expect.poll(async () => (await api(request).get<Seeded>(`/title/${movie.id}`)).versions[0]?.monitored).toBe(false);
      await page.keyboard.press("Space");
      await expect(monitored).toBeChecked();

      // A dialog is left with Escape, without a change.
      await tabTo(page, page.getByRole("button", { name: "Rename Standard" }), true);
      await page.keyboard.press("Enter");
      const renaming = page.getByRole("dialog", { name: "Rename Standard" });
      await expect(renaming.getByLabel("Name")).toBeFocused();
      await write(page, "Never saved");
      await page.keyboard.press("Escape");
      await expect(renaming).toBeHidden();
      await expect(page.getByRole("button", { name: "Rename Standard" })).toBeFocused();
      expect((await api(request).get<Seeded>(`/title/${movie.id}`)).versions.map((version) => version.name)).toEqual(["Standard"]);
    },
  },
  "/system/status": {
    from: "/",
    reach: ({ page }) => follow(page, "System"),
    use: async ({ page }) => {
      // Nothing is done on this page but reading it; its neighbours are a Tab and an Enter away, in both directions.
      await tab(page, "System", "Health");
      await expect(page).toHaveURL(/\/system\/health$/);
      await tabTo(page, page.getByRole("navigation", { name: "System pages" }).getByRole("link", { name: "Status", exact: true }));
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(/\/system\/status$/);
      await expect(page.getByRole("region", { name: "About" })).toBeVisible();
    },
  },
  "/system/health": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "System");
      await tab(page, "System", "Health");
    },
    use: async ({ page, request }) => {
      const check = page.getByRole("button", { name: "Check again" });
      await tabTo(page, check);
      const command = await queuedBy(page, /\/api\/v1\/command$/, () => page.keyboard.press("Enter"));
      expect(command.name).toBe("CheckHealth");
      expect((await ended(request, command.id)).status).toBe("completed");
      await expect(check).toBeFocused();
    },
  },
  "/system/tasks": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "System");
      await tab(page, "System", "Tasks");
    },
    use: async ({ page, request }) => {
      // A task is run now, with Space.
      await tabTo(page, page.getByRole("button", { name: "Run Check Health now" }));
      const command = await queuedBy(page, /\/api\/v1\/task\/CheckHealth\/run$/, () => page.keyboard.press("Space"));
      expect(command.name).toBe("CheckHealth");
      await expect(said(page, "Check Health was started").first()).toBeVisible();
      expect((await ended(request, command.id)).status).toBe("completed");

      // How often it runs is looked at and left as it is.
      const change = page.getByRole("button", { name: "Change how often Check Health runs" });
      await tabTo(page, change, true);
      await page.keyboard.press("Enter");
      const dialog = page.getByRole("dialog", { name: "How often Check Health runs" });
      await expect(dialog.getByLabel("Every")).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(dialog).toBeHidden();
      await expect(change).toBeFocused();
    },
  },
  "/system/queue": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "System");
      await tab(page, "System", "Queue");
    },
    use: async ({ page }) => {
      // What has run is read; from here the keyboard leads on to the log.
      await expect(rows(page, "Commands").first()).toBeVisible();
      await tabTo(page, page.getByRole("navigation", { name: "System pages" }).getByRole("link", { name: "Logs", exact: true }));
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(/\/system\/logs$/);
    },
  },
  "/system/logs": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "System");
      await tab(page, "System", "Logs");
    },
    use: async ({ page }) => {
      // The log is searched, and the question before clearing it is answered with Escape.
      await tabTo(page, page.getByRole("searchbox", { name: "Search the log" }));
      await write(page, "listening");
      await page.keyboard.press("Enter");
      await expect(page).toHaveURL(/\/system\/logs\?q=listening$/);
      const clear = page.getByRole("button", { name: "Clear" });
      await tabTo(page, clear);
      await page.keyboard.press("Enter");
      const confirm = page.getByRole("dialog", { name: "Clear the log?" });
      await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
      await page.keyboard.press("Escape");
      await expect(confirm).toBeHidden();
      await expect(clear).toBeFocused();
    },
  },
  "/system/backups": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "System");
      await tab(page, "System", "Backups");
    },
    use: async ({ page, request }) => {
      const make = page.getByRole("button", { name: "Back up now" });
      await tabTo(page, make);
      const command = await queuedBy(page, /\/api\/v1\/command$/, () => page.keyboard.press("Enter"));
      expect(command.name).toBe("Backup");
      const done = await ended(request, command.id);
      expect(done.status, done.message ?? "").toBe("completed");
      const name = /^Backup created: ([^;]+)/.exec(done.message ?? "")?.[1] ?? "no backup was named";
      await expect(rows(page, "Backups").filter({ hasText: name })).toHaveCount(1);

      // And deleted again, after the question, which starts on the answer that changes nothing.
      await tabTo(page, page.getByRole("button", { name: `Delete ${name}` }));
      await page.keyboard.press("Enter");
      const confirm = page.getByRole("dialog", { name: "Delete this backup?" });
      await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
      await tabTo(page, confirm.getByRole("button", { name: "Delete backup" }));
      await page.keyboard.press("Enter");
      await expect(confirm).toBeHidden();
      await expect(rows(page, "Backups").filter({ hasText: name })).toHaveCount(0);
      // What opened the question went with the backup: the keyboard is at the top of the page's content, not lost.
      await expect(page.getByRole("main")).toBeFocused();
    },
  },
  "/settings/general": {
    from: "/",
    reach: ({ page }) => follow(page, "Settings"),
    use: async ({ page, request }) => {
      // A value is changed, the button that saves it is reached, and the change is given up.
      // Saving with the keyboard is done on a server of its own (see the test of the URL
      // base): on this one each section belongs to a test that checks what is stored in it.
      const before = await api(request).get<{ commandHistoryDays: number }>("/settings/history");
      const section = page.getByRole("region", { name: "History" });
      const days = section.getByLabel("Days finished commands are kept");
      await tabTo(page, days);
      await write(page, String(before.commandHistoryDays + 1));
      const save = section.getByRole("button", { name: "Save" });
      await expect(save).toBeEnabled();
      await tabTo(page, save);
      await tabTo(page, section.getByRole("button", { name: "Discard" }));
      await page.keyboard.press("Enter");
      await expect(days).toHaveValue(String(before.commandHistoryDays));
      await expect(save).toBeDisabled();
      expect(await api(request).get("/settings/history")).toEqual(before);
    },
  },
  "/settings/root-folders": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "Settings");
      await tab(page, "Settings", "Root folders");
    },
    use: async ({ page, request, info }) => {
      // A folder is added through the form, and removed after the question.
      const folder = mediaFolder(info, unique("keyboard"));
      const add = page.getByTestId("folders-movies").getByRole("button", { name: "Add folder for movies" });
      await tabTo(page, add);
      await page.keyboard.press("Enter");
      const dialog = page.getByRole("dialog", { name: "Add a root folder" });
      await expect(dialog).toBeVisible();
      await tabTo(page, dialog.getByLabel("Path"));
      await write(page, folder);
      await tabTo(page, dialog.getByRole("button", { name: "Add folder" }));
      await page.keyboard.press("Enter");
      await expect(dialog).toBeHidden();
      await expect(add).toBeFocused();
      await expect(page.getByTestId("root-folder").filter({ hasText: folder })).toHaveCount(1);

      await tabTo(page, page.getByRole("button", { name: `Remove ${folder}` }));
      await page.keyboard.press("Space");
      const confirm = page.getByRole("dialog", { name: "Remove this root folder?" });
      await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
      await tabTo(page, confirm.getByRole("button", { name: "Remove folder" }));
      await page.keyboard.press("Enter");
      await expect(confirm).toBeHidden();
      await expect(page.getByTestId("root-folder").filter({ hasText: folder })).toHaveCount(0);
      await expect(page.getByRole("main")).toBeFocused();
      expect((await api(request).get<{ path: string }[]>("/rootfolder")).map((stored) => stored.path)).not.toContain(folder);
    },
  },
  "/settings/tags": {
    from: "/",
    reach: async ({ page }) => {
      await follow(page, "Settings");
      await tab(page, "Settings", "Tags");
    },
    use: async ({ page, request }) => {
      // A tag is added by writing its label and pressing Enter, and deleted after the question.
      const label = unique("keyboard");
      const add = page.getByRole("button", { name: "Add tag" });
      await tabTo(page, add);
      await page.keyboard.press("Enter");
      const dialog = page.getByRole("dialog", { name: "Add a tag" });
      await expect(dialog.getByLabel("Label")).toBeFocused();
      await write(page, label);
      await page.keyboard.press("Enter");
      await expect(dialog).toBeHidden();
      await expect(add).toBeFocused();
      await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(1);

      await tabTo(page, page.getByRole("button", { name: `Delete ${label}` }));
      await page.keyboard.press("Enter");
      const confirm = page.getByRole("dialog", { name: `Delete ${label}?` });
      await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
      await tabTo(page, confirm.getByRole("button", { name: "Delete tag" }));
      await page.keyboard.press("Enter");
      await expect(confirm).toBeHidden();
      await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(0);
      await expect(page.getByRole("main")).toBeFocused();
      expect((await api(request).get<{ label: string }[]>("/tag")).map((tag) => tag.label)).not.toContain(label);
    },
  },
  // No link leads to an address of nothing; it is come to by its address, and left with the keyboard.
  "/no-such-area": {
    from: "/no-such-area",
    reach: async () => undefined,
    use: async ({ page }) => {
      await tabTo(page, page.getByRole("link", { name: "Go to the home page" }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
    },
  },
  "/nothing/at/this/address": {
    from: "/nothing/at/this/address",
    reach: async () => undefined,
    use: async ({ page }) => {
      await tabTo(page, page.getByRole("link", { name: "Go to the home page" }));
      await page.keyboard.press("Enter");
      await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
    },
  },
};

for (const entry of PAGES) {
  test(`${entry.address} is reached and used with the keyboard alone`, async ({ page, request }, info) => {
    test.setTimeout(120_000);
    const movie = await seedTitle(request, info, "movie", { name: unique("Keyboard") });
    const given = { page, request, info, movie };
    const way = WAYS[entry.address];

    await page.goto(way.from);
    await expect(page.getByRole("heading", { level: 1 })).toBeVisible();
    await way.reach(given);
    await expect(page.getByRole("heading", { name: headingOf(entry, movie), level: 1 })).toBeVisible();
    await expect(page).toHaveURL(new RegExp(`${addressOf(entry, movie).replace(/[/]$/, "")}/?$`));

    // Everything on the page that Tab stops at is shown when it has the keyboard, inside the window.
    await expect(page.locator("[data-loading]")).toHaveCount(0);
    expect(await tabThrough(page)).toBeGreaterThan(3);

    await way.use(given);
  });
}

test("the first Tab on a page offers to skip to its content, and Enter takes the offer", async ({ page }) => {
  await page.goto("/system/tasks");
  await expect(page.getByRole("heading", { name: "System", level: 1 })).toBeVisible();
  await page.keyboard.press("Tab");
  const skip = page.getByRole("link", { name: "Skip to the content" });
  await expect(skip).toBeFocused();
  expect(await focusProblems(page)).toEqual([]);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
  // The next stop is in the content, not back in the navigation.
  await page.keyboard.press("Tab");
  expect(await page.evaluate(() => document.querySelector("main")?.contains(document.activeElement))).toBe(true);
});
