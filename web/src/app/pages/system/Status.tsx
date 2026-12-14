import { useQuery } from "@tanstack/react-query";
import { Disks } from "@/app/pages/Dashboard";
import { QueryView } from "@/app/QueryView";
import { formatDateTime, formatRelative } from "@/lib/format";
import { diskSpaceQuery, statusQuery } from "@/lib/queries";
import { t } from "@/lib/i18n";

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
          {t("About")}
        </h2>
        <QueryView query={status} loading={t("Loading status")} failure={t("The status of the server could not be loaded.")}>
          {(info) => (
            <dl className={`${card} divide-y divide-line`}>
              <Row label={t("Version")} testId="version">
                {info.version}
              </Row>
              <Row label={t("Safe mode")} testId="safe-mode">
                {info.safeMode ? t("On: files, download clients and media servers are not changed") : t("Off")}
              </Row>
              {info.readOnlyServices.length > 0 ? (
                <Row label={t("Read-only services")} testId="read-only-services">
                  {info.readOnlyServices.join(", ")}
                </Row>
              ) : null}
              <Row label={t("Started")}>
                <time dateTime={info.startedAt} title={formatDateTime(info.startedAt)}>
                  {formatRelative(info.startedAt)}
                </time>
              </Row>
              <Row label={t("Database")}>
                {ENGINES[info.databaseEngine] ?? info.databaseEngine} {info.databaseVersion}
              </Row>
              <Row label={t("Data directory")}>{info.dataDir}</Row>
              <Row label={t("System")}>
                {info.os} ({info.arch})
              </Row>
              {info.urlBase ? <Row label={t("URL base")}>{info.urlBase}</Row> : null}
              <Row label={t("Media types")}>{info.mediaTypes.map((type) => type.plural).join(", ")}</Row>
            </dl>
          )}
        </QueryView>
      </section>
      <section aria-labelledby="status-disks">
        <h2 id="status-disks" className="mb-3 text-lg font-semibold">
          {t("Disk space")}
        </h2>
        <Disks disks={disks} />
      </section>
    </div>
  );
}
