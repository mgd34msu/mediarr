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

export const HISTORY_PAGE_SIZE = 20;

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
    queryKey: ["trashHistory", page],
    queryFn: ({ signal }) => apiGet<Page<TrashSyncRecord>>(withQuery("/trash/history", { page, pageSize: HISTORY_PAGE_SIZE }), signal),
    placeholderData: keepPreviousData,
  });

export const PLAN_KIND_LABEL: Record<TrashPlanKind, string> = {
  customFormat: "Custom format",
  qualityProfile: "Quality profile",
  qualitySizes: "Quality sizes",
  naming: "Naming",
};

export const PLAN_ACTION_LABEL: Record<TrashPlanAction, string> = {
  create: "Create",
  update: "Change",
  delete: "Delete",
  unchanged: "Unchanged",
};

export const KEPT_REASON_LABEL: Record<TrashKeptReason, string> = {
  pinned: "Pinned",
  editedLocally: "Changed in Mediarr",
  renamed: "Renamed in Mediarr",
  notApplicable: "Not applicable",
};
