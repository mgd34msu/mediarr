// Reads for the maintenance rules, and the words for what they hold. As in queries.ts, the
// first part of each key is the realtime resource name.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { ApiError, apiGet } from "./api";
import { type PagedSource, serverList } from "./paged";
import { withQuery } from "./queries";
import type {
  MaintenanceAction,
  MaintenanceCleanupConditions,
  MaintenanceExclusions,
  MaintenanceFilters,
  MaintenanceStalledConditions,
  MaintenanceOutcome,
  MaintenanceRule,
  MaintenanceRuleInput,
  MaintenanceRuleKind,
  MaintenanceRunDetail,
  MaintenanceRunItem,
  MaintenanceRunSummary,
  MaintenanceStatus,
  Page,
} from "./shapes";
import { pageRows } from "./uiSettings";
import { t } from "@/lib/i18n";

// Rows on a page of the runs.
export { pageRows as RUN_PAGE_SIZE };

export interface RunView {
  page: number;
  ruleId?: number;
  /** "true" for dry runs, "false" for real runs, "" for both. */
  dryRun: "" | "true" | "false";
}

export const maintenanceStatusQuery = () =>
  queryOptions({ queryKey: ["maintenanceRule", "status"], queryFn: ({ signal }) => apiGet<MaintenanceStatus>("/maintenance/status", signal) });

export const maintenanceRulesQuery = () =>
  queryOptions({ queryKey: ["maintenanceRule", "list"], queryFn: ({ signal }) => apiGet<MaintenanceRule[]>("/maintenance/rule", signal) });

export const maintenanceRunsQuery = (view: RunView) =>
  queryOptions({
    queryKey: ["maintenanceRun", "list", view, pageRows],
    queryFn: ({ signal }) =>
      apiGet<Page<MaintenanceRunSummary>>(withQuery("/maintenance/run", { page: view.page, pageSize: pageRows, ruleId: view.ruleId, dryRun: view.dryRun }), signal),
    placeholderData: keepPreviousData,
  });

/** What a run found and did, by page. */
export function maintenanceRunItems(id: number): PagedSource<MaintenanceRunItem> {
  const pages = serverList<MaintenanceRunItem>(["maintenanceRun", "items", id], `/maintenance/run/${id}/items`);
  return {
    ...pages,
    fetch: async (page, pageSize, signal) => {
      try {
        return await pages.fetch(page, pageSize, signal);
      } catch (error) {
        // A server without this address gives all of a run at once.
        if (!(error instanceof ApiError) || error.status !== 404) throw error;
        const { items } = await apiGet<MaintenanceRunDetail>(`/maintenance/run/${id}`, signal);
        const start = (page - 1) * pageSize;
        return { page, pageSize, total: items.length, records: items.slice(start, start + pageSize) };
      }
    },
  };
}

export const KIND_LABEL: Record<MaintenanceRuleKind, string> = {
  stalled: t("Stalled downloads"),
  cleanup: t("Library cleanup"),
};

export const ACTION_LABEL: Record<MaintenanceAction, string> = {
  removeFromClient: t("Remove from the download client"),
  blocklist: t("Blocklist the release"),
  research: t("Search for another release"),
  removeFromCollections: t("Remove from media server collections"),
  unmonitor: t("Unmonitor"),
  deleteFiles: t("Delete files (to the recycle bin)"),
  deleteTitle: t("Delete the title"),
  notify: t("Notify"),
};

export const ACTIONS_OF: Record<MaintenanceRuleKind, MaintenanceAction[]> = {
  stalled: ["removeFromClient", "blocklist", "research", "notify"],
  cleanup: ["removeFromCollections", "unmonitor", "deleteFiles", "deleteTitle", "notify"],
};

/** Actions that delete or remove something; safe mode only lets rules with them do dry runs. */
export const DELETING: ReadonlySet<MaintenanceAction> = new Set(["removeFromClient", "deleteFiles", "deleteTitle", "removeFromCollections"]);

export const OUTCOME_LABEL: Record<MaintenanceOutcome, string> = {
  wouldAct: t("Would act"),
  acted: t("Done"),
  failed: t("Failed"),
  waiting: t("Grace period"),
  excluded: t("Excluded"),
  refused: t("Refused"),
};

/** Every field given: what the server always sends, and what the editor holds. */
type Full<T> = { [K in keyof T]-?: Exclude<T[K], undefined> };

export type RuleDraft = Omit<Full<MaintenanceRuleInput>, "stalled" | "cleanup" | "filters" | "exclusions"> & {
  stalled: Full<MaintenanceStalledConditions>;
  cleanup: Full<MaintenanceCleanupConditions>;
  filters: Full<MaintenanceFilters>;
  exclusions: Full<MaintenanceExclusions>;
};

/** A rule as the editor holds it: what is left out is the default of its kind. */
export function draftOf(input: MaintenanceRuleInput): RuleDraft {
  const base = newRule(input.kind);
  return {
    name: input.name,
    kind: input.kind,
    enabled: input.enabled ?? base.enabled,
    dryRun: input.dryRun ?? base.dryRun,
    intervalMinutes: input.intervalMinutes ?? base.intervalMinutes,
    graceHours: input.graceHours ?? base.graceHours,
    combine: input.combine ?? base.combine,
    stalled: { ...base.stalled, ...defined(input.stalled) },
    cleanup: { ...base.cleanup, ...defined(input.cleanup) },
    filters: { ...base.filters, ...defined(input.filters) },
    exclusions: { ...base.exclusions, ...defined(input.exclusions) },
    actions: input.actions ?? base.actions,
    addImportExclusion: input.addImportExclusion ?? base.addImportExclusion,
  };
}

/** The fields that are given, without those left out. */
function defined<T extends object>(value: T | undefined): Partial<T> {
  if (!value) return {};
  return Object.fromEntries(Object.entries(value).filter(([, item]) => item !== undefined)) as Partial<T>;
}

export function newRule(kind: MaintenanceRuleKind): RuleDraft {
  return {
    name: "",
    kind,
    enabled: true,
    dryRun: true,
    intervalMinutes: kind === "stalled" ? 30 : 24 * 60,
    graceHours: kind === "stalled" ? 0 : 24,
    combine: kind === "stalled" ? "any" : "all",
    stalled: {
      noProgressMinutes: kind === "stalled" ? 120 : null,
      noPeersMinutes: null,
      metadataMinutes: null,
      slowBelowKib: null,
      slowMinutes: 30,
      failedImport: false,
    },
    cleanup: {
      addedDays: kind === "cleanup" ? 365 : null,
      watchedBy: null,
      unwatchedDays: null,
      sizeAboveGib: null,
      sizeBelowGib: null,
      qualities: [],
      rating: null,
      requestedBy: [],
      tags: [],
    },
    filters: { mediaTypes: [], includeTags: [], excludeTags: [], rootFolders: [], profiles: [], monitored: null, downloadClients: [] },
    exclusions: { titleIds: [], tagIds: [], activeRequests: kind === "cleanup", requestedWithinDays: null },
    actions: ["notify"],
    addImportExclusion: false,
  };
}
