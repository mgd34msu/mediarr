import { expect, type Page, test } from "@playwright/test";
import { api, expectAccessible, overflow, refused, rootFolder, rows, said, type Seeded, seedTitle, unique } from "./support";

interface Listed {
  total: number;
  records: { id: number; name: string }[];
}

/** Types into the search field of a library and submits it. */
async function search(page: Page, label: string, text: string): Promise<void> {
  const box = page.getByRole("searchbox", { name: label });
  await box.fill(text);
  await box.press("Enter");
}

test("a movie in the library is listed, found by searching, and opens", async ({ page, request }, info) => {
  // Its name begins with an article, which it is not sorted by but is found by.
  const name = unique("The Heat");
  const movie = await seedTitle(request, info, "movie", { name, year: 1995 });

  await page.goto("/movies");
  await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
  await search(page, "Search movies", name.toUpperCase());
  await expect.poll(() => Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ q: name.toUpperCase() });
  const found = rows(page, "Movies");
  await expect(found).toHaveCount(1);
  await expect(found).toContainText(name);
  await expect(found).toContainText("1995");
  await expect(found).toContainText("Standard, monitored");
  await expect(page.getByText("1 movie", { exact: true })).toBeVisible();
  const listed = await api(request).get<Listed>(`/library/movie?search=${encodeURIComponent(name)}`);
  expect(listed.records.map((record) => record.id)).toEqual([movie.id]);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  const nothing = unique("nothing");
  await search(page, "Search movies", nothing);
  await expect(page.getByText(`Nothing matches “${nothing}”`)).toBeVisible();
  await expect(page.getByText("0 movies", { exact: true })).toBeVisible();
  await expectAccessible(page);
  await page.goBack();
  await expect(page.getByRole("searchbox", { name: "Search movies" })).toHaveValue(name.toUpperCase());

  await found.getByRole("link", { name }).click();
  await expect(page).toHaveURL(new RegExp(`/movies/${movie.id}$`));
  await expect(page.getByRole("heading", { name: `${name} (1995)`, level: 1 })).toBeVisible();
  await expect(page).toHaveTitle(`${name} · Movies · Mediarr`);
  await expect(page.getByTestId("version-Standard")).toContainText(movie.versions[0]?.path ?? "no path");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await page.getByRole("main").getByRole("link", { name: "Movies", exact: true }).click();
  await expect(page).toHaveURL(/\/movies$/);
  await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
});

test("more titles than fit on a page are paged through, and the address says where one is", async ({ page, request }, info) => {
  const prefix = unique("Paged");
  const folder = await rootFolder(request, info, "movie");
  const names = Array.from({ length: 55 }, (_, index) => `${prefix} ${String(index + 1).padStart(2, "0")}`);
  for (let start = 0; start < names.length; start += 11) {
    await Promise.all(names.slice(start, start + 11).map((name) => seedTitle(request, info, "movie", { name, rootFolderId: folder.id })));
  }

  await page.goto(`/movies?q=${prefix}`);
  const listed = rows(page, "Movies");
  const pages = page.getByRole("navigation", { name: "Pages" });
  await expect(listed).toHaveCount(50);
  await expect(listed.first()).toContainText(`${prefix} 01`);
  await expect(page.getByText("55 movies", { exact: true })).toBeVisible();
  await expect(pages).toContainText("1 to 50 of 55");
  await expect(pages).toContainText("1 / 2");
  await expect(pages.getByRole("button", { name: "Previous page" })).toBeDisabled();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await pages.getByRole("button", { name: "Next page" }).click();
  await expect(listed).toHaveCount(5);
  await expect(pages).toContainText("51 to 55 of 55");
  await expect(pages.getByRole("button", { name: "Next page" })).toBeDisabled();
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ page: "2", q: prefix });
  const second = await api(request).get<Listed>(`/library/movie?search=${prefix}&page=2&pageSize=50`);
  expect(second.records.map((record) => record.name)).toEqual(names.slice(50));
  for (const name of names.slice(50)) await expect(listed.filter({ hasText: name })).toHaveCount(1);

  // The address is the whole of where one is: loading it again shows the same page.
  await page.reload();
  await expect(listed).toHaveCount(5);
  await expect(listed.last()).toContainText(`${prefix} 55`);
  await expect(page.getByRole("searchbox", { name: "Search movies" })).toHaveValue(prefix);
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ page: "2", q: prefix });

  await pages.getByRole("button", { name: "Previous page" }).click();
  await expect(listed).toHaveCount(50);
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ q: prefix });

  // A new search starts at its first page.
  await pages.getByRole("button", { name: "Next page" }).click();
  await expect(listed).toHaveCount(5);
  await search(page, "Search movies", `${prefix} 5`);
  await expect(listed).toHaveCount(6);
  await expect(pages).toHaveCount(0);
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ q: `${prefix} 5` });

  // A page past the end is not an empty screen: the address is put right, to the last page there is.
  await page.goto(`/movies?q=${prefix}&page=9`);
  await expect(listed).toHaveCount(5);
  await expect(pages).toContainText("51 to 55 of 55");
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ page: "2", q: prefix });
  // And when the last page empties while it is shown, the one before it takes its place.
  for (const record of second.records) await api(request).delete(`/title/${record.id}`);
  await expect(listed).toHaveCount(50);
  await expect(page.getByText("50 movies", { exact: true })).toBeVisible();
  await expect(pages).toHaveCount(0);
  expect(Object.fromEntries(new URL(page.url()).searchParams)).toEqual({ q: prefix });
  expect((await api(request).get<Listed>(`/library/movie?search=${prefix}`)).total).toBe(50);
});

test("an area with nothing in it says so", async ({ page, request }) => {
  // No test adds an artist: music is the area that stays empty on the server the tests share.
  expect((await api(request).get<Listed>("/library/artist")).total).toBe(0);
  await page.goto("/music");
  await expect(page.getByRole("heading", { name: "Music", level: 1 })).toBeVisible();
  await expect(page.getByText("No artists yet")).toBeVisible();
  await expect(page.getByText("Artists that are added to the library are listed here.")).toBeVisible();
  await expect(page.getByText("0 artists", { exact: true })).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Pages" })).toHaveCount(0);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("a title added or removed elsewhere shows in an open list without reloading", async ({ page, request }, info) => {
  const name = unique("Live Show");
  await page.goto(`/tv?q=${encodeURIComponent(name)}`);
  await expect(page.getByText(`Nothing matches “${name}”`)).toBeVisible();

  const series = await seedTitle(request, info, "series", { name, version: "HD" });
  const listed = rows(page, "TV");
  await expect(listed).toHaveCount(1);
  await expect(listed).toContainText(name);
  await expect(page.getByText("1 series", { exact: true })).toBeVisible();

  await api(request).delete(`/title/${series.id}`);
  await expect(page.getByText(`Nothing matches “${name}”`)).toBeVisible();
  await expect(listed).toHaveCount(0);
});

test("the tags of a title are changed on its page", async ({ page, request }, info) => {
  const [first, second] = [unique("first"), unique("second")];
  const one = await api(request).post<{ id: number }>("/tag", { label: first });
  const two = await api(request).post<{ id: number }>("/tag", { label: second });
  const name = unique("Tagged");
  const movie = await seedTitle(request, info, "movie", { name, tags: [one.id] });

  await page.goto(`/movies/${movie.id}`);
  const tags = page.getByRole("region", { name: "Tags" });
  await expect(tags).toContainText(first);
  await expect(tags).not.toContainText(second);

  await tags.getByRole("button", { name: "Edit tags" }).click();
  const dialog = page.getByRole("dialog", { name: `Tags of ${name}` });
  await expect(dialog.getByRole("checkbox", { name: first, exact: true })).toBeChecked();
  await expect(dialog.getByRole("checkbox", { name: second, exact: true })).not.toBeChecked();
  await dialog.getByRole("checkbox", { name: second, exact: true }).check();
  await dialog.getByRole("checkbox", { name: first, exact: true }).uncheck();
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toBeHidden();
  await expect(tags).toContainText(second);
  await expect(tags).not.toContainText(first);
  expect((await api(request).get<Seeded>(`/title/${movie.id}`)).tags).toEqual([two.id]);

  // Left without saving, nothing changes.
  await tags.getByRole("button", { name: "Edit tags" }).click();
  await dialog.getByRole("checkbox", { name: second, exact: true }).uncheck();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await expect(tags).toContainText(second);
  expect((await api(request).get<Seeded>(`/title/${movie.id}`)).tags).toEqual([two.id]);

  await tags.getByRole("button", { name: "Edit tags" }).click();
  await dialog.getByRole("checkbox", { name: second, exact: true }).uncheck();
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(tags).toContainText("No tags");
  expect((await api(request).get<Seeded>(`/title/${movie.id}`)).tags).toEqual([]);
});

test("versions of a title are added, renamed, set aside and removed", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "movie");
  const name = unique("Versions");
  const movie = await seedTitle(request, info, "movie", { name, rootFolderId: folder.id });
  const stored = async () => (await api(request).get<Seeded>(`/title/${movie.id}`)).versions;

  await page.goto(`/movies/${movie.id}`);
  const versions = page.getByRole("region", { name: "Versions" });
  await expect(page.getByTestId("version-Standard")).toContainText(folder.path);
  // The only version of a title cannot be taken away.
  await expect(versions.getByRole("button", { name: "Remove Standard" })).toBeDisabled();

  await versions.getByRole("button", { name: "Add version" }).click();
  const adding = page.getByRole("dialog", { name: `Add a version of ${name}` });
  await expect(adding.getByRole("button", { name: "Add version" })).toBeDisabled();
  await adding.getByLabel("Name").fill("standard");
  await expect(adding.getByRole("alert")).toHaveText("Another version of this has that name.");
  await expect(adding.getByRole("button", { name: "Add version" })).toBeDisabled();
  await adding.getByLabel("Name").fill("4K");
  await adding.getByLabel("Root folder").selectOption(String(folder.id));
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await adding.getByRole("button", { name: "Add version" }).click();
  await expect(adding).toBeHidden();
  await expect(page.getByTestId("version-4K")).toContainText(folder.path);
  expect((await stored()).map((version) => [version.name, version.rootFolderId, version.monitored])).toEqual([
    ["Standard", folder.id, true],
    ["4K", folder.id, true],
  ]);

  await versions.getByRole("button", { name: "Rename 4K" }).click();
  const renaming = page.getByRole("dialog", { name: "Rename 4K" });
  await expect(renaming.getByLabel("Name")).toHaveValue("4K");
  await renaming.getByLabel("Name").fill("UHD");
  await renaming.getByLabel("Name").press("Enter");
  await expect(renaming).toBeHidden();
  await expect(page.getByTestId("version-UHD")).toBeVisible();
  await expect(page.getByTestId("version-4K")).toHaveCount(0);
  expect((await stored()).map((version) => version.name)).toEqual(["Standard", "UHD"]);

  const monitored = page.getByTestId("version-UHD").getByRole("switch", { name: "Monitored" });
  await expect(monitored).toBeChecked();
  await page.getByTestId("version-UHD").getByText("Monitored", { exact: true }).click();
  await expect(monitored).not.toBeChecked();
  expect((await stored()).map((version) => version.monitored)).toEqual([true, false]);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await versions.getByRole("button", { name: "Remove UHD" }).click();
  const confirm = page.getByRole("dialog", { name: "Remove UHD?" });
  await expect(confirm).toContainText("Mediarr forgets this version and what it monitors. Files on disk are left as they are.");
  await expectAccessible(page);
  await confirm.getByRole("button", { name: "Remove version" }).click();
  await expect(confirm).toBeHidden();
  await expect(said(page, "UHD was removed")).toBeVisible();
  await expect(page.getByTestId("version-UHD")).toHaveCount(0);
  await expect(versions.getByRole("button", { name: "Remove Standard" })).toBeDisabled();
  expect((await stored()).map((version) => version.name)).toEqual(["Standard"]);
});

test("a version is added in the first root folder also when the folders arrive after the form was opened", async ({ page, request }, info) => {
  const movie = await seedTitle(request, info, "movie", { name: unique("Late Folders") });
  let release = (): void => undefined;
  const held = new Promise<void>((resolve) => {
    release = resolve;
  });
  await page.route(/\/api\/v1\/rootfolder$/, async (route) => {
    await held;
    await route.continue();
  });

  await page.goto(`/movies/${movie.id}`);
  await page.getByRole("button", { name: "Add version" }).click();
  const dialog = page.getByRole("dialog", { name: /^Add a version of / });
  await dialog.getByLabel("Name").fill("Late");
  await expect(dialog.getByLabel("Root folder")).toHaveCount(0);
  await expect(dialog.getByRole("button", { name: "Add version" })).toBeDisabled();

  release();
  const folder = dialog.getByLabel("Root folder");
  await expect(folder).toBeVisible();
  const chosen = await folder.inputValue();
  expect(chosen).toBe(await folder.locator("option").first().getAttribute("value"));
  await dialog.getByRole("button", { name: "Add version" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("version-Late")).toBeVisible();
  const added = (await api(request).get<Seeded>(`/title/${movie.id}`)).versions.find((version) => version.name === "Late");
  expect(added?.rootFolderId).toBe(Number(chosen));
});

test("the server's refusal to remove the last version of a title is shown, and the version stays", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "movie");
  const movie = await seedTitle(request, info, "movie", { name: unique("Last Version"), rootFolderId: folder.id });
  await api(request).post(`/title/${movie.id}/version`, { name: "Extended", rootFolderId: folder.id, folder: unique("extended") });

  await page.goto(`/movies/${movie.id}`);
  await page.getByRole("button", { name: "Remove Extended" }).click();
  const confirm = page.getByRole("dialog", { name: "Remove Extended?" });
  await expect(confirm).toBeVisible();
  // While the question is open, the other version is removed somewhere else.
  await api(request).delete(`/version/${movie.versions[0]?.id}`);
  await expect.poll(async () => (await api(request).get<Seeded>(`/title/${movie.id}`)).versions.length).toBe(1);

  await confirm.getByRole("button", { name: "Remove version" }).click();
  await expect(refused(page, "The version was not removed. this is the title's only version; delete the title to stop tracking it")).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  await expect(page.getByTestId("version-Extended")).toBeVisible();
  await expect(page.getByRole("button", { name: "Remove Extended" })).toBeDisabled();
  expect((await api(request).get<Seeded>(`/title/${movie.id}`)).versions.map((version) => version.name)).toEqual(["Extended"]);
});

test("monitoring is set per version, and a season takes its episodes with it", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "series");
  const name = unique("The Show");
  const series = await seedTitle(request, info, "series", {
    name,
    year: 2020,
    version: "HD",
    rootFolderId: folder.id,
    items: [
      {
        kind: "season",
        number: 1,
        name: "Season 1",
        children: [
          { kind: "episode", number: 1, name: "Pilot" },
          { kind: "episode", number: 2, name: "Second" },
        ],
      },
      { kind: "season", number: 2, name: "Season 2", children: [{ kind: "episode", number: 1, name: "Return" }] },
    ],
  });
  const uhd = await api(request).post<{ id: number }>(`/title/${series.id}/version`, { name: "4K", rootFolderId: folder.id, folder: unique("show-4k") });
  const hd = series.versions[0]?.id ?? 0;
  /** The versions each item is monitored in, by what the item is called. */
  const monitoring = async () => {
    const detail = await api(request).get<Seeded>(`/title/${series.id}`);
    return Object.fromEntries(detail.items.map((item) => [item.name, [...item.monitoredIn].sort((a, b) => a - b)]));
  };
  const both = [hd, uhd.id].sort((a, b) => a - b);
  expect(await monitoring()).toEqual({ "Season 1": both, Pilot: both, Second: both, "Season 2": both, Return: both });

  await page.goto(`/tv/${series.id}`);
  await expect(page.getByRole("heading", { name: `${name} (2020)`, level: 1 })).toBeVisible();
  const seasons = page.getByRole("region", { name: "Seasons" });
  await expect(seasons.getByLabel("Monitoring shown for")).toHaveValue(String(hd));
  const season = seasons.getByRole("checkbox", { name: "Monitor Season 1 in HD" });
  const pilot = seasons.getByRole("checkbox", { name: "Monitor Episode 1, Pilot, in HD" });
  const second = seasons.getByRole("checkbox", { name: "Monitor Episode 2, Second, in HD" });
  await expect(season).toBeChecked();
  await expect(pilot).toBeChecked();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  // A season folds away its episodes and brings them back.
  const fold = seasons.getByRole("button", { name: "Season 2", exact: true });
  const inSecond = seasons.getByRole("checkbox", { name: "Monitor Episode 1, Return, in HD" });
  await expect(fold).toHaveAttribute("aria-expanded", "true");
  await fold.click();
  await expect(fold).toHaveAttribute("aria-expanded", "false");
  await expect(inSecond).toBeHidden();
  await fold.click();
  await expect(inSecond).toBeVisible();

  // Taking a season out takes its episodes out, in this version only.
  await season.click();
  await expect(season).not.toBeChecked();
  await expect(pilot).not.toBeChecked();
  await expect(second).not.toBeChecked();
  await expect(seasons.getByRole("checkbox", { name: "Monitor Season 2 in HD" })).toBeChecked();
  await expect(seasons.getByRole("checkbox", { name: "Monitor Episode 1, Return, in HD" })).toBeChecked();
  expect(await monitoring()).toEqual({ "Season 1": [uhd.id], Pilot: [uhd.id], Second: [uhd.id], "Season 2": both, Return: both });

  // One episode is put back by itself.
  await second.click();
  await expect(second).toBeChecked();
  await expect(season).not.toBeChecked();
  expect(await monitoring()).toEqual({ "Season 1": [uhd.id], Pilot: [uhd.id], Second: both, "Season 2": both, Return: both });

  // The other version has kept its own.
  await seasons.getByLabel("Monitoring shown for").selectOption({ label: "4K" });
  await expect(seasons.getByRole("checkbox", { name: "Monitor Season 1 in 4K" })).toBeChecked();
  await seasons.getByRole("checkbox", { name: "Monitor Episode 1, Return, in 4K" }).click();
  await expect(seasons.getByRole("checkbox", { name: "Monitor Episode 1, Return, in 4K" })).not.toBeChecked();
  expect(await monitoring()).toEqual({ "Season 1": [uhd.id], Pilot: [uhd.id], Second: both, "Season 2": both, Return: [hd] });

  // A whole version is set aside with its switch.
  const whole = page.getByTestId("version-HD").getByRole("switch", { name: "Monitored" });
  await expect(whole).toBeChecked();
  await page.getByTestId("version-HD").getByText("Monitored", { exact: true }).click();
  await expect(whole).not.toBeChecked();
  const versions = (await api(request).get<Seeded>(`/title/${series.id}`)).versions;
  expect(versions.map((version) => [version.name, version.monitored])).toEqual([
    ["HD", false],
    ["4K", true],
  ]);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("removing a title asks first, and returns to the list without it", async ({ page, request }, info) => {
  const name = unique("Removed");
  const movie = await seedTitle(request, info, "movie", { name });

  await page.goto(`/movies/${movie.id}`);
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  const confirm = page.getByRole("dialog", { name: `Remove ${name}?` });
  await expect(confirm).toContainText("Mediarr forgets this movie, its versions and what it monitors. Files on disk are left as they are.");
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  expect((await api(request).get<Seeded>(`/title/${movie.id}`)).name).toBe(name);

  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await confirm.getByRole("button", { name: "Remove movie" }).click();
  await expect(page).toHaveURL(/\/movies$/);
  await expect(page.getByRole("heading", { name: "Movies", level: 1 })).toBeVisible();
  await expect(said(page, `${name} was removed from the library`)).toBeVisible();
  expect((await request.get(`/api/v1/title/${movie.id}`)).status()).toBe(404);

  await search(page, "Search movies", name);
  await expect(page.getByText(`Nothing matches “${name}”`)).toBeVisible();
  expect((await api(request).get<Listed>(`/library/movie?search=${name}`)).total).toBe(0);
});

test("a title that is not there, and an area that does not exist, say so under a heading", async ({ page, request }, info) => {
  await page.goto("/tv/987654321");
  await expect(page.getByRole("heading", { name: "Not found", level: 1 })).toBeVisible();
  await expect(page.getByText("This series is not in the library")).toBeVisible();
  await expect(page).toHaveTitle("Not found · TV · Mediarr");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
  await page.getByRole("link", { name: "Back to tv" }).click();
  await expect(page.getByRole("heading", { name: "TV", level: 1 })).toBeVisible();

  // A title is found only in the area of its own media type.
  const movie = await seedTitle(request, info, "movie", { name: unique("Elsewhere") });
  await page.goto(`/tv/${movie.id}`);
  await expect(page.getByRole("heading", { name: "Not found", level: 1 })).toBeVisible();
  await expect(page.getByText("There is nothing at this address")).toBeVisible();
  await expect(page).toHaveTitle("Not found · Mediarr");

  for (const nowhere of [`/${unique("area")}`, `/${unique("area")}/1`]) {
    await page.goto(nowhere);
    await expect(page.getByRole("heading", { name: "Not found", level: 1 }), nowhere).toBeVisible();
    await expect(page.getByText("There is nothing at this address"), nowhere).toBeVisible();
    await expect(page).toHaveTitle("Not found · Mediarr");
  }
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});
