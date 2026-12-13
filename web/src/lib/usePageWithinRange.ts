import { useEffect, useRef } from "react";
import { PAGE_SIZE } from "./queries";

/** The last page a list of `total` records has; a list of nothing still has its first. */
export function lastPageOf(total: number, pageSize: number = PAGE_SIZE): number {
  return Math.max(1, Math.ceil(total / pageSize));
}

interface PagedRead {
  data: { total: number } | undefined;
  /** Whether `data` is still that of the page shown before, kept while this one loads. */
  isPlaceholderData: boolean;
}

/**
 * Keeps a paged list on a page it has. A page past the end is an empty screen with no way
 * back: an address with too high a number, or the last page after everything on it was
 * removed. Then `goTo` is called with the last page there is.
 */
export function usePageWithinRange(read: PagedRead, page: number, goTo: (page: number) => void): void {
  const last = read.data && !read.isPlaceholderData ? lastPageOf(read.data.total) : undefined;
  // The way there is made anew at every render; what decides is where one is and where the list ends.
  const way = useRef(goTo);
  useEffect(() => {
    way.current = goTo;
  });
  useEffect(() => {
    if (last !== undefined && page > last) way.current(last);
  }, [last, page]);
}
