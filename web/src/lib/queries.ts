// Every read the interface makes, in one place. The first part of a key is the name the
// realtime channel uses for the resource, so that a change announced there finds what to
// refresh (see `keysFor`).

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet } from "./api";
import { pageRows } from "./uiSettings";
import type {
  BackupInfo,
  DownloadClientKind,
  DownloadClientView,
  ImportListExclusionResource,
  ImportListResource,
  ImportListSchema,
  QueueSummary,
  RemotePathMapping,
  Command,
  DiskSpace,
  HealthIssue,
  LogFile,
  MediaTypeDescriptor,
  Page,
  PendingRestore,
  RootFolder,
  SystemStatus,
  Tag,
  TagDetail,
  Task,
  Title,
  TitleDetail,
} from "./shapes";

export const statusQuery = () =>
  queryOptions({ queryKey: ["system", "status"], queryFn: ({ signal }) => apiGet<SystemStatus>("/system/status", signal), staleTime: 60_000 });

export const mediaTypesQuery = () =>
  queryOptions({
    queryKey: ["mediatype"],
    queryFn: ({ signal }) => apiGet<MediaTypeDescriptor[]>("/mediatype", signal),
    // The media types are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const healthQuery = () => queryOptions({ queryKey: ["health"], queryFn: ({ signal }) => apiGet<HealthIssue[]>("/health", signal) });

export const diskSpaceQuery = () => queryOptions({ queryKey: ["rootFolder", "diskSpace"], queryFn: ({ signal }) => apiGet<DiskSpace[]>("/diskspace", signal) });

export const tagsQuery = () => queryOptions({ queryKey: ["tag", "detail"], queryFn: ({ signal }) => apiGet<TagDetail[]>("/tag/detail", signal) });

/** The tags alone, for pickers: what each is called, without what carries it. */
export const tagListQuery = () => queryOptions({ queryKey: ["tag", "list"], queryFn: ({ signal }) => apiGet<Tag[]>("/tag", signal) });

export const rootFoldersQuery = () => queryOptions({ queryKey: ["rootFolder", "list"], queryFn: ({ signal }) => apiGet<RootFolder[]>("/rootfolder", signal) });

/** One root folder with the folders in it that nothing in the library uses; the list leaves those out. */
export const rootFolderQuery = (id: number) => queryOptions({ queryKey: ["rootFolder", "one", id], queryFn: ({ signal }) => apiGet<RootFolder>(`/rootfolder/${id}`, signal) });

export const commandsQuery = () => queryOptions({ queryKey: ["command"], queryFn: ({ signal }) => apiGet<Command[]>("/command", signal) });

export const tasksQuery = () => queryOptions({ queryKey: ["task"], queryFn: ({ signal }) => apiGet<Task[]>("/task", signal) });

export const backupsQuery = () => queryOptions({ queryKey: ["backup", "list"], queryFn: ({ signal }) => apiGet<BackupInfo[]>("/backup", signal) });

export const pendingRestoreQuery = () =>
  queryOptions({ queryKey: ["backup", "restore"], queryFn: ({ signal }) => apiGet<PendingRestore | null>("/backup/restore", signal) });

export const settingsSectionsQuery = () => queryOptions({ queryKey: ["settings"], queryFn: ({ signal }) => apiGet<string[]>("/settings", signal), staleTime: Number.POSITIVE_INFINITY });

export const libraryCountsQuery = () =>
  queryOptions({ queryKey: ["title", "counts"], queryFn: ({ signal }) => apiGet<Record<string, number>>("/library/counts", signal) });

export interface LibraryView {
  page: number;
  search: string;
  /** One of the media type's sort keys; the first when left out. */
  sortBy?: string;
  descending?: boolean;
  /** Only titles with a monitored version ("true"), or with none ("false"). */
  monitored?: "" | "true" | "false";
  /** `<field>:<value>` of a sortable field of the titles' data. */
  filter?: string;
  /** Titles on a page; PAGE_SIZE when left out. */
  pageSize?: number;
}

export const PAGE_SIZE = 50;

export function withQuery(path: string, values: Record<string, string | number | undefined>): string {
  const query = new URLSearchParams();
  for (const [name, value] of Object.entries(values)) {
    if (value !== undefined && value !== "") query.set(name, String(value));
  }
  const text = query.toString();
  return text ? `${path}?${text}` : path;
}

export const libraryQuery = (mediaType: string, view: LibraryView) =>
  queryOptions({
    queryKey: ["title", "list", mediaType, view],
    queryFn: ({ signal }) =>
      apiGet<Page<Title>>(withQuery(`/library/${encodeURIComponent(mediaType)}`, {
          page: view.page,
          pageSize: view.pageSize ?? PAGE_SIZE,
          search: view.search,
          sortBy: view.sortBy,
          descending: view.descending ? "true" : undefined,
          monitored: view.monitored,
          filter: view.filter,
        }), signal),
    // The page that was showing stays while the next one loads.
    placeholderData: keepPreviousData,
  });

export const titleQuery = (id: number) => queryOptions({ queryKey: ["title", "one", id], queryFn: ({ signal }) => apiGet<TitleDetail>(`/title/${id}`, signal) });

export const logFilesQuery = () => queryOptions({ queryKey: ["log", "files"], queryFn: ({ signal }) => apiGet<LogFile[]>("/log/file", signal) });

export const settingsQuery = <T>(section: string) =>
  queryOptions({ queryKey: [`settings/${section}`], queryFn: ({ signal }) => apiGet<T>(`/settings/${encodeURIComponent(section)}`, signal) });

export const downloadClientKindsQuery = () =>
  queryOptions({
    queryKey: ["downloadClient", "kinds"],
    queryFn: ({ signal }) => apiGet<DownloadClientKind[]>("/downloadclient/kind", signal),
    // The kinds are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const downloadClientsQuery = () =>
  queryOptions({ queryKey: ["downloadClient", "list"], queryFn: ({ signal }) => apiGet<DownloadClientView[]>("/downloadclient", signal) });

export const importListSchemaQuery = () =>
  queryOptions({
    queryKey: ["importList", "schema"],
    queryFn: ({ signal }) => apiGet<ImportListSchema>("/importlist/schema", signal),
    // The kinds are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const importListsQuery = () => queryOptions({ queryKey: ["importList", "list"], queryFn: ({ signal }) => apiGet<ImportListResource[]>("/importlist", signal) });

export interface ExclusionView {
  page: number;
  search: string;
}

export const importListExclusionsQuery = (view: ExclusionView) =>
  queryOptions({
    queryKey: ["importListExclusion", view, pageRows],
    queryFn: async ({ signal }) => {
      const ask = (page: number) => apiGet<Page<ImportListExclusionResource>>(withQuery("/exclusions", { page, pageSize: pageRows, search: view.search }), signal);
      const found = await ask(view.page);
      // Removing all that was on a later page leaves it empty: the last page there is stands in.
      return found.records.length === 0 && found.page > 1 && found.total > 0 ? ask(Math.ceil(found.total / found.pageSize)) : found;
    },
    placeholderData: keepPreviousData,
  });

export const remotePathMappingsQuery = () =>
  queryOptions({ queryKey: ["remotePathMapping"], queryFn: ({ signal }) => apiGet<RemotePathMapping[]>("/remotepathmapping", signal) });

export const queueStatusQuery = () => queryOptions({ queryKey: ["queue", "status"], queryFn: ({ signal }) => apiGet<QueueSummary>("/queue/status", signal) });

// Resources whose change also changes what another resource's reads return.
const ALSO: Record<string, string[]> = {
  // A finished command is how tasks, backups and health checks get done.
  command: ["task", "backup", "metadataCache", "queue"],
  // The reading of a release title is scored with these.
  customFormat: ["parse"],
  qualityProfile: ["parse"],
  // Titles carry tags and live in root folders; their counts are part of both.
  title: ["tag", "rootFolder", "discover"],
  tag: ["title", "autoTag"],
  // A provider's state is part of the health of the application and of each media type's order.
  metadataProvider: ["health", "metadataSettings"],
  metadataSettings: ["metadataProvider"],
  metadataSource: ["health"],
  // A purged or refreshed cache changes what the providers' answers are.
  metadataCache: ["metadataSearch", "metadataTitle", "metadataAlbum", "metadataCredits", "metadataMappings"],
  // A client's state and the mappings are part of the health, and of what the queue shows.
  downloadClient: ["health", "queue"],
  notification: ["health", "tag"],
  remotePathMapping: ["health", "queue"],
  // A grab adds to the queue; a failed download adds to the blocklist. Each is in the history.
  grab: ["queue", "history"],
  downloadFailed: ["queue", "blocklist", "history"],
  downloadImported: ["queue", "title", "mediaRequest", "discover", "history"],
  queue: ["blocklist"],
  // Indexers and proxies carry tags; what a tag is used by counts them.
  indexer: ["tag"],
  // Lists carry tags, and the health says when they fail or have lost their root folder.
  importList: ["tag", "health"],
  rootFolder: ["importList"],
  indexerProxy: ["tag"],
  // Requests, the blocklist and what the media servers hold are the marks on Discover.
  mediaRequest: ["discover", "issue"],
  mediaRequestBlock: ["discover"],
  mediaServer: ["discover", "mediaServerItem"],
  mediaServerItem: ["discover", "mediaRequest"],
  // A changed user may be the one signed in.
  user: ["authMe"],
  issue: ["discover"],
  // What a media file has decides what it misses; what is done is recorded.
  subtitle: ["subtitleWanted", "subtitleHistory"],
  // Wanted, the calendar and the library say what is on disk; deleting a file announces no title.
  mediaFile: ["title", "subtitle", "subtitleWanted"],
  logFile: ["log"],
  mediaStatusMark: ["discover"],
  subtitleProfile: ["subtitle", "subtitleWanted"],
  subtitleHistory: ["subtitle"],
  subtitleBlacklist: ["subtitleHistory"],
  subtitleProvider: ["health"],
  userWatchlist: ["discover"],
  // Applying a sync changes what Mediarr has, and so the preview and what the sync wrote.
  trashHistory: ["trashSync", "customFormat", "qualityProfile", "qualityDefinition", "naming"],
  trashSelection: ["trashSync"],
  trashOverride: ["trashSync"],
  // A run changes when its rule last ran and how.
  maintenanceRun: ["maintenanceRule"],
  maintenanceRule: ["maintenanceRun"],
  // A run that ends changes whether one is going on; an import changes nearly everything.
  migrationRun: ["migration", "title", "rootFolder", "tag", "health"],
};

/** The first parts of the keys to refresh when the server announces a change to `resource`. */
export function keysFor(resource: string): string[] {
  return [resource, ...(ALSO[resource] ?? [])];
}
