import { t } from "@/lib/i18n";

// Apart from the page, which is loaded only when it is opened: the router reads the address first.
export const SUBTITLE_TABS = [
  { id: "general", label: t("General") },
  { id: "languages", label: t("Languages & profiles") },
  { id: "providers", label: t("Providers") },
  { id: "scoring", label: t("Scoring") },
  { id: "sync", label: t("Sync") },
  { id: "translation", label: t("Translation") },
  { id: "postprocessing", label: t("Post-processing") },
] as const;

export type SubtitleTab = (typeof SUBTITLE_TABS)[number]["id"];

export function subtitleTabFrom(value: unknown): SubtitleTab {
  return SUBTITLE_TABS.some((tab) => tab.id === value) ? (value as SubtitleTab) : "general";
}
