import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Disks } from "@/app/pages/Dashboard";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { formatDateTime, formatRelative } from "@/lib/format";
import { diskSpaceQuery, statusQuery } from "@/lib/queries";

const card = "rounded-xl border border-line bg-surface";

function Row({ label, children, testId }: { label: string; children: React.ReactNode; testId?: string }) {
  return (
    <div className="flex flex-col gap-0.5 px-4 py-3 sm:flex-row sm:gap-4">
      <dt className="shrink-0 text-sm text-ink-muted sm:w-48">{label}</dt>
      <dd className="min-w-0 wrap-anywhere" data-testid={testId}>
        {children}
      </dd>
    </div>
  );
}

const ENGINES: Record<string, string> = { sqlite: "SQLite", postgres: "PostgreSQL" };

const RUNTIME: Record<string, string> = { console: "Console", service: "Service", docker: "Docker" };

/** Restart and shut down, each asked again before it is done. */
function Lifecycle() {
  const [asking, setAsking] = useState<"restart" | "shutdown" | null>(null);
  const run = useAction((what: "restart" | "shutdown") => apiPost(`/system/${what}`), {
    done: (_, what) => (what === "restart" ? "Mediarr is restarting" : "Mediarr is shutting down"),
    refresh: [],
    failed: "Mediarr could not be stopped.",
    onDone: () => setAsking(null),
  });
  return (
    <div className="mt-4 flex flex-wrap gap-2">
      <Button icon="restore" onClick={() => setAsking("restart")}>
        Restart
      </Button>
      <Button variant="danger" onClick={() => setAsking("shutdown")}>
        Shut down
      </Button>
      <Dialog
        open={asking !== null}
        onClose={() => setAsking(null)}
        title={asking === "restart" ? "Restart Mediarr?" : "Shut Mediarr down?"}
        footer={
          <>
            <Button onClick={() => setAsking(null)}>Cancel</Button>
            <Button variant={asking === "shutdown" ? "danger" : "primary"} busy={run.isPending} onClick={() => asking && run.mutate(asking)}>
              {asking === "restart" ? "Restart" : "Shut down"}
            </Button>
          </>
        }
      >
        <p>
          {asking === "restart"
            ? "Running tasks get a moment to finish; the interface comes back when Mediarr has started again."
            : "Mediarr stops. It only starts again when its service manager or you start it."}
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
          About
        </h2>
        <QueryView query={status} loading="Loading status" failure="The status of the server could not be loaded.">
          {(info) => (
            <dl className={`${card} divide-y divide-line`}>
              <Row label="Name">{info.instanceName}</Row>
              <Row label="Version" testId="version">
                {info.version}
              </Row>
              <Row label="Runs as">
                {RUNTIME[info.runtimeMode] ?? info.runtimeMode}, process {info.processId}
              </Row>
              {info.applicationUrl ? <Row label="Application URL">{info.applicationUrl}</Row> : null}
              <Row label="Safe mode" testId="safe-mode">
                {info.safeMode ? "On: files, download clients and media servers are not changed" : "Off"}
              </Row>
              {info.readOnlyServices.length > 0 ? (
                <Row label="Read-only services" testId="read-only-services">
                  {info.readOnlyServices.join(", ")}
                </Row>
              ) : null}
              <Row label="Started">
                <time dateTime={info.startedAt} title={formatDateTime(info.startedAt)}>
                  {formatRelative(info.startedAt)}
                </time>
              </Row>
              <Row label="Database">
                {ENGINES[info.databaseEngine] ?? info.databaseEngine} {info.databaseVersion}
              </Row>
              <Row label="Data directory">{info.dataDir}</Row>
              <Row label="System">
                {info.os} ({info.arch})
              </Row>
              {info.urlBase ? <Row label="URL base">{info.urlBase}</Row> : null}
              <Row label="Media types">{info.mediaTypes.map((type) => type.plural).join(", ")}</Row>
            </dl>
          )}
        </QueryView>
        <Lifecycle />
      </section>
      <section aria-labelledby="status-disks">
        <h2 id="status-disks" className="mb-3 text-lg font-semibold">
          Disk space
        </h2>
        <Disks disks={disks} />
      </section>
    </div>
  );
}
