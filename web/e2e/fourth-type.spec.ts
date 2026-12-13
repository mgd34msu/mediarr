import { expect, test } from "@playwright/test";
import { api, ended, expectAccessible, mediaFolder, navigate, onPhone, overflow, queuedBy, refused, rootFolder, rows, said, type Seeded, seedTitle, unique } from "./support";

// These run against the application with a media type added that nothing in the interface was
// written for, in safe mode. Whatever shows of it comes from what the server says about it.

interface Issue {
  source: string;
  level: string;
  message: string;
}

const chapters = (names: string[]) => names.map((name, index) => ({ kind: "chapter", number: index + 1, name }));

test("the fourth media type has its place in the navigation, and safe mode is said on every page", async ({ page, request }) => {
  const status = await api(request).get<{ safeMode: boolean; mediaTypes: { area: string; plural: string }[] }>("/system/status");
  expect(status.safeMode).toBe(true);
  expect(status.mediaTypes.map((type) => type.area)).toEqual(["movies", "tv", "music", "audiobooks"]);

  await page.goto("/");
  const banner = page.getByTestId("safe-mode-banner");
  await expect(banner).toContainText("Safe mode is on. Files, download clients and media servers are not changed.");
  await expect(page.getByTestId("area-card-audiobooks")).toContainText("Audiobooks");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  const main = page.getByRole("navigation", { name: "Main" });
  if (onPhone(page)) {
    // The bar holds three areas; the fourth is one press further, with the rest.
    await expect(main.getByRole("link", { name: "Audiobooks" })).toHaveCount(0);
    await main.getByRole("button", { name: "More" }).click();
    const more = page.getByRole("dialog", { name: "More" });
    await expect(more.getByRole("link", { name: "Audiobooks" })).toBeVisible();
    await expectAccessible(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.keyboard.press("Escape");
    await expect(more).toBeHidden();
  } else {
    await expect(main.getByRole("link", { name: "Audiobooks" })).toBeVisible();
  }

  await navigate(page, "Audiobooks");
  await expect(page).toHaveURL(/\/audiobooks$/);
  await expect(page.getByRole("heading", { name: "Audiobooks", level: 1 })).toBeVisible();
  await expect(page).toHaveTitle("Audiobooks · Mediarr");
  await expect(banner).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);

  await page.goto("/system/status");
  await expect(page.getByTestId("safe-mode")).toHaveText("On: files, download clients and media servers are not changed");
  await expect(page.getByRole("region", { name: "About" })).toContainText("Movies, TV, Music, Audiobooks");
  await expect(banner).toBeVisible();
  await expectAccessible(page);
});

test("its library and the page of one title work from what the server says about the type", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "audiobook");
  const name = unique("The Long Walk");
  const book = await seedTitle(request, info, "audiobook", { name, year: 1979, version: "Unabridged", rootFolderId: folder.id, items: chapters(["Opening", "The Road", "The End"]) });
  const stored = async () => api(request).get<Seeded>(`/title/${book.id}`);

  await page.goto("/audiobooks");
  const box = page.getByRole("searchbox", { name: "Search audiobooks" });
  await box.fill(name);
  await box.press("Enter");
  const listed = rows(page, "Audiobooks");
  await expect(listed).toHaveCount(1);
  await expect(listed).toContainText("1979");
  await expect(listed).toContainText("Unabridged, monitored");
  await expect(page.getByText("1 audiobook", { exact: true })).toBeVisible();
  if (!onPhone(page)) await expect(page.getByRole("columnheader", { name: "Audiobook", exact: true })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await listed.getByRole("link", { name }).click();
  await expect(page).toHaveURL(new RegExp(`/audiobooks/${book.id}$`));
  await expect(page.getByRole("heading", { name: `${name} (1979)`, level: 1 })).toBeVisible();
  await expect(page).toHaveTitle(`${name} · Audiobooks · Mediarr`);
  await expect(page.getByTestId("version-Unabridged")).toContainText(folder.path);
  await expect(page.getByTestId("version-Unabridged")).toContainText("New chapters are looked for");

  // What is below a title is called what the type calls it.
  const below = page.getByRole("region", { name: "Chapters" });
  const road = below.getByRole("checkbox", { name: "Monitor Chapter 2, The Road, in Unabridged" });
  await expect(below.getByRole("checkbox")).toHaveCount(3);
  await expect(road).toBeChecked();
  await road.click();
  await expect(road).not.toBeChecked();
  const version = book.versions[0]?.id ?? 0;
  expect(Object.fromEntries((await stored()).items.map((item) => [item.name, item.monitoredIn]))).toEqual({ Opening: [version], "The Road": [], "The End": [version] });
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await page.getByRole("button", { name: "Add version" }).click();
  const adding = page.getByRole("dialog", { name: `Add a version of ${name}` });
  await expect(adding).toContainText("for example “Unabridged” and one more");
  await adding.getByLabel("Name").fill("Abridged");
  await adding.getByLabel("Root folder").selectOption(String(folder.id));
  await expectAccessible(page);
  await adding.getByRole("button", { name: "Add version" }).click();
  await expect(adding).toBeHidden();
  await expect(page.getByTestId("version-Abridged")).toBeVisible();
  expect((await stored()).versions.map((kept) => kept.name)).toEqual(["Unabridged", "Abridged"]);
  await expect(below.getByLabel("Monitoring shown for")).toHaveValue(String(version));

  await page.getByRole("button", { name: "Remove", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: `Remove ${name}?` });
  await expect(confirm).toContainText("Mediarr forgets this audiobook, its versions and what it monitors.");
  await confirm.getByRole("button", { name: "Remove audiobook" }).click();
  await expect(page).toHaveURL(/\/audiobooks$/);
  await expect(said(page, `${name} was removed from the library`)).toBeVisible();
  expect((await request.get(`/api/v1/title/${book.id}`)).status()).toBe(404);

  await page.goto("/audiobooks/987654321");
  await expect(page.getByRole("heading", { name: "Not found", level: 1 })).toBeVisible();
  await expect(page.getByText("This audiobook is not in the library")).toBeVisible();
  await expect(page.getByRole("link", { name: "Back to audiobooks" })).toBeVisible();
});

test("a root folder for it is added on the settings page, also in safe mode", async ({ page, request }, info) => {
  const folder = mediaFolder(info, unique("shelf"));
  await page.goto("/settings/root-folders");
  const own = page.getByTestId("folders-audiobooks");
  await expect(own.getByRole("heading", { name: "Audiobooks", level: 2 })).toBeVisible();
  await own.getByRole("button", { name: "Add folder for audiobooks" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a root folder" });
  await expect(dialog.getByLabel("Holds")).toHaveValue("audiobook");
  await dialog.getByLabel("Path").fill(folder);
  await dialog.getByRole("button", { name: "Add folder" }).click();
  await expect(dialog).toBeHidden();
  await expect(own.getByTestId("root-folder").filter({ hasText: folder })).toContainText("free of");
  const kept = (await api(request).get<{ id: number; path: string; mediaType: string }[]>("/rootfolder?mediaType=audiobook")).find((candidate) => candidate.path === folder);
  expect(kept).toMatchObject({ mediaType: "audiobook" });
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("the settings it brings are on the settings page, named after their keys, and are saved", async ({ page, request }) => {
  expect(await api(request).get<string[]>("/settings")).toContain("audiobooks");
  const before = await api(request).get<{ checkHistoryDays: number }>("/settings/audiobooks");
  const days = before.checkHistoryDays === 45 ? 46 : 45;
  try {
    await page.goto("/settings/general");
    await expect(page.getByRole("heading", { level: 2 })).toHaveText(["Audiobooks", "Backups", "History", "Logging"]);
    const section = page.getByTestId("settings-audiobooks");
    const field = section.getByLabel("Check history days");
    await expect(field).toHaveValue(String(before.checkHistoryDays));
    await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await expectAccessible(page);

    // The section's own rule is the server's to know; its reason is shown.
    await field.fill("0");
    await section.getByRole("button", { name: "Save" }).click();
    await expect(refused(page, "Audiobooks settings were not saved. audiobook checks are kept for 1 to 365 days")).toBeVisible();
    expect(await api(request).get<{ checkHistoryDays: number }>("/settings/audiobooks")).toEqual(before);

    await field.fill(String(days));
    await section.getByRole("button", { name: "Save" }).click();
    await expect(said(page, "Audiobooks settings were saved")).toBeVisible();
    await expect(field).toHaveValue(String(days));
    await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(await api(request).get<{ checkHistoryDays: number }>("/settings/audiobooks")).toEqual({ checkHistoryDays: days });
  } finally {
    await api(request).put("/settings/audiobooks", before);
  }
});

test("its task is run from the tasks page like any other", async ({ page, request }, info) => {
  await seedTitle(request, info, "audiobook", { name: unique("Checked"), version: "Unabridged", items: chapters(["One", "Two"]) });
  await page.goto("/system/tasks");
  const row = rows(page, "Scheduled tasks").filter({ hasText: "Check Audiobooks" });
  await expect(row).toContainText("Every 12 hours");
  const command = await queuedBy(page, /\/api\/v1\/task\/CheckAudiobooks\/run$/, () => row.getByRole("button", { name: "Run Check Audiobooks now" }).click());
  await expect(said(page, "Check Audiobooks was started")).toBeVisible();
  const done = await ended(request, command.id);
  expect(done.status, done.message ?? "").toBe("completed");
  expect(done.message).toMatch(/^Checked \d+ audiobooks with \d+ chapters$/);

  await page.getByRole("navigation", { name: "System pages" }).getByRole("link", { name: "Queue" }).click();
  const queued = rows(page, "Commands").filter({ has: page.locator(`time[datetime="${command.queuedAt}"]`) }).filter({ hasText: "Check Audiobooks" });
  await expect(queued).toContainText("Done");
  await expect(queued).toContainText(done.message ?? "no message");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("an audiobook without chapters is a health issue, until it has one", async ({ page, request }, info) => {
  // This is the only test that adds an audiobook without chapters, so the count is its own.
  const without = (issues: Issue[]) => issues.filter((issue) => issue.source === "AudiobookChapters").map((issue) => issue.message);
  const worded = (count: number) => (count === 0 ? [] : [count === 1 ? "1 audiobook has no chapters" : `${count} audiobooks have no chapters`]);
  const found = without(await api(request).get<Issue[]>("/health"));
  const already = found[0] ? Number.parseInt(found[0], 10) : 0;
  expect(found).toEqual(worded(already));

  await page.goto("/system/health");
  const issues = page.getByRole("list", { name: "Health issues" }).getByRole("listitem");
  // Safe mode is itself worth knowing wherever health is shown.
  const safe = issues.filter({ hasText: "Safe mode is on: files, download clients and media servers are read-only" });
  await expect(safe).toContainText("Notice");
  await expect(safe).toContainText("SafeModeCheck");
  await expect(page.getByTestId("health-ok")).toHaveCount(0);

  const book = await seedTitle(request, info, "audiobook", { name: unique("Empty Book"), version: "Unabridged" });
  const message = worded(already + 1)[0] ?? "";
  const issue = issues.filter({ hasText: message });
  await expect(issue).toHaveCount(1);
  await expect(issue).toContainText("Warning");
  await expect(issue).toContainText("AudiobookChapters");
  expect(without(await api(request).get<Issue[]>("/health"))).toEqual([message]);
  if (!onPhone(page)) await expect(page.getByRole("navigation", { name: "Main" }).getByTestId("health-count")).toContainText(/\d+ health issues?/);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  // Checking again finds the same: it is the state of the library, not a moment's.
  const again = await queuedBy(page, /\/api\/v1\/command$/, () => page.getByRole("button", { name: "Check again" }).click());
  expect((await ended(request, again.id)).status).toBe("completed");
  await expect(issue).toHaveCount(1);

  await api(request).post(`/title/${book.id}/items`, { items: chapters(["The only chapter"]) });
  await expect(issue).toHaveCount(0);
  expect(without(await api(request).get<Issue[]>("/health"))).toEqual(worded(already));
  await expect(safe).toHaveCount(1);
});
