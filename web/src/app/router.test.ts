import { createMemoryHistory } from "@tanstack/react-router";
import { describe, expect, it } from "vitest";
import { levelFrom, makeRouter, pageFrom } from "./router";

describe("a page number in an address", () => {
  it("is taken as it is when it is a whole number of one or more", () => {
    expect(pageFrom(1)).toBe(1);
    expect(pageFrom(7)).toBe(7);
    expect(pageFrom("12")).toBe(12);
    expect(pageFrom(" 3 ")).toBe(3);
  });

  it("is the first page for anything else that was typed there", () => {
    for (const typed of [0, -1, 2.5, "0", "-4", "1.5", "two", "", "  ", Number.NaN, Number.POSITIVE_INFINITY, 2 ** 53, "9007199254740993"]) {
      expect(pageFrom(typed), String(typed)).toBe(1);
    }
  });

  it("is the first page when it is not there or is not a number at all", () => {
    for (const missing of [undefined, null, true, {}, [], ["2"]]) expect(pageFrom(missing)).toBe(1);
  });
});

describe("a log level in an address", () => {
  it("is one of the five the server knows, spelled as the server spells them", () => {
    for (const level of ["trace", "debug", "info", "warn", "error"]) expect(levelFrom(level)).toBe(level);
  });

  it("is no level for anything else", () => {
    for (const typed of ["", "WARN", "warning", "loud", " info", 3, null, undefined, ["error"], { level: "error" }]) expect(levelFrom(typed)).toBe("");
  });
});

/** What the page at the end of the address is given as its view: the search after it was checked. */
const view = (router: Awaited<ReturnType<typeof at>>) => router.state.matches.at(-1)?.search;

/** The router at an address, as it is after a person opened that address. */
async function at(address: string) {
  const router = makeRouter("");
  router.update({ history: createMemoryHistory({ initialEntries: [address] }) });
  await router.load();
  return router;
}

describe("the routes", () => {
  it("read the view of the log from the address, whatever is in it", async () => {
    expect(view(await at("/system/logs?page=3&level=warn&q=backup"))).toEqual({ page: 3, level: "warn", q: "backup" });
    expect(view(await at("/system/logs?page=0&level=loud"))).toEqual({ page: 1, level: "", q: "" });
    // Text that looks like a number is still text to search for.
    expect(view(await at("/system/logs?q=404"))).toEqual({ page: 1, level: "", q: "404" });
  });

  it("read the page and the search of a library from the address", async () => {
    const router = await at("/movies?page=2&q=heat");
    expect(router.state.location.pathname).toBe("/movies");
    expect(view(router)).toEqual({ page: 2, q: "heat" });
    expect(view(await at("/tv?page=many"))).toEqual({ page: 1, q: "" });
  });

  it("leave out of an address what is the first page of everything", async () => {
    const router = await at("/");
    expect(router.buildLocation({ to: "/$area", params: { area: "movies" }, search: { page: 1, q: "" } }).href).toBe("/movies");
    expect(router.buildLocation({ to: "/$area", params: { area: "movies" }, search: { page: 2, q: "" } }).href).toBe("/movies?page=2");
    expect(router.buildLocation({ to: "/$area", params: { area: "tv" }, search: { page: 1, q: "the wire" } }).href).toBe("/tv?q=the+wire");
    expect(router.buildLocation({ to: "/system/logs", search: { page: 1, level: "", q: "" } }).href).toBe("/system/logs");
    expect(router.buildLocation({ to: "/system/logs", search: { page: 1, level: "error", q: "" } }).href).toBe("/system/logs?level=error");
  });

  it("send the bare sections on to their first page", async () => {
    expect((await at("/system")).state.location.pathname).toBe("/system/status");
    expect((await at("/settings")).state.location.pathname).toBe("/settings/general");
  });

  it("live under the URL base the server is given", async () => {
    const router = makeRouter("/mediarr");
    router.update({ history: createMemoryHistory({ initialEntries: ["/mediarr/system/tasks"] }) });
    await router.load();
    expect(router.state.matches.at(-1)?.routeId).toBe("/system/tasks");
    expect(router.buildLocation({ to: "/settings/tags" }).href).toBe("/mediarr/settings/tags");
  });
});
