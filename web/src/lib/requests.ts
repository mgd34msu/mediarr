// Reads for users, requests, issues, discovery and media servers, and the words for what
// they hold. As in queries.ts, the first part of each key is the realtime resource name.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet, urlBase } from "./api";
import type {
  AuthSessionView,
  DiscoverCollection,
  DiscoverMedia,
  DiscoverMediaStatus,
  DiscoverNamed,
  DiscoverOption,
  DiscoverPartStatus,
  DiscoverRecent,
  DiscoverPerson,
  DiscoverResults,
  DiscoverSlider,
  DiscoverTitle,
  Image,
  IssueCounts,
  IssueKind,
  IssuePage,
  IssueStatus,
  IssueView,
  MediaAvailability,
  MediaRequestBlock,
  MediaRequestCounts,
  MediaRequestPage,
  MediaRequestRule,
  MediaRequestStatus,
  MediaServerAccount,
  MediaServerView,
  NotificationType,
  PermissionInfo,
  PlexDevice,
  UserApiKeyView,
  UserDetail,
  UserImportCandidate,
  UserPage,
  UserRole,
  UserWatchlistEntry,
} from "./shapes";
import { pageRows } from "./uiSettings";
import type { Tone } from "@/ui/feedback";
import { t } from "@/lib/i18n";

function withQuery(path: string, values: Record<string, string | number | boolean | undefined | null>): string {
  const query = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    if (value !== undefined && value !== null && value !== "" && value !== false) query.set(name, String(value));
  }
  const text = query.toString();
  return text ? `${path}?${text}` : path;
}

/** A picture by its address relative to the API, as the server gives `local` and avatars. */
export function localSrc(local: string | null | undefined, height?: number): string | undefined {
  if (!local) return undefined;
  if (/^https?:\/\//.test(local)) return local;
  const base = `${urlBase()}/api/v1/${local.replace(/^\//, "")}`;
  if (height === undefined) return base;
  return `${base}${base.includes("?") ? "&" : "?"}height=${height}`;
}

/** The best picture of the kinds asked for, as an address. */
export function pictureOf(images: readonly Image[], height: number | undefined, ...kinds: Image["kind"][]): string | undefined {
  for (const kind of kinds) {
    const found = images.filter((image) => image.kind === kind && image.season === null);
    if (found.length === 0) continue;
    const best = found.reduce((a, b) => ((b.score ?? 0) > (a.score ?? 0) ? b : a));
    return localSrc(best.local, height);
  }
  return undefined;
}

// ---- users ----

// Rows on a page of the lists of users, requests and issues.
export { pageRows as PAGE };

export interface UserListView {
  page: number;
  search: string;
  sort: string;
}

export const usersQuery = (view: UserListView) =>
  queryOptions({
    queryKey: ["user", "list", view, pageRows],
    queryFn: ({ signal }) => apiGet<UserPage>(withQuery("/user", { page: view.page, pageSize: pageRows, search: view.search, sort: view.sort }), signal),
    placeholderData: keepPreviousData,
  });

export const userQuery = (id: number) => queryOptions({ queryKey: ["user", "one", id], queryFn: ({ signal }) => apiGet<UserDetail>(`/user/${id}`, signal) });

export const permissionsQuery = () =>
  queryOptions({ queryKey: ["permissions"], queryFn: ({ signal }) => apiGet<PermissionInfo[]>("/user/permissions", signal), staleTime: Number.POSITIVE_INFINITY });

export const rolesQuery = () => queryOptions({ queryKey: ["roles"], queryFn: ({ signal }) => apiGet<UserRole[]>("/user/roles", signal), staleTime: Number.POSITIVE_INFINITY });

export const importCandidatesQuery = (serverId: number) =>
  queryOptions({ queryKey: ["user", "import", serverId], queryFn: ({ signal }) => apiGet<UserImportCandidate[]>(`/user/import/${serverId}`, signal) });

export const sessionsQuery = () => queryOptions({ queryKey: ["authSession"], queryFn: ({ signal }) => apiGet<AuthSessionView[]>("/me/session", signal) });

export const apiKeysQuery = () => queryOptions({ queryKey: ["userApiKey"], queryFn: ({ signal }) => apiGet<UserApiKeyView[]>("/me/apikey", signal) });

export const myWatchlistQuery = () => queryOptions({ queryKey: ["userWatchlist", "me"], queryFn: ({ signal }) => apiGet<UserWatchlistEntry[]>("/me/watchlist", signal) });

export const watchlistOfQuery = (userId: number) =>
  queryOptions({ queryKey: ["userWatchlist", userId], queryFn: ({ signal }) => apiGet<UserWatchlistEntry[]>(`/discover/watchlist/${userId}`, signal) });

export const USER_TYPE_LABEL: Record<string, string> = { local: t("Local"), plex: t("Plex"), jellyfin: t("Jellyfin"), emby: t("Emby"), oidc: t("Single sign-on"), external: t("External") };

export const NOTIFICATION_LABEL: Record<NotificationType, string> = {
  requestPending: t("A request waits for approval"),
  requestAutoRequested: t("Something was requested from a watchlist"),
  requestAutoApproved: t("A request was approved by itself"),
  requestApproved: t("A request was approved"),
  requestDeclined: t("A request was declined"),
  requestAvailable: t("A request became available"),
  requestFailed: t("A request could not be added"),
  issueCreated: t("An issue was reported"),
  issueComment: t("An issue was commented on"),
  issueResolved: t("An issue was resolved"),
  issueReopened: t("An issue was reopened"),
  testNotification: t("A test notification"),
};

// ---- requests ----

export interface RequestListView {
  page: number;
  filter: string;
  sort: string;
  mine: boolean;
  userId?: number | undefined;
}

export const requestsQuery = (view: RequestListView, me: number) =>
  queryOptions({
    queryKey: ["mediaRequest", "list", view, pageRows],
    queryFn: ({ signal }) =>
      apiGet<MediaRequestPage>(
        withQuery("/request", { page: view.page, pageSize: pageRows, filter: view.filter, sort: view.sort, requestedBy: view.mine ? me : view.userId }),
        signal,
      ),
    placeholderData: keepPreviousData,
  });

export const requestCountsQuery = () => queryOptions({ queryKey: ["mediaRequest", "count"], queryFn: ({ signal }) => apiGet<MediaRequestCounts>("/request/count", signal) });

export const requestRulesQuery = () => queryOptions({ queryKey: ["mediaRequestRule"], queryFn: ({ signal }) => apiGet<MediaRequestRule[]>("/request/rule", signal) });

export const requestBlocklistQuery = () => queryOptions({ queryKey: ["mediaRequestBlock"], queryFn: ({ signal }) => apiGet<MediaRequestBlock[]>("/request/blocklist", signal) });

/** "deleted" is a request whose files are gone from the media servers and the library since. */
type RequestStatus = MediaRequestStatus | "deleted";

export const REQUEST_STATUS_LABEL: Record<RequestStatus, string> = {
  pending: t("Pending"),
  approved: t("Approved"),
  declined: t("Declined"),
  failed: t("Failed"),
  partiallyAvailable: t("Partly available"),
  available: t("Available"),
  deleted: t("Deleted"),
};

export const REQUEST_STATUS_TONE: Record<RequestStatus, Tone> = {
  pending: "warn",
  approved: "accent",
  declined: "danger",
  failed: "danger",
  partiallyAvailable: "ok",
  available: "ok",
  deleted: "neutral",
};

export const REQUEST_FILTERS: [string, string][] = [
  ["all", t("All")],
  ["pending", t("Pending")],
  ["approved", t("Approved")],
  ["processing", t("Processing")],
  ["available", t("Available")],
  ["unavailable", t("Not available")],
  ["declined", t("Declined")],
  ["failed", t("Failed")],
];

// ---- issues ----

export interface IssueListView {
  page: number;
  filter: string;
  sort: string;
}

export const issuesQuery = (view: IssueListView) =>
  queryOptions({
    queryKey: ["issue", "list", view, pageRows],
    queryFn: ({ signal }) => apiGet<IssuePage>(withQuery("/issue", { page: view.page, pageSize: pageRows, filter: view.filter, sort: view.sort }), signal),
    placeholderData: keepPreviousData,
  });

export const issueQuery = (id: number) => queryOptions({ queryKey: ["issue", "one", id], queryFn: ({ signal }) => apiGet<IssueView>(`/issue/${id}`, signal) });

export const issueCountsQuery = () => queryOptions({ queryKey: ["issue", "count"], queryFn: ({ signal }) => apiGet<IssueCounts>("/issue/count", signal) });

export const ISSUE_KIND_LABEL: Record<IssueKind, string> = { video: t("Video"), audio: t("Audio"), subtitles: t("Subtitles"), other: t("Other") };
export const ISSUE_STATUS_LABEL: Record<IssueStatus, string> = { open: t("Open"), resolved: t("Resolved") };

// ---- discovery ----

export interface DiscoverListParams {
  media?: DiscoverMedia | undefined;
  list: string;
  id?: string | undefined;
  code?: string | undefined;
  region?: string | undefined;
  term?: string | undefined;
  week?: boolean | undefined;
}

export const discoverListQuery = (params: DiscoverListParams, page = 1) =>
  queryOptions({
    queryKey: ["discover", "list", params, page],
    queryFn: ({ signal }) => apiGet<DiscoverResults>(withQuery("/discover/list", { ...params, page }), signal),
    staleTime: 5 * 60_000,
    placeholderData: keepPreviousData,
  });

export const discoverMusicQuery = (term: string, page = 1) =>
  queryOptions({
    queryKey: ["discover", "music", term, page],
    queryFn: ({ signal }) => apiGet<DiscoverResults>(withQuery("/discover/music", { term, page }), signal),
    enabled: term.trim() !== "",
    staleTime: 5 * 60_000,
  });

export const discoverTitleQuery = (mediaType: string, id: string, source?: string) =>
  queryOptions({
    queryKey: ["discover", "title", mediaType, id, source ?? ""],
    queryFn: ({ signal }) => apiGet<DiscoverTitle>(withQuery(`/discover/title/${encodeURIComponent(mediaType)}/${encodeURIComponent(id)}`, { source }), signal),
  });

export const discoverCatalogQuery = (catalog: string, media?: DiscoverMedia, region?: string) =>
  queryOptions({
    queryKey: ["discover", "catalog", catalog, media ?? "", region ?? ""],
    queryFn: ({ signal }) => apiGet<DiscoverOption[]>(withQuery(`/discover/catalog/${catalog}`, { media, region }), signal),
    staleTime: 60 * 60_000,
  });

export const discoverNamedQuery = (term: string, keywords: boolean) =>
  queryOptions({
    queryKey: ["discover", "named", term, keywords],
    queryFn: ({ signal }) => apiGet<DiscoverNamed>(withQuery("/discover/named", { term, keywords, page: 1 }), signal),
    enabled: term.trim().length > 1,
  });

export const personQuery = (id: string) => queryOptions({ queryKey: ["discover", "person", id], queryFn: ({ signal }) => apiGet<DiscoverPerson>(`/discover/person/${encodeURIComponent(id)}`, signal) });

export const collectionQuery = (id: string) =>
  queryOptions({ queryKey: ["discover", "collection", id], queryFn: ({ signal }) => apiGet<DiscoverCollection>(`/discover/collection/${encodeURIComponent(id)}`, signal) });

export const recentlyAddedQuery = () => queryOptions({ queryKey: ["mediaServerItem", "recent"], queryFn: ({ signal }) => apiGet<DiscoverRecent[]>("/discover/recent", signal) });

export const slidersQuery = () => queryOptions({ queryKey: ["discoverSlider"], queryFn: ({ signal }) => apiGet<DiscoverSlider[]>("/discover/slider", signal) });

export const AVAILABILITY_LABEL: Record<MediaAvailability, string> = {
  unknown: "",
  pending: t("Requested"),
  processing: t("Processing"),
  partiallyAvailable: t("Partly available"),
  available: t("Available"),
  blocklisted: t("Blocklisted"),
  deleted: t("Deleted"),
};

export const AVAILABILITY_TONE: Record<MediaAvailability, Tone> = {
  unknown: "neutral",
  pending: "warn",
  processing: "accent",
  partiallyAvailable: "ok",
  available: "ok",
  blocklisted: "danger",
  deleted: "neutral",
};

/**
 * Whether a title can still be asked for. With `parts`, the seasons or albums of the title,
 * they decide: one that is there or on its way says nothing of the others, and with none left
 * there is nothing to choose. When only the specials are left, the status of the title decides
 * as it does without parts: the server takes requests for them only where the settings say so.
 */
export function requestable(status: DiscoverMediaStatus, fourK = false, parts: readonly DiscoverPartStatus[] = []): boolean {
  const availability = fourK ? status.availability4k : status.availability;
  if (parts.length > 0 && availability !== "blocklisted") {
    const left = parts.filter((part) => (fourK ? part.availability4k : part.availability) === "unknown");
    if (left.length === 0) return false;
    if (left.some((part) => part.number !== 0)) return true;
  }
  return availability === "unknown" || availability === "partiallyAvailable" || availability === "deleted";
}

/** The media type a Discover entry is requested as, from the kind of entry. */
export function mediaTypeOf(media: DiscoverMedia, status?: DiscoverMediaStatus): string | undefined {
  if (status?.mediaType) return status.mediaType;
  if (media === "movie") return "movie";
  if (media === "series") return "series";
  if (media === "artist") return "artist";
  return undefined;
}

export const SLIDER_LABEL: Record<DiscoverSlider["kind"], string> = {
  recentlyAdded: t("Recently added"),
  recentRequests: t("Recent requests"),
  plexWatchlist: t("Your watchlist"),
  trending: t("Trending"),
  popularMovies: t("Popular films"),
  movieGenres: t("Film genres"),
  upcomingMovies: t("Upcoming films"),
  studios: t("Studios"),
  popularSeries: t("Popular series"),
  seriesGenres: t("Series genres"),
  upcomingSeries: t("Upcoming series"),
  networks: t("Networks"),
  movieKeyword: t("Films with a keyword"),
  seriesKeyword: t("Series with a keyword"),
  movieGenre: t("Films of a genre"),
  seriesGenre: t("Series of a genre"),
  studio: t("Films of a studio"),
  network: t("Series of a network"),
  search: t("Search results"),
  movieStreaming: t("Films on a streaming service"),
  seriesStreaming: t("Series on a streaming service"),
};

/** The well-known film studios the Studios row offers, by their TMDB company ids. */
export const STUDIOS: [number, string][] = [
  [2, "Walt Disney Pictures"],
  [127928, "20th Century Studios"],
  [34, "Sony Pictures"],
  [174, "Warner Bros. Pictures"],
  [33, "Universal"],
  [4, "Paramount"],
  [3, "Pixar"],
  [521, "DreamWorks"],
  [420, "Marvel Studios"],
  [9993, "DC"],
  [1, "Lucasfilm"],
  [41077, "A24"],
];

/** The well-known networks the Networks row offers, by their TMDB network ids. */
export const NETWORKS: [number, string][] = [
  [213, "Netflix"],
  [2739, "Disney+"],
  [1024, "Prime Video"],
  [2552, "Apple TV+"],
  [453, "Hulu"],
  [49, "HBO"],
  [4353, "Discovery+"],
  [2, "ABC"],
  [19, "FOX"],
  [359, "Cinemax"],
  [174, "AMC"],
  [67, "Showtime"],
  [318, "Starz"],
  [71, "The CW"],
  [6, "NBC"],
  [16, "CBS"],
  [4330, "Paramount+"],
  [4, "BBC One"],
  [56, "Cartoon Network"],
  [80, "Adult Swim"],
  [13, "Nickelodeon"],
  [3353, "Peacock"],
];

// ---- media servers ----

export const mediaServersQuery = () => queryOptions({ queryKey: ["mediaServer", "list"], queryFn: ({ signal }) => apiGet<MediaServerView[]>("/mediaserver", signal) });

export const mediaServerAccountsQuery = (id: number) =>
  queryOptions({ queryKey: ["mediaServer", "accounts", id], queryFn: ({ signal }) => apiGet<MediaServerAccount[]>(`/mediaserver/${id}/accounts`, signal) });

export const plexDevicesQuery = (enabled: boolean) =>
  queryOptions({ queryKey: ["mediaServer", "plexDevices"], queryFn: ({ signal }) => apiGet<PlexDevice[]>("/mediaserver/plex/devices", signal), enabled, retry: false });

export const SERVER_KIND_LABEL: Record<MediaServerView["kind"], string> = { plex: t("Plex"), jellyfin: t("Jellyfin"), emby: t("Emby") };
