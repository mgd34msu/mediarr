import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { api, expectAccessible, mediaFolder, overflow, refused, rootFolder, said, type Seeded, unique } from "./support";

interface StoredFolder {
  id: number;
  mediaType: string;
  path: string;
  name: string;
  accessible: boolean;
  freeSpace: number | null;
  unmappedFolders: { name: string; path: string }[];
}

test("a folder on disk becomes a root folder, with its free space and the folders in it that belong to nothing", async ({ page, request }, info) => {
  const folder = mediaFolder(info, unique("films"));
  mkdirSync(join(folder, "Some Film (1999)"));
  mkdirSync(join(folder, "Another Film (2001)"));

  await page.goto("/settings/root-folders");
  const movies = page.getByTestId("folders-movies");
  await movies.getByRole("button", { name: "Add folder for movies" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a root folder" });
  await expect(dialog.getByLabel("Holds")).toHaveValue("movie");
  await expect(dialog.getByRole("button", { name: "Add folder" })).toBeDisabled();
  await dialog.getByLabel("Path").fill(folder);
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await dialog.getByRole("button", { name: "Add folder" }).click();
  await expect(dialog).toBeHidden();
  await expect(said(page, `${folder} was added`)).toBeVisible();

  const row = movies.getByTestId("root-folder").filter({ hasText: folder });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText(/\d (B|KB|MB|GB|TB|PB) free of [\d.,]+ (B|KB|MB|GB|TB|PB)/);
  await expect(row).not.toContainText("Cannot be reached");
  const inside = row.getByText("2 folders in it belong to nothing in the library");
  await inside.click();
  await expect(row.getByRole("listitem")).toHaveText(["Another Film (2001)", "Some Film (1999)"]);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  const stored = (await api(request).get<StoredFolder[]>("/rootfolder")).find((candidate) => candidate.path === folder);
  expect(stored).toMatchObject({ mediaType: "movie", accessible: true });
  expect(stored?.freeSpace ?? 0).toBeGreaterThan(0);
  const detail = await api(request).get<StoredFolder>(`/rootfolder/${stored?.id}`);
  expect(detail.unmappedFolders.map((unmapped) => unmapped.name)).toEqual(["Another Film (2001)", "Some Film (1999)"]);

  // A folder that a version in the library lives in belongs to something, and is no longer listed.
  await api(request).post<Seeded>("/title", {
    mediaType: "movie",
    foreignId: unique("id"),
    name: unique("Some Film"),
    versions: [{ name: "Standard", rootFolderId: stored?.id, folder: "Some Film (1999)" }],
  });
  await expect(row.getByText("1 folder in it belongs to nothing in the library")).toBeVisible();
  await expect(row.getByRole("listitem")).toHaveText(["Another Film (2001)"]);
});

test("a folder for another media type is added under the name it is given", async ({ page, request }, info) => {
  const folder = mediaFolder(info, unique("shows"));
  const name = unique("Shows");
  await page.goto("/settings/root-folders");
  await page.getByTestId("folders-movies").getByRole("button", { name: "Add folder for movies" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a root folder" });
  await dialog.getByLabel("Holds").selectOption({ label: "TV" });
  await dialog.getByLabel("Path").fill(`  ${folder}/  `);
  await dialog.getByLabel("Name").fill(name);
  await dialog.getByLabel("Name").press("Enter");
  await expect(dialog).toBeHidden();

  const row = page.getByTestId("folders-tv").getByTestId("root-folder").filter({ hasText: folder });
  await expect(row).toContainText(name);
  await expect(page.getByTestId("folders-movies").getByTestId("root-folder").filter({ hasText: folder })).toHaveCount(0);
  const stored = (await api(request).get<StoredFolder[]>("/rootfolder?mediaType=series")).find((candidate) => candidate.path === folder);
  expect(stored).toMatchObject({ mediaType: "series", name });
});

test("a path that is not a full path, or that is not there, is refused with the server's reason and nothing is added", async ({ page, request }, info) => {
  const missing = join(mediaFolder(info, unique("parent")), "not-there");
  const relative = `${unique("relative")}/path`;
  await page.goto("/settings/root-folders");
  await page.getByTestId("folders-music").getByRole("button", { name: "Add folder for music" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a root folder" });

  await dialog.getByLabel("Path").fill(relative);
  await dialog.getByRole("button", { name: "Add folder" }).click();
  await expect(refused(page, `The folder was not added. ${relative} is not an absolute path`)).toBeVisible();
  await expect(dialog).toBeVisible();

  await dialog.getByLabel("Path").fill(missing);
  await dialog.getByRole("button", { name: "Add folder" }).click();
  await expect(refused(page, `The folder was not added. ${missing} cannot be used`)).toBeVisible();
  await expect(dialog).toBeVisible();
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);

  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByTestId("root-folder").filter({ hasText: missing })).toHaveCount(0);
  const paths = (await api(request).get<StoredFolder[]>("/rootfolder")).map((folder) => folder.path);
  expect(paths).not.toContain(missing);
  expect(paths.filter((path) => path.includes(relative))).toEqual([]);
  expect(existsSync(missing)).toBe(false);
});

test("removing a root folder asks first, and what is in the library and on disk stays", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "movie");
  const title = await api(request).post<Seeded>("/title", {
    mediaType: "movie",
    foreignId: unique("id"),
    name: unique("Kept Film"),
    versions: [{ name: "Standard", rootFolderId: folder.id }],
  });
  const path = title.versions[0]?.path;
  expect(path).toContain(folder.path);

  await page.goto("/settings/root-folders");
  const row = page.getByTestId("folders-movies").getByTestId("root-folder").filter({ hasText: folder.path });
  await row.getByRole("button", { name: `Remove ${folder.path}` }).click();
  const confirm = page.getByRole("dialog", { name: "Remove this root folder?" });
  await expect(confirm).toContainText(
    `Mediarr stops putting new additions into ${folder.path}. The folder and everything in it stay on disk, and what is already in the library keeps its place.`,
  );
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  await expect(row).toHaveCount(1);
  expect((await api(request).get<StoredFolder>(`/rootfolder/${folder.id}`)).path).toBe(folder.path);

  await row.getByRole("button", { name: `Remove ${folder.path}` }).click();
  await confirm.getByRole("button", { name: "Remove folder" }).click();
  await expect(confirm).toBeHidden();
  await expect(said(page, `${folder.path} was removed`)).toBeVisible();
  await expect(row).toHaveCount(0);

  expect((await request.get(`/api/v1/rootfolder/${folder.id}`)).status()).toBe(404);
  const kept = await api(request).get<Seeded>(`/title/${title.id}`);
  expect(kept.versions.map((version) => version.path)).toEqual([path]);
  expect(existsSync(folder.path)).toBe(true);
});

test("a root folder added or removed elsewhere shows without reloading", async ({ page, request }, info) => {
  await page.goto("/settings/root-folders");
  const music = page.getByTestId("folders-music");
  await expect(music.getByRole("heading", { name: "Music", level: 2 })).toBeVisible();

  const folder = await rootFolder(request, info, "artist");
  const row = music.getByTestId("root-folder").filter({ hasText: folder.path });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("free of");

  await api(request).delete(`/rootfolder/${folder.id}`);
  await expect(row).toHaveCount(0);
});
