import { describe, expect, it } from "vitest";
import type { TagDetail } from "@/lib/shapes";
import { usedBy } from "./Tags";

function tag(usage: Record<string, number[]>): TagDetail {
  return { id: 1, label: "anime", usage, usageCount: Object.values(usage).reduce((sum, ids) => sum + ids.length, 0) };
}

describe("what a tag is used by", () => {
  it("is said to be nothing when nothing carries it", () => {
    expect(usedBy(tag({}))).toBe("Not used");
    expect(usedBy(tag({ title: [] }))).toBe("Not used");
  });

  it("counts titles in the singular and the plural", () => {
    expect(usedBy(tag({ title: [4] }))).toBe("1 title");
    expect(usedBy(tag({ title: [4, 9, 11] }))).toBe("3 titles");
  });

  it("counts kinds of things it has no words for under the server's name for them", () => {
    expect(usedBy(tag({ title: [1, 2], indexer: [7] }))).toBe("2 titles, 1 indexer");
    expect(usedBy(tag({ indexer: [7, 8] }))).toBe("2 indexer");
  });

  it("leaves out the kinds of which there are none", () => {
    expect(usedBy(tag({ title: [], indexer: [3], downloadClient: [] }))).toBe("1 indexer");
  });
});
