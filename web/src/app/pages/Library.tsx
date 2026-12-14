import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { TitleStats } from "@/lib/api-types";
import { formatBytes, formatRelative } from "@/lib/format";
import { dataImages, dataText, pickDataImage, pictureSrc, statsQuery } from "@/lib/library";
import { metadataMediaTypesQuery } from "@/lib/metadata";
import { libraryQuery, mediaTypesQuery, PAGE_SIZE } from "@/lib/queries";
import { usePageWithinRange } from "@/lib/usePageWithinRange";
import type { MediaTypeDescriptor, Title } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState, Loading } from "@/ui/feedback";
import { Button } from "@/ui/Button";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { Pagination } from "@/ui/Pagination";
import { SearchBox } from "@/ui/SearchBox";
import { SelectField } from "@/ui/form";
import { Artwork } from "./MetadataSearch";
import { NotFound } from "./NotFound";
import { TitleEditor } from "./title/TitleEditor";
import { locale, t } from "@/lib/i18n";

const secondaryLink = "inline-flex min-h-11 items-center gap-2 rounded-lg border border-line px-4 text-sm font-medium";

/**
 * The media type whose area of the interface this is; undefined while the media types are
 * not known, and when they are known and none has this area. `known` tells the two apart.
 */
export function useArea(area: string): { type: MediaTypeDescriptor | undefined; known: boolean; types: UseQueryResult<MediaTypeDescriptor[]> } {
  const types = useQuery(mediaTypesQuery());
  return { type: types.data?.find((candidate) => candidate.area === area), known: types.data !== undefined, types };
}

/** What a page of an area shows for as long as it is not known which media type the area is: that it is loading, or that it failed. */
export function AreaUnknown({ types }: { types: UseQueryResult<MediaTypeDescriptor[]> }) {
  return (
    <>
      {/* The page still has its heading, for those who find their way by headings; it names
          no more than the library, because which part of it this is is not known yet. */}
      <div data-unknown="">
        <PageHeader title={t("Library")} />
      </div>
      <QueryView query={types} loading={t("Loading the library")} failure={t("The media types could not be loaded, so this part of the library cannot be shown.")}>
        {() => null}
      </QueryView>
    </>
  );
}

function columns(type: MediaTypeDescriptor, stats: Map<number, TitleStats>): Column<Title>[] {
  return [
    {
      id: "name",
      header: type.titleLabel,
      primary: true,
      cell: (title) => (
        <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(title.id) }} className="text-accent underline-offset-4 hover:underline">
          {title.name}
        </Link>
      ),
    },
    { id: "year", header: t("Year"), cell: (title) => title.year ?? "" },
    ...type.titleFields
      .filter((field) => field.inList)
      .map(
        (field): Column<Title> => ({
          id: `data.${field.key}`,
          header: field.label,
          wideOnly: true,
          cell: (title) => {
            const value = dataText(title, field.key);
            return field.choices.find((choice) => choice.value === value)?.label ?? value ?? "";
          },
        }),
      ),
    {
      id: "versions",
      header: t("Versions"),
      cell: (title) => (
        <span className="flex flex-wrap justify-end gap-1 md:justify-start">
          {title.versions.map((version) => (
            <Badge key={version.id} tone={version.monitored ? "accent" : "neutral"}>
              {version.name}
              <span className="sr-only">{version.monitored ? t(", monitored") : t(", not monitored")}</span>
            </Badge>
          ))}
        </span>
      ),
    },
    {
      id: "files",
      header: t("On disk"),
      wideOnly: true,
      cell: (title) => {
        const stat = stats.get(title.id);
        return stat && stat.fileCount > 0 ? `${stat.fileCount} ${stat.fileCount === 1 ? "file" : "files"} · ${formatBytes(stat.sizeOnDisk)}` : <Badge tone="warn">{t("Missing")}</Badge>;
      },
    },
    { id: "added", header: t("Added"), wideOnly: true, cell: (title) => formatRelative(title.addedAt) },
  ];
}

type Layout = "table" | "posters" | "overview";

/** How a person last looked at the library of a media type: kept in the browser, per area. */
interface LibraryLook {
  layout: Layout;
  sortBy: string;
  descending: boolean;
  monitored: "" | "true" | "false";
  filter: string;
}

function useLook(area: string, firstSortKey: string): [LibraryLook, (change: Partial<LibraryLook>) => void] {
  const key = `mediarr.library.${area}`;
  const initial = (): LibraryLook => {
    const fallback: LibraryLook = { layout: "table", sortBy: firstSortKey, descending: false, monitored: "", filter: "" };
    try {
      const stored = JSON.parse(window.localStorage.getItem(key) ?? "null") as Partial<LibraryLook> | null;
      return stored && typeof stored === "object" ? { ...fallback, ...stored } : fallback;
    } catch {
      return fallback;
    }
  };
  const [look, setLook] = useState<LibraryLook>(initial);
  useEffect(() => {
    try {
      window.localStorage.setItem(key, JSON.stringify(look));
    } catch {
      // A browser that keeps nothing still shows the library; it just forgets the choice.
    }
  }, [key, look]);
  return [look, (change) => setLook((current) => ({ ...current, ...change }))];
}

/** The titles as posters, or as posters beside what they are about. */
function Gallery({ type, titles, stats, overview }: { type: MediaTypeDescriptor; titles: Title[]; stats: Map<number, TitleStats>; overview: boolean }) {
  return (
    <ul className={overview ? "flex flex-col gap-3" : "grid grid-cols-2 gap-4 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6"}>
      {titles.map((title) => {
        const poster = pickDataImage(dataImages(title), "poster", "cover", "thumb");
        const stat = stats.get(title.id);
        const monitored = title.versions.some((version) => version.monitored);
        const status = dataText(title, "status");
        return (
          <li key={title.id} className={overview ? "flex gap-4 rounded-xl border border-line bg-surface p-3" : ""}>
            <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(title.id) }} className={overview ? "shrink-0" : "block"}>
              <Artwork
                src={poster ? pictureSrc(poster.url, overview ? 250 : 360) : undefined}
                alt={overview ? "" : title.name}
                icon={type.icon}
                className={`aspect-[2/3] ${overview ? "w-24" : "w-full"} ${monitored ? "" : "opacity-60"}`}
              />
            </Link>
            <div className={overview ? "min-w-0 flex-1" : "mt-2"}>
              <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(title.id) }} className="font-medium underline-offset-4 hover:underline">
                {title.name}
              </Link>
              <p className="text-sm text-ink-muted">
                {[title.year, status, stat && stat.fileCount > 0 ? formatBytes(stat.sizeOnDisk) : undefined].filter((part) => part !== undefined && part !== null && part !== "").join(" · ")}
              </p>
              {overview && title.overview ? <p className="mt-2 line-clamp-3 text-sm leading-relaxed">{title.overview}</p> : null}
              {!monitored ? <Badge tone="neutral">{t("Not monitored")}</Badge> : null}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

/** The library of one media type. What it is called and how it reads comes from the type's own description. */
export function LibraryPage() {
  const { area } = useParams({ from: "/$area" });
  const view = useSearch({ from: "/$area" });
  const navigate = useNavigate({ from: "/$area" });
  const { type, known, types } = useArea(area);

  const metadata = useQuery(metadataMediaTypesQuery());
  const hasMetadata = type !== undefined && (metadata.data ?? []).some((candidate) => candidate.id === type.id);
  const [look, setLook] = useLook(area, type?.sortKeys[0]?.id ?? "name");
  const sortBy = type?.sortKeys.some((key) => key.id === look.sortBy) ? look.sortBy : (type?.sortKeys[0]?.id ?? "name");
  const filterable = (type?.titleFields ?? []).filter((field) => field.sortable && field.choices.length > 0);
  const filter = filterable.some((field) => look.filter.startsWith(`${field.key}:`)) ? look.filter : "";
  const list = useQuery({
    ...libraryQuery(type?.id ?? "", { page: view.page, search: view.q, sortBy, descending: look.descending, monitored: look.monitored, filter }),
    enabled: type !== undefined,
  });
  const choose = (change: Partial<LibraryLook>) => {
    setLook(change);
    if (view.page !== 1) void navigate({ search: { page: 1, q: view.q } });
  };
  const stats = useQuery({ ...statsQuery(type?.id ?? ""), enabled: type !== undefined });
  const byTitle = new Map((stats.data ?? []).map((stat) => [stat.titleId, stat]));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [editing, setEditing] = useState(false);
  usePageTitle(known && !type ? t("Not found") : type?.plural);
  usePageWithinRange(list, view.page, (page) => void navigate({ search: { page, q: view.q }, replace: true }));

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;

  return (
    <>
      <PageHeader
        title={type.plural}
        description={list.data ? `${list.data.total.toLocaleString(locale())} ${list.data.total === 1 ? type.titleLabel.toLowerCase() : type.titlePlural.toLowerCase()}` : undefined}
        actions={
          <>
            {type.id === "movie" ? (
              <Link to="/$area/collections" params={{ area: type.area }} className={secondaryLink}>
                <Icon name="library" className="size-4" />
                {t("Collections")}
              </Link>
            ) : null}
            {type.itemKinds.length > 0 ? (
              <Link to="/$area/pass" params={{ area: type.area }} className={secondaryLink}>
                <Icon name="check" className="size-4" />
                {t("{label} pass", { label: type.itemKinds[0]?.label })}
              </Link>
            ) : null}
            {type.api !== "" ? (
              <Link to="/$area/import" params={{ area: type.area }} className={secondaryLink}>
                <Icon name="folder" className="size-4" />
                {t("Import existing")}
              </Link>
            ) : null}
            {hasMetadata ? (
              <Link
                to="/$area/search"
                params={{ area: type.area }}
                search={{ q: view.q, scope: "title" }}
                className="inline-flex min-h-11 items-center gap-2 rounded-lg bg-accent px-4 text-sm font-medium text-on-accent"
              >
                <Icon name="search" className="size-4" />
                {t("Find {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })}
              </Link>
            ) : null}
          </>
        }
      />
      <div className="mb-4 flex flex-wrap items-end gap-3">
        <SearchBox
          key={view.q}
          label={t("Search {plural}", { plural: type.plural.toLowerCase() })}
          value={view.q}
          onSearch={(q) => void navigate({ search: { page: 1, q } })}
          className="w-full sm:max-w-sm"
        />
        <div className="w-40">
          <SelectField label={t("Show as")} value={look.layout} onChange={(event) => setLook({ layout: event.target.value as Layout })}>
            <option value="table">{t("Table")}</option>
            <option value="posters">{t("Posters")}</option>
            <option value="overview">{t("Overview")}</option>
          </SelectField>
        </div>
        <div className="w-44">
          <SelectField label={t("Sort by")} value={sortBy} onChange={(event) => choose({ sortBy: event.target.value })}>
            {type.sortKeys.map((key) => (
              <option key={key.id} value={key.id}>
                {key.label}
              </option>
            ))}
          </SelectField>
        </div>
        <div className="w-36">
          <SelectField label={t("Order")} value={look.descending ? "desc" : "asc"} onChange={(event) => choose({ descending: event.target.value === "desc" })}>
            <option value="asc">{t("Ascending")}</option>
            <option value="desc">{t("Descending")}</option>
          </SelectField>
        </div>
        <div className="w-40">
          <SelectField label={t("Monitored")} value={look.monitored} onChange={(event) => choose({ monitored: event.target.value as LibraryLook["monitored"] })}>
            <option value="">{t("All")}</option>
            <option value="true">{t("Monitored")}</option>
            <option value="false">{t("Not monitored")}</option>
          </SelectField>
        </div>
        {filterable.map((field) => (
          <div key={field.key} className="w-40">
            <SelectField
              label={field.label}
              value={filter.startsWith(`${field.key}:`) ? filter.slice(field.key.length + 1) : ""}
              onChange={(event) => choose({ filter: event.target.value ? `${field.key}:${event.target.value}` : "" })}
            >
              <option value="">{t("All")}</option>
              {field.choices.map((choice) => (
                <option key={choice.value} value={choice.value}>
                  {choice.label}
                </option>
              ))}
            </SelectField>
          </div>
        ))}
      </div>
      <QueryView query={list} loading={t("Loading {plural}", { plural: type.plural.toLowerCase() })} failure={t("{plural} could not be loaded.", { plural: type.plural })}>
        {(page) =>
          page.total > 0 && page.records.length === 0 ? (
            // A page past the end; the last page there is is on its way.
            <Loading label={t("Loading {plural}", { plural: type.plural.toLowerCase() })} />
          ) : page.records.length === 0 ? (
            view.q ? (
              <EmptyState icon="search" title={t("Nothing matches “{q}”", { q: view.q })}>
                {t("Check the spelling, or search for less.")}
              </EmptyState>
            ) : (
              <EmptyState icon={type.icon} title={t("No {titlePlural} yet", { titlePlural: type.titlePlural.toLowerCase() })}>
                {t("{titlePlural} that are added to the library are listed here.", { titlePlural: type.titlePlural })}
              </EmptyState>
            )
          ) : (
            <>
              {type.api !== "" && selected.size > 0 ? (
                <div className="mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-3">
                  <span className="text-sm">{t("{size} chosen", { size: selected.size })}</span>
                  <Button icon="edit" onClick={() => setEditing(true)}>
                    {t("Edit")}
                  </Button>
                  <Button variant="quiet" onClick={() => setSelected(new Set())}>
                    {t("Clear")}
                  </Button>
                </div>
              ) : null}
              {look.layout === "table" ? (
                <DataList
                  label={type.plural}
                  columns={columns(type, byTitle)}
                  rows={page.records}
                  rowKey={(title) => title.id}
                  {...(type.api !== "" ? { selection: { selected, onChange: setSelected, label: (title: Title) => t("Choose {name}", { name: title.name }) } } : {})}
                />
              ) : (
                <Gallery type={type} titles={page.records} stats={byTitle} overview={look.layout === "overview"} />
              )}
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { page: next, q: view.q } })} />
            </>
          )
        }
      </QueryView>
      {editing ? <TitleEditor type={type} ids={[...selected].map(Number)} onClose={() => setEditing(false)} onDone={() => setSelected(new Set())} /> : null}
    </>
  );
}
