import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, urlBase } from "@/lib/api";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { logFilesQuery } from "@/lib/queries";
import type { LogLevel, LogRecord } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, EmptyState, type Tone } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { SearchBox } from "@/ui/SearchBox";
import { locale, t } from "@/lib/i18n";
import { VirtualList } from "@/ui/VirtualList";
import { serverList, usePagedRows } from "@/lib/paged";

/** How often the newest records are read again while they are in view. */
const REREAD_MS = 10_000;

const LEVELS: LogLevel[] = ["trace", "debug", "info", "warn", "error"];
const LEVEL_NAME: Record<LogLevel, string> = { trace: t("Trace"), debug: t("Debug"), info: t("Info"), warn: t("Warning"), error: t("Error") };
const LEVEL_TONE: Record<LogLevel, Tone> = { trace: "neutral", debug: "neutral", info: "accent", warn: "warn", error: "danger" };

function shown(value: unknown): string {
  return typeof value === "string" ? value : JSON.stringify(value);
}

function Record({ record }: { record: LogRecord }) {
  const fields = Object.entries(record.fields);
  return (
    <div className="px-4 py-3" data-testid="log-record">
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
    </div>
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
  const records = usePagedRows(serverList<LogRecord>(["log", "records"], "/log", { minLevel: view.level, search: view.q }));
  const queryClient = useQueryClient();
  // The server does not announce records as they are written. They are read again while the
  // top of the list is shown; further down, new ones would move what is being read.
  const firstShown = useRef(0);
  const { setRange } = records;
  const onRange = useCallback(
    (range: [number, number]) => {
      firstShown.current = range[0];
      setRange(range);
    },
    [setRange],
  );
  useEffect(() => {
    const timer = window.setInterval(() => {
      if (firstShown.current === 0 && !document.hidden) void queryClient.invalidateQueries({ queryKey: ["log", "records"] });
    }, REREAD_MS);
    return () => window.clearInterval(timer);
  }, [queryClient]);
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
      <div className="mb-2 flex flex-wrap items-end gap-3">
        <SearchBox key={view.q} label={t("Search the log")} describedBy={searchNote} value={view.q} onSearch={(q) => void navigate({ search: { level: view.level, q } })} className="min-w-0 grow basis-72" />
        <div className="min-w-0 grow basis-56 sm:grow-0">
          <SelectField
            label={t("Least serious level shown")}
            value={view.level}
            onChange={(event) => void navigate({ search: { level: event.target.value as LogLevel | "", q: view.q } })}
          >
            <option value="">{t("All levels")}</option>
            {LEVELS.map((level) => (
              <option key={level} value={level}>
                {LEVEL_NAME[level]}
              </option>
            ))}
          </SelectField>
        </div>
        <div className="flex max-w-full flex-wrap gap-2">
          <Button icon="refresh" onClick={() => void queryClient.invalidateQueries({ queryKey: ["log"] })}>
            {t("Refresh")}
          </Button>
          <Button icon="trash" onClick={() => setClearing(true)}>
            {t("Clear")}
          </Button>
        </div>
      </div>
      <p id={searchNote} className="mb-4 text-sm text-ink-muted" data-testid="log-search-covers">
        {t("The search looks at the message of a record and at the name of its logger, not at the other things a record carries.")}
      </p>

      <QueryView query={records.first} loading={t("Loading the log")} failure={t("The log could not be loaded.")}>
        {() =>
          records.total === 0 ? (
            <EmptyState icon="logs" title={filtered ? t("Nothing in the log matches") : t("The log is empty")}>
              {filtered ? t("Search for less, or show more levels. The search looks only at messages and at the names of loggers.") : t("What the server reports is listed here.")}
            </EmptyState>
          ) : (
            <VirtualList
              label={t("Log records")}
              count={records.total ?? 0}
              rowAt={records.rowAt}
              onRange={onRange}
              rowKey={(record) => record.id}
              estimate={76}
              resetKey={`${view.level}|${view.q}`}
              render={(record) => <Record record={record} />}
            />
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
