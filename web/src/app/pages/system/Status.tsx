import { useQuery } from "@tanstack/react-query";
import { DiskMeter } from "@/app/pages/Dashboard";
import { QueryView } from "@/app/QueryView";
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
              <Row label="Version" testId="version">
                {info.version}
              </Row>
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
      </section>
      <section aria-labelledby="status-disks">
        <h2 id="status-disks" className="mb-3 text-lg font-semibold">
          Disk space
        </h2>
        <QueryView query={disks} loading="Measuring disks" failure="Disk space could not be read.">
          {(list) => (
            <ul className={`${card} flex flex-col gap-4 p-4`}>
              {list.map((disk) => (
                <li key={disk.path}>
                  <DiskMeter disk={disk} />
                </li>
              ))}
            </ul>
          )}
        </QueryView>
      </section>
    </div>
  );
}
