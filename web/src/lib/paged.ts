// A list the server serves in pages, read as one long list: only the pages that hold the rows
// near what is in sight are asked for, so a list of any length scrolls from its first row to
// its last without the whole of it being fetched. Each page is a read of its own, whose key
// starts with the resource's name, so that a change announced on the realtime channel
// refreshes the pages on screen and no others.

import { keepPreviousData, type QueryKey, useQueries, useQueryClient, type UseQueryResult } from "@tanstack/react-query";
import { useCallback, useMemo, useState } from "react";
import { apiGet } from "./api";
import type { Page } from "./api-types";

export interface PagedSource<T> {
  /** What the list is, without the page: its first part is the resource's realtime name. */
  key: QueryKey;
  fetch: (page: number, pageSize: number, signal: AbortSignal) => Promise<Page<T>>;
  pageSize?: number;
  enabled?: boolean;
}

export interface PagedRows<T> {
  /** The read of the first page: whether the list is loading, failed, or there. */
  first: UseQueryResult<Page<T>>;
  /** How many rows the list has; undefined until the first page is here. */
  total: number | undefined;
  /** The row at an index, or undefined while its page is on its way. */
  rowAt: (index: number) => T | undefined;
  /** Tells which rows are in sight, from the first to the one after the last. */
  setRange: (range: [number, number]) => void;
  /** Some page is being read. */
  fetching: boolean;
}

export const LIST_PAGE_SIZE = 100;

export function usePagedRows<T>({ key, fetch, pageSize = LIST_PAGE_SIZE, enabled = true }: PagedSource<T>): PagedRows<T> {
  const [range, setRangeState] = useState<[number, number]>([0, pageSize]);
  const setRange = useCallback((next: [number, number]) => {
    setRangeState((current) => (current[0] === next[0] && current[1] === next[1] ? current : next));
  }, []);
  const firstPage = Math.floor(range[0] / pageSize) + 1;
  const lastPage = Math.floor(Math.max(range[0], range[1] - 1) / pageSize) + 1;
  const pages = useMemo(() => {
    const out = [1];
    for (let page = Math.max(2, firstPage); page <= lastPage; page++) out.push(page);
    return out;
  }, [firstPage, lastPage]);

  const reads = useQueries({
    queries: pages.map((page) => ({
      queryKey: [...key, "page", pageSize, page],
      queryFn: ({ signal }: { signal: AbortSignal }) => fetch(page, pageSize, signal),
      enabled,
      // The first page of the list as it was stays until the first page of the list as it is
      // now is here: a new search does not empty the screen first.
      ...(page === 1 ? { placeholderData: keepPreviousData } : {}),
    })),
  });

  const byPage = new Map<number, Page<T> | undefined>(pages.map((page, index) => [page, reads[index]?.data]));
  const first = reads[0] as UseQueryResult<Page<T>>;
  // The latest word on the length of the list is the one to believe.
  let total = first.data?.total;
  for (const read of reads) if (read.data && read.dataUpdatedAt > (first.dataUpdatedAt ?? 0)) total = read.data.total;

  const queryClient = useQueryClient();
  const rowAt = (index: number): T | undefined => {
    const page = Math.floor(index / pageSize) + 1;
    // A page no longer in sight is still known as long as it is kept: what a filter makes of
    // its rows does not depend on where one has scrolled to.
    if (!byPage.has(page)) byPage.set(page, queryClient.getQueryData<Page<T>>([...key, "page", pageSize, page]));
    return byPage.get(page)?.records[index - (page - 1) * pageSize];
  };

  return { first, total, rowAt, setRange, fetching: reads.some((read) => read.isFetching) };
}

/** A list the API serves at `path` with `page` and `pageSize`, narrowed by `params`. */
export function serverList<T>(key: QueryKey, path: string, params: Record<string, string | number | boolean | undefined> = {}): PagedSource<T> {
  return {
    key: [...key, params],
    fetch: (page, pageSize, signal) => {
      const query = new URLSearchParams();
      const values: Record<string, string | number | boolean | undefined> = { ...params, page, pageSize };
      for (const [name, value] of Object.entries(values)) {
        if (value !== undefined && value !== "") query.set(name, String(value));
      }
      return apiGet<Page<T>>(`${path}?${query.toString()}`, signal);
    },
  };
}
