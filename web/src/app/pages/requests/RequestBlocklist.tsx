import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete } from "@/lib/api";
import { useCan } from "@/lib/auth";
import { formatRelative } from "@/lib/format";
import { mediaTypesQuery } from "@/lib/queries";
import { requestBlocklistQuery } from "@/lib/requests";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { t } from "@/lib/i18n";

/** The titles that cannot be requested, for those who may see them. It can be long, so it is read and shown on demand. */
export function RequestBlocklist() {
  const can = useCan();
  const manage = can("MANAGE_BLOCKLIST");
  const allowed = manage || can("VIEW_BLOCKLIST");
  const [open, setOpen] = useState(false);
  const blocked = useQuery({ ...requestBlocklistQuery(), enabled: allowed && open });
  const mediaTypes = useQuery(mediaTypesQuery());
  const unblock = useAction((id: number) => apiDelete(`/request/blocklist/${id}`), {
    refresh: ["mediaRequestBlock", "discover"],
    done: () => t("It can be requested again"),
    failed: t("It was not taken off the blocklist."),
  });
  if (!allowed) return null;
  return (
    <details className="mt-8 rounded-xl border border-line bg-surface p-4" open={open} onToggle={(event) => setOpen(event.currentTarget.open)}>
      <summary className="cursor-pointer text-lg font-semibold">{t("Request blocklist")}</summary>
      <p className="mt-1 mb-3 text-sm text-ink-muted">{t("Titles nobody can request. Titles are put here from their page on Discover.")}</p>
      {open ? (
        <QueryView query={blocked} loading={t("Loading the blocklist")} failure={t("The blocklist could not be loaded.")} compact>
          {(all) =>
            all.length === 0 ? (
              <p className="text-sm text-ink-muted">{t("Nothing is blocklisted.")}</p>
            ) : (
              <ul className="divide-y divide-line">
                {all.map((entry) => (
                  <li key={entry.id} className="flex flex-wrap items-center gap-3 py-3">
                    <div className="min-w-0 flex-1">
                      <Link
                        to="/discover/title/$mediaType/$id"
                        params={{ mediaType: entry.mediaType, id: entry.foreignId }}
                        search={{ source: entry.source }}
                        className="font-medium hover:underline"
                      >
                        {entry.title}
                      </Link>
                      <p className="text-xs text-ink-muted">
                        {[
                          mediaTypes.data?.find((type) => type.id === entry.mediaType)?.titleLabel ?? entry.mediaType,
                          entry.user ? t("by {name}", { name: entry.user.displayName }) : null,
                          formatRelative(entry.createdAt),
                          entry.reason,
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </p>
                    </div>
                    {manage ? (
                      <Button variant="quiet" onClick={() => unblock.mutate(entry.id)}>
                        {t("Allow again")}
                      </Button>
                    ) : null}
                  </li>
                ))}
              </ul>
            )
          }
        </QueryView>
      ) : null}
    </details>
  );
}
