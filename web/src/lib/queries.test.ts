import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  backupsQuery,
  commandsQuery,
  diskSpaceQuery,
  healthQuery,
  keysFor,
  libraryCountsQuery,
  libraryQuery,
  logFilesQuery,
  logQuery,
  mediaTypesQuery,
  pendingRestoreQuery,
  rootFolderQuery,
  rootFoldersQuery,
  settingsQuery,
  settingsSectionsQuery,
  statusQuery,
  tagsQuery,
  tasksQuery,
  titleQuery,
} from "./queries";

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("query keys", () => {
  it("begin with the name the realtime channel uses for the resource", () => {
    expect(tagsQuery().queryKey[0]).toBe("tag");
    expect(libraryQuery("movie", { page: 1, search: "" }).queryKey[0]).toBe("title");
    expect(logQuery({ page: 1, minLevel: "", search: "" }).queryKey[0]).toBe("log");
    expect(settingsQuery("backup").queryKey[0]).toBe("settings/backup");
  });

  it("tell different views of one list apart", () => {
    const first = libraryQuery("movie", { page: 1, search: "" }).queryKey;
    expect(libraryQuery("movie", { page: 2, search: "" }).queryKey).not.toEqual(first);
    expect(libraryQuery("series", { page: 1, search: "" }).queryKey).not.toEqual(first);
    expect(libraryQuery("movie", { page: 1, search: "heat" }).queryKey).not.toEqual(first);
  });

  it("refresh what depends on a changed resource along with it", () => {
    expect(keysFor("health")).toEqual(["health"]);
    expect(keysFor("command")).toEqual(["command", "task", "backup"]);
    expect(keysFor("title")).toContain("rootFolder");
  });

  it("name every read after the resource whose change makes it out of date", () => {
    const first = (options: { queryKey: readonly unknown[] }) => options.queryKey[0];
    expect(first(statusQuery())).toBe("system");
    expect(first(mediaTypesQuery())).toBe("mediatype");
    expect(first(healthQuery())).toBe("health");
    expect(first(commandsQuery())).toBe("command");
    expect(first(tasksQuery())).toBe("task");
    expect(first(settingsSectionsQuery())).toBe("settings");
    for (const options of [rootFoldersQuery(), rootFolderQuery(3), diskSpaceQuery()]) expect(first(options)).toBe("rootFolder");
    for (const options of [backupsQuery(), pendingRestoreQuery()]) expect(first(options)).toBe("backup");
    for (const options of [titleQuery(9), libraryCountsQuery(), libraryQuery("movie", { page: 1, search: "" })]) expect(first(options)).toBe("title");
    for (const options of [logFilesQuery(), logQuery({ page: 1, minLevel: "", search: "" })]) expect(first(options)).toBe("log");
  });

  it("tell one title, one root folder and one section of settings from another", () => {
    expect(titleQuery(1).queryKey).not.toEqual(titleQuery(2).queryKey);
    expect(rootFolderQuery(1).queryKey).not.toEqual(rootFolderQuery(2).queryKey);
    expect(rootFolderQuery(1).queryKey).not.toEqual(rootFoldersQuery().queryKey);
    expect(settingsQuery("logs").queryKey).not.toEqual(settingsQuery("history").queryKey);
    expect(logQuery({ page: 1, minLevel: "warn", search: "" }).queryKey).not.toEqual(logQuery({ page: 1, minLevel: "", search: "" }).queryKey);
  });
});

describe("what a change on the server refreshes", () => {
  it("is the resource itself for one that nothing else is made of", () => {
    for (const resource of ["health", "rootFolder", "task", "backup", "log", "system", "settings/logs", "something-new"]) expect(keysFor(resource)).toEqual([resource]);
  });

  it("is the titles and the tags together, each carrying counts of the other", () => {
    expect(keysFor("tag")).toEqual(["tag", "title"]);
    expect(keysFor("title")).toEqual(["title", "tag", "rootFolder"]);
  });

  it("is the tasks and the backups along with the commands that do their work", () => {
    expect(keysFor("command")).toEqual(["command", "task", "backup"]);
  });
});

describe("what the reads ask the server for", () => {
  /** Runs a read and returns the addresses it asked for. */
  async function asked(read: (client: QueryClient) => Promise<unknown>): Promise<string[]> {
    const fetched = vi.fn<(url: string) => Promise<Response>>(async () => new Response("{}", { status: 200 }));
    vi.stubGlobal("fetch", fetched);
    await read(new QueryClient());
    return fetched.mock.calls.map(([url]) => url);
  }

  it("is one page of a library, with the search only when there is one", async () => {
    expect(await asked((client) => client.fetchQuery(libraryQuery("movie", { page: 1, search: "" })))).toEqual(["/api/v1/library/movie?page=1&pageSize=50"]);
    expect(await asked((client) => client.fetchQuery(libraryQuery("series", { page: 3, search: "the wire & co" })))).toEqual(["/api/v1/library/series?page=3&pageSize=50&search=the+wire+%26+co"]);
    expect(await asked((client) => client.fetchQuery(libraryQuery("a/b", { page: 1, search: "" })))).toEqual(["/api/v1/library/a%2Fb?page=1&pageSize=50"]);
  });

  it("is one page of the log, with the level and the search only when they are set", async () => {
    expect(await asked((client) => client.fetchQuery(logQuery({ page: 1, minLevel: "", search: "" })))).toEqual(["/api/v1/log?page=1&pageSize=50"]);
    expect(await asked((client) => client.fetchQuery(logQuery({ page: 2, minLevel: "warn", search: "refused" })))).toEqual(["/api/v1/log?page=2&pageSize=50&minLevel=warn&search=refused"]);
  });

  it("is one thing by its id or its name", async () => {
    expect(await asked((client) => client.fetchQuery(titleQuery(12)))).toEqual(["/api/v1/title/12"]);
    expect(await asked((client) => client.fetchQuery(rootFolderQuery(4)))).toEqual(["/api/v1/rootfolder/4"]);
    expect(await asked((client) => client.fetchQuery(settingsQuery("logs")))).toEqual(["/api/v1/settings/logs"]);
    expect(await asked((client) => client.fetchQuery(tagsQuery()))).toEqual(["/api/v1/tag/detail"]);
    expect(await asked((client) => client.fetchQuery(pendingRestoreQuery()))).toEqual(["/api/v1/backup/restore"]);
  });
});
