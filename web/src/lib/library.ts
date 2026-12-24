// What the library knows about titles besides the titles themselves: their files, their
// history, what is wanted, what comes out when, and for movies their collections.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet, urlBase } from "./api";
import type {
  ArtistImportCandidate,
  CalendarEntry,
  ManualImportCandidate,
  MediaFile,
  MediaHistoryRecord,
  MovieCollection,
  MovieImportCandidate,
  Page,
  RenamePreview,
  RootFolder,
  SeriesImportCandidate,
  Title,
  TitleStats,
} from "./api-types";
import { t } from "@/lib/i18n";

function withQuery(path: string, values: Record<string, string | number | boolean | undefined>): string {
  const query = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    if (value !== undefined && value !== "") query.set(name, String(value));
  }
  const text = query.toString();
  return text ? `${path}?${text}` : path;
}

export const titleFilesQuery = (titleId: number) =>
  queryOptions({ queryKey: ["mediaFile", "title", titleId], queryFn: ({ signal }) => apiGet<MediaFile[]>(`/title/${titleId}/files`, signal) });

/** Everything that happened to a title, newest first: the history of any of its items is in it, however long ago. */
export const titleHistoryQuery = (titleId: number) =>
  queryOptions({
    queryKey: ["history", "title", titleId],
    queryFn: async ({ signal }): Promise<Page<MediaHistoryRecord>> => {
      const records = await apiGet<MediaHistoryRecord[]>(`/media-history/title/${titleId}`, signal);
      return { page: 1, pageSize: records.length, total: records.length, records };
    },
  });

export const renamePreviewQuery = (titleId: number) =>
  queryOptions({ queryKey: ["mediaFile", "rename", titleId], queryFn: ({ signal }) => apiGet<RenamePreview[]>(`/title/${titleId}/rename`, signal) });

export const statsQuery = (mediaType: string) =>
  queryOptions({
    queryKey: ["mediaFile", "stats", mediaType],
    queryFn: ({ signal }) => apiGet<TitleStats[]>(`/stats/${encodeURIComponent(mediaType)}`, signal),
    // The figures of every title at once: announced changes do not have them counted again and again.
    meta: { everyMs: 10_000 },
  });

export interface CalendarView {
  start: string;
  end: string;
  unmonitored: boolean;
}

export const calendarQuery = (view: CalendarView) =>
  queryOptions({
    queryKey: ["title", "calendar", view],
    queryFn: ({ signal }) => apiGet<CalendarEntry[]>(withQuery("/calendar", { ...view, unmonitored: view.unmonitored || undefined }), signal),
    placeholderData: keepPreviousData,
  });

/** The address of the calendar feed, for calendar applications; they cannot sign in, so `apikey` is what lets them read it. */
export function calendarFeedUrl(unmonitored: boolean, apikey?: string): string {
  const path = withQuery("/calendar/feed.ics", { unmonitored: unmonitored || undefined, apikey });
  return `${window.location.origin}${urlBase()}/api/v1${path}`;
}

export interface ManualImportView {
  folder: string;
  downloadId: string;
  titleId?: number;
  filterExistingFiles: boolean;
}

export const manualImportQuery = (view: ManualImportView) =>
  queryOptions({
    queryKey: ["mediaFile", "manual", view],
    queryFn: ({ signal }) =>
      apiGet<ManualImportCandidate[]>(
        withQuery("/manualimport", { folder: view.folder, downloadId: view.downloadId, titleId: view.titleId, filterExistingFiles: view.filterExistingFiles }),
        signal,
      ),
    enabled: view.folder !== "" || view.downloadId !== "",
  });

export const collectionsQuery = () => queryOptions({ queryKey: ["collection", "list"], queryFn: ({ signal }) => apiGet<MovieCollection[]>("/collection", signal) });

/**
 * What a root folder is called in a list to choose from: its name, and its path beside it when
 * another one in the list has the same name, as `/disk1/movies` and `/disk2/movies` do.
 */
export function rootFolderLabel(folder: RootFolder, listed: RootFolder[]): string {
  const name = folder.name || folder.path;
  const shared = listed.some((other) => other.id !== folder.id && other.name.toLowerCase() === name.toLowerCase());
  return shared ? `${name} (${folder.path})` : name;
}

/** A folder of a root folder no title uses, as every media type that imports existing folders describes it. */
export type ImportCandidate = ArtistImportCandidate | MovieImportCandidate | SeriesImportCandidate;

/** The folders alone, which are there at once: what each fits is asked for one by one. */
export const importFoldersQuery = (api: string, rootFolderId: number) =>
  queryOptions({
    queryKey: ["rootFolder", "import", api, rootFolderId],
    queryFn: ({ signal }) => apiGet<ImportCandidate[]>(withQuery(`/${api}/import/${rootFolderId}`, { lookUp: false }), signal),
  });

/**
 * What one folder fits, asked of the metadata providers: up to a second or more for each. That
 * nothing fits is asked anew the next time, as one of the providers may have been away.
 */
export const importMatchQuery = (api: string, rootFolderId: number, folder: string) =>
  queryOptions({
    queryKey: ["importMatch", api, rootFolderId, folder],
    queryFn: async ({ signal }) => (await apiGet<ImportCandidate[]>(withQuery(`/${api}/import/${rootFolderId}`, { folder }), signal))[0] ?? null,
    staleTime: (query) => (query.state.data?.matches.length ? 15 * 60_000 : 0),
    gcTime: 15 * 60_000,
  });

// ----- what titles carry in their data --------------------------------------------------------

export interface DataImage {
  kind: string;
  url: string;
  local?: string | null;
}

export interface DataCredit {
  kind: "cast" | "crew";
  name: string;
  character?: string | null;
  job?: string | null;
  image?: string | null;
}

function record(title: Title): Record<string, unknown> {
  const data = title.data;
  return data !== null && typeof data === "object" && !Array.isArray(data) ? (data as Record<string, unknown>) : {};
}

/** A text value of a title's data, when there is one. */
export function dataText(title: Title, key: string): string | undefined {
  const value = record(title)[key];
  return typeof value === "string" && value !== "" ? value : typeof value === "number" ? String(value) : undefined;
}

export function dataList(title: Title, key: string): string[] {
  const value = record(title)[key];
  return Array.isArray(value) ? value.filter((entry): entry is string => typeof entry === "string") : [];
}

export function dataImages(title: Title): DataImage[] {
  const value = record(title).images;
  if (!Array.isArray(value)) return [];
  return value.filter((entry): entry is DataImage => typeof entry === "object" && entry !== null && typeof (entry as DataImage).url === "string");
}

export function dataCredits(title: Title): DataCredit[] {
  const value = record(title).credits;
  if (!Array.isArray(value)) return [];
  return value.filter((entry): entry is DataCredit => typeof entry === "object" && entry !== null && typeof (entry as DataCredit).name === "string");
}

export function dataRatings(title: Title): [string, number][] {
  const value = record(title).ratings;
  if (value === null || typeof value !== "object" || Array.isArray(value)) return [];
  return Object.entries(value as Record<string, unknown>).flatMap(([source, rating]) => {
    const number = typeof rating === "number" ? rating : typeof rating === "object" && rating !== null ? (rating as { value?: unknown }).value : undefined;
    return typeof number === "number" ? [[source, number] as [string, number]] : [];
  });
}

export function dataCollection(title: Title): { tmdbId: number; title: string } | undefined {
  const value = record(title).collection;
  if (value === null || typeof value !== "object") return undefined;
  const entry = value as { tmdbId?: unknown; title?: unknown };
  return typeof entry.tmdbId === "number" && typeof entry.title === "string" ? { tmdbId: entry.tmdbId, title: entry.title } : undefined;
}

/** The address Mediarr serves a provider's picture at: the browser never asks the provider. */
export function pictureSrc(url: string, height?: 70 | 180 | 250 | 360 | 500): string {
  const query = new URLSearchParams({ url });
  if (height !== undefined) query.set("height", String(height));
  return `${urlBase()}/api/v1/metadata/image?${query.toString()}`;
}

export function pickDataImage(images: DataImage[], ...kinds: string[]): DataImage | undefined {
  for (const kind of kinds) {
    const found = images.find((image) => image.kind === kind);
    if (found) return found;
  }
  return undefined;
}

export const EVENT_LABEL: Record<string, string> = {
  unknown: t("Unknown"),
  grabbed: t("Grabbed"),
  downloadFolderImported: t("Imported"),
  downloadFailed: t("Download failed"),
  fileDeleted: t("Deleted"),
  folderImported: t("Folder imported"),
  fileRenamed: t("Renamed"),
  downloadIgnored: t("Ignored"),
  fileRetagged: t("Tags written"),
  importIncomplete: t("Partly imported"),
};
