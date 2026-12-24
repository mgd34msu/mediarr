import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { QueryView } from "@/app/QueryView";
import { useCan, useMe } from "@/lib/auth";
import { PAGE, REQUEST_FILTERS, requestCountsQuery, requestsQuery } from "@/lib/requests";
import { usePageTitle } from "@/lib/usePageTitle";
import { EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { Pagination } from "@/ui/Pagination";
import { cn } from "@/ui/cn";
import { RequestBlocklist } from "./RequestBlocklist";
import { RequestCard } from "./RequestCard";
import { useLastPage } from "../useLastPage";
import { t } from "@/lib/i18n";

export interface RequestsSearch {
  page: number;
  filter: string;
  sort: string;
  mine: boolean;
}

/** Requests: one's own, or everyone's for those who may see them, with the counts on top. */
export function RequestsPage() {
  usePageTitle(t("Requests"));
  const me = useMe();
  const can = useCan();
  const seeAll = can("MANAGE_REQUESTS", "REQUEST_VIEW");
  const search = useSearch({ from: "/requests" });
  const navigate = useNavigate({ from: "/requests" });
  const mine = !seeAll || search.mine;
  const view = { page: search.page, filter: search.filter, sort: search.sort, mine };
  const requests = useQuery(requestsQuery(view, me.user.id));
  const counts = useQuery({ ...requestCountsQuery(), enabled: seeAll });
  const go = (change: Partial<RequestsSearch>) => void navigate({ search: (previous) => ({ ...previous, page: 1, ...change }) });
  useLastPage(requests, PAGE, (page) => void navigate({ search: (previous) => ({ ...previous, page }), replace: true }));

  return (
    <>
      <PageHeader title={t("Requests")} icon="inbox" description={seeAll ? undefined : t("What you asked for and where it stands.")} />
      {counts.data ? (
        <div role="group" aria-label={t("Requests by status")} className="mb-6 grid grid-cols-3 gap-3 sm:grid-cols-6">
          {(
            [
              [t("Pending"), counts.data.pending, "pending"],
              [t("Processing"), counts.data.processing, "processing"],
              [t("Available"), counts.data.available, "available"],
              [t("Declined"), counts.data.declined, "declined"],
              [t("Failed"), counts.data.failed, "failed"],
              [t("All"), counts.data.total, "all"],
            ] as const
          ).map(([label, count, filter]) => (
            <button
              key={label}
              type="button"
              aria-pressed={search.filter === filter}
              onClick={() => go({ filter })}
              className={cn("rounded-xl border bg-surface p-3 text-start hover:border-accent", search.filter === filter ? "border-accent" : "border-line")}
            >
              <span className="block text-xs text-ink-muted">{label}</span>
              <span className="block text-2xl font-semibold">{count}</span>
            </button>
          ))}
        </div>
      ) : null}
      <div className="mb-4 flex flex-wrap items-end gap-3">
        {seeAll ? (
          <div role="group" aria-label={t("Whose requests")} className="flex rounded-lg border border-line p-0.5">
            {(
              [
                [false, t("Everyone's")],
                [true, t("Mine")],
              ] as const
            ).map(([value, label]) => (
              <button
                key={label}
                type="button"
                aria-pressed={search.mine === value}
                onClick={() => go({ mine: value })}
                className={cn("min-h-10 rounded-md px-3 text-sm", search.mine === value ? "bg-surface-raised text-ink" : "text-ink-muted")}
              >
                {label}
              </button>
            ))}
          </div>
        ) : null}
        <div className="w-44">
          <SelectField label={t("Show")} value={search.filter} onChange={(event) => go({ filter: event.target.value })}>
            {REQUEST_FILTERS.map(([value, label]) => (
              <option key={value} value={value}>
                {label}
              </option>
            ))}
          </SelectField>
        </div>
        <div className="w-44">
          <SelectField label={t("Order")} value={search.sort} onChange={(event) => go({ sort: event.target.value })}>
            <option value="added">{t("Newest request first")}</option>
            <option value="modified">{t("Last changed first")}</option>
          </SelectField>
        </div>
      </div>
      <QueryView query={requests} loading={t("Loading requests")} failure={t("The requests could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="inbox" title={t("No requests")}>
              {search.filter === "all" ? t("What is requested shows here.") : t("None that match.")}
            </EmptyState>
          ) : (
            <div className="flex flex-col gap-3">
              {page.records.map((request) => (
                <RequestCard key={request.id} request={request} />
              ))}
              <Pagination page={page.page} pageSize={PAGE} total={page.total} onPage={(next) => void navigate({ search: (previous) => ({ ...previous, page: next }) })} />
            </div>
          )
        }
      </QueryView>
      <RequestBlocklist />
    </>
  );
}
