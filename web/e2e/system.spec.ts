import { mkdirSync, rmdirSync } from "node:fs";
import { expect, test } from "@playwright/test";
import { api, backupArchive, ended, expectAccessible, onPhone, overflow, queuedBy, type RanCommand, rootFolder, rows, said, unique, uploadBackup } from "./support";

interface Status {
  version: string;
  safeMode: boolean;
  readOnlyServices: string[];
  startedAt: string;
  os: string;
  arch: string;
  databaseEngine: string;
  databaseVersion: string;
  dataDir: string;
  urlBase: string;
  mediaTypes: { plural: string }[];
}

interface Task {
  name: string;
  label: string;
  intervalSecs: number;
  minIntervalSecs: number;
  lastExecution: string | null;
  lastStart: string | null;
  lastDurationMs: number | null;
  nextExecution: string | null;
}

interface Issue {
  source: string;
  level: string;
  message: string;
}

interface LogRecord {
  level: string;
  message: string;
  fields: Record<string, unknown>;
}

test("the status page says what the server says about itself", async ({ page, request }) => {
  const status = await api(request).get<Status>("/system/status");
  const disks = await api(request).get<{ label: string; path: string }[]>("/diskspace");
  expect(status.databaseEngine).toBe("sqlite");
  expect(status.safeMode).toBe(false);

  await page.goto("/system/status");
  const about = page.getByRole("region", { name: "About" });
  await expect(about.getByTestId("version")).toHaveText(status.version);
  await expect(about.getByTestId("safe-mode")).toHaveText("Off");
  await expect(about.getByTestId("read-only-services")).toHaveCount(status.readOnlyServices.length === 0 ? 0 : 1);
  // The row of the list that carries the label: the box the label is directly in, not one of the boxes around the whole list.
  const told = (label: string) => about.locator("div:has(> dt)").filter({ has: page.locator("dt", { hasText: new RegExp(`^${label}$`) }) }).locator("dd");
  await expect(told("Database")).toHaveText(`SQLite ${status.databaseVersion}`);
  await expect(told("Data directory")).toHaveText(status.dataDir);
  await expect(told("System")).toHaveText(`${status.os} (${status.arch})`);
  await expect(told("Media types")).toHaveText(status.mediaTypes.map((type) => type.plural).join(", "));
  await expect(told("Started").locator("time")).toHaveAttribute("datetime", status.startedAt);
  expect(status.urlBase).toBe("");
  await expect(about.locator("dt", { hasText: "URL base" })).toHaveCount(0);

  const space = page.getByRole("region", { name: "Disk space" });
  expect(disks.length).toBeGreaterThan(0);
  await expect(space.getByRole("meter", { name: "Space used on Application data" })).toBeVisible();
  await expect(space.getByRole("listitem").first()).toContainText(/free of/);
  if (!onPhone(page)) await expect(page.getByRole("navigation", { name: "Main" })).toContainText(`Version ${status.version}`);
  await expect(page).toHaveTitle("Status · System · Mediarr");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("a root folder that disappears is reported when health is checked again, and forgotten once it is back", async ({ page, request }, info) => {
  const folder = await rootFolder(request, info, "movie");
  const message = `Root folder ${folder.path} is missing or cannot be read`;
  const reported = async () => (await api(request).get<Issue[]>("/health")).filter((issue) => issue.message === message);

  await page.goto("/system/health");
  await expect(page.getByRole("button", { name: "Check again" })).toBeVisible();
  expect(await reported()).toEqual([]);
  await expect(page.getByText(message)).toHaveCount(0);

  rmdirSync(folder.path);
  const first = await queuedBy(page, /\/api\/v1\/command$/, () => page.getByRole("button", { name: "Check again" }).click());
  expect(first.name).toBe("CheckHealth");
  await expect(said(page, "Checking again").first()).toBeVisible();
  expect((await ended(request, first.id)).status).toBe("completed");

  const issue = page.getByRole("list", { name: "Health issues" }).getByRole("listitem").filter({ hasText: message });
  await expect(issue).toHaveCount(1);
  await expect(issue).toContainText("Error");
  await expect(issue).toContainText("RootFolderCheck");
  expect(await reported()).toEqual([{ source: "RootFolderCheck", level: "error", message }]);
  // The navigation counts what needs attention wherever one is.
  if (!onPhone(page)) await expect(page.getByRole("navigation", { name: "Main" }).getByTestId("health-count")).toContainText(/\d+ health issues?/);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  mkdirSync(folder.path);
  const second = await queuedBy(page, /\/api\/v1\/command$/, () => page.getByRole("button", { name: "Check again" }).click());
  expect((await ended(request, second.id)).status).toBe("completed");
  await expect(issue).toHaveCount(0);
  expect(await reported()).toEqual([]);
  await api(request).delete(`/rootfolder/${folder.id}`);
});

test("a task run by hand shows when it last ran, and its command is in the queue", async ({ page, request }) => {
  const before = await api(request).get<Task>("/task/Housekeeping");
  await page.goto("/system/tasks");
  const row = rows(page, "Scheduled tasks").filter({ hasText: "Housekeeping" });
  await expect(row).toHaveCount(1);
  if (before.lastStart === null) await expect(row).toContainText("Never");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  const command = await queuedBy(page, /\/api\/v1\/task\/Housekeeping\/run$/, () => row.getByRole("button", { name: "Run Housekeeping now" }).click());
  expect(command.name).toBe("Housekeeping");
  await expect(said(page, "Housekeeping was started")).toBeVisible();
  const done = await ended(request, command.id);
  expect(done.status, done.message ?? "").toBe("completed");

  let after = before;
  await expect
    .poll(async () => {
      after = await api(request).get<Task>("/task/Housekeeping");
      return after.lastStart;
    })
    .not.toBe(before.lastStart);
  expect(after.lastDurationMs).not.toBeNull();
  // The page follows without being asked to.
  await expect(row.locator(`time[datetime="${after.lastStart}"]`)).toBeVisible();
  await expect(row.locator(`time[datetime="${after.nextExecution}"]`)).toBeVisible();
  await expect(row).not.toContainText("Never");

  await page.getByRole("navigation", { name: "System pages" }).getByRole("link", { name: "Queue" }).click();
  const queued = rows(page, "Commands").filter({ has: page.locator(`time[datetime="${command.queuedAt}"]`) }).filter({ hasText: "Housekeeping" });
  await expect(queued).toHaveCount(1);
  await expect(queued).toContainText("Done");
  await expect(queued).toContainText(done.message ?? "no message");
});

test("how often a task runs is changed, and not to less than the server allows", async ({ page, request }) => {
  const before = await api(request).get<Task>("/task/TrimLogs");
  expect(before.minIntervalSecs).toBe(3600);
  const days = before.intervalSecs === 2 * 86_400 ? 3 : 2;

  await page.goto("/system/tasks");
  const row = rows(page, "Scheduled tasks").filter({ hasText: "Trim Logs" });
  await row.getByRole("button", { name: "Change how often Trim Logs runs" }).click();
  const dialog = page.getByRole("dialog", { name: "How often Trim Logs runs" });
  const save = dialog.getByRole("button", { name: "Save" });

  await dialog.getByLabel("Every").fill("0");
  await expect(dialog.getByRole("alert")).toHaveText("A whole number above zero.");
  await expect(save).toBeDisabled();
  await dialog.getByLabel("Every").fill("30");
  await dialog.getByLabel("Unit").selectOption({ label: "minutes" });
  await expect(dialog.getByRole("alert")).toHaveText("Not more often than every hour.");
  await expect(save).toBeDisabled();
  await dialog.getByLabel("Every").press("Enter");
  await expect(dialog).toBeVisible();
  await expectAccessible(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect((await api(request).get<Task>("/task/TrimLogs")).intervalSecs).toBe(before.intervalSecs);
  // The limit is the server's own: it refuses the same interval when asked directly.
  const direct = await request.put("/api/v1/task/TrimLogs", { data: { intervalSecs: 1800 } });
  expect(direct.status()).toBe(400);
  expect(await direct.json()).toMatchObject({ code: "invalid", message: "TrimLogs cannot run more often than every 3600 seconds" });

  await dialog.getByLabel("Every").fill(String(days));
  await dialog.getByLabel("Unit").selectOption({ label: "days" });
  await expect(dialog.getByRole("alert")).toHaveCount(0);
  await save.click();
  await expect(dialog).toBeHidden();
  await expect(said(page, `Trim Logs now runs every ${days} days`)).toBeVisible();
  await expect(row).toContainText(`Every ${days} days`);
  const after = await api(request).get<Task>("/task/TrimLogs");
  expect(after.intervalSecs).toBe(days * 86_400);
  await expect(row.locator(`time[datetime="${after.nextExecution}"]`)).toBeVisible();

  // Changed back from elsewhere, as it was found; the page follows.
  await api(request).put("/task/TrimLogs", { intervalSecs: before.intervalSecs });
  await expect(row).not.toContainText(`Every ${days} days`);
});

test("a command queued elsewhere appears in the queue and is seen through to its end", async ({ page, request }) => {
  await page.goto("/system/queue");
  await expect(rows(page, "Commands").first()).toBeVisible();

  const command = await api(request).post<RanCommand>("/command", { name: "TrimLogs" });
  const row = rows(page, "Commands").filter({ has: page.locator(`time[datetime="${command.queuedAt}"]`) }).filter({ hasText: "Trim Logs" });
  await expect(row).toHaveCount(1);
  const done = await ended(request, command.id);
  expect(done.status, done.message ?? "").toBe("completed");
  await expect(row).toContainText("Done");
  await expect(row).toContainText(done.message ?? "no message");
  // Only what is still waiting or running can be cancelled.
  await expect(row.getByRole("button", { name: "Cancel Trim Logs" })).toHaveCount(0);
  if (!onPhone(page)) await expect(row).toContainText("By hand");
  await expect(page).toHaveTitle("Queue · System · Mediarr");
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);
});

test("the log is searched, narrowed by level, read from its files and cleared", async ({ page, request }) => {
  // Two things the server writes down: a backup that was uploaded (information), and a
  // request for a host name it does not answer to (a warning).
  const name = `${unique("logged")}.zip`;
  await uploadBackup(request, name, await backupArchive(request));
  const host = `${unique("elsewhere")}.example`;
  expect((await request.get("/api/v1/ping", { headers: { Host: host } })).status()).toBe(421);
  const stored = async (query: string) => (await api(request).get<{ total: number; records: LogRecord[] }>(`/log?pageSize=1000&${query}`)).records;

  await page.goto("/system/logs");
  const records = page.getByTestId("log-record");
  await expect(page.getByRole("list", { name: "Log records" })).toBeVisible();
  const box = page.getByRole("searchbox", { name: "Search the log" });
  const level = page.getByLabel("Least serious level shown");
  const view = () => Object.fromEntries(new URL(page.url()).searchParams);

  await box.fill("BACKUP uploaded");
  await box.press("Enter");
  await expect(records.filter({ hasText: name })).toHaveCount(1);
  await expect(records.filter({ hasText: name })).toContainText("Info");
  await expect.poll(view).toEqual({ q: "BACKUP uploaded" });
  await expect.poll(async () => [...new Set(await records.locator("p").allTextContents())]).toEqual(["backup uploaded"]);
  expect((await stored("search=backup%20uploaded")).filter((record) => record.fields.name === name)).toHaveLength(1);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  // An upload is not a warning: at that level the search finds nothing.
  await level.selectOption({ label: "Warning" });
  await expect(page.getByText("Nothing in the log matches")).toBeVisible();
  await expect.poll(view).toEqual({ level: "warn", q: "BACKUP uploaded" });
  await expectAccessible(page);

  await box.fill("");
  await box.press("Enter");
  const refusal = records.filter({ hasText: host });
  await expect(refusal).toHaveCount(1);
  await expect(refusal).toContainText("Warning");
  await expect(refusal).toContainText("refused a request for a host name that is not in allowed-hosts");
  await expect(records.filter({ hasText: name })).toHaveCount(0);
  await expect.poll(view).toEqual({ level: "warn" });
  await expect.poll(async () => (await records.locator("div > span:first-child").allTextContents()).filter((badge) => badge !== "Warning" && badge !== "Error")).toEqual([]);
  expect((await stored("minLevel=warn")).filter((record) => record.fields.host === host)).toHaveLength(1);

  // The address holds the view: it is the same after loading it again, and nonsense in it is the first page of everything.
  await page.reload();
  await expect(level).toHaveValue("warn");
  await expect(refusal).toHaveCount(1);
  await expect.poll(view).toEqual({ level: "warn" });
  await page.goto("/system/logs?level=loud&page=0&q=listening");
  await expect(level).toHaveValue("");
  await expect(box).toHaveValue("listening");
  await expect(records.first()).toContainText("mediarr listening");
  // A page past the end of what there is leads to the last page there is.
  await page.goto("/system/logs?page=99&q=listening");
  await expect(records.first()).toContainText("mediarr listening");
  await expect.poll(view).toEqual({ q: "listening" });

  const files = await api(request).get<{ name: string; size: number }[]>("/log/file");
  expect(files.length).toBeGreaterThan(0);
  const newest = files[0]?.name ?? "";
  const link = page.getByRole("region", { name: "Log files" }).getByRole("link", { name: newest, exact: true });
  await expect(link).toHaveAttribute("href", `/api/v1/log/file/${newest}`);
  const opening = page.waitForEvent("popup");
  await link.click();
  const opened = await opening;
  await expect(opened.locator("body")).toContainText(host);
  await opened.close();
  const file = await request.get(`/api/v1/log/file/${newest}`);
  expect(file.headers()["content-type"]).toContain("text/plain");
  expect(await file.text()).toContain(host);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await expectAccessible(page);

  await page.getByRole("button", { name: "Clear" }).click();
  const confirm = page.getByRole("dialog", { name: "Clear the log?" });
  await expect(confirm).toContainText("Every record stored in the database is removed. The log files stay.");
  await expectAccessible(page);
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(confirm).toBeHidden();
  expect((await stored("minLevel=warn")).filter((record) => record.fields.host === host)).toHaveLength(1);

  await page.getByRole("button", { name: "Clear" }).click();
  await confirm.getByRole("button", { name: "Clear the log" }).click();
  await expect(confirm).toBeHidden();
  await expect(said(page, /^[\d,.]+ records? (was|were) removed$/)).toBeVisible();
  // The start of the server, which the page was showing, is no longer among the records.
  await expect(page.getByText("Nothing in the log matches")).toBeVisible();
  await expect(records).toHaveCount(0);
  const left = await stored("");
  expect(left.filter((record) => record.fields.name === name || record.fields.host === host || record.message === "mediarr listening")).toEqual([]);
  // The files are where it still is, with the clearing itself.
  expect((await api(request).get<{ name: string }[]>("/log/file")).map((kept) => kept.name)).toContain(newest);
  expect(await (await request.get(`/api/v1/log/file/${newest}`)).text()).toContain("log records in the database were cleared");
});
