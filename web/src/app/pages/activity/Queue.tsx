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

const REFRESH = ["queue", "blocklist"];

const STATES: Record<TrackedState, [string, Tone]> = {
  downloading: ["Downloading", "accent"],
  importBlocked: ["Import blocked", "warn"],
  importPending: ["Waiting to import", "neutral"],
  importing: ["Importing", "accent"],
  imported: ["Imported", "ok"],
  failedPending: ["Failed", "danger"],
  failed: ["Failed", "danger"],
  ignored: ["Removed", "neutral"],
};

/** A release that waits to be grabbed, not a download. */
function isWaiting(item: QueueItem): boolean {
  return item.status === "delay" || item.status === "downloadClientUnavailable" || item.status === "fallback";
}

function stateOf(item: QueueItem): [string, Tone] {
  if (item.status === "delay") return ["Delayed", "neutral"];
  if (item.status === "downloadClientUnavailable") return ["Waiting for a download client", "warn"];
  if (item.status === "fallback") return ["Kept in reserve", "neutral"];
  if (item.trackedState === "downloading") {
    if (item.status === "paused") return ["Paused", "neutral"];
    if (item.status === "queued") return ["Queued", "neutral"];
    if (item.status === "completed") return ["Finished", "ok"];
    if (item.status === "warning") return ["Downloading, with a warning", "warn"];
  }
  return STATES[item.trackedState];
}

function Progress({ item }: { item: QueueItem }) {
  if (isWaiting(item)) {
    return (
      <p className="mt-2 flex flex-wrap gap-x-3 text-xs text-ink-muted">
        <span>{formatBytes(item.size)}</span>
        {item.estimatedCompletion ? <span title={item.estimatedCompletion}>Grabbed {formatRelative(item.estimatedCompletion)} unless a better release comes</span> : null}
      </p>
    );
  }
  const done = item.size > 0 ? Math.min(100, Math.max(0, ((item.size - item.sizeLeft) / item.size) * 100)) : item.status === "completed" ? 100 : 0;
  return (
    <div className="mt-2">
      <div
        role="progressbar"
        aria-label={`Progress of ${item.title}`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(done)}
        className="h-1.5 w-full overflow-hidden rounded-full bg-line"
      >
        <div className={`h-full ${item.trackedStatus === "error" ? "bg-danger" : item.trackedStatus === "warning" ? "bg-warn" : "bg-accent"}`} style={{ width: `${done}%` }} />
      </div>
      <p className="mt-1 flex flex-wrap gap-x-3 text-xs text-ink-muted">
        <span>
          {formatBytes(item.size - item.sizeLeft)} of {formatBytes(item.size)}
        </span>
        {item.timeLeft !== null && item.sizeLeft > 0 ? <span>{formatDuration(item.timeLeft * 1000)} left</span> : null}
        {item.seedRatio !== null ? <span>Ratio {item.seedRatio.toFixed(2)}</span> : null}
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
    { refresh: REFRESH, done: () => `${item.title} was removed from the queue`, failed: "It was not removed.", onDone: onClose },
  );
  return (
    <Dialog
      open
      title="Remove from the queue"
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            Remove
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm wrap-anywhere text-ink-muted">{item.title}</p>
        {isWaiting(item) ? (
          <Switch label="Add the release to the blocklist" help="It is not grabbed again." checked={blocklist} onChange={setBlocklist} />
        ) : (
          <Switch label="Remove from the download client" help="The download and its files are removed from the client." checked={removeFromClient} onChange={setRemoveFromClient} />
        )}
        {!removeFromClient && !isWaiting(item) ? (
          <Switch
            label="Move to the post-import category"
            help="The download stays in the client but leaves Mediarr's category, so it is not found again."
            checked={changeCategory}
            onChange={setChangeCategory}
          />
        ) : null}
        {item.grabbed ? (
          <>
            <Switch label="Add the release to the blocklist" help="It is not grabbed again." checked={blocklist} onChange={setBlocklist} />
            {blocklist ? <Switch label="Do not search for another release" checked={skipRedownload} onChange={setSkipRedownload} /> : null}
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
    done: (after) => (after.trackedState === "imported" ? `${item.title} was imported` : `${item.title} was tried again`),
    failed: "It could not be tried again.",
  });
  const grabNow = useAction(() => apiPost(`/queue/grab/${item.id}`), {
    refresh: REFRESH,
    done: () => `${item.title} was sent to a download client`,
    failed: "It could not be grabbed.",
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
            <span title={item.added}>Added {formatRelative(item.added)}</span>
          </p>
        </div>
        <div className="flex shrink-0 gap-1">
          {isWaiting(item) ? <IconButton icon="download" label={`Grab ${item.title} now`} busy={grabNow.isPending} onClick={() => grabNow.mutate(undefined)} /> : null}
          {canRetry ? <IconButton icon="refresh" label={`Try ${item.title} again`} busy={retry.isPending} onClick={() => retry.mutate(undefined)} /> : null}
          <IconButton icon="trash" label={`Remove ${item.title}`} onClick={onRemove} />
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
    done: () => "The download clients are being asked about the downloads",
    failed: "The queue was not refreshed.",
  });

  return (
    <section aria-labelledby="queue-heading">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <h2 id="queue-heading" className="flex items-center gap-2 text-lg font-semibold">
          Queue
          {status.data && status.data.errors > 0 ? <Badge tone="danger">{status.data.errors} with errors</Badge> : null}
          {status.data && status.data.warnings > 0 ? <Badge tone="warn">{status.data.warnings} with warnings</Badge> : null}
        </h2>
        <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
          Check now
        </Button>
      </div>
      <QueryView query={queue} loading="Loading the queue" failure="The queue could not be loaded.">
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="download" title="Nothing is downloading">
              Releases Mediarr grabs show here until they are imported.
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
