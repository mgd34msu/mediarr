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

/** How the subtitle providers are doing: which are left alone after errors, until when and why. */
export function SubtitleProviderStatusPage() {
  const status = useQuery(subtitleProviderStatusQuery());
  const reset = useAction((provider: string | null) => apiPost("/subtitle/provider/reset", { provider }), {
    refresh: ["subtitleProvider", "health"],
    done: (_, provider) => (provider ? `${provider} is asked again` : "Every provider is asked again"),
    failed: "The providers were not reset.",
  });
  const columns: Column<SubtitleProviderStatus>[] = [
    { id: "name", header: "Provider", primary: true, cell: (row) => row.name },
    {
      id: "state",
      header: "State",
      cell: (row) =>
        row.throttledUntil ? (
          <span className="flex flex-col">
            <Badge tone="warn">Left alone until {formatDateTime(row.throttledUntil)}</Badge>
            <span className="text-xs text-ink-muted">
              {row.throttleReason ?? ""}
              {row.throttleDescription ? ` · for ${row.throttleDescription}` : ""}
            </span>
          </span>
        ) : row.enabled ? (
          <Badge tone="ok">Active</Badge>
        ) : (
          <Badge>Off</Badge>
        ),
    },
    {
      id: "error",
      header: "Last error",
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
    { id: "success", header: "Last success", wideOnly: true, cell: (row) => (row.lastSuccessAt ? formatRelative(row.lastSuccessAt) : "") },
    { id: "searches", header: "Searches", align: "end", wideOnly: true, cell: (row) => row.searches },
    { id: "downloads", header: "Downloads", align: "end", cell: (row) => row.downloads },
    { id: "failures", header: "Failures", align: "end", wideOnly: true, cell: (row) => row.failures },
  ];
  return (
    <section aria-labelledby="subtitle-providers">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="subtitle-providers" className="text-lg font-semibold">
          Subtitle providers
        </h2>
        <Button icon="refresh" busy={reset.isPending && reset.variables === null} onClick={() => reset.mutate(null)}>
          Reset all
        </Button>
      </div>
      <QueryView query={status} loading="Loading the providers" failure="The providers' status could not be loaded.">
        {(rows) =>
          rows.length === 0 ? (
            <EmptyState icon="server" title="No subtitle provider is on">
              Turn providers on in Settings › Subtitles.
            </EmptyState>
          ) : (
            <DataList
              label="Subtitle providers"
              columns={columns}
              rows={rows}
              rowKey={(row) => row.provider}
              actions={(row) =>
                row.throttledUntil ? (
                  <Button variant="quiet" icon="refresh" busy={reset.isPending && reset.variables === row.provider} onClick={() => reset.mutate(row.provider)}>
                    Reset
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
