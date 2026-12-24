import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { QueryView } from "@/app/QueryView";
import { apiGet } from "@/lib/api";
import { useCan } from "@/lib/auth";
import { formatBytes, formatRelative } from "@/lib/format";
import {
  commandsQuery,
  diskSpaceQuery,
  healthQuery,
  libraryCountsQuery,
  mediaTypesQuery,
} from "@/lib/queries";
import type { Command, DiskSpace } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { buttonClass, Spinner } from "@/ui/Button";
import { Badge, Banner, ErrorState, type Tone } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { locale, t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";

export const commandTone: Record<Command["status"], Tone> = {
  queued: "neutral",
  started: "accent",
  completed: "ok",
  failed: "danger",
  cancelled: "warn",
  stopped: "warn",
  orphaned: "warn",
};

export const commandStatusLabel: Record<Command["status"], string> = {
  queued: t("Queued"),
  started: t("Running"),
  completed: t("Done"),
  failed: t("Failed"),
  cancelled: t("Cancelled"),
  stopped: t("Stopped"),
  orphaned: t("Interrupted"),
};

/** How full a disk is, as a bar and in words. */
export function DiskMeter({ disk }: { disk: DiskSpace }) {
  const used =
    disk.totalSpace > 0
      ? Math.min(1, Math.max(0, 1 - disk.freeSpace / disk.totalSpace))
      : 0;
  const percent = Math.round(used * 100);
  return (
    <div>
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 text-sm">
        <span className="min-w-0 font-medium wrap-anywhere">
          {disk.label || disk.path}
        </span>
        <span className="max-w-full text-ink-muted">
          {t("{bytes} free of {bytes2}", {
            bytes: formatBytes(disk.freeSpace),
            bytes2: formatBytes(disk.totalSpace),
          })}
        </span>
      </div>
      <div
        role="meter"
        aria-label={t("Space used on {value}", {
          value: disk.label || disk.path,
        })}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-valuetext={t("{percent}% used", { percent })}
        className="mt-1.5 h-2 overflow-hidden rounded-full bg-surface-raised"
      >
        <div
          className={
            percent >= 95
              ? "h-full bg-danger"
              : percent >= 85
                ? "h-full bg-warn"
                : "h-full bg-accent"
          }
          style={{ width: `${percent}%` }}
        />
      </div>
    </div>
  );
}

/** The disks the server knows of, each with how full it is. */
export function Disks({ disks }: { disks: UseQueryResult<DiskSpace[]> }) {
  return (
    <QueryView
      query={disks}
      loading={t("Measuring disks")}
      failure={t("Disk space could not be read.")}
    >
      {(list) =>
        list.length === 0 ? (
          <p className={`${card} p-4 text-sm text-ink-muted`}>
            {t("The server reports no disk.")}
          </p>
        ) : (
          <ul className={`${card} flex flex-col gap-4 p-4`}>
            {list.map((disk) => (
              <li key={disk.path}>
                <DiskMeter disk={disk} />
              </li>
            ))}
          </ul>
        )
      }
    </QueryView>
  );
}

/**
 * How many titles a media type has, where the number goes on its card. A number is shown only
 * when the server gave one: while it is on its way a mark turns in its place, and when it
 * could not be had the place stays empty and the page says why above the cards.
 */
function Count({
  counts,
  mediaType,
}: {
  counts: UseQueryResult<Record<string, number>>;
  mediaType: string;
}) {
  const count = counts.data?.[mediaType];
  if (count !== undefined)
    return (
      <span className="block text-2xl font-semibold tabular-nums">
        {count.toLocaleString(locale())}
      </span>
    );
  if (counts.data === undefined && !counts.isError) {
    return (
      <span className="flex h-8 items-center">
        <Spinner className="text-ink-muted" />
      </span>
    );
  }
  return null;
}

/** Until something was migrated, the way to bring over Radarr, Sonarr, Lidarr, Prowlarr, Bazarr and Seerr installs. */
function MigrateCard() {
  const can = useCan();
  const allowed = can("MANAGE_SETTINGS");
  const runs = useQuery({
    queryKey: ["migrationRuns"],
    queryFn: ({ signal }) => apiGet<unknown[]>("/migration/run", signal),
    enabled: allowed,
  });
  if (!allowed || !runs.data || runs.data.length > 0) return null;
  return (
    <section
      aria-labelledby="home-migrate"
      className={`${card} mb-6 flex flex-wrap items-center gap-4 p-4`}
    >
      <Icon name="restore" className="size-6 shrink-0 text-accent" />
      {/* Narrower than this, the text takes the line and the button goes below it. */}
      <div className="min-w-0 flex-1 basis-60">
        <h2 id="home-migrate" className="font-semibold">
          {t("Bring over your existing apps")}
        </h2>
        <p className="text-sm text-ink-muted">
          {t(
            "Pull in the library, indexers, download clients, profiles, users and requests of Radarr, Sonarr, Lidarr, Prowlarr, Bazarr and Jellyseerr or Overseerr. They are only read, never changed.",
          )}
        </p>
      </div>
      <Link to="/settings/migration" className={buttonClass("primary")}>
        {t("Migrate from arr apps")}
      </Link>
    </section>
  );
}

export function Dashboard() {
  usePageTitle(t("Home"));
  const health = useQuery(healthQuery());
  const types = useQuery(mediaTypesQuery());
  const counts = useQuery(libraryCountsQuery());
  const disks = useQuery(diskSpaceQuery());
  const commands = useQuery(commandsQuery());

  return (
    <>
      <PageHeader title={t("Home")} icon="home" />

      <MigrateCard />

      <section aria-label={t("Health")} className="mb-6">
        <QueryView
          query={health}
          loading={t("Checking health")}
          failure={t("The health of the system could not be loaded.")}
        >
          {(issues) =>
            issues.length === 0 ? (
              <Banner tone="ok" title={t("Everything is in order")} />
            ) : (
              <Banner
                tone={
                  issues.some((issue) => issue.level === "error")
                    ? "danger"
                    : "warn"
                }
                title={
                  issues.length === 1
                    ? t("One thing needs attention")
                    : t("{length} things need attention", {
                        length: issues.length,
                      })
                }
                action={
                  <Link
                    to="/system/health"
                    className="self-center text-sm font-medium text-accent underline-offset-4 hover:underline"
                  >
                    {t("Details")}
                  </Link>
                }
              >
                <ul className="list-inside list-disc">
                  {issues.slice(0, 3).map((issue) => (
                    <li key={`${issue.source}:${issue.message}`}>
                      {issue.message}
                    </li>
                  ))}
                </ul>
              </Banner>
            )
          }
        </QueryView>
      </section>

      <section aria-labelledby="home-library" className="mb-8">
        <h2 id="home-library" className="mb-3 text-lg font-semibold">
          {t("Library")}
        </h2>
        <QueryView
          query={types}
          loading={t("Loading the library")}
          failure={t("The library could not be loaded.")}
        >
          {(list) => (
            <>
              {counts.isError ? (
                <div className="mb-3">
                  <ErrorState
                    title={t("How much is in the library could not be loaded.")}
                    error={counts.error}
                    onRetry={() => void counts.refetch()}
                    stale={counts.data !== undefined}
                  />
                </div>
              ) : counts.data === undefined ? (
                <p role="status" data-loading="" className="sr-only">
                  {t("Counting what is in the library")}
                </p>
              ) : null}
              <ul className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
                {list.map((type) => (
                  <li key={type.id}>
                    <Link
                      to="/$area"
                      params={{ area: type.area }}
                      className={`${card} flex h-full flex-col gap-3 p-4 hover:border-accent`}
                      data-testid={`area-card-${type.area}`}
                    >
                      <Icon name={type.icon} className="size-6 text-accent" />
                      <span>
                        <Count counts={counts} mediaType={type.id} />
                        <span className="text-sm text-ink-muted">
                          {type.titlePlural}
                        </span>
                      </span>
                    </Link>
                  </li>
                ))}
              </ul>
            </>
          )}
        </QueryView>
      </section>

      <div className="grid grid-cols-1 gap-8 lg:grid-cols-2">
        <section aria-labelledby="home-disks">
          <h2 id="home-disks" className="mb-3 text-lg font-semibold">
            {t("Disk space")}
          </h2>
          <Disks disks={disks} />
        </section>

        <section aria-labelledby="home-activity">
          <h2 id="home-activity" className="mb-3 text-lg font-semibold">
            {t("Recent activity")}
          </h2>
          <QueryView
            query={commands}
            loading={t("Loading activity")}
            failure={t("Recent activity could not be loaded.")}
          >
            {(list) =>
              list.length === 0 ? (
                <p className={`${card} p-4 text-sm text-ink-muted`}>
                  {t("Nothing has run yet.")}
                </p>
              ) : (
                <ul className={`${card} divide-y divide-line`}>
                  {list.slice(0, 6).map((command) => (
                    <li
                      key={command.id}
                      className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 px-4 py-3 text-sm"
                    >
                      <span className="min-w-0 flex-1 basis-40">
                        <span className="block truncate font-medium">
                          {command.label}
                        </span>
                        <span className="text-ink-muted">
                          {formatRelative(
                            command.endedAt ??
                              command.startedAt ??
                              command.queuedAt,
                          )}
                        </span>
                      </span>
                      <Badge tone={commandTone[command.status]}>
                        {commandStatusLabel[command.status]}
                      </Badge>
                    </li>
                  ))}
                </ul>
              )
            }
          </QueryView>
        </section>
      </div>
    </>
  );
}
