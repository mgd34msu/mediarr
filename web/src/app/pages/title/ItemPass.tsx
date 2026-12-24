import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPut } from "@/lib/api";
import type { Item, MediaTypeDescriptor, Title, TitleDetail, Version } from "@/lib/api-types";
import { useCan } from "@/lib/auth";
import { libraryQuery, titleQuery } from "@/lib/queries";
import { pageRows } from "@/lib/uiSettings";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { EmptyState } from "@/ui/feedback";
import { Pagination } from "@/ui/Pagination";
import { PageHeader } from "@/ui/PageHeader";
import { SearchBox } from "@/ui/SearchBox";
import { AreaUnknown, useArea } from "../Library";
import { NotFound } from "../NotFound";
import { useLastPage } from "../useLastPage";
import { t } from "@/lib/i18n";

const REFRESH = ["title"];

/** The outermost items of one title, each a button that monitors it or stops monitoring it in one version. */
function Row({ type, title, manages }: { type: MediaTypeDescriptor; title: Title; manages: boolean }) {
  const detail = useQuery(titleQuery(title.id));
  const [versionId, setVersionId] = useState<number | undefined>(undefined);
  const outer = type.itemKinds[0];
  const toggleTitle = useAction((input: { version: Version; monitored: boolean }) => apiPut<Version>(`/version/${input.version.id}`, { monitored: input.monitored }), {
    refresh: REFRESH,
    failed: t("{name} was not changed.", { name: title.name }),
  });
  const toggleItem = useAction(
    (input: { version: Version; item: Item; monitored: boolean }) =>
      apiPut(`/version/${input.version.id}/monitored`, { itemIds: [input.item.id], monitored: input.monitored, withDescendants: true }),
    { refresh: REFRESH, failed: t("Monitoring was not changed.") },
  );
  return (
    <li className="flex flex-col gap-3 px-4 py-3 md:flex-row md:items-center">
      <div className="min-w-0 md:w-72">
        <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(title.id) }} className="font-medium text-accent underline-offset-4 hover:underline">
          {title.name}
        </Link>
        {title.year ? <span className="text-ink-muted"> ({title.year})</span> : null}
      </div>
      <QueryView query={detail} loading={t("Loading the {value}", { value: outer?.plural.toLowerCase() ?? t("items") })} failure={t("This could not be loaded.")} compact>
        {(full: TitleDetail) => {
          const version = full.versions.find((candidate) => candidate.id === versionId) ?? full.versions[0];
          if (!version || !outer) return null;
          const outermost = full.items
            .filter((item) => item.kind === outer.id)
            .sort((a, b) => (a.number ?? Number.MAX_SAFE_INTEGER) - (b.number ?? Number.MAX_SAFE_INTEGER));
          return (
            <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
              {full.versions.length > 1 ? (
                <select
                  aria-label={t("Version of {name}", { name: title.name })}
                  className="min-h-11 max-w-full min-w-0 rounded-lg border border-line bg-surface px-2 text-sm sm:max-w-64"
                  value={version.id}
                  onChange={(event) => setVersionId(Number(event.target.value))}
                >
                  {full.versions.map((candidate) => (
                    <option key={candidate.id} value={candidate.id}>
                      {candidate.name}
                    </option>
                  ))}
                </select>
              ) : null}
              <button
                type="button"
                aria-pressed={version.monitored}
                disabled={!manages}
                className={`min-h-11 rounded-lg border px-3 text-sm font-medium disabled:cursor-not-allowed ${version.monitored ? "border-accent bg-accent text-on-accent" : "border-line text-ink-muted"}`}
                onClick={() => toggleTitle.mutate({ version, monitored: !version.monitored })}
              >
                {version.monitored ? t("Monitored") : t("Not monitored")}
              </button>
              {outermost.map((item) => {
                const on = item.monitoredIn.includes(version.id);
                const label = outer.numbered && item.number !== null ? (item.number === 0 && item.name ? item.name : `${outer.label} ${item.number}`) : item.name;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-pressed={on}
                    disabled={!manages}
                    className={`min-h-11 rounded-lg border px-3 text-sm disabled:cursor-not-allowed ${on ? "border-accent text-accent" : "border-line text-ink-muted line-through"}`}
                    onClick={() => toggleItem.mutate({ version, item, monitored: !on })}
                  >
                    {label}
                  </button>
                );
              })}
            </div>
          );
        }}
      </QueryView>
    </li>
  );
}

/**
 * Upstream's season pass, for every media type whose titles have items: what is monitored of
 * many titles at once, the title and each of its outermost items (the seasons of a series).
 */
export function ItemPassPage() {
  const { area } = useParams({ from: "/$area/pass" });
  const { type, known, types } = useArea(area);
  // Those who only manage requests may read what is monitored; changing it is for those who manage
  // the library.
  const manages = useCan()("MANAGE_SETTINGS");
  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const list = useQuery({ ...libraryQuery(type?.id ?? "", { page, search, pageSize: pageRows }), enabled: type !== undefined && type.itemKinds.length > 0 });
  useLastPage(list, pageRows, setPage);
  const unable = known && (!type || type.itemKinds.length === 0);
  usePageTitle(unable ? t("Not found") : t("{value} pass", { value: type?.itemKinds[0]?.label ?? "" }), type?.plural);
  if (unable) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  return (
    <>
      <PageHeader title={t("{value} pass", { value: type.itemKinds[0]?.label ?? "" })} description={t("What is monitored of many {titlePlural} at once", { titlePlural: type.titlePlural.toLowerCase() })} />
      <SearchBox
        label={t("Search {plural}", { plural: type.plural.toLowerCase() })}
        value={search}
        onSearch={(q) => {
          setSearch(q);
          setPage(1);
        }}
        className="mb-4 sm:max-w-sm"
      />
      <QueryView query={list} loading={t("Loading {plural}", { plural: type.plural.toLowerCase() })} failure={t("{plural} could not be loaded.", { plural: type.plural })}>
        {(result) =>
          result.records.length === 0 ? (
            <EmptyState icon={type.icon} title={t("No {titlePlural} here", { titlePlural: type.titlePlural.toLowerCase() })}>
              {t("{titlePlural} that are added to the library are listed here.", { titlePlural: type.titlePlural })}
            </EmptyState>
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {result.records.map((title) => (
                  <Row key={title.id} type={type} title={title} manages={manages} />
                ))}
              </ul>
              <Pagination page={result.page} pageSize={result.pageSize} total={result.total} onPage={setPage} />
            </>
          )
        }
      </QueryView>
    </>
  );
}
