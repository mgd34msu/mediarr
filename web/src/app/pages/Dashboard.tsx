import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { QueryView } from "@/app/QueryView";
import { formatBytes, formatRelative } from "@/lib/format";
import { commandsQuery, diskSpaceQuery, healthQuery, libraryCountsQuery, mediaTypesQuery } from "@/lib/queries";
import type { Command, DiskSpace } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { Badge, Banner, type Tone } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";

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
  queued: "Queued",
  started: "Running",
  completed: "Done",
  failed: "Failed",
  cancelled: "Cancelled",
  stopped: "Stopped",
  orphaned: "Interrupted",
};

/** How full a disk is, as a bar and in words. */
export function DiskMeter({ disk }: { disk: DiskSpace }) {
  const used = disk.totalSpace > 0 ? Math.min(1, Math.max(0, 1 - disk.freeSpace / disk.totalSpace)) : 0;
  const percent = Math.round(used * 100);
  return (
    <div>
      <div className="flex items-baseline justify-between gap-3 text-sm">
        <span className="min-w-0 font-medium wrap-anywhere">{disk.label || disk.path}</span>
        <span className="shrink-0 text-ink-muted">
          {formatBytes(disk.freeSpace)} free of {formatBytes(disk.totalSpace)}
        </span>
      </div>
      <div
        role="meter"
        aria-label={`Space used on ${disk.label || disk.path}`}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        aria-valuetext={`${percent}% used`}
        className="mt-1.5 h-2 overflow-hidden rounded-full bg-surface-raised"
      >
        <div className={percent >= 95 ? "h-full bg-danger" : percent >= 85 ? "h-full bg-warn" : "h-full bg-accent"} style={{ width: `${percent}%` }} />
      </div>
    </div>
  );
}

export function Dashboard() {
  usePageTitle("Home");
  const health = useQuery(healthQuery());
  const types = useQuery(mediaTypesQuery());
  const counts = useQuery(libraryCountsQuery());
  const disks = useQuery(diskSpaceQuery());
  const commands = useQuery(commandsQuery());

  return (
    <>
      <PageHeader title="Home" />

      <section aria-label="Health" className="mb-6">
        <QueryView query={health} loading="Checking health" failure="The health of the system could not be loaded.">
          {(issues) =>
            issues.length === 0 ? (
              <Banner tone="ok" title="Everything is in order" />
            ) : (
              <Banner
                tone={issues.some((issue) => issue.level === "error") ? "danger" : "warn"}
                title={issues.length === 1 ? "One thing needs attention" : `${issues.length} things need attention`}
                action={
                  <Link to="/system/health" className="self-center text-sm font-medium text-accent underline-offset-4 hover:underline">
                    Details
                  </Link>
                }
              >
                <ul className="list-inside list-disc">
                  {issues.slice(0, 3).map((issue) => (
                    <li key={`${issue.source}:${issue.message}`}>{issue.message}</li>
                  ))}
                </ul>
              </Banner>
            )
          }
        </QueryView>
      </section>

      <section aria-labelledby="home-library" className="mb-8">
        <h2 id="home-library" className="mb-3 text-lg font-semibold">
          Library
        </h2>
        <QueryView query={types} loading="Loading the library" failure="The library could not be loaded.">
          {(list) => (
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
                      <span className="block text-2xl font-semibold tabular-nums">{(counts.data?.[type.id] ?? 0).toLocaleString()}</span>
                      <span className="text-sm text-ink-muted">{type.titlePlural}</span>
                    </span>
                  </Link>
                </li>
              ))}
            </ul>
          )}
        </QueryView>
      </section>

      <div className="grid gap-8 lg:grid-cols-2">
        <section aria-labelledby="home-disks">
          <h2 id="home-disks" className="mb-3 text-lg font-semibold">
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

        <section aria-labelledby="home-activity">
          <h2 id="home-activity" className="mb-3 text-lg font-semibold">
            Recent activity
          </h2>
          <QueryView query={commands} loading="Loading activity" failure="Recent activity could not be loaded.">
            {(list) =>
              list.length === 0 ? (
                <p className={`${card} p-4 text-sm text-ink-muted`}>Nothing has run yet.</p>
              ) : (
                <ul className={`${card} divide-y divide-line`}>
                  {list.slice(0, 6).map((command) => (
                    <li key={command.id} className="flex items-center justify-between gap-3 px-4 py-3 text-sm">
                      <span className="min-w-0">
                        <span className="block truncate font-medium">{command.label}</span>
                        <span className="text-ink-muted">{formatRelative(command.endedAt ?? command.startedAt ?? command.queuedAt)}</span>
                      </span>
                      <Badge tone={commandTone[command.status]}>{commandStatusLabel[command.status]}</Badge>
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
