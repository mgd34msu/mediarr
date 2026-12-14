import type { UseQueryResult } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { Spinner } from "@/ui/Button";
import { ErrorState, Loading } from "@/ui/feedback";

/**
 * What a read shows in each state it can be in, so that no page has to remember one of them:
 *
 * - on its way, with nothing to show yet: that it is loading;
 * - failed, with nothing to show: that it failed, why, and a way to try again;
 * - there: the data.
 *
 * Data that was already there stays on screen while it is fetched again. When fetching it
 * again fails, it stays and the failure is said above it, because what is shown may no longer
 * be true. When what is shown belongs to the view before this one (the page of a list that
 * was showing, kept while the next loads), it is dimmed and said to be loading.
 */
export function QueryView<T>({
  query,
  loading,
  failure,
  compact = false,
  children,
}: {
  query: UseQueryResult<T>;
  /** Said while loading, for example "Loading tags". */
  loading: string;
  /** Said when it failed, for example "The tags could not be loaded." */
  failure: string;
  /** For a part of a page rather than the whole of it: the loading line takes little room. */
  compact?: boolean;
  children: (data: T) => ReactNode;
}) {
  const retry = () => void query.refetch();
  if (query.data === undefined) {
    if (query.error) return <ErrorState title={failure} error={query.error} onRetry={retry} />;
    return <Loading label={loading} compact={compact} />;
  }
  const waiting = query.isPlaceholderData;
  // The same frame whatever is said above the data, so that what is shown (and the place in
  // it of someone using the keyboard) is not built anew when a note comes or goes.
  return (
    <div className="relative" aria-busy={waiting || undefined}>
      {query.error ? (
        <div className="mb-4">
          <ErrorState title={failure} error={query.error} onRetry={retry} stale />
        </div>
      ) : null}
      {waiting ? (
        <p
          role="status"
          data-loading=""
          className="arrives-late absolute inset-x-0 top-3 z-10 mx-auto flex w-fit max-w-full items-center gap-2 rounded-full border border-line bg-surface-raised px-3 py-1.5 text-sm shadow-lg"
        >
          <Spinner className="shrink-0" />
          {loading}
        </p>
      ) : null}
      <div className={waiting ? "dims-late" : undefined}>{children(query.data)}</div>
    </div>
  );
}
