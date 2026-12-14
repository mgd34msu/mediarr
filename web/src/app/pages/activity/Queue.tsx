import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import { formatBytes, formatDuration, formatRelative } from "@/lib/format";
import { PAGE_SIZE, queueQuery, queueStatusQuery } from "@/lib/queries";
import type { Command, QueueItem, TrackedState } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import { Button, IconButton } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, type Tone } from "@/ui/feedback";
import { Switch } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { t } from "@/lib/i18n";

const REFRESH = ["queue", "blocklist"];

const STATES: Record<TrackedState, [string, Tone]> = {
  downloading: ["Downloading", "accent"],
  importBlocked: [t("Import blocked"), "warn"],
  importPending: [t("Waiting to import"), "neutral"],
  importing: ["Importing", "accent"],
  imported: ["Imported", "ok"],
  failedPending: ["Failed", "danger"],
  failed: ["Failed", "danger"],
  ignored: ["Removed", "neutral"],
};

function stateOf(item: QueueItem): [string, Tone] {
  if (item.trackedState === "downloading") {
    if (item.status === "paused") return ["Paused", "neutral"];
    if (item.status === "queued") return ["Queued", "neutral"];
    if (item.status === "completed") return ["Finished", "ok"];
    if (item.status === "warning") return ["Downloading, with a warning", "warn"];
  }
  return STATES[item.trackedState];
}

function Progress({ item }: { item: QueueItem }) {
  const done = item.size > 0 ? Math.min(100, Math.max(0, ((item.size - item.sizeLeft) / item.size) * 100)) : item.status === "completed" ? 100 : 0;
  return (
    <div className="mt-2">
      <div
        role="progressbar"
        aria-label={t("Progress of {title}", { title: item.title })}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(done)}
        className="h-1.5 w-full overflow-hidden rounded-full bg-line"
      >
        <div className={`h-full ${item.trackedStatus === "error" ? "bg-danger" : item.trackedStatus === "warning" ? "bg-warn" : "bg-accent"}`} style={{ width: `${done}%` }} />
      </div>
      <p className="mt-1 flex flex-wrap gap-x-3 text-xs text-ink-muted">
        <span>
          {t("{bytes} of {bytes2}", { bytes: formatBytes(item.size - item.sizeLeft), bytes2: formatBytes(item.size) })}
        </span>
        {item.timeLeft !== null && item.sizeLeft > 0 ? <span>{t("{duration} left", { duration: formatDuration(item.timeLeft * 1000) })}</span> : null}
        {item.seedRatio !== null ? <span>{t("Ratio {seedRatio}", { seedRatio: item.seedRatio.toFixed(2) })}</span> : null}
      </p>
    </div>
  );
}

function RemoveDialog({ item, onClose }: { item: QueueItem; onClose: () => void }) {
  const [removeFromClient, setRemoveFromClient] = useState(true);
  const [blocklist, setBlocklist] = useState(false);
  const [skipRedownload, setSkipRedownload] = useState(false);
  const [changeCategory, setChangeCategory] = useState(false);
  const remove = useAction(
    () => {
      const query = new URLSearchParams({
        removeFromClient: String(removeFromClient),
        blocklist: String(blocklist),
        skipRedownload: String(skipRedownload),
        changeCategory: String(!removeFromClient && changeCategory),
      });
      return apiDelete(`/queue/${item.id}?${query.toString()}`);
    },
    { refresh: REFRESH, done: () => t("{title} was removed from the queue", { title: item.title }), failed: t("It was not removed."), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={t("Remove from the queue")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            {t("Remove")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm wrap-anywhere text-ink-muted">{item.title}</p>
        <Switch label={t("Remove from the download client")} help={t("The download and its files are removed from the client.")} checked={removeFromClient} onChange={setRemoveFromClient} />
        {!removeFromClient ? (
          <Switch
            label={t("Move to the post-import category")}
            help={t("The download stays in the client but leaves Mediarr's category, so it is not found again.")}
            checked={changeCategory}
            onChange={setChangeCategory}
          />
        ) : null}
        {item.grabbed ? (
          <>
            <Switch label={t("Add the release to the blocklist")} help={t("It is not grabbed again.")} checked={blocklist} onChange={setBlocklist} />
            {blocklist ? <Switch label={t("Do not search for another release")} checked={skipRedownload} onChange={setSkipRedownload} /> : null}
          </>
        ) : null}
      </div>
    </Dialog>
  );
}

function Entry({ item, onRemove }: { item: QueueItem; onRemove: () => void }) {
  const [label, tone] = stateOf(item);
  const retry = useAction(() => apiPost<QueueItem>(`/queue/${item.id}/retry`), {
    refresh: REFRESH,
    done: (after) => (after.trackedState === "imported" ? t("{title} was imported", { title: item.title }) : t("{title} was tried again", { title: item.title })),
    failed: t("It could not be tried again."),
  });
  const canRetry = item.grabbed && (item.trackedState === "importBlocked" || item.trackedState === "importPending" || item.trackedState === "failed" || item.trackedState === "failedPending");
  return (
    <li className="px-4 py-3" data-testid="queue-item">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0 flex-1">
          <p className="font-medium wrap-anywhere">{item.titleName ?? item.title}</p>
          {item.titleName ? <p className="text-sm wrap-anywhere text-ink-muted">{item.title}</p> : null}
          <p className="mt-1 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
            <Badge tone={tone}>{label}</Badge>
            <span>{item.downloadClient}</span>
            {item.quality ? <Badge>{item.quality}</Badge> : null}
            {item.indexer ? <span>{item.indexer}</span> : null}
            <span title={item.added}>{t("Added {relative}", { relative: formatRelative(item.added) })}</span>
          </p>
        </div>
        <div className="flex shrink-0 gap-1">
          {canRetry ? <IconButton icon="refresh" label={t("Try {title} again", { title: item.title })} busy={retry.isPending} onClick={() => retry.mutate(undefined)} /> : null}
          <IconButton icon="trash" label={t("Remove {title}", { title: item.title })} onClick={onRemove} />
        </div>
      </div>
      <Progress item={item} />
      {item.statusMessages.length > 0 || item.errorMessage ? (
        <ul className={`mt-2 flex flex-col gap-1 text-sm ${item.trackedStatus === "error" ? "text-danger" : "text-warn"}`}>
          {item.statusMessages.map((message) => (
            <li key={message.title}>
              <span className="font-medium">{message.title}</span>
              {message.messages.length > 0 ? <span className="text-ink-muted">: {message.messages.join(" ")}</span> : null}
            </li>
          ))}
          {item.errorMessage && item.statusMessages.length === 0 ? <li>{item.errorMessage}</li> : null}
        </ul>
      ) : null}
    </li>
  );
}

export function ActivityQueuePage() {
  const view = useSearch({ from: "/activity/queue" });
  const navigate = useNavigate({ from: "/activity/queue" });
  const queue = useQuery(queueQuery({ page: view.page }));
  const status = useQuery(queueStatusQuery());
  usePageWithinRange(queue, view.page, (page) => void navigate({ search: { page }, replace: true }));
  const [removing, setRemoving] = useState<QueueItem | null>(null);
  const refresh = useAction(() => apiPost<Command>("/queue/refresh"), {
    refresh: ["command"],
    done: () => t("The download clients are being asked about the downloads"),
    failed: t("The queue was not refreshed."),
  });

  return (
    <section aria-labelledby="queue-heading">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <h2 id="queue-heading" className="flex items-center gap-2 text-lg font-semibold">
          {t("Queue")}
          {status.data && status.data.errors > 0 ? <Badge tone="danger">{t("{errors} with errors", { errors: status.data.errors })}</Badge> : null}
          {status.data && status.data.warnings > 0 ? <Badge tone="warn">{t("{warnings} with warnings", { warnings: status.data.warnings })}</Badge> : null}
        </h2>
        <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
          {t("Check now")}
        </Button>
      </div>
      <QueryView query={queue} loading={t("Loading the queue")} failure={t("The queue could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="download" title={t("Nothing is downloading")}>
              {t("Releases Mediarr grabs show here until they are imported.")}
            </EmptyState>
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {page.records.map((item) => (
                  <Entry key={item.id} item={item} onRemove={() => setRemoving(item)} />
                ))}
              </ul>
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { page: next } })} />
            </>
          )
        }
      </QueryView>
      {removing ? <RemoveDialog item={removing} onClose={() => setRemoving(null)} /> : null}
    </section>
  );
}
