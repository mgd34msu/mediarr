import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { useCan, useMe } from "@/lib/auth";
import { watchlistOfQuery } from "@/lib/requests";
import type { UserWatchlistEntry } from "@/lib/shapes";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { EmptyState } from "@/ui/feedback";
import { t } from "@/lib/i18n";

/** The titles of a watchlist, each leading to its page; `action` is what can be done with one. */
export function WatchlistTitles({ watchlist, empty, action }: { watchlist: UseQueryResult<UserWatchlistEntry[]>; empty: ReactNode; action?: (entry: UserWatchlistEntry) => ReactNode }) {
  return (
    <QueryView query={watchlist} loading={t("Loading the watchlist")} failure={t("The watchlist could not be loaded.")} compact>
      {(list) =>
        list.length === 0 ? (
          empty
        ) : (
          <ul className="mt-3 divide-y divide-line">
            {list.map((entry) => (
              <li key={entry.id} className="flex min-h-11 items-center gap-3 py-2">
                <Link
                  to="/discover/title/$mediaType/$id"
                  params={{ mediaType: entry.mediaType, id: entry.foreignId }}
                  search={{ source: entry.source }}
                  className="min-w-0 flex-1 truncate text-sm hover:underline"
                >
                  {entry.title}
                </Link>
                {action?.(entry)}
              </li>
            ))}
          </ul>
        )
      }
    </QueryView>
  );
}

function OthersTitles({ userId }: { userId: number }) {
  return <WatchlistTitles watchlist={useQuery(watchlistOfQuery(userId))} empty={<EmptyState icon="star" title={t("Nothing on this watchlist")} />} />;
}

/** Whether the signed-in user may see the watchlist of the user `id`: one's own is on one's profile. */
function useMaySee(id: number): boolean {
  const me = useMe();
  const can = useCan();
  return id !== me.user.id && can("WATCHLIST_VIEW");
}

/** The watchlist of another user as a part of their page, for those who may see it. */
export function WatchlistOf({ userId }: { userId: number }) {
  if (!useMaySee(userId)) return null;
  return (
    <section className="rounded-xl border border-line bg-surface p-4">
      <h2 className="text-lg font-semibold">{t("Watchlist")}</h2>
      <OthersTitles userId={userId} />
    </section>
  );
}

/** A way to the watchlist of someone who is named, for those who may see it. */
export function WatchlistButton({ user }: { user: { id: number; displayName: string } }) {
  const [open, setOpen] = useState(false);
  if (!useMaySee(user.id)) return null;
  const title = t("Watchlist of {displayName}", { displayName: user.displayName });
  return (
    <>
      <button type="button" aria-label={title} className="text-accent hover:underline" onClick={() => setOpen(true)}>
        {t("Watchlist")}
      </button>
      {open ? (
        <Dialog open title={title} onClose={() => setOpen(false)} footer={<Button onClick={() => setOpen(false)}>{t("Close")}</Button>}>
          <OthersTitles userId={user.id} />
        </Dialog>
      ) : null}
    </>
  );
}
