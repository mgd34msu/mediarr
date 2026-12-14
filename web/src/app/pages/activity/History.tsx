import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { applyCustomFilter, CustomFilterMenu, type FilterField } from "@/app/components/CustomFilters";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import { historyQuery, mediaTypesQuery, PAGE_SIZE } from "@/lib/queries";
import type { CustomFilter, MediaHistoryRecord } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { SelectField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import type { Tone } from "@/ui/feedback";
import { t } from "@/lib/i18n";

const EVENTS: Record<string, { label: string; icon: string; tone: Tone }> = {
  grabbed: { label: t("Grabbed"), icon: "download", tone: "accent" },
  downloadFolderImported: { label: t("Imported"), icon: "check", tone: "ok" },
  folderImported: { label: t("Added from folder"), icon: "folder", tone: "ok" },
  downloadFailed: { label: t("Download failed"), icon: "warning", tone: "danger" },
  fileDeleted: { label: t("File deleted"), icon: "trash", tone: "warn" },
  fileRenamed: { label: t("File renamed"), icon: "edit", tone: "neutral" },
  downloadIgnored: { label: t("Ignored"), icon: "close", tone: "neutral" },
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

function EventBadge({ record }: { record: MediaHistoryRecord }) {
  const event = EVENTS[record.eventType] ?? EVENTS.unknown;
  if (!event) return null;
  return (
    <span className="inline-flex items-center gap-1.5">
      <Icon name={event.icon} className="size-4 shrink-0" title={event.label} />
      <Badge tone={event.tone}>{event.label}</Badge>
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
  const list = useQuery(historyQuery({ page: view.page, eventType: view.eventType }));
  const types = useQuery(mediaTypesQuery());
  usePageWithinRange(list, view.page, (page) => void navigate({ search: (old) => ({ ...old, page }), replace: true }));
  const [filter, setFilter] = useState<CustomFilter | null>(null);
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
    { id: "event", header: t("Event"), cell: (record) => <EventBadge record={record} /> },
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
          <div className="min-w-48">
            <SelectField label={t("Event")} value={view.eventType} onChange={(event) => void navigate({ search: { page: 1, eventType: event.target.value } })}>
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
      <QueryView query={list} loading={t("Loading the history")} failure={t("The history could not be loaded.")}>
        {(page) => {
          const rows = applyCustomFilter(page.records, filter);
          return rows.length === 0 ? (
            <EmptyState icon="history" title={page.records.length === 0 ? t("Nothing has happened yet") : t("No record on this page meets the filter")}>
              {page.records.length === 0 ? t("Grabs, imports, failures and deletions are listed here.") : t("The filter applies to the records of the page shown.")}
            </EmptyState>
          ) : (
            <>
              <DataList
                label={t("History")}
                columns={columns}
                rows={rows}
                rowKey={(record) => record.id}
                actions={(record) => (
                  <>
                    {record.eventType === "grabbed" && record.downloadId ? (
                      <IconButton icon="warning" label={t("Mark {sourceTitle} as failed", { sourceTitle: record.sourceTitle })} onClick={() => setFailing(record)} />
                    ) : null}
                    <IconButton icon="info" label={t("Details of {sourceTitle}", { sourceTitle: record.sourceTitle })} onClick={() => setShown(record)} />
                  </>
                )}
              />
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: (old) => ({ ...old, page: next }) })} />
            </>
          );
        }}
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
        {t("The download is removed from its client, the release is blocklisted and another one is searched for. This only works while the download is still in the queue.")}
      </ConfirmDialog>
    </section>
  );
}
