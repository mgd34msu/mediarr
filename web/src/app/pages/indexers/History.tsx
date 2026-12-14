import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { HistoryRecord } from "@/lib/api-types";
import { formatDateTime } from "@/lib/format";
import { HISTORY_PAGE_SIZE, type HistoryView, historyQuery, indexersQuery } from "@/lib/indexers";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";

const EVENTS: Record<string, string> = { query: "Search", rss: "RSS", grab: "Grab", auth: "Login" };

export function HistoryPage() {
  const [view, setView] = useState<HistoryView>({ page: 1, eventType: "" });
  const history = useQuery(historyQuery(view));
  const indexers = useQuery(indexersQuery());
  const [clearing, setClearing] = useState(false);
  const names = new Map((indexers.data ?? []).map((indexer) => [indexer.id, indexer.name]));
  const clear = useAction(() => apiPost("/command", { name: "ClearIndexerHistory" }), {
    refresh: ["indexerHistory"],
    done: () => "The history is being cleared",
    failed: "The history was not cleared.",
    onDone: () => setClearing(false),
  });

  const columns: Column<HistoryRecord>[] = [
    { id: "what", header: "What", primary: true, cell: (record) => record.title ?? record.query ?? (record.eventType === "rss" ? "Newest releases" : EVENTS[record.eventType] ?? record.eventType) },
    { id: "event", header: "Event", cell: (record) => <Badge tone={record.successful ? "neutral" : "danger"}>{`${EVENTS[record.eventType] ?? record.eventType}${record.successful ? "" : ", failed"}`}</Badge> },
    { id: "indexer", header: "Indexer", cell: (record) => names.get(record.indexerId) ?? `Indexer ${record.indexerId}` },
    { id: "results", header: "Results", align: "end", cell: (record) => (record.results ?? "").toLocaleString(), wideOnly: true },
    { id: "source", header: "Source", cell: (record) => record.source, wideOnly: true },
    { id: "date", header: "When", cell: (record) => formatDateTime(record.date) },
  ];

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="w-56">
          <SelectField label="Event" value={view.eventType} onChange={(event) => setView({ page: 1, eventType: event.target.value as HistoryView["eventType"] })}>
            <option value="">All events</option>
            <option value="query">Searches</option>
            <option value="rss">RSS</option>
            <option value="grab">Grabs</option>
            <option value="auth">Logins</option>
          </SelectField>
        </div>
        <Button icon="trash" onClick={() => setClearing(true)}>
          Clear history
        </Button>
      </div>
      <QueryView query={history} loading="Loading the history" failure="The history could not be loaded.">
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="history" title="Nothing in the history">
              Searches, grabs and logins of the indexers are kept here.
            </EmptyState>
          ) : (
            <>
              <DataList label="Indexer history" columns={columns} rows={page.records} rowKey={(record) => record.id} />
              <Pagination page={view.page} pageSize={HISTORY_PAGE_SIZE} total={page.totalRecords} onPage={(next) => setView({ ...view, page: next })} />
            </>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={clearing}
        title="Clear the indexer history?"
        confirmLabel="Clear history"
        destructive
        busy={clear.isPending}
        onConfirm={() => clear.mutate(undefined)}
        onClose={() => setClearing(false)}
      >
        Every search, grab and login kept for the indexers is removed, and the statistics start again.
      </ConfirmDialog>
    </div>
  );
}
