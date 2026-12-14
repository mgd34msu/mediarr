// Writes the catalogue of every language (src/i18n/<tag>.json) from the translations the
// upstream applications ship.
//
// A string of Mediarr's English catalogue is translated where one of the upstream applications
// has a key whose English text is the same string (letter case, white space and a closing full
// stop aside) and a translation of that key into the language. The Servarr applications are
// asked first (Radarr, Sonarr, Lidarr, Prowlarr: src/NzbDrone.Core/Localization/Core), then
// Seerr (src/i18n/locale). A translation is taken only when it names the same placeholders as
// the English string. A catalogue holds only what it translates; the interface shows English
// for the rest.
//
//   MEDIARR_REFERENCE_ROOT=<path to reference> bun tools/i18n/fill.ts

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { LOCALES } from "../../src/lib/locales";

const WEB = join(import.meta.dirname, "..", "..");
const REFERENCE = process.env.MEDIARR_REFERENCE_ROOT ?? join(WEB, "..", "reference");
const SERVARR = ["radarr", "sonarr", "lidarr", "prowlarr"] as const;

type Catalogue = Record<string, string>;

function read(path: string): Catalogue {
  if (!existsSync(path)) return {};
  const parsed = JSON.parse(readFileSync(path, "utf8").replace(/^\uFEFF/, "")) as unknown;
  if (parsed === null || typeof parsed !== "object") return {};
  const out: Catalogue = {};
  for (const [key, value] of Object.entries(parsed)) if (typeof value === "string") out[key] = value;
  return out;
}

const servarrPath = (app: string, file: string) => join(REFERENCE, app, "src", "NzbDrone.Core", "Localization", "Core", `${file}.json`);
const seerrPath = (file: string) => join(REFERENCE, "seerr", "src", "i18n", "locale", `${file}.json`);

/** The same English, whatever the letter case, the spacing and a closing full stop. */
function normal(text: string): string {
  return text.trim().replace(/\s+/g, " ").replace(/[.…:]+$/, "").toLowerCase();
}

function placeholders(text: string): string {
  return [...text.matchAll(/\{([A-Za-z0-9_]+)\}/g)]
    .map((match) => match[1])
    .sort()
    .join(",");
}

/** Ends the translation as the English ends: with a full stop or without. */
function punctuate(english: string, translated: string): string {
  const text = translated.trim();
  const stops = /[.。．।!?！？]$/;
  if (english.endsWith(".") && !stops.test(text)) return `${text}.`;
  if (!english.endsWith(".") && text.endsWith(".") && !text.endsWith("...")) return text.slice(0, -1);
  return text;
}

interface Source {
  /** The upstream English, by key. */
  english: Catalogue;
  /** The keys of each English text, by its normal form. */
  keys: Map<string, string[]>;
  /** The translations, by upstream file name. */
  load: (file: string) => Catalogue;
}

function source(english: Catalogue, load: (file: string) => Catalogue): Source {
  const keys = new Map<string, string[]>();
  for (const [key, text] of Object.entries(english)) {
    const found = keys.get(normal(text));
    if (found) found.push(key);
    else keys.set(normal(text), [key]);
  }
  const cache = new Map<string, Catalogue>();
  return {
    english,
    keys,
    load: (file) => {
      let catalogue = cache.get(file);
      if (!catalogue) {
        catalogue = load(file);
        cache.set(file, catalogue);
      }
      return catalogue;
    },
  };
}

const ours = read(join(WEB, "src", "i18n", "en.json"));
const servarr = SERVARR.map((app) => source(read(servarrPath(app, "en")), (file) => read(servarrPath(app, file))));
const seerr = source(read(seerrPath("en")), (file) => read(seerrPath(file)));
if (servarr.every((one) => Object.keys(one.english).length === 0) && Object.keys(seerr.english).length === 0) {
  process.stderr.write(`${`no upstream catalogues under ${REFERENCE}; set MEDIARR_REFERENCE_ROOT`}\n`);
  process.exit(1);
}

const done = new Map<string, Catalogue>();
for (const locale of LOCALES) {
  if (locale.tag === "en") continue;
  const out: Catalogue = {};
  for (const [key, english] of Object.entries(ours)) {
    const wanted = normal(english);
    const names = placeholders(english);
    const candidates: [Source, string[]][] = [...servarr.map((one): [Source, string[]] => [one, locale.servarr]), [seerr, locale.seerr]];
    search: for (const [from, files] of candidates) {
      for (const upstreamKey of from.keys.get(wanted) ?? []) {
        if (placeholders(from.english[upstreamKey] ?? "") !== names) continue;
        for (const file of files) {
          const translated = from.load(file)[upstreamKey];
          if (translated && translated.trim() !== "" && placeholders(translated) === names) {
            out[key] = punctuate(english, translated);
            break search;
          }
        }
      }
    }
  }
  const base = locale.fallback ? done.get(locale.fallback) : undefined;
  for (const [key, text] of Object.entries(base ?? {})) out[key] ??= text;
  done.set(locale.tag, out);
  const sorted = Object.fromEntries(Object.keys(out).sort().map((key) => [key, out[key]]));
  writeFileSync(join(WEB, "src", "i18n", `${locale.tag}.json`), `${JSON.stringify(sorted, null, 2)}\n`);
  process.stdout.write(`${`${locale.tag}\t${Object.keys(out).length} of ${Object.keys(ours).length}`}\n`);
}
