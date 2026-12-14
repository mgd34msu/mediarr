import { useQuery } from "@tanstack/react-query";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { SubtitleProviderStatus } from "@/lib/api-types";
import { formatDateTime, formatRelative } from "@/lib/format";
import { subtitleProviderStatusQuery } from "@/lib/subtitles";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { t } from "@/lib/i18n";

/** How the subtitle providers are doing: which are left alone after errors, until when and why. */
export function SubtitleProviderStatusPage() {
  const status = useQuery(subtitleProviderStatusQuery());
  const reset = useAction((provider: string | null) => apiPost("/subtitle/provider/reset", { provider }), {
    refresh: ["subtitleProvider", "health"],
    done: (_, provider) => (provider ? t("{provider} is asked again", { provider }) : t("Every provider is asked again")),
    failed: t("The providers were not reset."),
  });
  const columns: Column<SubtitleProviderStatus>[] = [
    { id: "name", header: t("Provider"), primary: true, cell: (row) => row.name },
    {
      id: "state",
      header: t("State"),
      cell: (row) =>
        row.throttledUntil ? (
          <span className="flex flex-col">
            <Badge tone="warn">{t("Left alone until {dateTime}", { dateTime: formatDateTime(row.throttledUntil) })}</Badge>
            <span className="text-xs text-ink-muted">
              {row.throttleReason ?? ""}
              {row.throttleDescription ? " " + t("· for {throttleDescription}", { throttleDescription: row.throttleDescription }) : ""}
            </span>
          </span>
        ) : row.enabled ? (
          <Badge tone="ok">{t("Active")}</Badge>
        ) : (
          <Badge>{t("Off")}</Badge>
        ),
    },
    {
      id: "error",
      header: t("Last error"),
      wideOnly: true,
      cell: (row) =>
        row.lastError ? (
          <span className="wrap-anywhere">
            {row.lastError}
            {row.lastErrorAt ? <span className="text-ink-muted"> · {formatRelative(row.lastErrorAt)}</span> : null}
          </span>
        ) : (
          ""
        ),
    },
    { id: "success", header: t("Last success"), wideOnly: true, cell: (row) => (row.lastSuccessAt ? formatRelative(row.lastSuccessAt) : "") },
    { id: "searches", header: t("Searches"), align: "end", wideOnly: true, cell: (row) => row.searches },
    { id: "downloads", header: t("Downloads"), align: "end", cell: (row) => row.downloads },
    { id: "failures", header: t("Failures"), align: "end", wideOnly: true, cell: (row) => row.failures },
  ];
  return (
    <section aria-labelledby="subtitle-providers">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="subtitle-providers" className="text-lg font-semibold">
          {t("Subtitle providers")}
        </h2>
        <Button icon="refresh" busy={reset.isPending && reset.variables === null} onClick={() => reset.mutate(null)}>
          {t("Reset all")}
        </Button>
      </div>
      <QueryView query={status} loading={t("Loading the providers")} failure={t("The providers' status could not be loaded.")}>
        {(rows) =>
          rows.length === 0 ? (
            <EmptyState icon="server" title={t("No subtitle provider is on")}>
              {t("Turn providers on in Settings › Subtitles.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("Subtitle providers")}
              columns={columns}
              rows={rows}
              rowKey={(row) => row.provider}
              actions={(row) =>
                row.throttledUntil ? (
                  <Button variant="quiet" icon="refresh" busy={reset.isPending && reset.variables === row.provider} onClick={() => reset.mutate(row.provider)}>
                    {t("Reset")}
                  </Button>
                ) : null
              }
            />
          )
        }
      </QueryView>
    </section>
  );
}
