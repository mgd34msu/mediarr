import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Disks } from "@/app/pages/Dashboard";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPost } from "@/lib/api";
import type { DnsCacheEntry } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { formatDateTime, formatRelative } from "@/lib/format";
import { diskSpaceQuery, statusQuery } from "@/lib/queries";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";

function Row({
  label,
  children,
  testId,
}: {
  label: string;
  children: React.ReactNode;
  testId?: string;
}) {
  return (
    <div className="flex flex-col gap-0.5 px-4 py-3 sm:flex-row sm:gap-4">
      <dt className="shrink-0 text-sm text-ink-muted sm:w-48">{label}</dt>
      <dd className="min-w-0 wrap-anywhere" data-testid={testId}>
        {children}
      </dd>
    </div>
  );
}

const ENGINES: Record<string, string> = {
  sqlite: "SQLite",
  postgres: "PostgreSQL",
};

const RUNTIME: Record<string, string> = {
  console: t("Console"),
  service: t("Service"),
  docker: t("Docker"),
};

/** The host names whose lookups are cached, each of which can be looked up again (Seerr's DNS cache). */
function DnsCache() {
  const entries = useQuery({
    queryKey: ["dnsCache"],
    queryFn: ({ signal }) => apiGet<DnsCacheEntry[]>("/system/dns", signal),
  });
  const flush = useAction(
    (host: string) => apiPost(`/system/dns/${encodeURIComponent(host)}/flush`),
    {
      refresh: ["dnsCache"],
      done: (_, host) => t("{host} will be looked up again", { host }),
      failed: t("The lookup could not be forgotten."),
    },
  );
  return (
    <QueryView
      query={entries}
      compact
      loading={t("Loading the DNS cache")}
      failure={t("The DNS cache could not be read.")}
    >
      {(list) =>
        list.length === 0 ? (
          <p className="text-ink-muted">{t("No lookups are cached.")}</p>
        ) : (
          <ul className={`${card} divide-y divide-line`}>
            {list.map((entry) => (
              <li
                key={entry.host}
                className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-3"
              >
                <span className="min-w-0 flex-1 wrap-anywhere font-medium">
                  {entry.host}
                </span>
                <span className="text-sm text-ink-muted wrap-anywhere">
                  {entry.addresses.join(", ")}
                </span>
                <span className="text-sm text-ink-muted">
                  {formatRelative(entry.resolvedAt)}
                </span>
                <Button
                  onClick={() => flush.mutate(entry.host)}
                  busy={flush.isPending && flush.variables === entry.host}
                >
                  {t("Flush")}
                </Button>
              </li>
            ))}
          </ul>
        )
      }
    </QueryView>
  );
}

/** Restart and shut down, each asked again before it is done. */
function Lifecycle() {
  const [asking, setAsking] = useState<"restart" | "shutdown" | null>(null);
  const run = useAction(
    (what: "restart" | "shutdown") => apiPost(`/system/${what}`),
    {
      done: (_, what) =>
        what === "restart"
          ? t("Mediarr is restarting")
          : t("Mediarr is shutting down"),
      refresh: [],
      failed: t("Mediarr could not be stopped."),
      onDone: () => setAsking(null),
    },
  );
  return (
    <div className="mt-4 flex flex-wrap gap-2">
      <Button icon="restore" onClick={() => setAsking("restart")}>
        {t("Restart")}
      </Button>
      <Button variant="danger" onClick={() => setAsking("shutdown")}>
        {t("Shut down")}
      </Button>
      <Dialog
        open={asking !== null}
        onClose={() => setAsking(null)}
        title={
          asking === "restart" ? t("Restart Mediarr?") : t("Shut Mediarr down?")
        }
        footer={
          <>
            <Button onClick={() => setAsking(null)}>{t("Cancel")}</Button>
            <Button
              variant={asking === "shutdown" ? "danger" : "primary"}
              busy={run.isPending}
              onClick={() => asking && run.mutate(asking)}
            >
              {asking === "restart" ? t("Restart") : t("Shut down")}
            </Button>
          </>
        }
      >
        <p>
          {asking === "restart"
            ? t(
                "Running tasks get a moment to finish; the interface comes back when Mediarr has started again.",
              )
            : t(
                "Mediarr stops. It only starts again when its service manager or you start it.",
              )}
        </p>
      </Dialog>
    </div>
  );
}

export function StatusPage() {
  const status = useQuery(statusQuery());
  const disks = useQuery(diskSpaceQuery());
  return (
    <div className="grid gap-8 lg:grid-cols-2">
      <section aria-labelledby="status-about">
        <h2 id="status-about" className="mb-3 text-lg font-semibold">
          {t("About")}
        </h2>
        <QueryView
          query={status}
          loading={t("Loading status")}
          failure={t("The status of the server could not be loaded.")}
        >
          {(info) => (
            <dl className={`${card} divide-y divide-line`}>
              <Row label={t("Name")}>{info.instanceName}</Row>
              <Row label={t("Version")} testId="version">
                {info.version}
              </Row>
              <Row label={t("Runs as")}>
                {t("{mode}, process {id}", {
                  mode: RUNTIME[info.runtimeMode] ?? info.runtimeMode,
                  id: String(info.processId),
                })}
              </Row>
              {info.applicationUrl ? (
                <Row label={t("Application URL")}>{info.applicationUrl}</Row>
              ) : null}
              <Row label={t("Safe mode")} testId="safe-mode">
                {info.safeMode
                  ? t(
                      "On: files, download clients and media servers are not changed",
                    )
                  : t("Off")}
              </Row>
              {info.readOnlyServices.length > 0 ? (
                <Row
                  label={t("Read-only services")}
                  testId="read-only-services"
                >
                  {info.readOnlyServices.join(", ")}
                </Row>
              ) : null}
              <Row label={t("Started")}>
                <time
                  dateTime={info.startedAt}
                  title={formatDateTime(info.startedAt)}
                >
                  {formatRelative(info.startedAt)}
                </time>
              </Row>
              <Row label={t("Database")}>
                {ENGINES[info.databaseEngine] ?? info.databaseEngine}{" "}
                {info.databaseVersion}
              </Row>
              <Row label={t("Data directory")}>{info.dataDir}</Row>
              <Row label={t("System")}>
                {info.os} ({info.arch})
              </Row>
              {info.urlBase ? (
                <Row label={t("URL base")}>{info.urlBase}</Row>
              ) : null}
              <Row label={t("Media types")}>
                {info.mediaTypes.map((type) => type.plural).join(", ")}
              </Row>
            </dl>
          )}
        </QueryView>
        <Lifecycle />
      </section>
      <section aria-labelledby="status-disks">
        <h2 id="status-disks" className="mb-3 text-lg font-semibold">
          {t("Disk space")}
        </h2>
        <Disks disks={disks} />
      </section>
      <section aria-labelledby="status-dns">
        <h2 id="status-dns" className="mb-3 text-lg font-semibold">
          {t("DNS cache")}
        </h2>
        <DnsCache />
      </section>
    </div>
  );
}
