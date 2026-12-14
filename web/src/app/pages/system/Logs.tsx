import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useId, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, urlBase } from "@/lib/api";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { logFilesQuery, logQuery, PAGE_SIZE } from "@/lib/queries";
import type { LogLevel, LogRecord } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, EmptyState, Loading, type Tone } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { SearchBox } from "@/ui/SearchBox";
import { locale, t } from "@/lib/i18n";

const LEVELS: LogLevel[] = ["trace", "debug", "info", "warn", "error"];
const LEVEL_NAME: Record<LogLevel, string> = { trace: t("Trace"), debug: t("Debug"), info: t("Info"), warn: t("Warning"), error: t("Error") };
const LEVEL_TONE: Record<LogLevel, Tone> = { trace: "neutral", debug: "neutral", info: "accent", warn: "warn", error: "danger" };

function shown(value: unknown): string {
  return typeof value === "string" ? value : JSON.stringify(value);
}

function Record({ record }: { record: LogRecord }) {
  const fields = Object.entries(record.fields);
  return (
    <li className="px-4 py-3" data-testid="log-record">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-sm">
        <Badge tone={LEVEL_TONE[record.level]}>{LEVEL_NAME[record.level]}</Badge>
        <time dateTime={record.time} title={formatDateTime(record.time)} className="text-ink-muted">
          {formatDateTime(record.time)}
        </time>
        <span className="min-w-0 wrap-anywhere text-ink-muted">{record.logger}</span>
      </div>
      <p className="mt-1.5 wrap-anywhere whitespace-pre-wrap">{record.message}</p>
      {fields.length > 0 ? (
        <dl className="mt-1.5 grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5 font-mono text-xs text-ink-muted">
          {fields.map(([name, value]) => (
            <div key={name} className="contents">
              <dt>{name}</dt>
              <dd className="min-w-0 wrap-anywhere">{shown(value)}</dd>
            </div>
          ))}
        </dl>
      ) : null}
    </li>
  );
}

function Files() {
  const files = useQuery(logFilesQuery());
  return (
    <section aria-labelledby="log-files" className="mt-10">
      <h2 id="log-files" className="mb-3 text-lg font-semibold">
        {t("Log files")}
      </h2>
      <QueryView query={files} loading={t("Loading log files")} failure={t("The log files could not be listed.")}>
        {(list) =>
          list.length === 0 ? (
            <p className="rounded-xl border border-line bg-surface p-4 text-sm text-ink-muted">{t("No log file has been written yet.")}</p>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {list.map((file) => (
                <li key={file.name} className="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 px-4 py-2">
                  <a
                    href={`${urlBase()}/api/v1/log/file/${encodeURIComponent(file.name)}`}
                    target="_blank"
                    rel="noreferrer"
                    className="flex min-h-11 items-center font-medium wrap-anywhere text-accent underline-offset-4 hover:underline"
                  >
                    {file.name}
                  </a>
                  <span className="text-sm text-ink-muted">
                    {t("{bytes}, written {relative}", { bytes: formatBytes(file.size), relative: formatRelative(file.modified) })}
                  </span>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </section>
  );
}

export function LogsPage() {
  const view = useSearch({ from: "/system/logs" });
  const navigate = useNavigate({ from: "/system/logs" });
  const [clearing, setClearing] = useState(false);
  const records = useQuery(logQuery({ page: view.page, minLevel: view.level, search: view.q }));
  usePageWithinRange(records, view.page, (page) => void navigate({ search: { ...view, page }, replace: true }));
  const clear = useAction(() => apiDelete<{ removed: number }>("/log"), {
    refresh: ["log"],
    done: (result) => (result.removed === 1 ? t("1 record was removed") : t("{removed} records were removed", { removed: result.removed.toLocaleString(locale()) })),
    failed: t("The log was not cleared."),
    onDone: () => setClearing(false),
  });
  const filtered = view.q !== "" || view.level !== "";
  const searchNote = useId();

  return (
    <>
      <div className="mb-2 grid gap-3 sm:grid-cols-[1fr_14rem_auto] sm:items-end">
        <SearchBox key={view.q} label={t("Search the log")} describedBy={searchNote} value={view.q} onSearch={(q) => void navigate({ search: { page: 1, level: view.level, q } })} />
        <SelectField
          label={t("Least serious level shown")}
          value={view.level}
          onChange={(event) => void navigate({ search: { page: 1, level: event.target.value as LogLevel | "", q: view.q } })}
        >
          <option value="">{t("All levels")}</option>
          {LEVELS.map((level) => (
            <option key={level} value={level}>
              {LEVEL_NAME[level]}
            </option>
          ))}
        </SelectField>
        <Button icon="trash" onClick={() => setClearing(true)}>
          {t("Clear")}
        </Button>
      </div>
      <p id={searchNote} className="mb-4 text-sm text-ink-muted" data-testid="log-search-covers">
        {t("The search looks at the message of a record and at the name of its logger, not at the other things a record carries.")}
      </p>

      <QueryView query={records} loading={t("Loading the log")} failure={t("The log could not be loaded.")}>
        {(page) =>
          page.total > 0 && page.records.length === 0 ? (
            // A page past the end; the last page there is is on its way.
            <Loading label={t("Loading the log")} />
          ) : page.records.length === 0 ? (
            <EmptyState icon="logs" title={filtered ? t("Nothing in the log matches") : t("The log is empty")}>
              {filtered ? t("Search for less, or show more levels. The search looks only at messages and at the names of loggers.") : t("What the server reports is listed here.")}
            </EmptyState>
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface" aria-label={t("Log records")}>
                {page.records.map((record) => (
                  <Record key={record.id} record={record} />
                ))}
              </ul>
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { ...view, page: next } })} />
            </>
          )
        }
      </QueryView>

      <Files />

      <ConfirmDialog open={clearing} title={t("Clear the log?")} confirmLabel={t("Clear the log")} destructive busy={clear.isPending} onConfirm={() => clear.mutate(undefined)} onClose={() => setClearing(false)}>
        {t("Every record stored in the database is removed. The log files stay.")}
      </ConfirmDialog>
    </>
  );
}
