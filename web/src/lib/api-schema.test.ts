// @vitest-environment node
import { readFileSync } from "node:fs";
import ts from "typescript";
import { describe, expect, it } from "vitest";

import { DOCUMENT, SCHEMA_FILE, TYPES_FILE, aliases, generate } from "../../tools/gen-api";

const REGENERATE = "run scripts/gen-api and commit what it changes";

describe("the generated API types", () => {
  it("are what the checked-in description generates", async () => {
    const { schema, types } = await generate(readFileSync(DOCUMENT, "utf8"));
    // Compared as a boolean: a diff of thousands of generated lines helps nobody.
    expect(readFileSync(SCHEMA_FILE, "utf8") === schema, `api-schema.d.ts is out of date: ${REGENERATE}`).toBe(true);
    expect(readFileSync(TYPES_FILE, "utf8") === types, `api-types.ts is out of date: ${REGENERATE}`).toBe(true);
  });

  it("name every schema of the description", () => {
    const document = JSON.parse(readFileSync(DOCUMENT, "utf8")) as { components: { schemas: Record<string, unknown> } };
    const names = Object.keys(document.components.schemas);
    expect(names).toContain("TitleDetail");
    const exported = [...readFileSync(TYPES_FILE, "utf8").matchAll(/^export type (\w+)/gm)].map((match) => match[1]);
    expect(exported).toEqual(expect.arrayContaining(names));
    // One alias with a parameter stands for every kind of page.
    expect(exported).toContain("Page");
  });

  it("give a generic type one alias, and refuse uses that do not share a shape", () => {
    const item = { type: "object", properties: { id: { type: "integer" } } };
    const list = (of: string) => ({
      type: "object",
      properties: { total: { type: "integer" }, records: { type: "array", items: { $ref: `#/components/schemas/${of}` } } },
    });
    const written = aliases({ components: { schemas: { A: item, B: item, List_A: list("A"), List_B: list("B") } } });
    expect(written).toContain('export type List_A = components["schemas"]["List_A"];');
    expect(written).toContain('export type List<T> = Omit<components["schemas"]["List_A"], "records"> & { records: T[] };');

    const other = { type: "object", properties: { records: { type: "array", items: item }, first: { $ref: "#/components/schemas/B" } } };
    expect(() => aliases({ components: { schemas: { A: item, B: item, List_A: list("A"), List_B: other } } })).toThrow(/do not share one shape/);
  });

  // The project's own type check skips declaration files, so this one is checked here.
  it("type-check", () => {
    const program = ts.createProgram([SCHEMA_FILE, TYPES_FILE], {
      strict: true,
      noEmit: true,
      skipLibCheck: false,
      target: ts.ScriptTarget.ES2023,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      types: [],
    });
    const problems = ts.getPreEmitDiagnostics(program).map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n"));
    expect(problems).toEqual([]);
    expect(program.getSourceFiles().some((file) => file.fileName === SCHEMA_FILE)).toBe(true);
  }, 60_000);
});
