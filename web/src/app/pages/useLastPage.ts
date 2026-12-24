import { useEffect, useEffectEvent } from "react";
import type { UseQueryResult } from "@tanstack/react-query";
import { useUiSettingsSettled } from "@/lib/uiSettings";

/**
 * Goes to the last page there is when the one asked for has nothing on it: removing the only
 * entry of a later page would otherwise read as an empty list, without buttons to get back.
 */
export function useLastPage(query: UseQueryResult<{ page: number; total: number; records: readonly unknown[] }>, pageSize: number, onPage: (page: number) => void): void {
  // Until the settings say how many rows a page has, a page can seem to be past the end.
  const settled = useUiSettingsSettled();
  const data = !settled || query.isFetching || query.isPlaceholderData ? undefined : query.data;
  const last = data && data.records.length === 0 && data.page > 1 ? Math.max(1, Math.ceil(data.total / pageSize)) : undefined;
  const go = useEffectEvent(onPage);
  useEffect(() => {
    if (last !== undefined) go(last);
  }, [last]);
}
