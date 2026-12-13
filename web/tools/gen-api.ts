// Turns the API's OpenAPI description into the TypeScript the web interface is written against.
//
// Two files come out of src/lib/openapi.json, which the server itself prints (`mediarr --openapi`):
//
//   src/lib/api-schema.d.ts  every path, operation and schema, as openapi-typescript writes them
//   src/lib/api-types.ts     one alias per schema under the schema's own name, for importing
//
// Both are checked in, and a test regenerates them and fails when they differ. Run
// scripts/gen-api after changing the API; it prints the description and then runs this.
//
// Usage: bun tools/gen-api.ts

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import openapiTS, { astToString } from "openapi-typescript";

export const LIB = join(import.meta.dirname, "..", "src", "lib");
export const DOCUMENT = join(LIB, "openapi.json");
export const SCHEMA_FILE = join(LIB, "api-schema.d.ts");
export const TYPES_FILE = join(LIB, "api-types.ts");

const BANNER = "// Generated from openapi.json by scripts/gen-api. Do not edit: change the API and run the script.\n\n";

type Schema = { $ref?: string; type?: unknown; items?: Schema; properties?: Record<string, Schema> };

const refName = (schema: Schema | undefined) => schema?.$ref?.replace("#/components/schemas/", "");

// A generic type of the server is described once per use, as `Page_Title` and `Page_LogRecord`.
// One alias with a parameter stands for all of them: the fields that hold the argument take the
// parameter, the rest are read from the first use.
function genericAlias(base: string, uses: [name: string, argument: string][], schemas: Record<string, Schema>): string {
  const shape = (name: string, argument: string) =>
    Object.entries(schemas[name]?.properties ?? {}).map(([field, schema]) => {
      if (refName(schema) === argument) return [field, "T"];
      if (schema.type === "array" && refName(schema.items) === argument) return [field, "T[]"];
      return [field, null];
    });
  const [first, ...rest] = uses.map(([name, argument]) => shape(name, argument));
  if (!first || rest.some((other) => JSON.stringify(other) !== JSON.stringify(first))) {
    throw new Error(`the uses of ${base} do not share one shape; describe them by hand in tools/gen-api.ts`);
  }
  const generic = first.filter(([, type]) => type !== null);
  if (generic.length === 0) throw new Error(`no field of ${base} holds its argument`);
  const omitted = generic.map(([field]) => JSON.stringify(field)).join(" | ");
  const fields = generic.map(([field, type]) => `${field}: ${type}`).join("; ");
  return `export type ${base}<T> = Omit<components["schemas"]["${uses[0]?.[0]}"], ${omitted}> & { ${fields} };\n`;
}

export function aliases(document: { components?: { schemas?: Record<string, Schema> } }): string {
  const schemas = document.components?.schemas ?? {};
  const names = Object.keys(schemas).sort();
  const generics = new Map<string, [string, string][]>();
  let out = `${BANNER}import type { components } from "./api-schema";\n\n`;
  for (const name of names) {
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(name)) throw new Error(`schema name ${name} is not usable as a type name`);
    out += `export type ${name} = components["schemas"]["${name}"];\n`;
    const split = name.indexOf("_");
    const [base, argument] = [name.slice(0, split), name.slice(split + 1)];
    if (split > 0 && argument in schemas) generics.set(base, [...(generics.get(base) ?? []), [name, argument]]);
  }
  for (const [base, uses] of generics) {
    if (base in schemas) throw new Error(`${base} is both a schema and the base of ${uses[0]?.[0]}`);
    out += `\n${genericAlias(base, uses, schemas)}`;
  }
  return out;
}

/** The contents both generated files should have for this description. */
export async function generate(documentText: string): Promise<{ schema: string; types: string }> {
  const document = JSON.parse(documentText);
  // The generator gets a copy: it resolves references in place.
  const schema = BANNER + astToString(await openapiTS(structuredClone(document)));
  return { schema, types: aliases(document) };
}

if (import.meta.main) {
  const { schema, types } = await generate(readFileSync(DOCUMENT, "utf8"));
  writeFileSync(SCHEMA_FILE, schema);
  writeFileSync(TYPES_FILE, types);
}
