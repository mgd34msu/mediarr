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

/** The API, for putting the application into the state a test starts from. */
export function api(request: APIRequestContext) {
  return {
    get: async <T>(path: string) => answered<T>(await request.get(`/api/v1${path}`), `GET ${path}`),
    post: async <T>(path: string, data?: unknown) => answered<T>(await request.post(`/api/v1${path}`, data === undefined ? {} : { data }), `POST ${path}`),
    put: async <T>(path: string, data: unknown) => answered<T>(await request.put(`/api/v1${path}`, { data }), `PUT ${path}`),
    delete: async (path: string): Promise<void> => {
      await answered<unknown>(await request.delete(`/api/v1${path}`), `DELETE ${path}`);
    },
  };
}

export interface Seeded {
  id: number;
  name: string;
  versions: { id: number; name: string; monitored: boolean }[];
  items: { id: number; kind: string; number: number | null; parentId: number | null; monitoredIn: number[] }[];
}

/** A root folder on disk for `mediaType`, registered with the server. */
export async function rootFolder(request: APIRequestContext, info: TestInfo, mediaType: string): Promise<{ id: number; path: string }> {
  return api(request).post("/rootfolder", { mediaType, path: mediaFolder(info, unique(mediaType)) });
}

/** The width that sticks out past the window; a page that fits has none. */
export async function overflow(page: Page): Promise<number> {
  return page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
}

/** Fails with the rules broken, by name, when the page as it is now has accessibility violations. */
export async function expectAccessible(page: Page): Promise<void> {
  const results = await new AxeBuilder({ page }).analyze();
  expect(results.violations.map((violation) => `${violation.id}: ${violation.help} (${violation.nodes.map((node) => node.target.join(" ")).join("; ")})`)).toEqual([]);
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
