import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useEffect, useMemo, useState } from "react";
import { applyCustomFilter, CustomFilterMenu, type FilterField } from "@/app/components/CustomFilters";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPost } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import { mediaTypesQuery, withQuery } from "@/lib/queries";
import { serverList, usePagedRows } from "@/lib/paged";
import type { CustomFilter, MediaHistoryRecord, Page } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import type { Column } from "@/ui/DataList";
import { VirtualDataList } from "@/ui/VirtualDataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { SelectField } from "@/ui/form";
import type { Tone } from "@/ui/feedback";
import { formatNumber, t } from "@/lib/i18n";

const EVENTS: Record<string, { label: string; icon: string; tone: Tone }> = {
  grabbed: { label: t("Grabbed"), icon: "download", tone: "accent" },
  downloadFolderImported: { label: t("Imported"), icon: "check", tone: "ok" },
  folderImported: { label: t("Added from folder"), icon: "folder", tone: "ok" },
  downloadFailed: { label: t("Download failed"), icon: "warning", tone: "danger" },
  fileDeleted: { label: t("File deleted"), icon: "trash", tone: "warn" },
  fileRenamed: { label: t("File renamed"), icon: "edit", tone: "neutral" },
  downloadIgnored: { label: t("Ignored"), icon: "close", tone: "neutral" },
  fileRetagged: { label: t("Tags written"), icon: "tag", tone: "neutral" },
  importIncomplete: { label: t("Partly imported"), icon: "warning", tone: "warn" },
  unknown: { label: t("Unknown"), icon: "info", tone: "neutral" },
};

const FILTER_FIELDS: FilterField[] = [
  { key: "sourceTitle", label: t("Source title"), type: "text" },
  { key: "eventType", label: t("Event"), type: "select", options: Object.entries(EVENTS).map(([value, event]) => [value, event.label]) },
  { key: "qualityName", label: t("Quality"), type: "text" },
  { key: "languages", label: t("Languages"), type: "text" },
  { key: "customFormats", label: t("Custom formats"), type: "text" },
  { key: "customFormatScore", label: t("Custom format score"), type: "number" },
  { key: "mediaType", label: t("Media type"), type: "text" },
  { key: "downloadId", label: t("Download id"), type: "text" },
  { key: "date", label: t("Date"), type: "date" },
];

/** As many records as the server gives at once. */
const FILTER_PAGE = 1000;

/**
 * The records of the history that meet a saved filter. The server knows nothing of such a
 * filter, so every record is read, a page after the other, and the matches among those read
 * so far are what the list holds.
 */
function useFilteredHistory(eventType: string, filter: CustomFilter | null) {
  const enabled = filter !== null;
  const read = useInfiniteQuery({
    queryKey: ["history", "media", "whole", eventType],
    initialPageParam: 1,
    queryFn: ({ pageParam, signal }) => apiGet<Page<MediaHistoryRecord>>(withQuery("/media-history", { eventType, page: pageParam, pageSize: FILTER_PAGE }), signal),
    getNextPageParam: (last, pages) => (pages.length * FILTER_PAGE < last.total ? pages.length + 1 : undefined),
    enabled,
  });
  const { hasNextPage, isFetching, isError, fetchNextPage } = read;
  useEffect(() => {
    if (enabled && hasNextPage && !isFetching && !isError) void fetchNextPage();
  }, [enabled, hasNextPage, isFetching, isError, fetchNextPage]);
  const { pages, looked, matches } = useMemo(() => {
    const pages = read.data?.pages ?? [];
    // What happens while the pages are read pushes records on to the next one: each counts once.
    const records = new Map(pages.flatMap((page) => page.records).map((record) => [record.id, record]));
    return { pages, looked: records.size, matches: applyCustomFilter([...records.values()], filter) };
  }, [read.data, filter]);
  return { read, matches, looked, total: pages.at(-1)?.total, complete: read.data !== undefined && !hasNextPage };
}

function EventBadge({ record }: { record: MediaHistoryRecord }) {
  const event = EVENTS[record.eventType] ?? EVENTS.unknown;
  if (!event) return null;
  return (
    <span className="inline-flex max-w-full min-w-0 items-center gap-1.5" title={event.label}>
      <Icon name={event.icon} className="size-4 shrink-0" title={event.label} />
      <span className="min-w-0">
        <Badge tone={event.tone}>{event.label}</Badge>
      </span>
    </span>
  );
}

function Details({ record, onClose }: { record: MediaHistoryRecord; onClose: () => void }) {
  const entries = Object.entries(record.data);
  return (
    <Dialog open title={t("Details")} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <p className="mb-3 text-sm wrap-anywhere">{record.sourceTitle}</p>
      <p className="mb-3 text-sm text-ink-muted">
        <EventBadge record={record} /> <span title={formatDateTime(record.date)}>{formatDateTime(record.date)}</span>
      </p>
      {entries.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("Nothing more is known of this record.")}</p>
      ) : (
        <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-2 text-sm">
          {entries.map(([key, value]) => (
            <div key={key} className="contents">
              <dt className="text-ink-muted">{key}</dt>
              <dd className="wrap-anywhere">{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </Dialog>
  );
}

export function ActivityHistoryPage() {
  const view = useSearch({ from: "/activity/history" });
  const navigate = useNavigate({ from: "/activity/history" });
  const rows = usePagedRows(serverList<MediaHistoryRecord>(["history", "media"], "/media-history", { eventType: view.eventType }));
  const types = useQuery(mediaTypesQuery());
  const [filter, setFilter] = useState<CustomFilter | null>(null);
  const filtered = useFilteredHistory(view.eventType, filter);
  const [shown, setShown] = useState<MediaHistoryRecord | null>(null);
  const [failing, setFailing] = useState<MediaHistoryRecord | null>(null);
  const fail = useAction((record: MediaHistoryRecord) => apiPost<MediaHistoryRecord>(`/media-history/${record.id}/failed`), {
    refresh: ["history", "queue", "blocklist"],
    done: (_, record) => t("{sourceTitle} was marked as failed", { sourceTitle: record.sourceTitle }),
    failed: t("It was not marked as failed."),
    onDone: () => setFailing(null),
  });

  const columns: Column<MediaHistoryRecord>[] = [
    {
      id: "title",
      header: t("Title"),
      primary: true,
      cell: (record) => {
        const area = types.data?.find((type) => type.id === record.mediaType)?.area;
        return record.titleId !== null && area ? (
          <Link to="/$area/$titleId" params={{ area, titleId: String(record.titleId) }} className="text-accent underline-offset-4 hover:underline">
            {record.sourceTitle}
          </Link>
        ) : (
          record.sourceTitle
        );
      },
    },
    // No wider: with the columns beside it the table just fits a page of full width.
    { id: "event", header: t("Event"), width: "11.5rem", cell: (record) => <EventBadge record={record} /> },
    { id: "quality", header: t("Quality"), cell: (record) => (record.qualityName ? <Badge>{record.qualityName}</Badge> : "") },
    { id: "languages", header: t("Languages"), wideOnly: true, cell: (record) => record.languages.join(", ") },
    {
      id: "formats",
      header: t("Custom formats"),
      wideOnly: true,
      cell: (record) =>
        record.customFormats.length === 0 ? (
          ""
        ) : (
          <span className="flex flex-wrap gap-1">
            {record.customFormats.map((name) => (
              <Badge key={name}>{name}</Badge>
            ))}
          </span>
        ),
    },
    { id: "date", header: t("Date"), cell: (record) => <span title={formatDateTime(record.date)}>{formatRelative(record.date)}</span> },
  ];

  return (
    <section aria-labelledby="history-heading">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="history-heading" className="text-lg font-semibold">
          {t("History")}
        </h2>
        <div className="flex flex-wrap items-end gap-3">
          {/* In vw, not %: a row as wide as its contents does not count a percentage, and wraps. */}
          <div className="max-w-full min-w-[min(12rem,50vw)]">
            <SelectField label={t("Event")} value={view.eventType} onChange={(event) => void navigate({ search: { eventType: event.target.value } })}>
              <option value="">{t("All events")}</option>
              {Object.entries(EVENTS).map(([value, event]) => (
                <option key={value} value={value}>
                  {event.label}
                </option>
              ))}
            </SelectField>
          </div>
          <CustomFilterMenu screen="history" fields={FILTER_FIELDS} value={filter?.id ?? null} onChange={setFilter} />
        </div>
      </div>
      <QueryView query={rows.first} loading={t("Loading the history")} failure={t("The history could not be loaded.")}>
        {() =>
          rows.total === 0 ? (
            <EmptyState icon="history" title={t("Nothing has happened yet")}>
              {t("Grabs, imports, failures and deletions are listed here.")}
            </EmptyState>
          ) : (
            <>
              {filter && filtered.read.isError ? (
                <p className="mb-2 flex flex-wrap items-center gap-2 text-sm text-danger" role="alert">
                  {t("The whole history could not be looked through.")}
                  <Button variant="quiet" icon="refresh" onClick={() => void (filtered.read.hasNextPage ? filtered.read.fetchNextPage() : filtered.read.refetch())}>
                    {t("Try again")}
                  </Button>
                </p>
              ) : filter && !filtered.complete ? (
                <p className="mb-2 text-sm text-ink-muted" role="status">
                  {t("Looking through the history: {looked} of {total} records so far.", { looked: formatNumber(filtered.looked), total: formatNumber(filtered.total ?? rows.total ?? 0) })}
                </p>
              ) : null}
              {filter && filtered.complete && filtered.matches.length === 0 ? (
                <EmptyState icon="search" title={t("Nothing matches the filter")} />
              ) : (
                <VirtualDataList
                  label={t("History")}
                  columns={columns}
                  count={filter ? filtered.matches.length : (rows.total ?? 0)}
                  rowAt={filter ? (index) => filtered.matches[index] : rows.rowAt}
                  {...(filter ? {} : { onRange: rows.setRange })}
                  rowKey={(record) => record.id}
                  resetKey={`${view.eventType}|${filter?.id ?? ""}`}
                  actionsWidth="7rem"
                  actions={(record) => (
                    <>
                      {record.eventType === "grabbed" && record.downloadId ? (
                        <IconButton icon="warning" label={t("Mark {sourceTitle} as failed", { sourceTitle: record.sourceTitle })} onClick={() => setFailing(record)} />
                      ) : null}
                      <IconButton icon="info" label={t("Details of {sourceTitle}", { sourceTitle: record.sourceTitle })} onClick={() => setShown(record)} />
                    </>
                  )}
                />
              )}
            </>
          )
        }
      </QueryView>
      {shown ? <Details record={shown} onClose={() => setShown(null)} /> : null}
      <ConfirmDialog
        open={failing !== null}
        title={t("Mark this download as failed?")}
        confirmLabel={t("Mark as failed")}
        destructive
        busy={fail.isPending}
        onConfirm={() => failing && fail.mutate(failing)}
        onClose={() => setFailing(null)}
      >
        {t("The release is blocklisted and another one is searched for, as the settings say. While it is still in the queue, the download is also removed from its client. Files that were imported from it stay.")}
      </ConfirmDialog>
    </section>
  );
}
