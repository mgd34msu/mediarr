// What the subtitle screens read from the server, and the words they use for it.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet } from "./api";
import { uiSettings } from "./uiSettings";
import type {
  Page,
  SubtitleBlacklistItem,
  SubtitleHistoryItem,
  SubtitleHistoryStats,
  SubtitleLanguageOption,
  SubtitleModInfo,
  SubtitleProfile,
  SubtitleProviderStatus,
  SubtitleProviderView,
  SubtitleSecretsView,
  SubtitleSettings,
  SubtitleTitleOverview,
  SubtitleWantedCounts,
  SubtitleWantedItem,
} from "./api-types";

/** Rows on a page of the subtitle tables: the page size of the UI settings. */
export function subtitlePageSize(): number {
  return uiSettings().pageSize;
}

function withQuery(path: string, values: Record<string, string | number | undefined>): string {
  const query = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    if (value !== undefined && value !== "") query.set(name, String(value));
  }
  const text = query.toString();
  return text ? `${path}?${text}` : path;
}

// The first part of every key is the resource the server announces changes of, so that the
// realtime channel refreshes what changed.
export const subtitleSettingsQuery = () =>
  queryOptions({ queryKey: ["settings", "subtitles"], queryFn: ({ signal }) => apiGet<SubtitleSettings>("/subtitle/settings", signal) });

export const subtitleSecretsQuery = () =>
  queryOptions({ queryKey: ["settings", "subtitleSecrets"], queryFn: ({ signal }) => apiGet<SubtitleSecretsView>("/subtitle/secrets", signal) });

export const subtitleLanguagesQuery = () =>
  queryOptions({
    queryKey: ["subtitleLanguage"],
    queryFn: ({ signal }) => apiGet<SubtitleLanguageOption[]>("/subtitle/language", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export const subtitleModsQuery = () =>
  queryOptions({
    queryKey: ["subtitleMod"],
    queryFn: ({ signal }) => apiGet<SubtitleModInfo[]>("/subtitle/mod", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export const subtitleProfilesQuery = () =>
  queryOptions({ queryKey: ["subtitleProfile"], queryFn: ({ signal }) => apiGet<SubtitleProfile[]>("/subtitle/profile", signal) });

export const subtitleProvidersQuery = () =>
  queryOptions({ queryKey: ["subtitleProvider", "list"], queryFn: ({ signal }) => apiGet<SubtitleProviderView[]>("/subtitle/provider", signal) });

export const subtitleProviderStatusQuery = () =>
  queryOptions({ queryKey: ["subtitleProvider", "status"], queryFn: ({ signal }) => apiGet<SubtitleProviderStatus[]>("/subtitle/provider/status", signal) });

export const titleSubtitlesQuery = (titleId: number) =>
  queryOptions({ queryKey: ["subtitle", "title", titleId], queryFn: ({ signal }) => apiGet<SubtitleTitleOverview>(`/subtitle/title/${titleId}`, signal) });

export interface SubtitleWantedView {
  page: number;
  kind: string;
}

export const subtitleWantedQuery = (view: SubtitleWantedView) =>
  queryOptions({
    queryKey: ["subtitleWanted", view, subtitlePageSize()],
    queryFn: ({ signal }) =>
      apiGet<Page<SubtitleWantedItem>>(withQuery("/subtitle/wanted", { page: view.page, pageSize: subtitlePageSize(), kind: view.kind }), signal),
    placeholderData: keepPreviousData,
  });

export const subtitleWantedCountQuery = () =>
  queryOptions({ queryKey: ["subtitleWanted", "count"], queryFn: ({ signal }) => apiGet<SubtitleWantedCounts>("/subtitle/wanted/count", signal) });

export interface SubtitleHistoryView {
  page: number;
  kind: string;
  action: string;
  provider: string;
  titleId?: number;
}

export const subtitleHistoryQuery = (view: SubtitleHistoryView) =>
  queryOptions({
    queryKey: ["subtitleHistory", view, subtitlePageSize()],
    queryFn: ({ signal }) =>
      apiGet<Page<SubtitleHistoryItem>>(
        withQuery("/subtitle/history", {
          page: view.page,
          pageSize: subtitlePageSize(),
          kind: view.kind,
          action: view.action,
          provider: view.provider,
          titleId: view.titleId,
        }),
        signal,
      ),
    placeholderData: keepPreviousData,
  });

export const subtitleStatsQuery = (days: number) =>
  queryOptions({
    queryKey: ["subtitleHistory", "stats", days],
    queryFn: ({ signal }) => apiGet<SubtitleHistoryStats>(withQuery("/subtitle/history/stats", { days }), signal),
  });

export const subtitleBlacklistQuery = (page: number) =>
  queryOptions({
    queryKey: ["subtitleBlacklist", page, subtitlePageSize()],
    queryFn: ({ signal }) => apiGet<Page<SubtitleBlacklistItem>>(withQuery("/subtitle/blacklist", { page, pageSize: subtitlePageSize() }), signal),
    placeholderData: keepPreviousData,
  });

/** What each action of the history is called. */
export const SUBTITLE_ACTIONS: Record<string, string> = {
  downloaded: "Downloaded",
  manual: "Manually downloaded",
  upgraded: "Upgraded",
  uploaded: "Uploaded",
  deleted: "Deleted",
  synced: "Synced",
  translated: "Translated",
  extracted: "Extracted",
  modified: "Modified",
  blacklisted: "Blacklisted",
};

/** `en:forced` as people read it, using the names the server gave. */
export function languageLabel(key: string, names: Map<string, string>): string {
  const [code = key, mark] = key.split(":");
  const name = names.get(code) ?? code;
  if (mark === "forced") return `${name} (forced)`;
  if (mark === "hi") return `${name} (HI)`;
  return name;
}
