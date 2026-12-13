import { describe, expect, it } from "vitest";
import { keysFor, libraryQuery, logQuery, settingsQuery, tagsQuery } from "./queries";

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
});
