import { useQuery } from "@tanstack/react-query";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPost } from "@/lib/api";
import type { Announcement, VersionInfo } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Badge } from "@/ui/feedback";
import { t } from "@/lib/i18n";

const MECHANISMS: Record<string, string> = {
  docker: t("Mediarr runs in a container: update it by pulling the new image and recreating the container."),
  apt: t("Mediarr was installed with apt: update it with your package manager."),
  external: t("Mediarr is updated by installing a new release in place of this one, or with the package manager it came from."),
};

/** What changed since the version this installation was updated from, until dismissed. */
function Announcements() {
  const list = useQuery({ queryKey: ["system", "announcements"], queryFn: ({ signal }) => apiGet<Announcement[]>("/system/announcements", signal) });
  const dismiss = useAction((hash: string) => apiPost<null>("/system/announcements", { hash }), {
    refresh: ["system"],
    failed: t("The announcement was not dismissed."),
  });
  const shown = (list.data ?? []).filter((one) => !one.dismissed);
  if (shown.length === 0) return null;
  return (
    <section aria-labelledby="updates-announcements" className="flex flex-col gap-3">
      <h2 id="updates-announcements" className="text-lg font-semibold">
        {t("Announcements")}
      </h2>
      {shown.map((one) => (
        <article key={one.hash} className="rounded-xl border border-accent/40 bg-surface p-4">
          <div className="flex flex-wrap items-start justify-between gap-2">
            <h3 className="text-base font-semibold">
              {one.text}
              {one.date ? <span className="ms-2 text-sm font-normal text-ink-muted">{one.date}</span> : null}
            </h3>
            <Button busy={dismiss.isPending && dismiss.variables === one.hash} onClick={() => dismiss.mutate(one.hash)}>
              {t("Dismiss")}
            </Button>
          </div>
          {one.details.length > 0 ? (
            <ul className="mt-2 list-disc ps-6 text-sm">
              {one.details.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          ) : null}
        </article>
      ))}
    </section>
  );
}

/** The version that runs and what changed in each version. Mediarr does not update itself. */
export function UpdatesPage() {
  const info = useQuery({ queryKey: ["system", "updates"], queryFn: ({ signal }) => apiGet<VersionInfo>("/system/updates", signal), staleTime: Number.POSITIVE_INFINITY });
  return (
    <QueryView query={info} loading={t("Loading the changelog")} failure={t("The changelog could not be loaded.")}>
      {(data) => (
        <div className="flex flex-col gap-6">
          <section aria-labelledby="updates-installed" className="rounded-xl border border-line bg-surface p-4">
            <h2 id="updates-installed" className="text-lg font-semibold">
              {t("Version {version}", { version: data.version })}
            </h2>
            <p className="mt-1 text-sm text-ink-muted">{MECHANISMS[data.updateMechanism] ?? MECHANISMS.external}</p>
          </section>
          <Announcements />
          {data.changelog.map((entry) => (
            <section key={entry.version} aria-labelledby={`version-${entry.version}`}>
              <h3 id={`version-${entry.version}`} className="flex items-center gap-2 text-base font-semibold">
                {entry.version}
                {entry.date ? <span className="text-sm font-normal text-ink-muted">{entry.date}</span> : null}
                {entry.installed ? <Badge tone="ok">{t("Installed")}</Badge> : null}
              </h3>
              <ul className="mt-2 list-disc ps-6 text-sm">
                {entry.changes.map((change) => (
                  <li key={change}>{change}</li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </QueryView>
  );
}
