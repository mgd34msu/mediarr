import { describe, expect, it } from "vitest";
import { PAGES } from "../../e2e/pages";
import { makeRouter } from "./router";

// The browser tests go through every page from a list of their own (e2e/pages.ts), because
// they cannot read the route table. This holds that list to the table.
describe("the list of pages the browser tests go through", () => {
  const router = makeRouter("");
  const routes = Object.values(router.routesById as Record<string, { id: string; fullPath: string; children?: unknown; options: { component?: unknown } }>);
  const isEnd = (route: (typeof routes)[number]) => route.children === undefined || (Array.isArray(route.children) ? route.children.length === 0 : Object.keys(route.children as object).length === 0);
  const pages = routes.filter((route) => isEnd(route) && route.options.component !== undefined).map((route) => route.fullPath);

  it("names every page of the route table, and no route that is not there", () => {
    expect(pages.length).toBeGreaterThanOrEqual(12);
    const listed = [...new Set(PAGES.map((page) => page.route).filter((route) => route !== null))];
    expect(listed.sort()).toEqual([...pages].sort());
  });

  it("opens every page at an address that its route answers to", () => {
    // The shape of a route's address: what is written out must be there as written, and a part that varies is one part.
    const shape = (fullPath: string) => new RegExp(`^${fullPath.replace(/\$[A-Za-z]+/g, "[^/]+")}$`);
    let checked = 0;
    for (const page of PAGES) {
      const address = page.address.replace("$movie", "5");
      // A route that is written out wins over one with a part that varies, as it does in the application.
      const answering = pages.filter((fullPath) => shape(fullPath).test(address)).sort((a, b) => a.split("$").length - b.split("$").length)[0] ?? null;
      expect(answering, address).toBe(page.route);
      checked += 1;
    }
    expect(checked).toBe(PAGES.length);
  });

  it("has an address of nothing among them", () => {
    expect(PAGES.filter((page) => page.route === null)).toHaveLength(1);
  });
});
