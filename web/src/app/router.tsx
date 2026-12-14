import { createRootRoute, createRoute, createRouter, redirect, type SearchSchemaInput, stripSearchParams } from "@tanstack/react-router";
import { urlBase } from "@/lib/api";
import type { LogLevel } from "@/lib/shapes";
import { useCan } from "@/lib/auth";
import { AuthGate } from "./AuthGate";
import { Dashboard } from "./pages/Dashboard";
import { browseSearchFrom, CollectionPage, DiscoverListPage, DiscoverSearchPage, PersonPage } from "./pages/discover/Browse";
import { DiscoverPage } from "./pages/discover/Discover";
import { TitleRequestPage } from "./pages/discover/TitleRequest";
import { IssuePage, IssuesPage } from "./pages/requests/Issues";
import { RequestsPage } from "./pages/requests/Requests";
import { MediaServersPage } from "./pages/settings/MediaServers";
import { UsersSettingsPage } from "./pages/settings/UsersSettings";
import { TrashGuidesPage } from "./pages/settings/TrashGuides";
import { MaintenanceRulesPage } from "./pages/settings/MaintenanceRules";
import { ProfilePage } from "./pages/users/Profile";
import { UserEditPage } from "./pages/users/UserEdit";
import { UsersPage } from "./pages/users/Users";
import { AppProfilesPage } from "./pages/indexers/AppProfiles";
import { HistoryPage as IndexerHistoryPage } from "./pages/indexers/History";
import { IndexersPage } from "./pages/indexers/Indexers";
import { ProxiesPage } from "./pages/indexers/Proxies";
import { SearchPage } from "./pages/indexers/Search";
import { IndexerSettingsPage } from "./pages/indexers/Settings";
import { StatsPage } from "./pages/indexers/Stats";
import { LibraryPage } from "./pages/Library";
import { MetadataAlbumPage, MetadataTitlePage } from "./pages/MetadataDetail";
import { MetadataSearchPage } from "./pages/MetadataSearch";
import { ActivityHistoryPage } from "./pages/activity/History";
import { ActivityBlocklistPage } from "./pages/activity/Blocklist";
import { ActivityQueuePage } from "./pages/activity/Queue";
import { NotFound } from "./pages/NotFound";
import { CustomFormatsPage } from "./pages/settings/CustomFormats";
import { ConnectPage } from "./pages/settings/Connect";
import { DownloadClientsPage } from "./pages/settings/DownloadClients";
import { ImportListsPage } from "./pages/settings/ImportLists";
import { GeneralSettingsPage } from "./pages/settings/General";
import { MediaManagementPage } from "./pages/settings/MediaManagement";
import { MetadataSettingsPage } from "./pages/settings/Metadata";
import { ProfilesPage } from "./pages/settings/Profiles";
import { QualityPage } from "./pages/settings/Quality";
import { RemotePathMappingsPage } from "./pages/settings/RemotePathMappings";
import { RootFoldersPage } from "./pages/settings/RootFolders";
import { TagsPage } from "./pages/settings/Tags";
import { BackupsPage } from "./pages/system/Backups";
import { HealthPage } from "./pages/system/Health";
import { LogsPage } from "./pages/system/Logs";
import { ParsePage } from "./pages/system/Parse";
import { QueuePage } from "./pages/system/Queue";
import { StatusPage } from "./pages/system/Status";
import { TasksPage } from "./pages/system/Tasks";
import { UpdatesPage } from "./pages/system/Updates";
import { UiSettingsPage } from "./pages/settings/UiSettings";
import { TitleDetailPage } from "./pages/TitleDetail";
import { CalendarPage } from "./pages/Calendar";
import { CollectionsPage } from "./pages/movies/Collections";
import { ImportExistingPage } from "./pages/title/ImportExisting";
import { ItemPassPage } from "./pages/title/ItemPass";
import { ManualImportPage } from "./pages/wanted/ManualImport";
import { SubtitleProviderStatusPage } from "./pages/subtitles/ProviderStatus";
import { SubtitleHistoryPage } from "./pages/subtitles/SubtitleHistory";
import { SubtitleSettingsPage, subtitleTabFrom } from "./pages/subtitles/SubtitleSettings";
import { WantedSubtitlesPage } from "./pages/subtitles/WantedSubtitles";
import { WantedCutoffPage, WantedMissingPage } from "./pages/wanted/Wanted";
import { ActivitySection, IndexersSection, SettingsSection, SystemSection, WantedSection } from "./sections";

/** A page number from an address: whole and at least one, whatever was typed there. */
export function pageFrom(value: unknown): number {
  const page = typeof value === "number" ? value : typeof value === "string" ? Number(value) : Number.NaN;
  return Number.isSafeInteger(page) && page >= 1 ? page : 1;
}

function textFrom(value: unknown): string {
  return typeof value === "string" ? value : typeof value === "number" ? String(value) : "";
}

const LEVELS: readonly string[] = ["trace", "debug", "info", "warn", "error"];

export function levelFrom(value: unknown): LogLevel | "" {
  return typeof value === "string" && LEVELS.includes(value) ? (value as LogLevel) : "";
}

const root = createRootRoute({ component: AuthGate, notFoundComponent: NotFound });

/** Home: the state of the installation for those who run it, Discover for everyone else. */
function Home() {
  const can = useCan();
  return can("MANAGE_SETTINGS") ? <Dashboard /> : <DiscoverPage />;
}

const home = createRoute({ getParentRoute: () => root, path: "/", component: Home });

const discover = createRoute({ getParentRoute: () => root, path: "discover", component: DiscoverPage });
const discoverList = createRoute({
  getParentRoute: () => root,
  path: "discover/list",
  component: DiscoverListPage,
  validateSearch: (search: Record<string, unknown>) => browseSearchFrom(search),
});
const discoverSearch = createRoute({
  getParentRoute: () => root,
  path: "discover/search",
  component: DiscoverSearchPage,
  validateSearch: (search: { q?: string } & SearchSchemaInput) => ({ q: textFrom(search.q) }),
  search: { middlewares: [stripSearchParams({ q: "" })] },
});
const discoverTitle = createRoute({
  getParentRoute: () => root,
  path: "discover/title/$mediaType/$id",
  component: TitleRequestPage,
  validateSearch: (search: { source?: string } & SearchSchemaInput) => ({ source: textFrom(search.source) }),
  search: { middlewares: [stripSearchParams({ source: "" })] },
});
const discoverPerson = createRoute({ getParentRoute: () => root, path: "discover/person/$id", component: PersonPage });
const discoverCollection = createRoute({ getParentRoute: () => root, path: "discover/collection/$id", component: CollectionPage });

const requests = createRoute({
  getParentRoute: () => root,
  path: "requests",
  component: RequestsPage,
  validateSearch: (search: { page?: number; filter?: string; sort?: string; mine?: boolean } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    filter: textFrom(search.filter) || "all",
    sort: textFrom(search.sort) || "added",
    mine: search.mine === true || (search.mine as unknown) === "true",
  }),
  search: { middlewares: [stripSearchParams({ page: 1, filter: "all", sort: "added", mine: false })] },
});
const issues = createRoute({
  getParentRoute: () => root,
  path: "issues",
  component: IssuesPage,
  validateSearch: (search: { page?: number; filter?: string; sort?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    filter: textFrom(search.filter) || "open",
    sort: textFrom(search.sort) || "added",
  }),
  search: { middlewares: [stripSearchParams({ page: 1, filter: "open", sort: "added" })] },
});
const issue = createRoute({ getParentRoute: () => root, path: "issues/$id", component: IssuePage });
const users = createRoute({
  getParentRoute: () => root,
  path: "users",
  component: UsersPage,
  validateSearch: (search: { page?: number; q?: string; sort?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    q: textFrom(search.q),
    sort: textFrom(search.sort) || "created",
  }),
  search: { middlewares: [stripSearchParams({ page: 1, q: "", sort: "created" })] },
});
const user = createRoute({ getParentRoute: () => root, path: "users/$id", component: UserEditPage });
const profile = createRoute({ getParentRoute: () => root, path: "profile", component: ProfilePage });

const system = createRoute({ getParentRoute: () => root, path: "system", component: SystemSection });
const systemIndex = createRoute({
  getParentRoute: () => system,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/system/status", replace: true });
  },
});
const status = createRoute({ getParentRoute: () => system, path: "status", component: StatusPage });
const health = createRoute({ getParentRoute: () => system, path: "health", component: HealthPage });
const tasks = createRoute({ getParentRoute: () => system, path: "tasks", component: TasksPage });
const queue = createRoute({ getParentRoute: () => system, path: "queue", component: QueuePage });
const logs = createRoute({
  getParentRoute: () => system,
  path: "logs",
  component: LogsPage,
  validateSearch: (search: { page?: number; level?: LogLevel | ""; q?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    level: levelFrom(search.level),
    q: textFrom(search.q),
  }),
  // What is not said in an address is the first page of everything.
  search: { middlewares: [stripSearchParams({ page: 1, level: "" as const, q: "" })] },
});
const backups = createRoute({ getParentRoute: () => system, path: "backups", component: BackupsPage });
const parse = createRoute({ getParentRoute: () => system, path: "parse", component: ParsePage });
const updates = createRoute({ getParentRoute: () => system, path: "updates", component: UpdatesPage });
const subtitleProviders = createRoute({ getParentRoute: () => system, path: "subtitle-providers", component: SubtitleProviderStatusPage });

const indexers = createRoute({ getParentRoute: () => root, path: "indexers", component: IndexersSection });
const indexersIndex = createRoute({
  getParentRoute: () => indexers,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/indexers/list", replace: true });
  },
});
const indexerList = createRoute({ getParentRoute: () => indexers, path: "list", component: IndexersPage });
const indexerSearch = createRoute({ getParentRoute: () => indexers, path: "search", component: SearchPage });
const indexerStats = createRoute({ getParentRoute: () => indexers, path: "stats", component: StatsPage });
const indexerHistory = createRoute({ getParentRoute: () => indexers, path: "history", component: IndexerHistoryPage });
const indexerProxies = createRoute({ getParentRoute: () => indexers, path: "proxies", component: ProxiesPage });
const indexerProfiles = createRoute({ getParentRoute: () => indexers, path: "profiles", component: AppProfilesPage });
const indexerSettings = createRoute({ getParentRoute: () => indexers, path: "settings", component: IndexerSettingsPage });

const settings = createRoute({ getParentRoute: () => root, path: "settings", component: SettingsSection });
const settingsIndex = createRoute({
  getParentRoute: () => settings,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/settings/general", replace: true });
  },
});
const general = createRoute({ getParentRoute: () => settings, path: "general", component: GeneralSettingsPage });
const uiSettingsRoute = createRoute({ getParentRoute: () => settings, path: "ui", component: UiSettingsPage });
const rootFolders = createRoute({ getParentRoute: () => settings, path: "root-folders", component: RootFoldersPage });
const tags = createRoute({ getParentRoute: () => settings, path: "tags", component: TagsPage });
const metadata = createRoute({ getParentRoute: () => settings, path: "metadata", component: MetadataSettingsPage });
const downloadClients = createRoute({ getParentRoute: () => settings, path: "download-clients", component: DownloadClientsPage });
const connect = createRoute({ getParentRoute: () => settings, path: "connect", component: ConnectPage });
const importLists = createRoute({ getParentRoute: () => settings, path: "import-lists", component: ImportListsPage });
const remotePathMappings = createRoute({ getParentRoute: () => settings, path: "remote-path-mappings", component: RemotePathMappingsPage });
const mediaManagement = createRoute({ getParentRoute: () => settings, path: "media-management", component: MediaManagementPage });
const profiles = createRoute({ getParentRoute: () => settings, path: "profiles", component: ProfilesPage });
const quality = createRoute({ getParentRoute: () => settings, path: "quality", component: QualityPage });
const customFormats = createRoute({ getParentRoute: () => settings, path: "custom-formats", component: CustomFormatsPage });
const mediaServers = createRoute({ getParentRoute: () => settings, path: "media-servers", component: MediaServersPage });
const usersSettings = createRoute({ getParentRoute: () => settings, path: "users", component: UsersSettingsPage });
const trashGuides = createRoute({ getParentRoute: () => settings, path: "trash-guides", component: TrashGuidesPage });
const maintenanceRules = createRoute({ getParentRoute: () => settings, path: "maintenance", component: MaintenanceRulesPage });
const subtitleSettings = createRoute({
  getParentRoute: () => settings,
  path: "subtitles",
  component: SubtitleSettingsPage,
  validateSearch: (search: { tab?: string } & SearchSchemaInput) => ({ tab: subtitleTabFrom(search.tab) }),
  search: { middlewares: [stripSearchParams({ tab: "general" as const })] },
});

const activity = createRoute({ getParentRoute: () => root, path: "activity", component: ActivitySection });
const activityIndex = createRoute({
  getParentRoute: () => activity,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/activity/queue", replace: true });
  },
});
const activityQueue = createRoute({
  getParentRoute: () => activity,
  path: "queue",
  component: ActivityQueuePage,
  validateSearch: (search: { page?: number } & SearchSchemaInput) => ({ page: pageFrom(search.page) }),
  search: { middlewares: [stripSearchParams({ page: 1 })] },
});
const activityBlocklist = createRoute({
  getParentRoute: () => activity,
  path: "blocklist",
  component: ActivityBlocklistPage,
  validateSearch: (search: { page?: number } & SearchSchemaInput) => ({ page: pageFrom(search.page) }),
  search: { middlewares: [stripSearchParams({ page: 1 })] },
});

const activityHistory = createRoute({
  getParentRoute: () => activity,
  path: "history",
  component: ActivityHistoryPage,
  validateSearch: (search: { page?: number; eventType?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    eventType: textFrom(search.eventType),
  }),
  search: { middlewares: [stripSearchParams({ page: 1, eventType: "" })] },
});

const activitySubtitles = createRoute({
  getParentRoute: () => activity,
  path: "subtitles",
  component: SubtitleHistoryPage,
  validateSearch: (search: { page?: number; kind?: string; action?: string; provider?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    kind: textFrom(search.kind),
    action: textFrom(search.action),
    provider: textFrom(search.provider),
  }),
  search: { middlewares: [stripSearchParams({ page: 1, kind: "", action: "", provider: "" })] },
});

const calendar = createRoute({
  getParentRoute: () => root,
  path: "calendar",
  component: CalendarPage,
  validateSearch: (search: { month?: string } & SearchSchemaInput) => ({ month: /^\d{4}-\d{2}$/.test(textFrom(search.month)) ? textFrom(search.month) : "" }),
  search: { middlewares: [stripSearchParams({ month: "" })] },
});

const wanted = createRoute({ getParentRoute: () => root, path: "wanted", component: WantedSection });
const wantedIndex = createRoute({
  getParentRoute: () => wanted,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/wanted/missing", replace: true });
  },
});
const wantedSearch = (search: { mediaType?: string; page?: number } & SearchSchemaInput) => ({ mediaType: textFrom(search.mediaType), page: pageFrom(search.page) });
const wantedMissing = createRoute({
  getParentRoute: () => wanted,
  path: "missing",
  component: WantedMissingPage,
  validateSearch: wantedSearch,
  search: { middlewares: [stripSearchParams({ mediaType: "", page: 1 })] },
});
const wantedCutoff = createRoute({
  getParentRoute: () => wanted,
  path: "cutoff",
  component: WantedCutoffPage,
  validateSearch: wantedSearch,
  search: { middlewares: [stripSearchParams({ mediaType: "", page: 1 })] },
});
const wantedSubtitles = createRoute({
  getParentRoute: () => wanted,
  path: "subtitles",
  component: WantedSubtitlesPage,
  validateSearch: (search: { kind?: string; page?: number } & SearchSchemaInput) => ({ kind: textFrom(search.kind), page: pageFrom(search.page) }),
  search: { middlewares: [stripSearchParams({ kind: "", page: 1 })] },
});
const manualImport = createRoute({
  getParentRoute: () => wanted,
  path: "manual-import",
  component: ManualImportPage,
  validateSearch: (search: { folder?: string; downloadId?: string } & SearchSchemaInput) => ({ folder: textFrom(search.folder), downloadId: textFrom(search.downloadId) }),
  search: { middlewares: [stripSearchParams({ folder: "", downloadId: "" })] },
});

// Every media type gets these two, whatever it is: the area's name is looked up among the
// media types the server reports.
const area = createRoute({
  getParentRoute: () => root,
  path: "$area",
  component: LibraryPage,
  validateSearch: (search: { page?: number; q?: string } & SearchSchemaInput) => ({ page: pageFrom(search.page), q: textFrom(search.q) }),
  search: { middlewares: [stripSearchParams({ page: 1, q: "" })] },
});
const title = createRoute({ getParentRoute: () => root, path: "$area/$titleId", component: TitleDetailPage });
// What the metadata providers know, for titles that are not in the library yet.
const find = createRoute({
  getParentRoute: () => root,
  path: "$area/search",
  component: MetadataSearchPage,
  validateSearch: (search: { q?: string; scope?: "title" | "item" } & SearchSchemaInput) => ({
    q: textFrom(search.q),
    scope: search.scope === "item" ? ("item" as const) : ("title" as const),
  }),
  search: { middlewares: [stripSearchParams({ q: "", scope: "title" as const })] },
});
const collections = createRoute({ getParentRoute: () => root, path: "$area/collections", component: CollectionsPage });
const importExisting = createRoute({ getParentRoute: () => root, path: "$area/import", component: ImportExistingPage });
const itemPass = createRoute({ getParentRoute: () => root, path: "$area/pass", component: ItemPassPage });
const found = createRoute({ getParentRoute: () => root, path: "$area/metadata/$source/$id", component: MetadataTitlePage });
const album = createRoute({ getParentRoute: () => root, path: "$area/album/$source/$id", component: MetadataAlbumPage });

const routeTree = root.addChildren([
  home,
  discover,
  discoverList,
  discoverSearch,
  discoverTitle,
  discoverPerson,
  discoverCollection,
  requests,
  issues,
  issue,
  users,
  user,
  profile,
  system.addChildren([systemIndex, status, health, tasks, queue, subtitleProviders, logs, parse, backups, updates]),
  indexers.addChildren([indexersIndex, indexerList, indexerSearch, indexerStats, indexerHistory, indexerProxies, indexerProfiles, indexerSettings]),
  settings.addChildren([
    settingsIndex,
    general,
    uiSettingsRoute,
    mediaManagement,
    profiles,
    quality,
    customFormats,
    rootFolders,
    downloadClients,
    connect,
    importLists,
    remotePathMappings,
    tags,
    metadata,
    mediaServers,
    usersSettings,
    subtitleSettings,
    trashGuides,
    maintenanceRules,
  ]),
  activity.addChildren([activityIndex, activityQueue, activityHistory, activityBlocklist, activitySubtitles]),
  calendar,
  wanted.addChildren([wantedIndex, wantedMissing, wantedCutoff, wantedSubtitles, manualImport]),
  area,
  title,
  find,
  collections,
  importExisting,
  itemPass,
  found,
  album,
]);

export function makeRouter(basepath: string = urlBase()) {
  return createRouter({ routeTree, basepath: basepath || "/", scrollRestoration: true, defaultPreload: "intent", defaultNotFoundComponent: NotFound });
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof makeRouter>;
  }
}
