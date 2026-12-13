import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { type APIRequestContext, expect, type Locator, type Page, test, type TestInfo } from "@playwright/test";
import { api, backupArchive, expectAccessible, expectFits, onPhone, rootFolder, rows, seedTitle, unique, uploadBackup } from "./support";

// Every dialog of the application, held to what a dialog owes the person using it: opening
// it puts them inside it, Tab does not lead out of it, Escape and a press beside it close
// it, and closing it puts them back on what they opened it from. The browser provides most
// of this for its own dialog element; this is where that is checked, for each dialog, at
// each size.

interface Opened {
  /** What is pressed to open the dialog. */
  opener: Locator;
  /** The name the dialog has. */
  name: string | RegExp;
  /** What has to be done after pressing the opener before the dialog is there, for a dialog that follows another. */
  after?: () => Promise<void>;
}

interface Entry {
  /** The file the dialog is written in, below src. */
  file: string;
  /** Which of the dialogs written in that file this is: several entries may open the same one in different ways. */
  written: string;
  /** What this entry opens. */
  what: string;
  /** Whether the dialog exists at this size. A dialog that does not is checked to be out of reach. */
  existsAt?: (page: Page) => boolean;
  /** Puts the application into a state in which the dialog can be opened, and opens the page it is on. */
  arrange: (page: Page, request: APIRequestContext, info: TestInfo) => Promise<Opened>;
}

async function titlePage(page: Page, request: APIRequestContext, info: TestInfo, versions: string[] = []) {
  const folder = await rootFolder(request, info, "movie");
  const name = unique("Dialogs");
  const movie = await seedTitle(request, info, "movie", { name, rootFolderId: folder.id });
  for (const version of versions) await api(request).post(`/title/${movie.id}/version`, { name: version, rootFolderId: folder.id, folder: unique("version") });
  await page.goto(`/movies/${movie.id}`);
  await expect(page.getByRole("heading", { name, level: 1 })).toBeVisible();
  return name;
}

async function backupsPage(page: Page, request: APIRequestContext) {
  const name = `${unique("dialogs")}.zip`;
  const backup = await uploadBackup(request, name, await backupArchive(request));
  await page.goto("/system/backups");
  const row = rows(page, "Backups").filter({ hasText: name });
  await expect(row).toHaveCount(1);
  return { name, backup, row };
}

const DIALOGS: Entry[] = [
  {
    file: "app/Shell.tsx",
    written: "the rest of the navigation",
    what: "the rest of the navigation, on a phone",
    existsAt: onPhone,
    arrange: async (page) => {
      await page.goto("/");
      await expect(page.getByRole("heading", { name: "Home", level: 1 })).toBeVisible();
      return { opener: page.getByRole("navigation", { name: "Main" }).getByRole("button", { name: "More" }), name: "More" };
    },
  },
  {
    file: "app/pages/TitleDetail.tsx",
    written: "the tags of a title",
    what: "the tags of a title",
    arrange: async (page, request, info) => {
      await api(request).post("/tag", { label: unique("dialog") });
      const name = await titlePage(page, request, info);
      return { opener: page.getByRole("button", { name: "Edit tags" }), name: `Tags of ${name}` };
    },
  },
  {
    file: "app/pages/TitleDetail.tsx",
    written: "the form of a version",
    what: "the form for a new version",
    arrange: async (page, request, info) => {
      const name = await titlePage(page, request, info);
      return { opener: page.getByRole("button", { name: "Add version" }), name: `Add a version of ${name}` };
    },
  },
  {
    file: "app/pages/TitleDetail.tsx",
    written: "the form of a version",
    what: "the form that renames a version",
    arrange: async (page, request, info) => {
      await titlePage(page, request, info);
      return { opener: page.getByRole("button", { name: "Rename Standard" }), name: "Rename Standard" };
    },
  },
  {
    file: "app/pages/TitleDetail.tsx",
    written: "the question before a version is removed",
    what: "the question before a version is removed",
    arrange: async (page, request, info) => {
      await titlePage(page, request, info, ["Extended"]);
      return { opener: page.getByRole("button", { name: "Remove Extended" }), name: "Remove Extended?" };
    },
  },
  {
    file: "app/pages/TitleDetail.tsx",
    written: "the question before a title is removed",
    what: "the question before a title is removed",
    arrange: async (page, request, info) => {
      const name = await titlePage(page, request, info);
      return { opener: page.getByRole("button", { name: "Remove", exact: true }), name: `Remove ${name}?` };
    },
  },
  {
    file: "app/pages/settings/RootFolders.tsx",
    written: "the form for a root folder",
    what: "the form for a root folder",
    arrange: async (page) => {
      await page.goto("/settings/root-folders");
      return { opener: page.getByTestId("folders-tv").getByRole("button", { name: "Add folder for tv" }), name: "Add a root folder" };
    },
  },
  {
    file: "app/pages/settings/RootFolders.tsx",
    written: "the question before a root folder is removed",
    what: "the question before a root folder is removed",
    arrange: async (page, request, info) => {
      const folder = await rootFolder(request, info, "movie");
      await page.goto("/settings/root-folders");
      return { opener: page.getByRole("button", { name: `Remove ${folder.path}` }), name: "Remove this root folder?" };
    },
  },
  {
    file: "app/pages/settings/Tags.tsx",
    written: "the form of a tag",
    what: "the form for a new tag",
    arrange: async (page) => {
      await page.goto("/settings/tags");
      return { opener: page.getByRole("button", { name: "Add tag" }), name: "Add a tag" };
    },
  },
  {
    file: "app/pages/settings/Tags.tsx",
    written: "the form of a tag",
    what: "the form that renames a tag",
    arrange: async (page, request) => {
      const label = unique("dialog");
      await api(request).post("/tag", { label });
      await page.goto("/settings/tags");
      return { opener: page.getByRole("button", { name: `Rename ${label}` }), name: `Rename ${label}` };
    },
  },
  {
    file: "app/pages/settings/Tags.tsx",
    written: "the question before a tag is deleted",
    what: "the question before a tag is deleted",
    arrange: async (page, request) => {
      const label = unique("dialog");
      await api(request).post("/tag", { label });
      await page.goto("/settings/tags");
      return { opener: page.getByRole("button", { name: `Delete ${label}` }), name: `Delete ${label}?` };
    },
  },
  {
    file: "app/pages/system/Backups.tsx",
    written: "the question before a restore",
    what: "the question before a restore",
    arrange: async (page, request) => {
      const { name, row } = await backupsPage(page, request);
      return { opener: row.getByRole("button", { name: `Restore ${name}` }), name: "Restore this backup?" };
    },
  },
  {
    file: "app/pages/system/Backups.tsx",
    written: "the question before a backup is deleted",
    what: "the question before a backup is deleted",
    arrange: async (page, request) => {
      const { name, row } = await backupsPage(page, request);
      return { opener: row.getByRole("button", { name: `Delete ${name}` }), name: "Delete this backup?" };
    },
  },
  {
    file: "app/pages/system/Backups.tsx",
    written: "what a restore came to",
    what: "what a restore came to",
    arrange: async (page, request) => {
      const { name, backup, row } = await backupsPage(page, request);
      // The test answers the request for the restore in the server's place, with what the
      // server says when it has taken one on: the server these tests share is never left
      // with a restore to apply, and the test of restoring finds none but its own.
      await page.route(/\/api\/v1\/backup\/\d+\/restore$/, async (route) => {
        if (route.request().method() !== "POST") return route.continue();
        await route.fulfill({
          status: 200,
          contentType: "application/json",
          body: JSON.stringify({ backup, engine: "sqlite", restartRequired: true, pending: true, message: "The backup was checked and is ready. Restart Mediarr to replace the database with it." }),
        });
      });
      // This dialog follows the question: opening it is asking for the restore and saying yes.
      const yes = page.getByRole("dialog", { name: "Restore this backup?" }).getByRole("button", { name: "Restore", exact: true });
      return { opener: row.getByRole("button", { name: `Restore ${name}` }), name: "Restart Mediarr to finish the restore", after: () => yes.press("Enter") };
    },
  },
  {
    file: "app/pages/system/Logs.tsx",
    written: "the question before the log is cleared",
    what: "the question before the log is cleared",
    arrange: async (page) => {
      await page.goto("/system/logs");
      return { opener: page.getByRole("button", { name: "Clear" }), name: "Clear the log?" };
    },
  },
  {
    file: "app/pages/system/Tasks.tsx",
    written: "how often a task runs",
    what: "the form for how often a task runs",
    arrange: async (page) => {
      await page.goto("/system/tasks");
      return { opener: page.getByRole("button", { name: "Change how often Housekeeping runs" }), name: "How often Housekeeping runs" };
    },
  },
];

/**
 * Where the keyboard is: inside the dialog (and on which of the things in it), on the
 * browser's own controls (which the page sees as nowhere), or somewhere else on the page.
 */
async function keyboardIs(dialog: Locator): Promise<string> {
  return dialog.evaluate((element) => {
    const active = document.activeElement;
    if (!active || active === document.body) return "with the browser";
    if (element.contains(active)) {
      // Each thing is told apart by a mark of its own, not by its place among the others: the
      // dialog may gain or lose content meanwhile (a root folder added elsewhere is one more
      // choice in a list) and shift every place after it.
      if (!(active instanceof HTMLElement || active instanceof SVGElement)) return "inside, on something without a mark";
      active.dataset.stop ??= String(element.querySelectorAll("[data-stop]").length + 1);
      return `inside, on stop ${active.dataset.stop}`;
    }
    return `outside, on <${active.tagName.toLowerCase()}> ${active.getAttribute("aria-label") ?? active.textContent ?? ""}`;
  });
}

test("every dialog written in the application is in the list that is checked here", () => {
  // The files below src, other than the dialog itself and tests, with how many dialogs each writes out.
  const src = join(dirname(test.info().config.configFile ?? ""), "src");
  const files = (readdirSync(src, { recursive: true }) as string[]).map((file) => file.replaceAll("\\", "/")).filter((file) => /\.tsx$/.test(file) && !/\.test\.tsx$/.test(file) && file !== "ui/Dialog.tsx");
  expect(files.length).toBeGreaterThan(10);
  const written: Record<string, number> = {};
  for (const file of files) {
    const count = readFileSync(join(src, file), "utf8").match(/<(Dialog|ConfirmDialog)\b/g)?.length ?? 0;
    if (count > 0) written[relative(src, join(src, file)).replaceAll("\\", "/")] = count;
  }
  const listed: Record<string, number> = {};
  for (const file of new Set(DIALOGS.map((entry) => entry.file))) listed[file] = new Set(DIALOGS.filter((entry) => entry.file === file).map((entry) => entry.written)).size;
  // A dialog added to the application fails here until it is listed above, and is then held to the same rules as the others.
  expect(listed).toEqual(written);
});

for (const entry of DIALOGS) {
  test(`${entry.what}: the keyboard goes into it, stays in it, and returns to where it was opened from`, async ({ page, request }, info) => {
    const { opener, name, after } = await entry.arrange(page, request, info);
    if (entry.existsAt && !entry.existsAt(page)) {
      // Not at this size: what opens it is not there to be pressed.
      await expect(opener).toBeHidden();
      await expect(page.getByRole("dialog")).toHaveCount(0);
      return;
    }
    const dialog = page.getByRole("dialog", { name });
    const open = async (key: "Enter" | "Space") => {
      await opener.focus();
      await expect(opener).toBeFocused();
      await opener.press(key);
      await after?.();
      await expect(dialog).toBeVisible();
      // What the dialog reads for itself is there: what can be used in it is all there is going to be.
      await expect(dialog.locator("[data-loading]")).toHaveCount(0);
    };

    // Opening it puts the keyboard inside it.
    await open("Enter");
    await expect.poll(() => keyboardIs(dialog)).toMatch(/^inside/);
    await expectFits(page, `${entry.what}, open`);
    await expectAccessible(page, `${entry.what}, open`);

    // No two of its buttons have the same name: someone who hears them cannot tell such buttons apart.
    const names = await dialog.getByRole("button").evaluateAll((buttons) => buttons.map((button) => (button.getAttribute("aria-label") ?? button.textContent ?? "").trim()));
    expect(names.length).toBeGreaterThan(0);
    expect(names.filter((label, index) => names.indexOf(label) !== index), `the buttons are ${names.join(", ")}`).toEqual([]);

    // Tab goes round inside it, in both directions, and never to the page behind it.
    const stops = await dialog.locator("a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), summary").count();
    expect(stops).toBeGreaterThan(0);
    const visited = new Set<string>();
    for (const key of ["Tab", "Shift+Tab"]) {
      for (let press = 0; press < stops + 3; press += 1) {
        await page.keyboard.press(key);
        const where = await keyboardIs(dialog);
        expect(where, `after ${key}, press ${press + 1}`).toMatch(/^(inside|with the browser)/);
        if (where.startsWith("inside")) visited.add(where);
      }
    }
    // Everything in it that can be used was come past.
    expect(visited.size).toBe(stops);

    // Escape closes it, and the keyboard is back on what opened it.
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    await expect(opener).toBeFocused();

    // A press beside it closes it too, with the same return.
    await open("Space");
    const box = await dialog.boundingBox();
    if (!box) throw new Error("the dialog is not laid out");
    // Beside it: above it, whether it is a sheet that rises from the bottom or a panel in the middle.
    const beside = { x: box.x + box.width / 2, y: box.y / 2 };
    expect(beside.y, "there is room above the dialog").toBeGreaterThan(4);
    await page.mouse.click(beside.x, beside.y);
    await expect(dialog).toBeHidden();
    await expect(opener).toBeFocused();

    // So does its own way out: the first button below it where it has buttons, else the cross in its corner.
    await open("Enter");
    const below = dialog.locator("[data-dialog-footer]").getByRole("button");
    const out = (await below.count()) > 0 ? below.first() : dialog.getByRole("button", { name: "Close" });
    await out.focus();
    await page.keyboard.press("Enter");
    await expect(dialog).toBeHidden();
    await expect(opener).toBeFocused();
    await expect(page.getByRole("dialog")).toHaveCount(0);
  });
}
