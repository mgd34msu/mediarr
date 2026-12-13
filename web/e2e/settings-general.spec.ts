import { expect, test } from "@playwright/test";
import { api, expectAccessible, overflow, refused, said } from "./support";

interface BackupSettings {
  folder: string;
  intervalDays: number;
  retentionDays: number;
}

interface HistorySettings {
  commandHistoryDays: number;
}

interface LogSettings {
  fileLevel: string;
  databaseLevel: string;
  rotateSizeBytes: number;
  filesKept: number;
  databaseRetentionDays: number;
}

// Each test changes one section and no other test changes the same one, so that tests running
// at the same time on one server do not see each other's values. Each puts back what it found.

test("the sections that ship are all on the page", async ({ page, request }) => {
  expect(await api(request).get<string[]>("/settings")).toEqual(["backup", "history", "logs"]);
  await page.goto("/settings/general");
  await expect(page.getByRole("heading", { name: "Settings", level: 1 })).toBeVisible();
  // In the order of what they are called.
  await expect(page.getByRole("heading", { level: 2 })).toHaveText(["Backups", "History", "Logging"]);
  for (const section of ["backup", "history", "logs"]) {
    await expect(page.getByTestId(`settings-${section}`).getByRole("button", { name: "Save" })).toBeDisabled();
    await expect(page.getByTestId(`settings-${section}`).getByRole("button", { name: "Discard" })).toHaveCount(0);
  }
  await expect(page).toHaveTitle("General · Settings · Mediarr");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("the backup settings show what is stored, and a change that is saved is stored", async ({ page, request }) => {
  const before = await api(request).get<BackupSettings>("/settings/backup");
  const days = before.retentionDays === 40 ? 41 : 40;
  try {
    await page.goto("/settings/general");
    const section = page.getByRole("region", { name: "Backups" });
    await expect(section).toContainText("A backup holds the database and the configuration file.");
    await expect(section.getByLabel("Folder")).toHaveValue(before.folder);
    await expect(section.getByLabel("Days between scheduled backups")).toHaveValue(String(before.intervalDays));
    const kept = section.getByLabel("Days scheduled backups are kept");
    await expect(kept).toHaveValue(String(before.retentionDays));
    await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();

    await kept.fill(String(days));
    await expect(section.getByRole("button", { name: "Discard" })).toBeVisible();
    await expectAccessible(page);
    await section.getByRole("button", { name: "Save" }).click();
    await expect(said(page, "Backups settings were saved")).toBeVisible();
    await expect(section.getByRole("button", { name: "Discard" })).toHaveCount(0);
    await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();
    await expect(kept).toHaveValue(String(days));
    expect(await api(request).get<BackupSettings>("/settings/backup")).toEqual({ ...before, retentionDays: days });

    await page.reload();
    await expect(section.getByLabel("Days scheduled backups are kept")).toHaveValue(String(days));
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  } finally {
    await api(request).put("/settings/backup", before);
  }
});

test("a value that cannot be right is said to be wrong, and nothing of it is saved", async ({ page, request }) => {
  const before = await api(request).get<HistorySettings>("/settings/history");
  try {
    await page.goto("/settings/general");
    const section = page.getByRole("region", { name: "History" });
    const days = section.getByLabel("Days finished commands are kept");
    const save = section.getByRole("button", { name: "Save" });
    await expect(days).toHaveValue(String(before.commandHistoryDays));

    // Not a number at all: the page says so and does not send it.
    await days.fill("many");
    await expect(section.getByRole("alert")).toHaveText("A number.");
    await expect(days).toHaveAttribute("aria-invalid", "true");
    await expect(save).toBeDisabled();
    await days.press("Enter");
    await expectAccessible(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await days.fill("");
    await expect(section.getByRole("alert")).toHaveText("A number.");
    await expect(save).toBeDisabled();

    // A number the server does not take: its reason is shown, and what was typed stays to be corrected.
    await days.fill("0");
    await expect(section.getByRole("alert")).toHaveCount(0);
    await save.click();
    await expect(refused(page, "History settings were not saved. command history is kept for 1 to 3650 days")).toBeVisible();
    await expect(days).toHaveValue("0");
    await expectAccessible(page);
    expect(await api(request).get<HistorySettings>("/settings/history")).toEqual(before);

    // Discarding goes back to what is stored.
    await section.getByRole("button", { name: "Discard" }).click();
    await expect(days).toHaveValue(String(before.commandHistoryDays));
    await expect(save).toBeDisabled();
    await expect(section.getByRole("button", { name: "Discard" })).toHaveCount(0);
    expect(await api(request).get<HistorySettings>("/settings/history")).toEqual(before);
  } finally {
    await api(request).put("/settings/history", before);
  }
});

test("the logging settings are shown in the units a person uses, discarded, saved, and follow a change made elsewhere", async ({ page, request }) => {
  const before = await api(request).get<LogSettings>("/settings/logs");
  const megabytes = before.rotateSizeBytes / 1_048_576;
  const kept = before.filesKept === 12 ? 13 : 12;
  const fileLevel = before.fileLevel === "debug" ? "info" : "debug";
  try {
    await page.goto("/settings/general");
    const section = page.getByRole("region", { name: "Logging" });
    const size = section.getByLabel("Size at which a new log file is started, in megabytes");
    const files = section.getByLabel("Log files kept");
    const toFiles = section.getByLabel("Least serious level written to the log files");
    await expect(toFiles).toHaveValue(before.fileLevel);
    await expect(section.getByLabel("Least serious level kept in the database")).toHaveValue(before.databaseLevel);
    await expect(section).toContainText("What the Logs page shows.");
    await expect(size).toHaveValue(String(megabytes));
    await expect(files).toHaveValue(String(before.filesKept));
    await expect(section.getByLabel("Days records are kept in the database")).toHaveValue(String(before.databaseRetentionDays));

    await files.fill("999");
    await size.fill("64");
    await toFiles.selectOption(fileLevel);
    await section.getByRole("button", { name: "Discard" }).click();
    await expect(files).toHaveValue(String(before.filesKept));
    await expect(size).toHaveValue(String(megabytes));
    await expect(toFiles).toHaveValue(before.fileLevel);
    expect(await api(request).get<LogSettings>("/settings/logs")).toEqual(before);

    await files.fill(String(kept));
    await size.fill("2.5");
    await toFiles.selectOption(fileLevel);
    await files.press("Enter");
    await expect(said(page, "Logging settings were saved")).toBeVisible();
    const saved = { ...before, filesKept: kept, rotateSizeBytes: 2_621_440, fileLevel };
    expect(await api(request).get<LogSettings>("/settings/logs")).toEqual(saved);
    await expect(size).toHaveValue("2.5");
    await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await expectAccessible(page);

    // A form nobody is typing in shows what is stored, also when that changes somewhere else.
    await api(request).put("/settings/logs", { ...saved, filesKept: kept + 5 });
    await expect(files).toHaveValue(String(kept + 5));
  } finally {
    await api(request).put("/settings/logs", before);
  }
});
