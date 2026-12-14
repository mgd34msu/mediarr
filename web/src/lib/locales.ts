// The languages the interface is translated into, and where each translation was taken from.
// Shared by the interface and by tools/i18n/fill.ts, which writes the catalogues.

export interface LocaleSpec {
  /** The language tag, as the catalogue is named (`src/i18n/<tag>.json`). */
  tag: string;
  /** Written right to left. */
  rtl?: boolean;
  /** The upstream catalogues of the Servarr applications (Radarr, Sonarr, Lidarr, Prowlarr) it is filled from, by file name. */
  servarr: string[];
  /** The upstream catalogues of Seerr it is filled from, by file name. */
  seerr: string[];
  /** A catalogue of the same language whose translations stand in where this one has none. */
  fallback?: string;
}

export const LOCALES: readonly LocaleSpec[] = [
  { tag: "en", servarr: ["en"], seerr: ["en"] },
  { tag: "ar", rtl: true, servarr: ["ar"], seerr: ["ar"] },
  { tag: "bg", servarr: ["bg"], seerr: ["bg"] },
  { tag: "bn", servarr: ["bn"], seerr: [] },
  { tag: "bs", servarr: ["bs"], seerr: [] },
  { tag: "ca", servarr: ["ca"], seerr: ["ca"] },
  { tag: "cs", servarr: ["cs"], seerr: ["cs"] },
  { tag: "da", servarr: ["da"], seerr: ["da"] },
  { tag: "de", servarr: ["de"], seerr: ["de"] },
  { tag: "el", servarr: ["el"], seerr: ["el"] },
  { tag: "es", servarr: ["es"], seerr: ["es"] },
  { tag: "es-MX", servarr: ["es_MX"], seerr: ["es_MX"], fallback: "es" },
  { tag: "et", servarr: ["et"], seerr: ["et"] },
  { tag: "eu", servarr: [], seerr: ["eu"] },
  { tag: "fa", rtl: true, servarr: ["fa"], seerr: [] },
  { tag: "fi", servarr: ["fi"], seerr: ["fi"] },
  { tag: "fr", servarr: ["fr"], seerr: ["fr"] },
  { tag: "he", rtl: true, servarr: ["he"], seerr: ["he"] },
  { tag: "hi", servarr: ["hi"], seerr: ["hi"] },
  { tag: "hr", servarr: ["hr"], seerr: ["hr"] },
  { tag: "hu", servarr: ["hu"], seerr: ["hu"] },
  { tag: "id", servarr: ["id"], seerr: ["id"] },
  { tag: "is", servarr: ["is"], seerr: [] },
  { tag: "it", servarr: ["it"], seerr: ["it"] },
  { tag: "ja", servarr: ["ja"], seerr: ["ja"] },
  { tag: "kab", servarr: [], seerr: ["kab"] },
  { tag: "ko", servarr: ["ko"], seerr: ["ko"] },
  { tag: "lb", servarr: [], seerr: ["lb"] },
  { tag: "lt", servarr: ["lt"], seerr: ["lt"] },
  { tag: "lv", servarr: ["lv"], seerr: [] },
  { tag: "nb-NO", servarr: ["nb_NO"], seerr: ["nb_NO"] },
  { tag: "nl", servarr: ["nl"], seerr: ["nl"] },
  { tag: "pl", servarr: ["pl"], seerr: ["pl"] },
  { tag: "pt", servarr: ["pt"], seerr: ["pt_PT"] },
  { tag: "pt-BR", servarr: ["pt_BR"], seerr: ["pt_BR"] },
  { tag: "ro", servarr: ["ro"], seerr: ["ro"] },
  { tag: "ru", servarr: ["ru"], seerr: ["ru"] },
  { tag: "sk", servarr: ["sk"], seerr: ["sk"] },
  { tag: "sl", servarr: [], seerr: ["sl"] },
  { tag: "sq", servarr: [], seerr: ["sq"] },
  { tag: "sr", servarr: ["sr"], seerr: ["sr"] },
  { tag: "sv", servarr: ["sv"], seerr: ["sv"] },
  { tag: "ta", servarr: ["ta"], seerr: [] },
  { tag: "th", servarr: ["th"], seerr: [] },
  { tag: "tr", servarr: ["tr"], seerr: ["tr"] },
  { tag: "uk", servarr: ["uk"], seerr: ["uk"] },
  { tag: "vi", servarr: ["vi"], seerr: ["vi"] },
  { tag: "zh-Hans", servarr: ["zh_CN", "zh_Hans"], seerr: ["zh_Hans"] },
  { tag: "zh-Hant", servarr: ["zh_TW"], seerr: ["zh_Hant"] },
];

/**
 * The catalogue that serves a language tag as a browser or a person gives it: the tag itself,
 * else its language with the region or script dropped, else the script a Chinese region
 * writes in; `undefined` when there is none.
 */
export function catalogueFor(wanted: string): string | undefined {
  const tag = wanted.trim().replace(/_/g, "-");
  if (tag === "") return undefined;
  const lower = tag.toLowerCase();
  const exact = LOCALES.find((spec) => spec.tag.toLowerCase() === lower);
  if (exact) return exact.tag;
  const [language = "", ...rest] = lower.split("-");
  if (language === "zh") {
    const traditional = rest.some((part) => ["hant", "tw", "hk", "mo"].includes(part));
    return traditional ? "zh-Hant" : "zh-Hans";
  }
  if (language === "no" || language === "nb" || language === "nn") return "nb-NO";
  return LOCALES.find((spec) => spec.tag.toLowerCase() === language)?.tag;
}
