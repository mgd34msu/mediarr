// Writes the English catalogue (src/i18n/en.json) from the strings the interface asks for.
//
// Every user-facing string is written in the code as `t("English text")`; the English text is
// its key. This collects them all, so that the catalogue holds exactly what is used, and the
// compiler then refuses any `t()` whose text is not in it. Run after adding or changing text:
//
//   bun tools/i18n/extract.ts && bun tools/i18n/fill.ts

import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const WEB = join(import.meta.dirname, "..", "..");
const SRC = join(WEB, "src");
const OUT = join(SRC, "i18n", "en.json");

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.(ts|tsx)$/.test(name) && !name.endsWith(".d.ts") ? [path] : [];
  });
}

// t("..."), with the text as one double-quoted literal, as the code base writes them.
const CALL = /(?<![\w$.])t\(\s*("(?:[^"\\\n]|\\.)*")/g;

// tn("one form", "other form", count), the two forms as literals.
const PLURAL = /(?<![\w$.])tn\(\s*("(?:[^"\\\n]|\\.)*")\s*,\s*("(?:[^"\\\n]|\\.)*")/g;

const keys = new Set<string>();
for (const file of sources(SRC)) {
  const text = readFileSync(file, "utf8");
  for (const match of text.matchAll(CALL)) keys.add(JSON.parse(match[1] ?? '""') as string);
  for (const match of text.matchAll(PLURAL)) {
    keys.add(JSON.parse(match[1] ?? '""') as string);
    keys.add(JSON.parse(match[2] ?? '""') as string);
  }
}
keys.delete("");

const catalogue: Record<string, string> = {};
for (const key of [...keys].sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))) catalogue[key] = key;
writeFileSync(OUT, `${JSON.stringify(catalogue, null, 2)}\n`);
process.stdout.write(`${keys.size} strings in ${OUT}\n`);
