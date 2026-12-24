// Reads for the TRaSH guide sync. As in queries.ts, the first part of each key is the realtime
// resource name.

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet } from "./api";
import { withQuery } from "./queries";
import type {
  Page,
  TrashCatalog,
  TrashKeptReason,
  TrashMediaSelectionView,
  TrashOverride,
  TrashPlanAction,
  TrashPlanKind,
  TrashSettingsView,
  TrashSyncPlan,
  TrashSyncRecord,
} from "./shapes";
import { pageRows } from "./uiSettings";
import { t } from "@/lib/i18n";

// Rows on a page of the sync history.
export { pageRows as HISTORY_PAGE_SIZE };

export const trashSettingsQuery = () =>
  queryOptions({ queryKey: ["trashSettings"], queryFn: ({ signal }) => apiGet<TrashSettingsView>("/trash/settings", signal) });

export const trashCatalogQuery = () =>
  queryOptions({ queryKey: ["trashCatalog"], queryFn: ({ signal }) => apiGet<TrashCatalog[]>("/trash/catalog", signal), staleTime: 5 * 60_000 });

export const trashSelectionsQuery = () =>
  queryOptions({ queryKey: ["trashSelection"], queryFn: ({ signal }) => apiGet<TrashMediaSelectionView[]>("/trash/selection", signal) });

export const trashOverridesQuery = () =>
  queryOptions({ queryKey: ["trashOverride"], queryFn: ({ signal }) => apiGet<TrashOverride[]>("/trash/override", signal) });

export const trashPreviewQuery = () =>
  queryOptions({ queryKey: ["trashSync"], queryFn: ({ signal }) => apiGet<TrashSyncPlan>("/trash/preview", signal) });

export const trashHistoryQuery = (page: number) =>
  queryOptions({
    queryKey: ["trashHistory", page, pageRows],
    queryFn: ({ signal }) => apiGet<Page<TrashSyncRecord>>(withQuery("/trash/history", { page, pageSize: pageRows }), signal),
    placeholderData: keepPreviousData,
  });

export const PLAN_KIND_LABEL: Record<TrashPlanKind, string> = {
  customFormat: t("Custom format"),
  qualityProfile: t("Quality profile"),
  qualitySizes: t("Quality sizes"),
  naming: t("Naming"),
};

export const PLAN_ACTION_LABEL: Record<TrashPlanAction, string> = {
  create: t("Create"),
  update: t("Change"),
  delete: t("Delete"),
  unchanged: t("Unchanged"),
};

export const KEPT_REASON_LABEL: Record<TrashKeptReason, string> = {
  pinned: t("Pinned"),
  editedLocally: t("Changed in Mediarr"),
  renamed: t("Renamed in Mediarr"),
  notApplicable: t("Not applicable"),
};
