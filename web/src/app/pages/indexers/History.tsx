import type { HistoryPage as HistoryAnswer } from "@/lib/api-types";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPost } from "@/lib/api";
import type { HistoryRecord } from "@/lib/api-types";
import { formatDateTime } from "@/lib/format";
import { type HistoryView, indexersQuery } from "@/lib/indexers";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column } from "@/ui/DataList";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { locale, t } from "@/lib/i18n";
import { VirtualDataList } from "@/ui/VirtualDataList";
import { usePagedRows } from "@/lib/paged";

const EVENTS: Record<string, string> = { query: t("Search"), rss: t("RSS"), grab: t("Grab"), auth: t("Login"), info: t("Capabilities") };

/** The name of an event; one this version does not know (written by a newer one) is unknown. */
function eventName(type: string): string {
  return EVENTS[type] ?? t("Unknown event");
}

export function HistoryPage() {
  const [eventType, setEventType] = useState<HistoryView["eventType"]>("");
  const history = usePagedRows<HistoryRecord>({
    key: ["indexerHistory", "page", eventType],
    fetch: async (page, pageSize, signal) => {
      const params = new URLSearchParams({ page: String(page), pageSize: String(pageSize) });
      if (eventType) params.set("eventType", eventType);
      const answer = await apiGet<HistoryAnswer>(`/history?${params.toString()}`, signal);
      return { page: answer.page, pageSize: answer.pageSize, total: answer.totalRecords, records: answer.records };
    },
  });
  const indexers = useQuery(indexersQuery());
  const [clearing, setClearing] = useState(false);
  const names = new Map((indexers.data ?? []).map((indexer) => [indexer.id, indexer.name]));
  const clear = useAction(() => apiPost("/command", { name: "ClearIndexerHistory" }), {
    refresh: ["indexerHistory"],
    done: () => t("The history is being cleared"),
    failed: t("The history was not cleared."),
    onDone: () => setClearing(false),
  });

  const columns: Column<HistoryRecord>[] = [
    // A search without words is stored with an empty query, which names nothing either.
    { id: "what", header: t("What"), primary: true, cell: (record) => record.title || record.query || (record.eventType === "rss" ? t("Newest releases") : record.message || eventName(record.eventType)) },
    { id: "event", header: t("Event"), cell: (record) => <Badge tone={record.successful ? "neutral" : "danger"}>{record.successful ? eventName(record.eventType) : t("{event}, failed", { event: eventName(record.eventType) })}</Badge> },
    { id: "indexer", header: t("Indexer"), cell: (record) => names.get(record.indexerId) ?? t("Indexer {id}", { id: record.indexerId }) },
    { id: "results", header: t("Results"), align: "end", cell: (record) => (record.results ?? "").toLocaleString(locale()), wideOnly: true },
    { id: "source", header: t("Source"), cell: (record) => record.source, wideOnly: true },
    { id: "date", header: t("When"), cell: (record) => formatDateTime(record.date) },
  ];

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="w-56">
          <SelectField label={t("Event")} value={eventType} onChange={(event) => setEventType(event.target.value as HistoryView["eventType"])}>
            <option value="">{t("All events")}</option>
            <option value="query">{t("Searches")}</option>
            <option value="rss">{t("RSS")}</option>
            <option value="grab">{t("Grabs")}</option>
            <option value="auth">{t("Logins")}</option>
            <option value="info">{t("Capabilities")}</option>
          </SelectField>
        </div>
        <Button icon="trash" onClick={() => setClearing(true)}>
          {t("Clear history")}
        </Button>
      </div>
      <QueryView query={history.first} loading={t("Loading the history")} failure={t("The history could not be loaded.")}>
        {() =>
          history.total === 0 ? (
            <EmptyState icon="history" title={t("Nothing in the history")}>
              {t("Searches, grabs and logins of the indexers are kept here.")}
            </EmptyState>
          ) : (
            <VirtualDataList
              label={t("Indexer history")}
              columns={columns}
              count={history.total ?? 0}
              rowAt={history.rowAt}
              onRange={history.setRange}
              resetKey={eventType}
              rowKey={(record) => record.id}
            />
          )
        }
      </QueryView>
      <ConfirmDialog
        open={clearing}
        title={t("Clear the indexer history?")}
        confirmLabel={t("Clear history")}
        destructive
        busy={clear.isPending}
        onConfirm={() => clear.mutate(undefined)}
        onClose={() => setClearing(false)}
      >
        {t("Every search, grab and login kept for the indexers is removed, and the statistics start again.")}
      </ConfirmDialog>
    </div>
  );
}
