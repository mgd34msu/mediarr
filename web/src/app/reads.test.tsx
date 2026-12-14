// Every read of every page, and of the frame around the pages, in each state a read can be
// in. The pages are taken from the route table and the reads from what each page asks for
// when it is opened, so that a page or a read added later is held to the same rules without
// being listed here:
//
//   - while an answer has not come, the part of the screen that waits for it says so;
//   - when the answer is a failure, that part says so, with the server's reason and a button
//     that asks again;
//   - in neither case does the screen say anything it would not say with all answers there:
//     no number, no "nothing here", no "not found" made out of not knowing.

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createMemoryHistory, RouterProvider } from "@tanstack/react-router";
import { act, cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  BackupInfo,
  Command,
  DiskSpace,
  HealthIssue,
  LogFile,
  LogRecord,
  MediaTypeDescriptor,
  Page,
  PendingRestore,
  RootFolder,
  SystemStatus,
  TagDetail,
  Task,
  Title,
  TitleDetail,
} from "@/lib/shapes";
import { ToastProvider } from "@/ui/toast";
import { makeRouter } from "./router";

// ----- a server that answers every read with something, so that "nothing" is never the truth -----

const LONG_AGO = "2020-01-01T00:00:00Z";

const TYPES: MediaTypeDescriptor[] = [
  {
    id: "movie",
    area: "movies",
    label: "Movie",
    plural: "Movies",
    titleLabel: "Movie",
    titlePlural: "Movies",
    icon: "film",
    iconPath: "M0 0h24v24H0z",
    itemKinds: [],
    defaultVersionName: "Standard",
    titleFields: [],
    versionFields: [],
    settings: [],
    sortKeys: [],
  },
  {
    id: "series",
    area: "tv",
    label: "Series",
    plural: "TV",
    titleLabel: "Series",
    titlePlural: "Series",
    icon: "tv",
    iconPath: "M0 0h24v24H0z",
    itemKinds: [
      { id: "season", label: "Season", plural: "Seasons", numbered: true, exclusive: false, fields: [] },
      { id: "episode", label: "Episode", plural: "Episodes", numbered: true, exclusive: false, fields: [] },
    ],
    defaultVersionName: "Standard",
    titleFields: [],
    versionFields: [],
    settings: [],
    sortKeys: [],
  },
];

const STATUS: SystemStatus = {
  appName: "Mediarr",
  version: "9.8.7",
  safeMode: true,
  readOnlyServices: ["sonarr"],
  startedAt: LONG_AGO,
  os: "linux",
  arch: "x86_64",
  databaseEngine: "sqlite",
  databaseVersion: "3.46",
  dataDir: "/var/lib/mediarr",
  urlBase: "",
  mediaTypes: TYPES,
  restartRequired: null,
};

const HEALTH: HealthIssue[] = [{ source: "RootFolderCheck", level: "warning", message: "Root folder /media/gone is missing or cannot be read" }];
const DISKS: DiskSpace[] = [{ path: "/media", label: "Media", freeSpace: 5 * 1024 ** 3, totalSpace: 20 * 1024 ** 3 }];
const COMMANDS: Command[] = [
  {
    id: 3,
    name: "Housekeeping",
    label: "Housekeeping",
    body: {},
    priority: "normal",
    status: "completed",
    trigger: "scheduled",
    queuedAt: LONG_AGO,
    startedAt: LONG_AGO,
    endedAt: LONG_AGO,
    durationMs: 1200,
    message: "Removed 4 finished commands",
  },
];
const TITLE: Title = {
  id: 5,
  mediaType: "movie",
  foreignId: "tmdb:949",
  name: "Heat",
  sortName: "heat",
  year: 1995,
  overview: "A detective and a thief.",
  data: {},
  addedAt: LONG_AGO,
  updatedAt: LONG_AGO,
  tags: [1],
  versions: [{ id: 8, titleId: 5, name: "Standard", position: 0, profileId: null, rootFolderId: 1, path: "/media/movies/Heat (1995)", monitored: true, data: {}, tags: [], addedAt: LONG_AGO }],
};
const DETAIL: TitleDetail = { ...TITLE, items: [] };
const TAGS: TagDetail[] = [{ id: 1, label: "anime", usage: { title: [5] }, usageCount: 1 }];
const FOLDER: RootFolder = {
  id: 1,
  mediaType: "movie",
  path: "/media/movies",
  name: "movies",
  createdAt: LONG_AGO,
  accessible: true,
  freeSpace: 5 * 1024 ** 3,
  totalSpace: 20 * 1024 ** 3,
  unmappedFolders: [],
};
const TASKS: Task[] = [{ name: "Housekeeping", label: "Housekeeping", intervalSecs: 86_400, minIntervalSecs: 3600, maxIntervalSecs: 604_800, lastExecution: LONG_AGO, lastStart: LONG_AGO, lastDurationMs: 12, nextExecution: LONG_AGO }];
const BACKUPS: BackupInfo[] = [{ id: 2, name: "mediarr_backup_2020.zip", kind: "manual", size: 4096, time: LONG_AGO }];
const WAITING: PendingRestore = { backup: "mediarr_backup_2020.zip", requestedAt: LONG_AGO };
const RECORDS: LogRecord[] = [{ id: 1, time: LONG_AGO, level: "info", logger: "mediarr_server", message: "mediarr listening", fields: { port: 7979 } }];
const FILES: LogFile[] = [{ name: "mediarr.log", size: 2048, modified: LONG_AGO }];

const paged = <T,>(records: T[]): Page<T> => ({ page: 1, pageSize: 50, total: records.length, records });

/** What the server answers to a read of `path` (below /api/v1, without the query). */
const ANSWERS: Record<string, unknown> = {
  "/system/status": STATUS,
  "/mediatype": TYPES,
  "/health": HEALTH,
  "/diskspace": DISKS,
  "/command": COMMANDS,
  "/library/counts": { movie: 3, series: 2 },
  "/library/movie": paged([TITLE]),
  "/title/5": DETAIL,
  "/tag/detail": TAGS,
  "/rootfolder": [FOLDER],
  "/rootfolder/1": { ...FOLDER, unmappedFolders: [{ name: "Unsorted", path: "/media/movies/Unsorted" }] },
  "/task": TASKS,
  "/backup": BACKUPS,
  "/backup/restore": WAITING,
  "/settings": ["backup"],
  "/settings/backup": { folder: "backups", intervalDays: 7, retentionDays: 28 },
  "/log": paged(RECORDS),
  "/log/file": FILES,
};

/** What stands for the parts of an address that vary. A route with a part not listed here fails its test until it is. */
const PARTS: Record<string, string> = { area: "movies", titleId: "5" };

const REASON = "Something went wrong on the server; the log has the details";

type Mode = "answers" | "fails" | "never answers";

interface Opened {
  /** Every read made, by path, in the order they were made. */
  requests: string[];
  /** Reads no answer is written for above. */
  unanswered: string[];
  queryClient: QueryClient;
}

// Stands where the browser's WebSocket is; the server it leads to says nothing.
class SilentSocket {
  onopen: unknown = null;
  onmessage: unknown = null;
  onclose: unknown = null;
  onerror: unknown = null;
  close() {
    return undefined;
  }
}

/** Opens the application at `address` against a server that treats the read of `odd` in the way `mode` says and answers all others. */
async function open(address: string, odd: string | null, mode: Mode): Promise<Opened> {
  const requests: string[] = [];
  const unanswered: string[] = [];
  vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const path = new URL(String(input), "http://localhost").pathname.replace(/^\/api\/v1/, "");
    requests.push(path);
    if (path === odd && mode === "never answers") {
      // Ends only when the page gives the request up.
      return new Promise((_, reject) => init?.signal?.addEventListener("abort", () => reject(new DOMException("given up", "AbortError"))));
    }
    if (path === odd && mode === "fails") {
      return Promise.resolve(new Response(JSON.stringify({ code: "internal", message: REASON }), { status: 500, headers: { "Content-Type": "application/json" } }));
    }
    if (!(path in ANSWERS)) {
      unanswered.push(path);
      return Promise.resolve(new Response(JSON.stringify({ code: "not_found", message: `this test has no answer for ${path}` }), { status: 404 }));
    }
    return Promise.resolve(new Response(JSON.stringify(ANSWERS[path]), { status: 200, headers: { "Content-Type": "application/json" } }));
  });
  const router = makeRouter("");
  router.update({ history: createMemoryHistory({ initialEntries: [address] }) });
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <RouterProvider router={router} />
      </ToastProvider>
    </QueryClientProvider>,
  );
  await settled(requests);
  return { requests, unanswered, queryClient };
}

/** Waits until every answer that is going to come has come and has been drawn. */
async function settled(requests: string[]): Promise<void> {
  let before = "";
  let same = 0;
  for (let turn = 0; turn < 400 && same < 4; turn += 1) {
    await act(async () => {
      await new Promise((done) => setTimeout(done, 5));
    });
    const now = `${requests.length}:${document.body.innerHTML}`;
    same = now === before && document.querySelector('[data-testid="page"]') ? same + 1 : 0;
    before = now;
  }
  expect(same, "the page came to rest").toBe(4);
}

/** The part of the screen that is the page itself; the rest is the frame around it. */
const pageRegion = () => screen.getByTestId("page");

/** The elements of a role, split into those of the page and those of the frame around it. */
function byRegion(role: "alert" | "status"): { page: HTMLElement[]; frame: HTMLElement[] } {
  const page = pageRegion();
  const all = screen.queryAllByRole(role);
  return { page: all.filter((element) => page.contains(element)), frame: all.filter((element) => !page.contains(element)) };
}

/**
 * Everything the screen says as a matter of fact: its text, leaving out what is said about a
 * read itself (that it is loading, that it failed, that something is not known).
 */
function claims(): Set<string> {
  const said = new Set<string>();
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const text = node.textContent?.trim() ?? "";
    if (text === "" || node.parentElement?.closest('[role="alert"], [role="status"], [data-unknown]')) continue;
    said.add(text);
  }
  for (const part of document.title.split(" · ")) said.add(`title: ${part}`);
  return said;
}

/** How many parts of the screen are waiting for, or were refused, the reads that are in the given state. */
function watchers(queryClient: QueryClient, state: "error" | "fetching"): number {
  return queryClient
    .getQueryCache()
    .getAll()
    .filter((query) => (state === "error" ? query.state.status === "error" : query.state.fetchStatus === "fetching"))
    .reduce((sum, query) => sum + query.getObserversCount(), 0);
}

/** An address that no page answers to: what is asked for there is asked for by the frame alone. */
const NOWHERE = "/nothing/at/this/address";

beforeEach(() => {
  vi.stubGlobal("WebSocket", SilentSocket);
  vi.stubGlobal("matchMedia", () => ({ matches: false, addEventListener: () => undefined, removeEventListener: () => undefined }));
  vi.stubGlobal("scrollTo", () => undefined);
  document.title = "";
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

// ----- the pages, from the route table --------------------------------------------------------------

const table = makeRouter("");
const routes = Object.values(table.routesById as Record<string, { id: string; fullPath: string; children?: unknown; options: { component?: unknown; beforeLoad?: unknown } }>);
/** The routes that are a page: the ends of the tree. The others are the frames their pages sit in. */
const leaves = routes.filter((route) => route.children === undefined || (Array.isArray(route.children) ? route.children.length === 0 : Object.keys(route.children as object).length === 0));
const pages = leaves.filter((route) => route.options.component !== undefined);

function addressOf(fullPath: string): string {
  return fullPath.replace(/\$([A-Za-z]+)/g, (_, part: string) => {
    const value = PARTS[part];
    if (value === undefined) throw new Error(`the route ${fullPath} has a part "${part}" that this test has no value for: add one to PARTS`);
    return value;
  });
}

const frameWatchersKnown = new Map<string, number>();

/** How many parts of the frame watch a read, found by opening an address where only the frame reads anything. */
async function frameWatchers(path: string, mode: Exclude<Mode, "answers">): Promise<number> {
  const key = `${path} ${mode}`;
  const known = frameWatchersKnown.get(key);
  if (known !== undefined) return known;
  const { queryClient } = await open(NOWHERE, path, mode);
  const count = watchers(queryClient, mode === "fails" ? "error" : "fetching");
  cleanup();
  frameWatchersKnown.set(key, count);
  return count;
}

interface Checked {
  reads: number;
  failures: number;
  waits: number;
}

/** Holds one page to the rules for every read it makes. Returns how much was checked. */
async function check(address: string): Promise<Checked> {
  const all = await open(address, null, "answers");
  expect(all.unanswered, "reads this test has no answer for").toEqual([]);
  // With every answer there, nothing is loading and nothing failed.
  expect(byRegion("alert"), `${address} with every answer`).toEqual({ page: [], frame: [] });
  expect(byRegion("status"), `${address} with every answer`).toEqual({ page: [], frame: [] });
  expect(pageRegion().textContent, `${address} with every answer`).not.toBe("");
  expect(screen.getAllByRole("heading", { level: 1 }), `${address} with every answer: one heading names the page`).toHaveLength(1);
  const truth = claims();
  const reads = [...new Set(all.requests)];
  cleanup();

  const checked: Checked = { reads: reads.length, failures: 0, waits: 0 };
  for (const path of reads) {
    for (const mode of ["fails", "never answers"] as const) {
      const where = `${address} when ${path} ${mode}`;
      const ofFrame = await frameWatchers(path, mode);
      const opened = await open(address, path, mode);
      const ofAll = watchers(opened.queryClient, mode === "fails" ? "error" : "fetching");
      expect(ofAll, `${where}: something is watching the read`).toBeGreaterThan(0);
      // Which parts of the screen wait for this read: the frame, the page, or both.
      const needs = { frame: ofFrame > 0, page: ofAll > ofFrame };

      expect(pageRegion().textContent, `${where}: the page is not blank`).not.toBe("");
      // Someone who finds their way by headings still finds the page.
      expect(screen.getAllByRole("heading", { level: 1 }), `${where}: one heading names the page`).toHaveLength(1);
      const invented = [...claims()].filter((text) => !truth.has(text));
      expect(invented, `${where}: the screen says what it does not know`).toEqual([]);

      const alerts = byRegion("alert");
      const statuses = byRegion("status");
      if (mode === "never answers") {
        expect(alerts, `${where}: nothing has failed`).toEqual({ page: [], frame: [] });
        for (const region of ["frame", "page"] as const) {
          if (!needs[region]) continue;
          expect(statuses[region].length, `${where}: the ${region} says that it is loading`).toBeGreaterThan(0);
          for (const status of statuses[region]) expect(status.textContent?.trim(), `${where}: a loading mark has words`).not.toBe("");
        }
        checked.waits += 1;
      } else {
        for (const region of ["frame", "page"] as const) {
          if (!needs[region]) continue;
          const failed = alerts[region].filter((alert) => alert.textContent?.includes(REASON));
          expect(failed.length, `${where}: the ${region} says that it failed, with the server's reason`).toBeGreaterThan(0);
          const retries = failed.flatMap((alert) => within(alert).queryAllByRole("button", { name: "Try again" }));
          expect(retries.length, `${where}: the ${region} offers to try again`).toBeGreaterThan(0);
          // Trying again asks the server again.
          const asked = opened.requests.filter((request) => request === path).length;
          for (const retry of retries) {
            if (retry.isConnected && !(retry as HTMLButtonElement).disabled) await userEvent.click(retry);
          }
          await settled(opened.requests);
          expect(opened.requests.filter((request) => request === path).length, `${where}: the ${region}'s button asked again`).toBeGreaterThan(asked);
        }
        // Still failing after being asked again, and still saying so.
        expect(screen.queryAllByRole("alert").some((alert) => alert.textContent?.includes(REASON)), `${where}: the failure is still shown after asking again`).toBe(true);
        checked.failures += 1;
      }
      cleanup();
    }
  }
  return checked;
}

describe("every read, loading and failing", () => {
  it("finds the pages in the route table", () => {
    // The table has pages; an address of nothing is checked as one more. Ends of the tree
    // that are not a page send on to one.
    expect(pages.length).toBeGreaterThanOrEqual(12);
    for (const route of leaves) {
      if (route.options.component === undefined) expect(route.options.beforeLoad, `${route.id} is neither a page nor a way to one`).toBeTypeOf("function");
    }
    for (const route of pages) expect(addressOf(route.fullPath), route.id).not.toContain("$");
  });

  it("knows what the frame reads on its own", async () => {
    const { requests, unanswered } = await open(NOWHERE, null, "answers");
    expect(unanswered).toEqual([]);
    expect([...new Set(requests)].sort()).toEqual(["/health", "/mediatype", "/system/status"]);
    expect(screen.getByText("There is nothing at this address")).toBeInTheDocument();
  });

  for (const route of [...pages.map((page) => ({ id: page.id, address: addressOf(page.fullPath) })), { id: "an address of nothing", address: NOWHERE }]) {
    it(`${route.id}: says so while any of its reads is on its way or has failed, and says nothing it does not know`, { timeout: 120_000 }, async () => {
      const checked = await check(route.address);
      // The frame's three reads at the least, each failing once and never answering once.
      expect(checked.reads).toBeGreaterThanOrEqual(3);
      expect(checked.failures).toBe(checked.reads);
      expect(checked.waits).toBe(checked.reads);
    });
  }
});

describe("the reads a dialog makes", () => {
  const TITLE_PAGE = "/movies/5";

  for (const mode of ["fails", "never answers"] as const) {
    it(`the tag editor of a title without tags says so when the read of the tags ${mode}`, async () => {
      const saved = ANSWERS["/title/5"];
      ANSWERS["/title/5"] = { ...DETAIL, tags: [] };
      try {
        const opened = await open(TITLE_PAGE, "/tag/detail", mode);
        // A title without tags does not ask for the tags until its editor is opened.
        expect(opened.requests).not.toContain("/tag/detail");
        expect(screen.getByText("No tags")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Edit tags" }));
        await settled(opened.requests);
        const dialog = screen.getByRole("dialog", { name: "Tags of Heat" });
        expect(opened.requests).toContain("/tag/detail");
        expect(within(dialog).queryByText(/There are no tags yet/)).toBeNull();
        expect(within(dialog).getByRole("button", { name: "Save" })).toBeDisabled();
        if (mode === "never answers") {
          expect(within(dialog).getByRole("status")).toHaveTextContent("Loading tags");
          expect(within(dialog).queryByRole("alert")).toBeNull();
        } else {
          const alert = within(dialog).getByRole("alert");
          expect(alert).toHaveTextContent("The tags could not be loaded.");
          expect(alert).toHaveTextContent(REASON);
          const asked = opened.requests.filter((request) => request === "/tag/detail").length;
          await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));
          await settled(opened.requests);
          expect(opened.requests.filter((request) => request === "/tag/detail").length).toBe(asked + 1);
        }
      } finally {
        ANSWERS["/title/5"] = saved;
      }
    });

    it(`the form for a new version says so when the read of the root folders ${mode}, not that there is none`, async () => {
      const opened = await open(TITLE_PAGE, "/rootfolder", mode);
      // The page of a title does not ask for the root folders; the form does.
      expect(opened.requests).not.toContain("/rootfolder");
      await userEvent.click(screen.getByRole("button", { name: "Add version" }));
      await settled(opened.requests);
      const dialog = screen.getByRole("dialog", { name: "Add a version of Heat" });
      expect(opened.requests).toContain("/rootfolder");
      expect(within(dialog).queryByText(/there is none/)).toBeNull();
      expect(within(dialog).queryByLabelText("Root folder")).toBeNull();
      await userEvent.type(within(dialog).getByLabelText("Name"), "Extended");
      expect(within(dialog).getByRole("button", { name: "Add version" })).toBeDisabled();
      if (mode === "never answers") {
        expect(within(dialog).getByRole("status")).toHaveTextContent("Loading root folders");
        expect(within(dialog).queryByRole("alert")).toBeNull();
      } else {
        const alert = within(dialog).getByRole("alert");
        expect(alert).toHaveTextContent("The root folders could not be loaded.");
        expect(alert).toHaveTextContent(REASON);
        const asked = opened.requests.filter((request) => request === "/rootfolder").length;
        await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));
        await settled(opened.requests);
        expect(opened.requests.filter((request) => request === "/rootfolder").length).toBe(asked + 1);
      }
    });
  }

  it("the form for a new version says that there is no root folder only when the server said so", async () => {
    const saved = ANSWERS["/rootfolder"];
    // A folder, but for another media type than the title's.
    ANSWERS["/rootfolder"] = [{ ...FOLDER, mediaType: "series" }];
    try {
      const opened = await open(TITLE_PAGE, null, "answers");
      await userEvent.click(screen.getByRole("button", { name: "Add version" }));
      await settled(opened.requests);
      const dialog = screen.getByRole("dialog", { name: "Add a version of Heat" });
      expect(within(dialog).getByText(/there is none\s+for movies yet/)).toBeInTheDocument();
      expect(within(dialog).queryByRole("status")).toBeNull();
    } finally {
      ANSWERS["/rootfolder"] = saved;
    }
  });

  it("renaming a version asks for no root folders at all", async () => {
    const opened = await open(TITLE_PAGE, "/rootfolder", "fails");
    await userEvent.click(screen.getByRole("button", { name: "Rename Standard" }));
    await settled(opened.requests);
    const dialog = screen.getByRole("dialog", { name: "Rename Standard" });
    expect(opened.requests).not.toContain("/rootfolder");
    expect(within(dialog).queryByRole("alert")).toBeNull();
    expect(within(dialog).queryByRole("status")).toBeNull();
  });
});

describe("the home page's numbers", () => {
  it("shows the number the server gave for each media type, and none for one it gave no number for", async () => {
    const saved = ANSWERS["/library/counts"];
    ANSWERS["/library/counts"] = { movie: 3 };
    try {
      await open("/", null, "answers");
      expect(screen.getByTestId("area-card-movies")).toHaveTextContent(/^3Movies$/);
      // Not "0": the server did not say how many series there are.
      expect(screen.getByTestId("area-card-tv")).toHaveTextContent(/^Series$/);
    } finally {
      ANSWERS["/library/counts"] = saved;
    }
  });
});
