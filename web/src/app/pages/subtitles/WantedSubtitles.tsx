import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { Command, SubtitleWantedItem } from "@/lib/api-types";
import { formatDateTime, formatRelative } from "@/lib/format";
import { mediaTypesQuery } from "@/lib/queries";
import { SUBTITLE_PAGE_SIZE, subtitleWantedCountQuery, subtitleWantedQuery } from "@/lib/subtitles";
import { useAction } from "@/lib/useAction";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { t } from "@/lib/i18n";

/** The subtitles media files miss, as their language profiles say (Bazarr's Wanted). */
export function WantedSubtitlesPage() {
  const view = useSearch({ from: "/wanted/subtitles" });
  const navigate = useNavigate({ from: "/wanted/subtitles" });
  const list = useQuery(subtitleWantedQuery({ page: view.page, kind: view.kind }));
  const counts = useQuery(subtitleWantedCountQuery());
  const types = useQuery(mediaTypesQuery());
  usePageWithinRange(list, view.page, (page) => void navigate({ search: (old) => ({ ...old, page }), replace: true }));
  const searchAll = useAction(() => apiPost<Command>("/command", { name: "SubtitleSearchWanted", body: view.kind ? { kind: view.kind } : {} }), {
    refresh: ["command"],
    done: () => t("Searching for every missing subtitle"),
    failed: t("The search was not started."),
  });
  const searchOne = useAction((item: SubtitleWantedItem) => apiPost<Command>("/command", { name: "SubtitleSearchFile", body: { mediaFileId: item.mediaFileId } }), {
    refresh: ["command"],
    done: (_, item) => t("Searching subtitles for {label}", { label: item.label }),
    failed: t("The search was not started."),
  });
  const columns: Column<SubtitleWantedItem>[] = [
    {
      id: "title",
      header: t("Media file"),
      primary: true,
      cell: (item) => {
        const area = types.data?.find((type) => type.id === item.mediaType)?.area;
        return area ? (
          <Link to="/$area/$titleId" params={{ area, titleId: String(item.titleId) }} className="text-accent underline-offset-4 hover:underline">
            {item.label}
          </Link>
        ) : (
          item.label
        );
      },
    },
    { id: "language", header: t("Missing"), cell: (item) => <Badge tone="warn">{item.languageName}</Badge> },
    {
      id: "searched",
      header: t("Last searched"),
      wideOnly: true,
      cell: (item) => (item.lastSearchAt ? <span title={formatDateTime(item.lastSearchAt)}>{formatRelative(item.lastSearchAt)}</span> : "Never"),
    },
    { id: "searches", header: t("Searches"), wideOnly: true, align: "end", cell: (item) => item.searches },
  ];
  return (
    <>
      <div className="mb-4 flex flex-wrap items-end gap-4">
        <div className="w-full sm:w-56">
          <SelectField label={t("Kind")} value={view.kind} onChange={(event) => void navigate({ search: { kind: event.target.value, page: 1 } })}>
            <option value="">{t("Films and episodes")}</option>
            <option value="movie">{t("Films")}{counts.data ? ` (${counts.data.movies})` : ""}</option>
            <option value="episode">{t("Episodes")}{counts.data ? ` (${counts.data.episodes})` : ""}</option>
          </SelectField>
        </div>
        <div className="ml-auto">
          <Button variant="primary" icon="search" busy={searchAll.isPending} onClick={() => searchAll.mutate(undefined)}>
            {t("Search all")}
          </Button>
        </div>
      </div>
      <QueryView query={list} loading={t("Loading the missing subtitles")} failure={t("The missing subtitles could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="check" title={t("No subtitle is missing")}>
              {t("Every media file has the subtitles its language profile asks for.")}
            </EmptyState>
          ) : (
            <>
              <DataList
                label={t("Missing subtitles")}
                columns={columns}
                rows={page.records}
                rowKey={(item) => item.id}
                actions={(item) => (
                  <Button variant="quiet" icon="search" busy={searchOne.isPending && searchOne.variables?.id === item.id} onClick={() => searchOne.mutate(item)}>
                    {t("Search")}
                  </Button>
                )}
              />
              <Pagination page={page.page} pageSize={SUBTITLE_PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: (old) => ({ ...old, page: next }) })} />
            </>
          )
        }
      </QueryView>
    </>
  );
}
