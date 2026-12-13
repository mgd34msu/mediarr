import type { UseQueryResult } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { ErrorState, Loading } from "@/ui/feedback";

/**
 * What a read shows while it loads, when it failed, and when it has data. Data that was
 * already there stays on screen while it is fetched again.
 */
export function QueryView<T>({
  query,
  loading,
  failure,
  children,
}: {
  query: UseQueryResult<T>;
  /** Said while loading, for example "Loading tags". */
  loading: string;
  /** Said when it failed, for example "The tags could not be loaded." */
  failure: string;
  children: (data: T) => ReactNode;
}) {
  if (query.data !== undefined) return <>{children(query.data)}</>;
  if (query.error) return <ErrorState title={failure} error={query.error} onRetry={() => void query.refetch()} />;
  return <Loading label={loading} />;
}
