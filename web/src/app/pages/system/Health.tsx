import { useQuery } from "@tanstack/react-query";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import { healthQuery } from "@/lib/queries";
import type { Command, HealthLevel } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Badge, Banner, type Tone } from "@/ui/feedback";
import { t } from "@/lib/i18n";

const tone: Record<HealthLevel, Tone> = { notice: "neutral", warning: "warn", error: "danger" };
const word: Record<HealthLevel, string> = { notice: t("Notice"), warning: t("Warning"), error: t("Error") };
const order: Record<HealthLevel, number> = { error: 0, warning: 1, notice: 2 };

export function HealthPage() {
  const health = useQuery(healthQuery());
  const check = useAction(() => apiPost<Command>("/command", { name: "CheckHealth" }), {
    refresh: ["command", "health"],
    done: () => t("Checking again"),
    failed: t("The checks were not started."),
  });
  return (
    <>
      <div className="mb-4 flex justify-end">
        <Button icon="refresh" busy={check.isPending} onClick={() => check.mutate(undefined)}>
          {t("Check again")}
        </Button>
      </div>
      <QueryView query={health} loading={t("Checking health")} failure={t("The health of the system could not be loaded.")}>
        {(issues) =>
          issues.length === 0 ? (
            <Banner tone="ok" title={t("Everything is in order")} testId="health-ok">
              {t("No check found anything to report.")}
            </Banner>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface" aria-label={t("Health issues")}>
              {[...issues]
                .sort((a, b) => order[a.level] - order[b.level])
                .map((issue) => (
                  <li key={`${issue.source}:${issue.message}`} className="flex flex-col gap-2 px-4 py-3 sm:flex-row sm:items-start sm:gap-4">
                    <span className="shrink-0 sm:w-24">
                      <Badge tone={tone[issue.level]}>{word[issue.level]}</Badge>
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block wrap-anywhere">{issue.message}</span>
                      <span className="text-sm text-ink-muted">{issue.source}</span>
                    </span>
                  </li>
                ))}
            </ul>
          )
        }
      </QueryView>
    </>
  );
}
