import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { api, backupArchive, ended, expectAccessible, overflow, queuedBy, refused, rows, said, type StoredBackup, unique, uploadBackup } from "./support";

const listed = async (request: Parameters<typeof api>[0]) => api(request).get<StoredBackup[]>("/backup");

test("a backup made by hand appears in the list and downloads as a zip archive", async ({ page, request }) => {
  await page.goto("/system/backups");
  const command = await queuedBy(page, /\/api\/v1\/command$/, () => page.getByRole("button", { name: "Back up now" }).click());
  expect(command.name).toBe("Backup");
  await expect(said(page, "A backup is being made").first()).toBeVisible();
  const done = await ended(request, command.id);
  expect(done.status, done.message ?? "").toBe("completed");
  const name = /^Backup created: ([^;]+)/.exec(done.message ?? "")?.[1] ?? "";
  expect(name).toMatch(/^mediarr_backup_v.+\.zip$/);

  const stored = (await listed(request)).find((backup) => backup.name === name);
  expect(stored).toMatchObject({ kind: "manual" });
  expect(stored?.size ?? 0).toBeGreaterThan(0);
  // The list follows without being asked to.
  const row = rows(page, "Backups").filter({ hasText: name });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("By hand");
  await expect(row.locator(`time[datetime="${stored?.time}"]`)).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  const saving = page.waitForEvent("download");
  await row.getByRole("link", { name: `Download ${name}` }).click();
  const saved = await saving;
  expect(saved.suggestedFilename()).toBe(name);
  const bytes = readFileSync(await saved.path());
  expect(bytes.subarray(0, 2).toString("latin1")).toBe("PK");
  expect(bytes.length).toBe(stored?.size);
});

test("an archive chosen on the page is kept as a backup, and a file that is not one is refused", async ({ page, request }) => {
  const archive = await backupArchive(request);
  const name = `${unique("uploaded")}.zip`;
  const garbage = `${unique("garbage")}.zip`;

  await page.goto("/system/backups");
  const choosing = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Upload a backup" }).click();
  await (await choosing).setFiles({ name, mimeType: "application/zip", buffer: archive });
  await expect(said(page, `${name} was uploaded`)).toBeVisible();
  const row = rows(page, "Backups").filter({ hasText: name });
  await expect(row).toHaveCount(1);
  await expect(row).toContainText("By hand");
  const stored = (await listed(request)).find((backup) => backup.name === name);
  expect(stored).toMatchObject({ kind: "manual", size: archive.length });
  // What was kept is the archive, whole: the server reads it and says what it holds.
  const version = (await api(request).get<{ version: string }>("/system/status")).version;
  expect((await api(request).get<{ manifest: { version: string } }>(`/backup/${stored?.id}`)).manifest.version).toBe(version);

  await page.getByLabel("Backup file to upload").setInputFiles({ name: garbage, mimeType: "application/zip", buffer: Buffer.from("this is not a zip archive") });
  await expect(refused(page, "The file was not accepted.")).toBeVisible();
  await expect(rows(page, "Backups").filter({ hasText: garbage })).toHaveCount(0);
  expect((await listed(request)).filter((backup) => backup.name === garbage)).toEqual([]);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("a restore waits for a restart, says so wherever the backups are shown, and can be called off", async ({ page, request }) => {
  const name = `${unique("restored")}.zip`;
  const backup = await uploadBackup(request, name, await backupArchive(request));
  const waiting = async () => (await api(request).get<{ backup: string } | null>("/backup/restore")) ?? null;
  // No other test asks for a restore: the one that waits is this one's.
  expect(await waiting()).toBeNull();

  try {
    await page.goto("/system/backups");
    const row = rows(page, "Backups").filter({ hasText: name });
    await row.getByRole("button", { name: `Restore ${name}` }).click();
    const confirm = page.getByRole("dialog", { name: "Restore this backup?" });
    await expect(confirm).toContainText(`Everything in the database is replaced by what ${name} holds`);
    await expect(confirm).toContainText("What changed since then is lost. Mediarr has to be restarted afterwards.");
    await expectAccessible(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await confirm.getByRole("button", { name: "Cancel" }).click();
    await expect(confirm).toBeHidden();
    expect(await waiting()).toBeNull();
    await expect(page.getByTestId("pending-restore")).toHaveCount(0);

    await row.getByRole("button", { name: `Restore ${name}` }).click();
    await confirm.getByRole("button", { name: "Restore", exact: true }).click();
    const outcome = page.getByRole("dialog", { name: "Restart Mediarr to finish the restore" });
    await expect(outcome.getByTestId("restore-outcome")).toHaveText("The backup was checked and is ready. Restart Mediarr to replace the database with it.");
    await expectAccessible(page);
    await outcome.getByRole("button", { name: "Close" }).last().click();
    await expect(outcome).toBeHidden();

    const banner = page.getByTestId("pending-restore");
    await expect(banner).toContainText("A restore is waiting for a restart");
    await expect(banner).toContainText(`The data from ${name} replaces the current data the next time Mediarr starts. Until then nothing has changed.`);
    expect(await waiting()).toMatchObject({ backup: name });
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await expectAccessible(page);
    // It waits on the server, not in the page.
    await page.reload();
    await expect(banner).toContainText(name);

    await banner.getByRole("button", { name: "Call it off" }).click();
    await expect(said(page, "The restore was called off")).toBeVisible();
    await expect(banner).toHaveCount(0);
    expect(await waiting()).toBeNull();
  } finally {
    // Whatever happened above, the server the tests share is never left with a restore to apply.
    await api(request).delete("/backup/restore");
  }
  expect((await listed(request)).map((kept) => kept.id)).toContain(backup.id);
});

test("a backup that arrives from elsewhere is listed without reloading, and is deleted after asking", async ({ page, request }) => {
  const archive = await backupArchive(request);
  await page.goto("/system/backups");
  await expect(page.getByRole("button", { name: "Back up now" })).toBeVisible();

  const name = `${unique("deleted")}.zip`;
  const backup = await uploadBackup(request, name, archive);
  const row = rows(page, "Backups").filter({ hasText: name });
  await expect(row).toHaveCount(1);

  await row.getByRole("button", { name: `Delete ${name}` }).click();
  const confirm = page.getByRole("dialog", { name: "Delete this backup?" });
  await expect(confirm).toContainText(`${name} is deleted from the backup folder. This cannot be undone.`);
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  expect((await listed(request)).map((kept) => kept.id)).toContain(backup.id);

  await row.getByRole("button", { name: `Delete ${name}` }).click();
  await confirm.getByRole("button", { name: "Delete backup" }).click();
  await expect(confirm).toBeHidden();
  await expect(said(page, `${name} was deleted`)).toBeVisible();
  await expect(row).toHaveCount(0);
  expect((await listed(request)).map((kept) => kept.id)).not.toContain(backup.id);
  expect((await request.get(`/api/v1/backup/${backup.id}/download`)).status()).toBe(404);
});
