import { expect, test } from "@playwright/test";
import { api, expectAccessible, mediaFolder, overflow, realtimeSwitch, rows, unique } from "./support";

test("a tag is added, renamed and deleted", async ({ page, request }) => {
  const label = unique("tag");
  await page.goto("/settings/tags");
  await page.getByRole("button", { name: "Add tag" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a tag" });
  await expect(dialog.getByRole("button", { name: "Add tag" })).toBeDisabled();
  await dialog.getByLabel("Label").fill(label);
  await expectAccessible(page);
  await dialog.getByRole("button", { name: "Add tag" }).click();
  await expect(dialog).toBeHidden();

  const row = rows(page, "Tags").filter({ hasText: label });
  await expect(row).toContainText("Not used");
  const stored = await api(request).get<{ id: number; label: string }[]>("/tag");
  expect(stored.map((tag) => tag.label)).toContain(label);

  const renamed = `${label}-renamed`;
  await row.getByRole("button", { name: `Rename ${label}` }).click();
  const rename = page.getByRole("dialog", { name: `Rename ${label}` });
  await expect(rename.getByLabel("Label")).toHaveValue(label);
  await rename.getByLabel("Label").fill(renamed);
  await rename.getByLabel("Label").press("Enter");
  await expect(rename).toBeHidden();
  await expect(rows(page, "Tags").filter({ hasText: renamed })).toHaveCount(1);
  expect(await overflow(page)).toBeLessThanOrEqual(0);

  await rows(page, "Tags").filter({ hasText: renamed }).getByRole("button", { name: `Delete ${renamed}` }).click();
  const confirm = page.getByRole("dialog", { name: `Delete ${renamed}?` });
  await expect(confirm).toContainText("Nothing carries it.");
  await confirm.getByRole("button", { name: "Delete tag" }).click();
  await expect(page.getByRole("status").filter({ hasText: `${renamed} was deleted` })).toBeVisible();
  await expect(rows(page, "Tags").filter({ hasText: renamed })).toHaveCount(0);
  expect((await api(request).get<{ label: string }[]>("/tag")).map((tag) => tag.label)).not.toContain(renamed);
});

test("a label that is taken is refused before it is sent, and a dialog can be left without a change", async ({ page, request }) => {
  const label = unique("taken");
  await api(request).post("/tag", { label });
  await page.goto("/settings/tags");
  await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(1);

  await page.getByRole("button", { name: "Add tag" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a tag" });
  await dialog.getByLabel("Label").fill(label.toUpperCase());
  await expect(dialog.getByRole("alert")).toHaveText("There is already a tag with this label.");
  await expect(dialog.getByRole("button", { name: "Add tag" })).toBeDisabled();
  await expectAccessible(page);
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();

  await page.getByRole("button", { name: "Add tag" }).click();
  await page.getByRole("dialog", { name: "Add a tag" }).getByRole("button", { name: "Cancel" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect((await api(request).get<{ label: string }[]>("/tag")).filter((tag) => tag.label.toLowerCase() === label)).toHaveLength(1);
});

test("what changes on the server shows without reloading, also after the connection was away", async ({ page, request }) => {
  const realtime = await realtimeSwitch(page);
  await page.goto("/settings/tags");
  await expect(page.getByRole("button", { name: "Add tag" })).toBeVisible();

  const live = unique("live");
  const created = await api(request).post<{ id: number }>("/tag", { label: live });
  await expect(rows(page, "Tags").filter({ hasText: live })).toHaveCount(1);
  await api(request).put(`/tag/${created.id}`, { label: `${live}-again` });
  await expect(rows(page, "Tags").filter({ hasText: `${live}-again` })).toHaveCount(1);
  await api(request).delete(`/tag/${created.id}`);
  await expect(rows(page, "Tags").filter({ hasText: live })).toHaveCount(0);

  // Made while the page could not hear of it; shown once it is connected again.
  await realtime.drop();
  await expect(page.getByTestId("offline-notice")).toBeVisible();
  const missed = unique("missed");
  await api(request).post("/tag", { label: missed });
  realtime.restore();
  await expect(rows(page, "Tags").filter({ hasText: missed })).toHaveCount(1, { timeout: 30_000 });
});

test("a tag that is in use says by what, is not deleted, and is deleted once nothing carries it", async ({ page, request }, info) => {
  const label = unique("used");
  const tag = await api(request).post<{ id: number }>("/tag", { label });
  const folder = await api(request).post<{ id: number }>("/rootfolder", { mediaType: "movie", path: mediaFolder(info, unique("movies")) });
  const name = unique("Tagged Movie");
  const title = await api(request).post<{ id: number }>("/title", {
    mediaType: "movie",
    foreignId: unique("tmdb"),
    name,
    tags: [tag.id],
    versions: [{ name: "Standard", rootFolderId: folder.id }],
  });

  await page.goto("/settings/tags");
  const row = rows(page, "Tags").filter({ hasText: label });
  await expect(row).toContainText("1 title");
  await row.getByRole("button", { name: `Delete ${label}` }).click();
  const inUse = page.getByRole("dialog", { name: `${label} is in use` });
  await expect(inUse).toContainText("It cannot be deleted while something carries it (1 title).");
  await expect(inUse.getByRole("button", { name: "Delete tag" })).toHaveCount(0);
  await inUse.getByRole("button", { name: "Understood" }).click();
  await expect(inUse).toHaveCount(0);
  // The server says the same to a client that asks anyway.
  const refused = await request.delete(`/api/v1/tag/${tag.id}`);
  expect(refused.status()).toBe(409);
  expect((await api(request).get<{ tags: number[] }>(`/title/${title.id}`)).tags).toEqual([tag.id]);

  // Taken off the title, it can be deleted.
  await api(request).put(`/title/${title.id}/tags`, { tags: [] });
  await expect(row).toContainText("Not used");
  await row.getByRole("button", { name: `Delete ${label}` }).click();
  const confirm = page.getByRole("dialog", { name: `Delete ${label}?` });
  await expect(confirm).toContainText("Nothing carries it.");
  await confirm.getByRole("button", { name: "Delete tag" }).click();
  await expect(rows(page, "Tags").filter({ hasText: label })).toHaveCount(0);
});
