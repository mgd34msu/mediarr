import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { blocklistQuery, PAGE_SIZE } from "@/lib/queries";
import type { BlocklistItem, BlocklistRemoved } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { Pagination } from "@/ui/Pagination";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["blocklist"];

function removedText(result: BlocklistRemoved): string {
  return result.removed === 1 ? "1 release was taken off the blocklist" : `${result.removed.toLocaleString(locale())} releases were taken off the blocklist`;
}

function Entry({ item, selected, onSelect, onRemove }: { item: BlocklistItem; selected: boolean; onSelect: (on: boolean) => void; onRemove: () => void }) {
  return (
    <li className="flex items-start gap-3 px-4 py-3" data-testid="blocklist-item">
      <input
        type="checkbox"
        className="mt-1 size-5 shrink-0 accent-accent"
        aria-label={t("Select {sourceTitle}", { sourceTitle: item.sourceTitle })}
        checked={selected}
        onChange={(event) => onSelect(event.target.checked)}
      />
      <div className="min-w-0 flex-1">
        <p className="font-medium wrap-anywhere">{item.sourceTitle}</p>
        {item.titleName ? <p className="text-sm text-ink-muted">{item.titleName}</p> : null}
        <p className="mt-1 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
          <Badge tone={item.protocol === "torrent" ? "accent" : "neutral"}>{item.protocol === "torrent" ? t("Torrent") : t("Usenet")}</Badge>
          {item.quality ? <Badge>{item.quality}</Badge> : null}
          {item.indexer ? <span>{item.indexer}</span> : null}
          {item.size !== null ? <span>{formatBytes(item.size)}</span> : null}
          <span title={formatDateTime(item.blockedAt)}>{t("Blocked {relative}", { relative: formatRelative(item.blockedAt) })}</span>
        </p>
        {item.message ? <p className="mt-1 text-sm wrap-anywhere text-ink-muted">{item.message}</p> : null}
      </div>
      <IconButton icon="trash" label={t("Take {sourceTitle} off the blocklist", { sourceTitle: item.sourceTitle })} onClick={onRemove} />
    </li>
  );
}

export function ActivityBlocklistPage() {
  const view = useSearch({ from: "/activity/blocklist" });
  const navigate = useNavigate({ from: "/activity/blocklist" });
  const list = useQuery(blocklistQuery({ page: view.page }));
  usePageWithinRange(list, view.page, (page) => void navigate({ search: { page }, replace: true }));
  const [selected, setSelected] = useState<number[]>([]);
  const [clearing, setClearing] = useState(false);
  const removeOne = useAction((item: BlocklistItem) => apiDelete(`/blocklist/${item.id}`), {
    refresh: REFRESH,
    done: (_, item) => t("{sourceTitle} was taken off the blocklist", { sourceTitle: item.sourceTitle }),
    failed: t("It was not taken off the blocklist."),
  });
  const removeSelected = useAction(() => apiDelete<BlocklistRemoved>("/blocklist", { ids: selected }), {
    refresh: REFRESH,
    done: removedText,
    failed: t("The selected releases were not taken off the blocklist."),
    onDone: () => setSelected([]),
  });
  const clear = useAction(() => apiPost<BlocklistRemoved>("/blocklist/clear"), {
    refresh: REFRESH,
    done: removedText,
    failed: t("The blocklist was not emptied."),
    onDone: () => {
      setSelected([]);
      setClearing(false);
    },
  });

  return (
    <section aria-labelledby="blocklist-heading">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <h2 id="blocklist-heading" className="text-lg font-semibold">
          {t("Blocklist")}
        </h2>
        <div className="flex gap-2">
          <Button icon="trash" disabled={selected.length === 0} busy={removeSelected.isPending} onClick={() => removeSelected.mutate(undefined)}>
            {t("Remove selected")}
          </Button>
          <Button variant="danger" disabled={(list.data?.total ?? 0) === 0} onClick={() => setClearing(true)}>
            {t("Clear")}
          </Button>
        </div>
      </div>
      <p className="mb-4 max-w-3xl text-sm text-ink-muted">{t("Releases here are not grabbed again: those whose download failed, and those removed from the queue with blocklisting.")}</p>
      <QueryView query={list} loading={t("Loading the blocklist")} failure={t("The blocklist could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="shield" title={t("The blocklist is empty")} />
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {page.records.map((item) => (
                  <Entry
                    key={item.id}
                    item={item}
                    selected={selected.includes(item.id)}
                    onSelect={(on) => setSelected(on ? [...selected, item.id] : selected.filter((id) => id !== item.id))}
                    onRemove={() => removeOne.mutate(item)}
                  />
                ))}
              </ul>
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { page: next } })} />
            </>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={clearing}
        title={t("Empty the blocklist?")}
        confirmLabel={t("Clear blocklist")}
        destructive
        busy={clear.isPending}
        onConfirm={() => clear.mutate(undefined)}
        onClose={() => setClearing(false)}
      >
        {t("Every release on it may then be grabbed again.")}
      </ConfirmDialog>
    </section>
  );
}
