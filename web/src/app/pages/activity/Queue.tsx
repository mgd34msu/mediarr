import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import { formatBytes, formatDuration, formatRelative } from "@/lib/format";
import { queueStatusQuery } from "@/lib/queries";
import type { Command, QueueItem, TrackedState } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, type Tone } from "@/ui/feedback";
import { Switch } from "@/ui/form";
import { t } from "@/lib/i18n";
import { VirtualList } from "@/ui/VirtualList";
import { serverList, usePagedRows } from "@/lib/paged";

const REFRESH = ["queue", "blocklist"];

const STATES: Record<TrackedState, [string, Tone]> = {
  downloading: [t("Downloading"), "accent"],
  importBlocked: [t("Import blocked"), "warn"],
  importPending: [t("Waiting to import"), "neutral"],
  importing: [t("Importing"), "accent"],
  imported: [t("Imported"), "ok"],
  failedPending: [t("Failed"), "danger"],
  failed: [t("Failed"), "danger"],
  ignored: [t("Removed"), "neutral"],
};

/** A release that waits to be grabbed, not a download. */
function isWaiting(item: QueueItem): boolean {
  return item.status === "delay" || item.status === "downloadClientUnavailable" || item.status === "fallback";
}

function stateOf(item: QueueItem): [string, Tone] {
  if (item.status === "delay") return [t("Delayed"), "neutral"];
  if (item.status === "unknown") return [t("In a state the client did not explain"), "warn"];
  if (item.status === "downloadClientUnavailable") return [t("Waiting for a download client"), "warn"];
  if (item.status === "fallback") return [t("Kept in reserve"), "neutral"];
  if (item.trackedState === "downloading") {
    if (item.status === "paused") return [t("Paused"), "neutral"];
    if (item.status === "queued") return [t("Queued"), "neutral"];
    if (item.status === "completed") return [t("Finished"), "ok"];
    if (item.status === "warning") return [t("Downloading, with a warning"), "warn"];
  }
  return STATES[item.trackedState];
}

function Progress({ item }: { item: QueueItem }) {
  if (isWaiting(item)) {
    return (
      <p className="mt-2 flex flex-wrap gap-x-3 text-xs text-ink-muted">
        <span>{formatBytes(item.size)}</span>
        {item.estimatedCompletion ? <span title={item.estimatedCompletion}>{t("Grabbed {time} unless a better release comes", { time: formatRelative(item.estimatedCompletion) })}</span> : null}
      </p>
    );
  }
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
        {isWaiting(item) ? (
          <Switch label={t("Add the release to the blocklist")} help={t("It is not grabbed again.")} checked={blocklist} onChange={setBlocklist} />
        ) : (
          <Switch label={t("Remove from the download client")} help={t("The download and its files are removed from the client.")} checked={removeFromClient} onChange={setRemoveFromClient} />
        )}
        {!removeFromClient && !isWaiting(item) ? (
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
  const grabNow = useAction(() => apiPost(`/queue/grab/${item.id}`), {
    refresh: REFRESH,
    done: () => t("{title} was sent to a download client", { title: item.title }),
    failed: t("It could not be grabbed."),
  });
  const canRetry = item.grabbed && (item.trackedState === "importBlocked" || item.trackedState === "importPending" || item.trackedState === "failed" || item.trackedState === "failedPending");
  const navigate = useNavigate();
  // What was grabbed is named by its download, so that the import is tied to it and its client
  // says whether the files must stay. Of anything else only the folder is known.
  const byHand = item.grabbed && item.downloadId ? { folder: "", downloadId: item.downloadId } : item.outputPath ? { folder: item.outputPath, downloadId: "" } : null;
  return (
    <div className="px-4 py-3" data-testid="queue-item">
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
          {isWaiting(item) ? <IconButton icon="download" label={t("Grab {title} now", { title: item.title })} busy={grabNow.isPending} onClick={() => grabNow.mutate(undefined)} /> : null}
          {item.trackedState === "importBlocked" && byHand ? (
            <IconButton icon="folder" label={t("Import {title} by hand", { title: item.title })} onClick={() => void navigate({ to: "/wanted/manual-import", search: byHand, state: item.versionId === null ? {} : { grabbedVersion: item.versionId } })} />
          ) : null}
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
              {message.messages.length > 0 ? <span className="text-ink-muted">: <bdi>{message.messages.join(" ")}</bdi></span> : null}
            </li>
          ))}
          {item.errorMessage && item.statusMessages.length === 0 ? <li>{item.errorMessage}</li> : null}
        </ul>
      ) : null}
    </div>
  );
}

export function ActivityQueuePage() {
  const queue = usePagedRows(serverList<QueueItem>(["queue", "list"], "/queue"));
  const status = useQuery(queueStatusQuery());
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
      <QueryView query={queue.first} loading={t("Loading the queue")} failure={t("The queue could not be loaded.")}>
        {() =>
          queue.total === 0 ? (
            <EmptyState icon="download" title={t("Nothing is downloading")}>
              {t("Releases Mediarr grabs show here until they are imported.")}
            </EmptyState>
          ) : (
            <VirtualList
              label={t("Queue")}
              count={queue.total ?? 0}
              rowAt={queue.rowAt}
              onRange={queue.setRange}
              rowKey={(item) => item.id}
              estimate={96}
              render={(item) => <Entry item={item} onRemove={() => setRemoving(item)} />}
            />
          )
        }
      </QueryView>
      {removing ? <RemoveDialog item={removing} onClose={() => setRemoving(null)} /> : null}
    </section>
  );
}
