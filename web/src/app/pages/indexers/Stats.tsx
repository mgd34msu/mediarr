import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { IndexerStats, SourceStats } from "@/lib/api-types";
import { statsQuery } from "@/lib/indexers";
import { type Column, DataList } from "@/ui/DataList";
import { EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { locale, t } from "@/lib/i18n";

const PERIODS = [
  { days: 1, label: t("The last day") },
  { days: 7, label: t("The last week") },
  { days: 30, label: t("The last 30 days") },
  { days: 0, label: t("Everything kept") },
];

/** A row of bars for one number of every indexer, longest first; the numbers are also in the table. */
function Bars({ title, rows, value, unit }: { title: string; rows: IndexerStats[]; value: (row: IndexerStats) => number; unit: string }) {
  const shown = [...rows].filter((row) => value(row) > 0).sort((a, b) => value(b) - value(a)).slice(0, 10);
  const most = Math.max(1, ...shown.map(value));
  return (
    <section aria-label={title} className="rounded-xl border border-line bg-surface p-4">
      <h2 className="mb-3 text-sm font-medium">{title}</h2>
      {shown.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("Nothing in this period.")}</p>
      ) : (
        <ul className="flex flex-col gap-2">
          {shown.map((row) => (
            <li key={row.indexerId} className="grid grid-cols-[minmax(0,8rem)_1fr_auto] items-center gap-2 text-sm">
              <span className="truncate">{row.indexerName}</span>
              <span className="h-2 rounded-full bg-line" aria-hidden="true">
                <span className="block h-2 rounded-full bg-accent" style={{ width: `${(value(row) / most) * 100}%` }} />
              </span>
              <span className="tabular-nums text-ink-muted">
                {value(row).toLocaleString(locale())} {unit}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

export function StatsPage() {
  const [days, setDays] = useState(7);
  const stats = useQuery(statsQuery({ days }));
  const columns: Column<IndexerStats>[] = [
    { id: "name", header: t("Indexer"), primary: true, cell: (row) => row.indexerName },
    { id: "queries", header: t("Queries"), align: "end", cell: (row) => row.numberOfQueries.toLocaleString(locale()) },
    { id: "rss", header: t("RSS"), align: "end", cell: (row) => row.numberOfRssQueries.toLocaleString(locale()), wideOnly: true },
    { id: "grabs", header: t("Grabs"), align: "end", cell: (row) => row.numberOfGrabs.toLocaleString(locale()) },
    { id: "failed", header: t("Failed"), align: "end", cell: (row) => (row.numberOfFailedQueries + row.numberOfFailedRssQueries + row.numberOfFailedGrabs).toLocaleString(locale()) },
    { id: "time", header: t("Average answer"), align: "end", cell: (row) => `${row.averageResponseTime.toLocaleString(locale())} ms` },
  ];
  const sourceColumns: Column<SourceStats>[] = [
    { id: "source", header: t("Asked by"), primary: true, cell: (row) => row.source },
    { id: "queries", header: t("Queries"), align: "end", cell: (row) => row.numberOfQueries.toLocaleString(locale()) },
    { id: "grabs", header: t("Grabs"), align: "end", cell: (row) => row.numberOfGrabs.toLocaleString(locale()) },
  ];
  return (
    <div className="flex flex-col gap-4">
      <div className="max-w-xs">
        <SelectField label={t("Period")} value={String(days)} onChange={(event) => setDays(Number(event.target.value))}>
          {PERIODS.map((period) => (
            <option key={period.days} value={period.days}>
              {period.label}
            </option>
          ))}
        </SelectField>
      </div>
      <QueryView query={stats} loading={t("Loading statistics")} failure={t("The statistics could not be loaded.")}>
        {(data) =>
          data.indexers.length === 0 ? (
            <EmptyState icon="stats" title={t("No statistics yet")}>
              {t("Searches and grabs are counted here once indexers have been used.")}
            </EmptyState>
          ) : (
            <div className="flex flex-col gap-4">
              <div className="grid gap-4 lg:grid-cols-3">
                <Bars title={t("Queries")} rows={data.indexers} value={(row) => row.numberOfQueries + row.numberOfRssQueries} unit="" />
                <Bars title={t("Grabs")} rows={data.indexers} value={(row) => row.numberOfGrabs} unit="" />
                <Bars title={t("Average answer time")} rows={data.indexers} value={(row) => row.averageResponseTime} unit="ms" />
              </div>
              <DataList label={t("Statistics by indexer")} columns={columns} rows={data.indexers} rowKey={(row) => row.indexerId} />
              {data.sources.length > 0 ? <DataList label={t("Statistics by source")} columns={sourceColumns} rows={data.sources} rowKey={(row) => row.source} /> : null}
            </div>
          )
        }
      </QueryView>
    </div>
  );
}
