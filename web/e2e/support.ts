import { randomBytes } from "node:crypto";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import { type APIRequestContext, type APIResponse, expect, type Page, type TestInfo, type WebSocketRoute } from "@playwright/test";

/** A name no other test uses, so that tests sharing a server find their own things. */
export function unique(word: string): string {
  return `${word}-${randomBytes(4).toString("hex")}`;
}

/** Whether the test runs at the phone's size, where navigation is a bar at the bottom. */
export function onPhone(page: Page): boolean {
  return (page.viewportSize()?.width ?? 0) < 768;
}

/** A new, empty folder on disk for the server to be pointed at. */
export function mediaFolder(info: TestInfo, name: string): string {
  const root = (info.config.metadata as { dataDir: string }).dataDir;
  const path = join(root, "media", info.project.name, name);
  mkdirSync(path, { recursive: true });
  return path;
}

async function answered<T>(response: APIResponse, what: string): Promise<T> {
  expect(response.ok(), `${what}: ${response.status()} ${await response.text()}`).toBe(true);
  return (response.status() === 204 ? undefined : await response.json()) as T;
}

/** The API, for putting the application into the state a test starts from. `base` is the URL base of a server that has one. */
export function api(request: APIRequestContext, base = "") {
  const at = (path: string) => `${base}/api/v1${path}`;
  return {
    get: async <T>(path: string) => answered<T>(await request.get(at(path)), `GET ${path}`),
    post: async <T>(path: string, data?: unknown) => answered<T>(await request.post(at(path), data === undefined ? {} : { data }), `POST ${path}`),
    put: async <T>(path: string, data: unknown) => answered<T>(await request.put(at(path), { data }), `PUT ${path}`),
    delete: async (path: string): Promise<void> => {
      await answered<unknown>(await request.delete(at(path)), `DELETE ${path}`);
    },
  };
}

export interface Seeded {
  id: number;
  name: string;
  tags: number[];
  versions: { id: number; name: string; monitored: boolean; path: string; rootFolderId: number | null }[];
  items: { id: number; kind: string; number: number | null; name: string; parentId: number | null; monitoredIn: number[] }[];
}

export interface SeedItem {
  kind: string;
  number?: number;
  name: string;
  children?: SeedItem[];
}

/** A title of `mediaType` in the library, with one version in a root folder of its own unless one is given. */
export async function seedTitle(
  request: APIRequestContext,
  info: TestInfo,
  mediaType: string,
  title: { name: string; year?: number; version?: string; rootFolderId?: number; items?: SeedItem[]; tags?: number[] },
): Promise<Seeded> {
  const rootFolderId = title.rootFolderId ?? (await rootFolder(request, info, mediaType)).id;
  return api(request).post<Seeded>("/title", {
    mediaType,
    foreignId: unique("id"),
    name: title.name,
    ...(title.year === undefined ? {} : { year: title.year }),
    tags: title.tags ?? [],
    versions: [{ name: title.version ?? "Standard", rootFolderId }],
    items: title.items ?? [],
  });
}

export interface RanCommand {
  id: number;
  name: string;
  label: string;
  status: string;
  queuedAt: string;
  message: string | null;
}

/** The command once it has ended, however it ended. */
export async function ended(request: APIRequestContext, id: number): Promise<RanCommand> {
  let command = await api(request).get<RanCommand>(`/command/${id}`);
  await expect
    .poll(
      async () => {
        command = await api(request).get<RanCommand>(`/command/${id}`);
        return command.status;
      },
      { message: `command ${id} ends`, timeout: 30_000 },
    )
    .not.toMatch(/^(queued|started)$/);
  return command;
}

/** Presses a button that queues a command, and returns the command the server answered with. */
export async function queuedBy(page: Page, path: RegExp, press: () => Promise<void>): Promise<RanCommand> {
  const answer = page.waitForResponse((response) => response.request().method() === "POST" && path.test(new URL(response.url()).pathname));
  await press();
  const response = await answer;
  expect(response.status()).toBe(201);
  return (await response.json()) as RanCommand;
}

/** The bytes of a backup of the server as it is now, made for the test that asks. */
export async function backupArchive(request: APIRequestContext): Promise<Buffer> {
  const queued = await api(request).post<RanCommand>("/command", { name: "Backup", body: { kind: "manual" } });
  const done = await ended(request, queued.id);
  expect(done.status, done.message ?? "").toBe("completed");
  const name = /^Backup created: ([^;]+)/.exec(done.message ?? "")?.[1];
  const made = (await api(request).get<{ id: number; name: string }[]>("/backup")).find((backup) => backup.name === name);
  if (!made) throw new Error(`the backup ${name ?? "(not named)"} is not listed`);
  const response = await request.get(`/api/v1/backup/${made.id}/download`);
  expect(response.ok(), `download of ${made.name}: ${response.status()}`).toBe(true);
  return response.body();
}

export interface StoredBackup {
  id: number;
  name: string;
  kind: string;
  size: number;
  time: string;
}

/** Hands the server an archive to keep as a backup, as another program would. */
export async function uploadBackup(request: APIRequestContext, name: string, archive: Buffer): Promise<StoredBackup> {
  const response = await request.post(`/api/v1/backup?name=${encodeURIComponent(name)}`, { headers: { "Content-Type": "application/zip" }, data: archive });
  return answered<StoredBackup>(response, `upload of ${name}`);
}

/** A message that came and goes by itself, saying that something worked. */
export function said(page: Page, text: string | RegExp) {
  return page.getByRole("status").filter({ hasText: text });
}

/** A message that stays until dismissed, saying that something did not work. */
export function refused(page: Page, text: string | RegExp) {
  return page.getByRole("alert").filter({ hasText: text });
}

/** A root folder on disk for `mediaType`, registered with the server. */
export async function rootFolder(request: APIRequestContext, info: TestInfo, mediaType: string): Promise<{ id: number; path: string }> {
  return api(request).post("/rootfolder", { mediaType, path: mediaFolder(info, unique(mediaType)) });
}

/** The width that sticks out past the window; a page that fits has none. */
export async function overflow(page: Page): Promise<number> {
  return page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
}

/** A name of exactly `length` characters with nowhere to break it: letters and digits only, no space and no dash. */
export function unbroken(word: string, length = 120): string {
  return `${word}${randomBytes(4).toString("hex")}`.padEnd(length, "W0m8");
}

/**
 * Everything on the page that does not fit the window, each said in words; a page that fits
 * gives an empty list. Three things do not fit: a page that scrolls sideways, a box that
 * reaches past an edge of the window without a box around it cutting it off, and a box that
 * scrolls sideways within itself (other than the strips of tabs, which are made to).
 */
export async function misfits(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const width = document.documentElement.clientWidth;
    const found: string[] = [];
    const say = (what: string, element: Element) => {
      const words = (element.textContent ?? "").trim().replace(/\s+/g, " ");
      found.push(`${what}: <${element.tagName.toLowerCase()} class="${element.getAttribute("class") ?? ""}"> ${words.length > 50 ? `${words.slice(0, 50)}...` : words}`);
    };
    const inside = (rect: DOMRect) => rect.right <= width + 1 && rect.left >= -1;
    if (document.documentElement.scrollWidth > width) {
      say("the page scrolls sideways", document.documentElement);
      // Whatever pushes it wider, seen or not: the boxes that reach furthest, the innermost of them.
      const furthest = [...document.body.querySelectorAll("*")]
        .map((element) => ({ element, right: element.getBoundingClientRect().right }))
        .filter(({ right }) => right > width + 1)
        .sort((a, b) => b.right - a.right || (a.element.contains(b.element) ? 1 : -1))
        .slice(0, 3);
      for (const { element, right } of furthest) say(`it reaches ${Math.round(right - width)} pixels past the window`, element);
    }
    for (const element of document.body.querySelectorAll("*")) {
      const style = getComputedStyle(element);
      const rect = element.getBoundingClientRect();
      if (style.display === "none" || style.visibility === "hidden" || rect.width === 0 || rect.height === 0) continue;
      const scrolls = style.overflowX === "auto" || style.overflowX === "scroll";
      if (scrolls && element.scrollWidth > element.clientWidth + 1 && !element.hasAttribute("data-scrolls-sideways")) say("scrolls sideways within itself", element);
      if (inside(rect)) continue;
      let cut = false;
      for (let around = element.parentElement; around && around !== document.body && !cut; around = around.parentElement) {
        cut = getComputedStyle(around).overflowX !== "visible" && inside(around.getBoundingClientRect());
      }
      if (!cut) say("reaches past the edge of the window", element);
    }
    return found;
  });
}

/** Fails, saying what does not fit, when something on the page as it is now does not fit the window. */
export async function expectFits(page: Page, where?: string): Promise<void> {
  expect(await misfits(page), where).toEqual([]);
}

/** Fails with the rules broken, by name, when the page as it is now has accessibility violations. */
export async function expectAccessible(page: Page, where?: string): Promise<void> {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((violation) => `${violation.id}: ${violation.help} (${violation.nodes.map((node) => node.target.join(" ")).join("; ")})`), where).toEqual([]);
}

/** Goes to a top-level page the way a person would at this size. */
export async function navigate(page: Page, name: string): Promise<void> {
  const main = page.getByRole("navigation", { name: "Main" });
  if (!onPhone(page)) {
    await main.getByRole("link", { name: new RegExp(`^${name}`) }).click();
    return;
  }
  const inBar = main.getByRole("link", { name, exact: true });
  if ((await inBar.count()) > 0) {
    await inBar.click();
    return;
  }
  await main.getByRole("button", { name: "More" }).click();
  await page.getByRole("dialog", { name: "More" }).getByRole("link", { name: new RegExp(`^${name}`) }).click();
}

/** The rows of a list, whichever of its two shapes is showing at this size. */
export function rows(page: Page, label: string) {
  return onPhone(page) ? page.getByRole("list", { name: label }).getByRole("listitem") : page.getByRole("table", { name: label }).locator("tbody tr");
}

/**
 * Puts the test between the page and the realtime channel. Call before the page is opened.
 * `drop` cuts the connection and refuses new ones; `restore` lets the page connect again.
 */
export async function realtimeSwitch(page: Page): Promise<{ drop: () => Promise<void>; restore: () => void }> {
  let refused = false;
  const open = new Set<WebSocketRoute>();
  await page.routeWebSocket(/\/api\/v1\/events$/, (socket) => {
    if (refused) {
      void socket.close();
      return;
    }
    socket.connectToServer();
    open.add(socket);
    socket.onClose(() => open.delete(socket));
  });
  return {
    drop: async () => {
      refused = true;
      await Promise.all([...open].map((socket) => socket.close()));
      open.clear();
    },
    restore: () => {
      refused = false;
    },
  };
}
