// The words of the interface, in the reader's language.
//
// Every string a person reads is looked up here by its English text, which is the key of the
// English catalogue (src/i18n/en.json). The catalogue of the language in use is loaded once,
// before any screen is built; choosing another language loads the page again in it. A string
// a catalogue does not have is shown in English.
//
// The language is the person's own choice when they made one, else the installation's, else
// the first the browser asks for that there is a catalogue of, else English.

import en from "@/i18n/en.json";
import { catalogueFor, LOCALES } from "./locales";

export type MessageKey = keyof typeof en;

/** Values put into a message where it names them in braces: `{count}`. */
export type MessageValues = Record<string, string | number | null | undefined>;

/** By language tag, the share of the interface's texts there is a translation of (vite.config.ts). */
declare const __TRANSLATED__: Readonly<Record<string, number>>;

const KEY = "mediarr-locale";
const english: Record<string, string> = en;
let messages: Record<string, string> = english;
let active = "en";

// Each language but English is a file of its own, fetched only by those who read it.
const catalogues = import.meta.glob<Record<string, string>>(["../i18n/*.json", "!../i18n/en.json"], { import: "default" });

// Values that say which one and not how many: a port, a record's number, a season, a year. A
// thousands separator would make them wrong ("port 7,878", "Season 2,024").
const NAMING = new Set(["number", "season", "episode", "id", "tagId", "port", "year", "start", "end", "status"]);

/** The message for `key` in the language in use, with `values` put in place. */
export function t(key: MessageKey, values?: MessageValues): string {
  const text = messages[key] || english[key] || key;
  if (!values) return text;
  return text.replace(/\{([A-Za-z0-9_]+)\}/g, (whole, name: string) => {
    const value = values[name];
    if (!(name in values)) return whole;
    if (typeof value !== "number") return value ?? "";
    return NAMING.has(name) ? String(value) : formatNumber(value);
  });
}

/**
 * Text that depends on a count: `one` for a single thing, `other` for any other number, both
 * English keys of the catalogue. `{count}` in either is the number, formatted for the language.
 * The catalogues hold the two forms the upstream projects have; a language with more forms
 * uses its `one` form where its rules say "one" and the other form elsewhere.
 */
export function tn(one: MessageKey, other: MessageKey, count: number, values?: MessageValues): string {
  return t(formFor(one, other, count), { count, ...values });
}

/**
 * The form for `count`. The rules of the language in use are for its own words: a form that is
 * not translated is shown in English and chosen as English chooses. Nor is a form that does not
 * name the number used for any other number than one, whatever the language counts as "one".
 */
function formFor(one: MessageKey, other: MessageKey, count: number): MessageKey {
  const ownOne = messages === english ? undefined : messages[one];
  const ownOther = messages === english ? undefined : messages[other];
  const singular = plurals().select(count) === "one";
  if (ownOne && singular && (count === 1 || ownOne.includes("{count}"))) return one;
  if (ownOther && (count !== 1 || !singular)) return other;
  return count === 1 ? one : other;
}

let pluralRules: Intl.PluralRules | undefined;
function plurals(): Intl.PluralRules {
  pluralRules ??= new Intl.PluralRules(active);
  return pluralRules;
}

/** The language tag in use, for `Intl` and for `lang`. */
export function locale(): string {
  return active;
}

export function isRtl(tag: string = active): boolean {
  return LOCALES.some((spec) => spec.tag === tag && spec.rtl === true);
}

/** A number in the reader's way of writing numbers. */
export function formatNumber(value: number, options?: Intl.NumberFormatOptions): string {
  return value.toLocaleString(active, options);
}

/** The name of a language in that language itself, as a language menu shows it. */
export function languageName(tag: string): string {
  try {
    const name = new Intl.DisplayNames([tag], { type: "language" }).of(tag);
    return name ? name.charAt(0).toLocaleUpperCase(tag) + name.slice(1) : tag;
  } catch {
    return tag;
  }
}

function stored(): string | undefined {
  try {
    return window.localStorage.getItem(KEY) ?? undefined;
  } catch {
    return undefined;
  }
}

/** The first of the browser's languages there is a catalogue of. */
function browserLocale(): string {
  for (const wanted of navigator.languages ?? [navigator.language]) {
    const found = catalogueFor(wanted);
    if (found) return found;
  }
  return "en";
}

/** The language the interface should be in: the person's choice, else the installation's, else the browser's. */
export function resolveLocale(mine: string | undefined, installation: string | undefined): string {
  return catalogueFor(mine ?? "") ?? catalogueFor(installation ?? "") ?? browserLocale();
}

// The language whose catalogue could not be had when the page was started.
let unreadable: string | undefined;

async function load(tag: string): Promise<void> {
  if (tag !== "en") {
    try {
      const loader = catalogues[`../i18n/${tag}.json`];
      if (!loader) throw new Error("no such catalogue");
      messages = await loader();
    } catch {
      // A catalogue that could not be fetched leaves the interface in English.
      messages = english;
      unreadable = tag;
      tag = "en";
    }
  }
  active = tag;
  const root = document.documentElement;
  root.lang = tag;
  root.dir = isRtl(tag) ? "rtl" : "ltr";
}

/** Loads the catalogue of the language last in use in this browser, or of the browser's own. Called once, before the first screen. */
export function startI18n(): Promise<void> {
  return load(catalogueFor(stored() ?? "") ?? browserLocale());
}

/**
 * Puts `tag` into effect. Every screen is built in one language, so another one is a fresh
 * start of the page; nothing happens when it is already the one in use, or the one this page
 * just failed to fetch: starting again for it would go round without end.
 */
export function switchLocale(tag: string): void {
  const next = catalogueFor(tag) ?? "en";
  if (next === active || next === unreadable) return;
  try {
    window.localStorage.setItem(KEY, next);
  } catch {
    // A browser that keeps nothing would come back in the language it started in, and be
    // sent round again: it stays in the language it has.
    return;
  }
  window.location.reload();
}

/** A language in a menu: its name, and how much of it there is when that is not all. */
function languageChoice(tag: string): string {
  const share = tag === "en" ? 1 : (__TRANSLATED__[tag] ?? 0);
  if (share >= 1) return languageName(tag);
  const percent = new Intl.NumberFormat(active, { style: "percent" }).format(Math.floor(share * 100) / 100);
  return t("{language} ({share} translated)", { language: languageName(tag), share: percent });
}

/**
 * The languages there are catalogues of, as `[tag, name]` in a menu's order; with `current` among
 * them when a stored value names a language there is no catalogue of, so that it is not lost.
 * A language that is only partly translated says so: the rest of the interface stays English.
 */
export function languageOptions(current = ""): [string, string][] {
  const options: [string, string][] = LOCALES.map((spec) => [spec.tag, languageChoice(spec.tag)]);
  options.sort((a, b) => a[1].localeCompare(b[1], active));
  if (current !== "" && !LOCALES.some((spec) => spec.tag === current)) options.unshift([current, current]);
  return options;
}
