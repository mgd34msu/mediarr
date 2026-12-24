import { type AnyRoute, createRootRoute, createRoute, createRouter, lazyRouteComponent, redirect, type SearchSchemaInput, stripSearchParams } from "@tanstack/react-router";
import type { ComponentType } from "react";
import { urlBase } from "@/lib/api";
import { useUiSettings } from "@/lib/uiSettings";
import type { LogLevel } from "@/lib/shapes";
import { useCan } from "@/lib/auth";
import { t } from "@/lib/i18n";
import { Loading } from "@/ui/feedback";
import { AuthGate } from "./AuthGate";
import { Dashboard } from "./pages/Dashboard";
import { browseSearchFrom } from "./pages/discover/browseSearch";
import { DiscoverPage } from "./pages/discover/Discover";
import { NotFound } from "./pages/NotFound";
import { subtitleTabFrom } from "./pages/subtitles/settingsTabs";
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
  component: lazyRouteComponent(() => import("./pages/discover/Browse"), "DiscoverListPage"),
  validateSearch: (search: Record<string, unknown>) => browseSearchFrom(search),
});
const discoverSearch = createRoute({
  getParentRoute: () => root,
  path: "discover/search",
  component: lazyRouteComponent(() => import("./pages/discover/Browse"), "DiscoverSearchPage"),
  validateSearch: (search: { q?: string } & SearchSchemaInput) => ({ q: textFrom(search.q) }),
  search: { middlewares: [stripSearchParams({ q: "" })] },
});
const discoverTitle = createRoute({
  getParentRoute: () => root,
  path: "discover/title/$mediaType/$id",
  component: lazyRouteComponent(() => import("./pages/discover/TitleRequest"), "TitleRequestPage"),
  validateSearch: (search: { source?: string } & SearchSchemaInput) => ({ source: textFrom(search.source) }),
  search: { middlewares: [stripSearchParams({ source: "" })] },
});
const discoverPerson = createRoute({ getParentRoute: () => root, path: "discover/person/$id", component: lazyRouteComponent(() => import("./pages/discover/Browse"), "PersonPage") });
const discoverCollection = createRoute({ getParentRoute: () => root, path: "discover/collection/$id", component: lazyRouteComponent(() => import("./pages/discover/Browse"), "CollectionPage") });

const requests = createRoute({
  getParentRoute: () => root,
  path: "requests",
  component: lazyRouteComponent(() => import("./pages/requests/Requests"), "RequestsPage"),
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
  component: lazyRouteComponent(() => import("./pages/requests/Issues"), "IssuesPage"),
  validateSearch: (search: { page?: number; filter?: string; sort?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    filter: textFrom(search.filter) || "open",
    sort: textFrom(search.sort) || "added",
  }),
  search: { middlewares: [stripSearchParams({ page: 1, filter: "open", sort: "added" })] },
});
const issue = createRoute({ getParentRoute: () => root, path: "issues/$id", component: lazyRouteComponent(() => import("./pages/requests/Issues"), "IssuePage") });
const users = createRoute({
  getParentRoute: () => root,
  path: "users",
  component: lazyRouteComponent(() => import("./pages/users/Users"), "UsersPage"),
  validateSearch: (search: { page?: number; q?: string; sort?: string } & SearchSchemaInput) => ({
    page: pageFrom(search.page),
    q: textFrom(search.q),
    sort: textFrom(search.sort) || "created",
  }),
  search: { middlewares: [stripSearchParams({ page: 1, q: "", sort: "created" })] },
});
const user = createRoute({ getParentRoute: () => root, path: "users/$id", component: lazyRouteComponent(() => import("./pages/users/UserEdit"), "UserEditPage") });
const profile = createRoute({ getParentRoute: () => root, path: "profile", component: lazyRouteComponent(() => import("./pages/users/Profile"), "ProfilePage") });

const system = createRoute({ getParentRoute: () => root, path: "system", component: SystemSection });
const systemIndex = createRoute({
  getParentRoute: () => system,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/system/status", replace: true });
  },
});
const status = createRoute({ getParentRoute: () => system, path: "status", component: lazyRouteComponent(() => import("./pages/system/Status"), "StatusPage") });
const health = createRoute({ getParentRoute: () => system, path: "health", component: lazyRouteComponent(() => import("./pages/system/Health"), "HealthPage") });
const tasks = createRoute({ getParentRoute: () => system, path: "tasks", component: lazyRouteComponent(() => import("./pages/system/Tasks"), "TasksPage") });
const queue = createRoute({ getParentRoute: () => system, path: "queue", component: lazyRouteComponent(() => import("./pages/system/Queue"), "QueuePage") });
const logs = createRoute({
  getParentRoute: () => system,
  path: "logs",
  component: lazyRouteComponent(() => import("./pages/system/Logs"), "LogsPage"),
  validateSearch: (search: { level?: LogLevel | ""; q?: string } & SearchSchemaInput) => ({
    level: levelFrom(search.level),
    q: textFrom(search.q),
  }),
  // What is not said in an address is everything.
  search: { middlewares: [stripSearchParams({ level: "" as const, q: "" })] },
});
const backups = createRoute({ getParentRoute: () => system, path: "backups", component: lazyRouteComponent(() => import("./pages/system/Backups"), "BackupsPage") });
const parse = createRoute({ getParentRoute: () => system, path: "parse", component: lazyRouteComponent(() => import("./pages/system/Parse"), "ParsePage") });
const updates = createRoute({ getParentRoute: () => system, path: "updates", component: lazyRouteComponent(() => import("./pages/system/Updates"), "UpdatesPage") });
const subtitleProviders = createRoute({ getParentRoute: () => system, path: "subtitle-providers", component: lazyRouteComponent(() => import("./pages/subtitles/ProviderStatus"), "SubtitleProviderStatusPage") });

const indexers = createRoute({ getParentRoute: () => root, path: "indexers", component: IndexersSection });
const indexersIndex = createRoute({
  getParentRoute: () => indexers,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/indexers/list", replace: true });
  },
});
const indexerList = createRoute({ getParentRoute: () => indexers, path: "list", component: lazyRouteComponent(() => import("./pages/indexers/Indexers"), "IndexersPage") });
const indexerSearch = createRoute({ getParentRoute: () => indexers, path: "search", component: lazyRouteComponent(() => import("./pages/indexers/Search"), "SearchPage") });
const indexerStats = createRoute({ getParentRoute: () => indexers, path: "stats", component: lazyRouteComponent(() => import("./pages/indexers/Stats"), "StatsPage") });
const indexerHistory = createRoute({ getParentRoute: () => indexers, path: "history", component: lazyRouteComponent(() => import("./pages/indexers/History"), "HistoryPage") });
const indexerProxies = createRoute({ getParentRoute: () => indexers, path: "proxies", component: lazyRouteComponent(() => import("./pages/indexers/Proxies"), "ProxiesPage") });
const indexerProfiles = createRoute({ getParentRoute: () => indexers, path: "profiles", component: lazyRouteComponent(() => import("./pages/indexers/AppProfiles"), "AppProfilesPage") });
const indexerSettings = createRoute({ getParentRoute: () => indexers, path: "settings", component: lazyRouteComponent(() => import("./pages/indexers/Settings"), "IndexerSettingsPage") });

const settings = createRoute({ getParentRoute: () => root, path: "settings", component: SettingsSection });
const settingsIndex = createRoute({
  getParentRoute: () => settings,
  path: "/",
  beforeLoad: () => {
    throw redirect({ to: "/settings/general", replace: true });
  },
});
const general = createRoute({ getParentRoute: () => settings, path: "general", component: lazyRouteComponent(() => import("./pages/settings/General"), "GeneralSettingsPage") });
const uiSettingsRoute = createRoute({ getParentRoute: () => settings, path: "ui", component: lazyRouteComponent(() => import("./pages/settings/UiSettings"), "UiSettingsPage") });
const rootFolders = createRoute({ getParentRoute: () => settings, path: "root-folders", component: lazyRouteComponent(() => import("./pages/settings/RootFolders"), "RootFoldersPage") });
const tags = createRoute({ getParentRoute: () => settings, path: "tags", component: lazyRouteComponent(() => import("./pages/settings/Tags"), "TagsPage") });
const metadata = createRoute({ getParentRoute: () => settings, path: "metadata", component: lazyRouteComponent(() => import("./pages/settings/Metadata"), "MetadataSettingsPage") });
const downloadClients = createRoute({ getParentRoute: () => settings, path: "download-clients", component: lazyRouteComponent(() => import("./pages/settings/DownloadClients"), "DownloadClientsPage") });
const connect = createRoute({ getParentRoute: () => settings, path: "connect", component: lazyRouteComponent(() => import("./pages/settings/Connect"), "ConnectPage") });
const importLists = createRoute({ getParentRoute: () => settings, path: "import-lists", component: lazyRouteComponent(() => import("./pages/settings/ImportLists"), "ImportListsPage") });
const remotePathMappings = createRoute({ getParentRoute: () => settings, path: "remote-path-mappings", component: lazyRouteComponent(() => import("./pages/settings/RemotePathMappings"), "RemotePathMappingsPage") });
const mediaManagement = createRoute({ getParentRoute: () => settings, path: "media-management", component: lazyRouteComponent(() => import("./pages/settings/MediaManagement"), "MediaManagementPage") });
const profiles = createRoute({ getParentRoute: () => settings, path: "profiles", component: lazyRouteComponent(() => import("./pages/settings/Profiles"), "ProfilesPage") });
const quality = createRoute({ getParentRoute: () => settings, path: "quality", component: lazyRouteComponent(() => import("./pages/settings/Quality"), "QualityPage") });
const customFormats = createRoute({ getParentRoute: () => settings, path: "custom-formats", component: lazyRouteComponent(() => import("./pages/settings/CustomFormats"), "CustomFormatsPage") });
const mediaServers = createRoute({ getParentRoute: () => settings, path: "media-servers", component: lazyRouteComponent(() => import("./pages/settings/MediaServers"), "MediaServersPage") });
const usersSettings = createRoute({ getParentRoute: () => settings, path: "users", component: lazyRouteComponent(() => import("./pages/settings/UsersSettings"), "UsersSettingsPage") });
const trashGuides = createRoute({ getParentRoute: () => settings, path: "trash-guides", component: lazyRouteComponent(() => import("./pages/settings/TrashGuides"), "TrashGuidesPage") });
const maintenanceRules = createRoute({ getParentRoute: () => settings, path: "maintenance", component: lazyRouteComponent(() => import("./pages/settings/MaintenanceRules"), "MaintenanceRulesPage") });
const migration = createRoute({ getParentRoute: () => settings, path: "migration", component: lazyRouteComponent(() => import("./pages/settings/Migration"), "MigrationPage") });
const subtitleSettings = createRoute({
  getParentRoute: () => settings,
  path: "subtitles",
  component: lazyRouteComponent(() => import("./pages/subtitles/SubtitleSettings"), "SubtitleSettingsPage"),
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
  component: lazyRouteComponent(() => import("./pages/activity/Queue"), "ActivityQueuePage"),
});
const activityBlocklist = createRoute({
  getParentRoute: () => activity,
  path: "blocklist",
  component: lazyRouteComponent(() => import("./pages/activity/Blocklist"), "ActivityBlocklistPage"),
});

const activityHistory = createRoute({
  getParentRoute: () => activity,
  path: "history",
  component: lazyRouteComponent(() => import("./pages/activity/History"), "ActivityHistoryPage"),
  validateSearch: (search: { eventType?: string } & SearchSchemaInput) => ({ eventType: textFrom(search.eventType) }),
  search: { middlewares: [stripSearchParams({ eventType: "" })] },
});

const activitySubtitles = createRoute({
  getParentRoute: () => activity,
  path: "subtitles",
  component: lazyRouteComponent(() => import("./pages/subtitles/SubtitleHistory"), "SubtitleHistoryPage"),
  validateSearch: (search: { kind?: string; action?: string; provider?: string } & SearchSchemaInput) => ({
    kind: textFrom(search.kind),
    action: textFrom(search.action),
    provider: textFrom(search.provider),
  }),
  search: { middlewares: [stripSearchParams({ kind: "", action: "", provider: "" })] },
});

const calendar = createRoute({
  getParentRoute: () => root,
  path: "calendar",
  component: lazyRouteComponent(() => import("./pages/Calendar"), "CalendarPage"),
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
const wantedSearch = (search: { mediaType?: string } & SearchSchemaInput) => ({ mediaType: textFrom(search.mediaType) });
const wantedMissing = createRoute({
  getParentRoute: () => wanted,
  path: "missing",
  component: lazyRouteComponent(() => import("./pages/wanted/Wanted"), "WantedMissingPage"),
  validateSearch: wantedSearch,
  search: { middlewares: [stripSearchParams({ mediaType: "" })] },
});
const wantedCutoff = createRoute({
  getParentRoute: () => wanted,
  path: "cutoff",
  component: lazyRouteComponent(() => import("./pages/wanted/Wanted"), "WantedCutoffPage"),
  validateSearch: wantedSearch,
  search: { middlewares: [stripSearchParams({ mediaType: "" })] },
});
const wantedSubtitles = createRoute({
  getParentRoute: () => wanted,
  path: "subtitles",
  component: lazyRouteComponent(() => import("./pages/subtitles/WantedSubtitles"), "WantedSubtitlesPage"),
  validateSearch: (search: { kind?: string } & SearchSchemaInput) => ({ kind: textFrom(search.kind) }),
  search: { middlewares: [stripSearchParams({ kind: "" })] },
});
const manualImport = createRoute({
  getParentRoute: () => wanted,
  path: "manual-import",
  component: lazyRouteComponent(() => import("./pages/wanted/ManualImport"), "ManualImportPage"),
  validateSearch: (search: { folder?: string; downloadId?: string } & SearchSchemaInput) => ({ folder: textFrom(search.folder), downloadId: textFrom(search.downloadId) }),
  search: { middlewares: [stripSearchParams({ folder: "", downloadId: "" })] },
});

// Every media type gets these two, whatever it is: the area's name is looked up among the
// media types the server reports.
const area = createRoute({
  getParentRoute: () => root,
  path: "$area",
  component: lazyRouteComponent(() => import("./pages/Library"), "LibraryPage"),
  validateSearch: (search: { q?: string } & SearchSchemaInput) => ({ q: textFrom(search.q) }),
  search: { middlewares: [stripSearchParams({ q: "" })] },
});
const title = createRoute({ getParentRoute: () => root, path: "$area/$titleId", component: lazyRouteComponent(() => import("./pages/TitleDetail"), "TitleDetailPage") });
// What the metadata providers know, for titles that are not in the library yet.
const find = createRoute({
  getParentRoute: () => root,
  path: "$area/search",
  component: lazyRouteComponent(() => import("./pages/MetadataSearch"), "MetadataSearchPage"),
  validateSearch: (search: { q?: string; scope?: "title" | "item" } & SearchSchemaInput) => ({
    q: textFrom(search.q),
    scope: search.scope === "item" ? ("item" as const) : ("title" as const),
  }),
  search: { middlewares: [stripSearchParams({ q: "", scope: "title" as const })] },
});
const collections = createRoute({ getParentRoute: () => root, path: "$area/collections", component: lazyRouteComponent(() => import("./pages/movies/Collections"), "CollectionsPage") });
const importExisting = createRoute({ getParentRoute: () => root, path: "$area/import", component: lazyRouteComponent(() => import("./pages/title/ImportExisting"), "ImportExistingPage") });
const itemPass = createRoute({ getParentRoute: () => root, path: "$area/pass", component: lazyRouteComponent(() => import("./pages/title/ItemPass"), "ItemPassPage") });
const found = createRoute({ getParentRoute: () => root, path: "$area/metadata/$source/$id", component: lazyRouteComponent(() => import("./pages/MetadataDetail"), "MetadataTitlePage") });
const album = createRoute({ getParentRoute: () => root, path: "$area/album/$source/$id", component: lazyRouteComponent(() => import("./pages/MetadataDetail"), "MetadataAlbumPage") });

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
    migration,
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

/**
 * Has each page drawn again when the date and time settings arrive or are changed. The
 * formatters read them as a page is drawn, and nothing else would draw it again. The page
 * stays the one it was, with what was typed into it.
 */
function followSettings(route: AnyRoute): void {
  const Component = route.options.component as (ComponentType & { preload?: () => Promise<void> }) | undefined;
  if (Component) {
    const Page = () => {
      useUiSettings();
      return <Component />;
    };
    // A page fetched on first visit says how to fetch it ahead of time.
    route.options.component = Component.preload ? Object.assign(Page, { preload: Component.preload }) : Page;
  }
  for (const child of Object.values(route.children ?? {})) followSettings(child as AnyRoute);
}

followSettings(routeTree);

export function makeRouter(basepath: string = urlBase()) {
  return createRouter({
    routeTree,
    basepath: basepath || "/",
    scrollRestoration: true,
    defaultPreload: "intent",
    defaultNotFoundComponent: NotFound,
    // Pages are fetched as they are first visited; a slow fetch shows that it is coming.
    defaultPendingComponent: PageLoading,
    defaultPendingMs: 300,
  });
}

function PageLoading() {
  return <Loading label={t("Loading the page")} />;
}

declare module "@tanstack/react-router" {
  interface Register {
    router: ReturnType<typeof makeRouter>;
  }
}
