import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { moduleOf } from "@/app/media/registry";
import { apiGet } from "@/lib/api";
import type { MediaSources, TitleStats } from "@/lib/api-types";
import { useCan } from "@/lib/auth";
import { formatBytes, formatRelative } from "@/lib/format";
import { formatNumber, t, tn } from "@/lib/i18n";
import { dataImages, dataText, pickDataImage, pictureSrc, statsQuery } from "@/lib/library";
import { metadataMediaTypesQuery, metadataSearchQuery } from "@/lib/metadata";
import { usePagedRows } from "@/lib/paged";
import { libraryQuery, mediaTypesQuery, withQuery } from "@/lib/queries";
import type { MediaTypeDescriptor, Page, Title } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { ArtworkRow } from "@/ui/ArtworkRow";
import { Button, buttonClass } from "@/ui/Button";
import type { Column } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { useArrowKeys } from "@/ui/keys";
import { PageHeader } from "@/ui/PageHeader";
import { SearchBox } from "@/ui/SearchBox";
import { VirtualDataList } from "@/ui/VirtualDataList";
import { useWidth, useWindowVirtual } from "@/ui/virtual";
import { Artwork } from "../components/Artwork";
import { HitCard } from "./MetadataSearch";
import { NotFound } from "./NotFound";
import { fieldValueName, statusName } from "./title/status";
import { TitleEditor } from "./title/TitleEditor";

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

function titleLink(type: MediaTypeDescriptor, title: Title) {
  return { to: "/$area/$titleId" as const, params: { area: type.area, titleId: String(title.id) } };
}

/** The statistics by title; only titles that have files are among them. Undefined until they are here. */
type Stats = Map<number, TitleStats> | undefined;

/** Whether a title has no file at all. Not said before the statistics are here. */
function isMissing(stats: Stats, titleId: number): boolean {
  return stats !== undefined && (stats.get(titleId)?.fileCount ?? 0) === 0;
}

function columns(type: MediaTypeDescriptor, stats: Stats): Column<Title>[] {
  return [
    {
      id: "name",
      header: type.titleLabel,
      primary: true,
      cell: (title) => (
        <Link {...titleLink(type, title)} className="text-accent underline-offset-4 hover:underline">
          {title.name}
        </Link>
      ),
    },
    { id: "year", header: t("Year"), width: "5rem", cell: (title) => title.year ?? "" },
    ...type.titleFields
      .filter((field) => field.inList)
      .map(
        (field): Column<Title> => ({
          id: `data.${field.key}`,
          header: field.label,
          wideOnly: true,
          cell: (title) => fieldValueName(field, dataText(title, field.key)) ?? "",
        }),
      ),
    {
      id: "versions",
      header: t("Versions"),
      width: "11rem",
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
      width: "10rem",
      cell: (title) => {
        const stat = stats?.get(title.id);
        if (stat && stat.fileCount > 0) return tn("{count} file · {size}", "{count} files · {size}", stat.fileCount, { size: formatBytes(stat.sizeOnDisk) });
        return isMissing(stats, title.id) ? <Badge tone="warn">{t("Missing")}</Badge> : "";
      },
    },
    { id: "added", header: t("Added"), wideOnly: true, width: "8rem", cell: (title) => formatRelative(title.addedAt) },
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
    const fallback: LibraryLook = { layout: "posters", sortBy: firstSortKey, descending: false, monitored: "", filter: "" };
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

/** A title's poster with its name under it; dimmed when nothing of it is monitored. */
function PosterCard({ type, title, missing }: { type: MediaTypeDescriptor; title: Title; missing: boolean }) {
  const poster = pickDataImage(dataImages(title), "poster", "cover", "thumb");
  const monitored = title.versions.some((version) => version.monitored);
  const square = moduleOf(type).artwork === "square";
  return (
    <Link {...titleLink(type, title)} className="group block rounded-lg focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent">
      <div className="relative">
        <Artwork
          src={poster ? pictureSrc(poster.url, 360) : undefined}
          alt=""
          icon={type.icon}
          className={`${square ? "aspect-square" : "aspect-[2/3]"} shadow-md transition-transform duration-200 group-hover:scale-[1.03] motion-reduce:transition-none motion-reduce:group-hover:scale-100 ${monitored ? "" : "opacity-60"}`}
        />
        {missing ? <span className="absolute inset-x-0 bottom-0 h-1 rounded-b-lg bg-warn" aria-hidden="true" /> : null}
      </div>
      <p className="mt-2 line-clamp-2 text-sm font-medium group-hover:underline">{title.name}</p>
      <p className="truncate text-xs text-ink-muted">
        {[title.year, !monitored ? t("Not monitored") : undefined, missing ? t("Missing") : undefined].filter((part) => part !== undefined && part !== null).join(" · ")}
      </p>
    </Link>
  );
}

/** One title with its poster and what it is about, for reading through a library. */
function OverviewCard({ type, title, stats }: { type: MediaTypeDescriptor; title: Title; stats: Stats }) {
  const poster = pickDataImage(dataImages(title), "poster", "cover", "thumb");
  const monitored = title.versions.some((version) => version.monitored);
  const square = moduleOf(type).artwork === "square";
  const status = statusName(dataText(title, "status"));
  const stat = stats?.get(title.id);
  const onDisk = stat && stat.fileCount > 0 ? formatBytes(stat.sizeOnDisk) : isMissing(stats, title.id) ? t("Missing") : undefined;
  return (
    <div className="flex gap-4 rounded-xl border border-line bg-surface p-3">
      <Link {...titleLink(type, title)} className="shrink-0" tabIndex={-1} aria-hidden="true">
        <Artwork src={poster ? pictureSrc(poster.url, 250) : undefined} alt="" icon={type.icon} className={`${square ? "aspect-square" : "aspect-[2/3]"} w-20 sm:w-24`} />
      </Link>
      <div className="min-w-0 flex-1">
        <Link {...titleLink(type, title)} className="font-medium underline-offset-4 hover:underline">
          {title.name}
        </Link>
        <p className="text-sm text-ink-muted">
          {[title.year, status, onDisk].filter((part) => part !== undefined && part !== null && part !== "").join(" · ")}
        </p>
        {title.overview ? <p className="mt-2 line-clamp-3 text-sm leading-relaxed">{title.overview}</p> : null}
        {!monitored ? <Badge tone="neutral">{t("Not monitored")}</Badge> : null}
      </div>
    </div>
  );
}

interface ListProps {
  type: MediaTypeDescriptor;
  count: number;
  rowAt: (index: number) => Title | undefined;
  stats: Stats;
  onRange: (range: [number, number]) => void;
  resetKey: string;
}

/** Posters of any number of titles, drawn a row of the grid at a time. */
function PosterGrid({ type, count, rowAt, stats, onRange, resetKey }: ListProps) {
  const [measureWidth, width] = useWidth();
  const square = moduleOf(type).artwork === "square";
  const gap = 16;
  const minimum = width < 480 ? 140 : 160;
  const lanes = Math.max(2, Math.floor((width + gap) / (minimum + gap)));
  const cardWidth = width > 0 ? (width - gap * (lanes - 1)) / lanes : minimum;
  const rows = Math.ceil(count / lanes);
  const { attach, items, before, after, measure, range } = useWindowVirtual({ count: rows, estimate: Math.round(cardWidth * (square ? 1 : 1.5) + 64 + gap), overscan: 3, resetKey: `${resetKey}|${lanes}` });
  const [start, end] = range;
  useEffect(() => {
    onRange([start * lanes, Math.min(count, end * lanes)]);
  }, [onRange, start, end, lanes, count]);
  return (
    <div ref={measureWidth}>
      <div ref={attach} role="list" aria-label={type.plural} style={{ paddingTop: before, paddingBottom: after }}>
        {items.map(({ index }) => (
          // A row of the grid; each title in it is an item of the list.
          <div key={index} data-index={index} ref={measure} className="grid" style={{ gridTemplateColumns: `repeat(${lanes}, minmax(0, 1fr))`, gap, paddingBottom: gap }}>
            {Array.from({ length: lanes }, (_, lane) => index * lanes + lane)
              .filter((at) => at < count)
              .map((at) => {
                const title = rowAt(at);
                return (
                  <div key={title?.id ?? `p${at}`} role="listitem" aria-setsize={count} aria-posinset={at + 1}>
                    {title ? (
                      <PosterCard type={type} title={title} missing={isMissing(stats, title.id)} />
                    ) : (
                      <div className={`${square ? "aspect-square" : "aspect-[2/3]"} animate-pulse rounded-lg bg-surface-raised motion-reduce:animate-none`}>
                        <span className="sr-only">{t("Loading")}</span>
                      </div>
                    )}
                  </div>
                );
              })}
          </div>
        ))}
      </div>
    </div>
  );
}

/** Overview cards of any number of titles. */
function OverviewList({ type, count, rowAt, stats, onRange, resetKey }: ListProps) {
  const { attach, items, before, after, measure, range } = useWindowVirtual({ count, estimate: 170, overscan: 4, resetKey });
  const [start, end] = range;
  useEffect(() => {
    onRange([start, end]);
  }, [onRange, start, end]);
  return (
    <ul ref={attach} aria-label={type.plural} style={{ paddingTop: before, paddingBottom: after }}>
      {items.map(({ index }) => {
        const title = rowAt(index);
        return (
          <li key={title?.id ?? `p${index}`} data-index={index} ref={measure} aria-setsize={count} aria-posinset={index + 1} className="pb-3">
            {title ? (
              <OverviewCard type={type} title={title} stats={stats} />
            ) : (
              <div className="h-36 animate-pulse rounded-xl bg-surface-raised motion-reduce:animate-none">
                <span className="sr-only">{t("Loading")}</span>
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

/** The top of an area: the backdrop of something recently added, the area's name, its own search and what can be done. */
function AreaHero({
  type,
  featured,
  total,
  q,
  onSearch,
  hasMetadata,
  manages,
}: {
  type: MediaTypeDescriptor;
  featured: Title | undefined;
  total: number | undefined;
  q: string;
  onSearch: (q: string) => void;
  hasMetadata: boolean;
  /** Whether the person may change the library: what can be done is offered to nobody else. */
  manages: boolean;
}) {
  const backdrop = featured ? pickDataImage(dataImages(featured), "fanart", "banner") : undefined;
  const pages = moduleOf(type).pages;
  return (
    <header className="relative -mx-4 -mt-6 mb-8 overflow-hidden sm:-mx-6 lg:mt-0 lg:rounded-2xl">
      {backdrop ? (
        <>
          <img src={pictureSrc(backdrop.url)} alt="" className="absolute inset-0 size-full object-cover object-top" />
          <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/80 to-canvas/30" />
          <div className="absolute inset-0 bg-linear-to-r from-canvas/90 to-transparent rtl:bg-linear-to-l" />
        </>
      ) : (
        <div className="absolute inset-0 bg-linear-to-br from-accent/25 via-surface to-canvas" />
      )}
      <div className="relative flex flex-col gap-4 px-4 pt-16 pb-6 sm:px-6 sm:pt-28 sm:pb-8">
        <div className="flex items-center gap-3 text-accent">
          <Icon name={type.icon} className="size-6 shrink-0" />
          {featured && backdrop ? (
            <p className="text-xs font-semibold tracking-[0.2em] uppercase">
              {t("Recently added")}: <span className="tracking-normal normal-case">{featured.name}</span>
            </p>
          ) : null}
        </div>
        <div>
          <h1 className="text-4xl font-bold tracking-tight sm:text-5xl">{type.plural}</h1>
          <p className="mt-1 min-h-6 text-ink-muted">{total === undefined ? null : t("{count} in the library", { count: total })}</p>
        </div>
        <SearchBox
          key={q}
          label={hasMetadata ? t("Search your {plural} and the providers", { plural: type.plural.toLowerCase() }) : t("Search {plural}", { plural: type.plural.toLowerCase() })}
          value={q}
          onSearch={onSearch}
          className="w-full max-w-xl"
          shortcut
          large
        />
        {manages ? (
          <div className="flex flex-wrap gap-2">
            {hasMetadata ? (
              <Link to="/$area/search" params={{ area: type.area }} search={{ q, scope: "title" }} className={buttonClass("primary")}>
                <Icon name="plus" className="size-4" />
                {t("Add {titleLabel}", { titleLabel: type.titleLabel.toLowerCase() })}
              </Link>
            ) : null}
            {pages.map((page) => (
              <Link key={page.to} to={page.to} params={{ area: type.area }} className={buttonClass("secondary")}>
                <Icon name={page.icon} className="size-4" />
                {page.label()}
              </Link>
            ))}
            {type.itemKinds.length > 0 ? (
              <Link to="/$area/pass" params={{ area: type.area }} className={buttonClass("secondary")}>
                <Icon name="check" className="size-4" />
                {t("{label} pass", { label: type.itemKinds[0]?.label })}
              </Link>
            ) : null}
            {type.api !== "" ? (
              <Link to="/$area/import" params={{ area: type.area }} className={buttonClass("secondary")}>
                <Icon name="folder" className="size-4" />
                {t("Import existing")}
              </Link>
            ) : null}
          </div>
        ) : null}
      </div>
    </header>
  );
}

/** The titles added last, as a row of posters. */
function RecentlyAdded({ type, recent }: { type: MediaTypeDescriptor; recent: Title[] }) {
  if (recent.length < 4) return null;
  const square = moduleOf(type).artwork === "square";
  return (
    <ArtworkRow title={t("Recently added")}>
      {recent.map((title) => (
        <li key={title.id} className={square ? "w-36 shrink-0 sm:w-44" : "w-32 shrink-0 sm:w-40"}>
          <PosterCard type={type} title={title} missing={false} />
        </li>
      ))}
    </ArtworkRow>
  );
}

/** What the providers know by the words searched for, beside what the library has. */
function ProviderMatches({ type, sources, term }: { type: MediaTypeDescriptor; sources: MediaSources; term: string }) {
  const hits = useQuery(metadataSearchQuery(sources.id, { term, scope: "title" }));
  const square = moduleOf(type).artwork === "square";
  const results = hits.data?.results.slice(0, 20) ?? [];
  const item = square ? "flex w-36 shrink-0 flex-col sm:w-44" : "flex w-32 shrink-0 flex-col sm:w-40";
  return (
    <ArtworkRow
      title={t("From the providers")}
      action={
        <Link
          to="/$area/search"
          params={{ area: type.area }}
          search={{ q: term, scope: "title" }}
          className="inline-flex min-h-11 items-center px-2 text-sm font-medium text-accent underline-offset-4 hover:underline"
        >
          {t("See all")}
        </Link>
      }
    >
      {hits.isPending ? (
        <li className="text-sm text-ink-muted" role="status">
          {t("Asking the providers about “{term}”", { term })}
        </li>
      ) : hits.isError ? (
        <li className="text-sm text-ink-muted">{t("The providers could not be searched.")}</li>
      ) : results.length === 0 ? (
        <li className="text-sm text-ink-muted">{t("Nothing found for “{term}”", { term })}</li>
      ) : (
        results.map((hit, index) => <HitCard key={`${hit.source}-${Object.values(hit.ids).join("-")}-${index}`} hit={hit} type={type} album={false} className={item} />)
      )}
    </ArtworkRow>
  );
}

const LAYOUTS: [Layout, () => string, string][] = [
  ["posters", () => t("Posters"), "library"],
  ["overview", () => t("Overview"), "logs"],
  ["table", () => t("Table"), "tasks"],
];

/** The library of one media type. What it is called and how it reads comes from the type's own description. */
export function LibraryPage() {
  const { area } = useParams({ from: "/$area" });
  // The router keeps one page for every area. Keyed by the area, so that the layout, the sort,
  // the filters and the ticked titles of one library do not stay on in the next.
  return <AreaLibrary key={area} area={area} />;
}

function AreaLibrary({ area }: { area: string }) {
  const view = useSearch({ from: "/$area" });
  const navigate = useNavigate({ from: "/$area" });
  const { type, known, types } = useArea(area);
  // Those who only manage requests may read what is in the library; its figures and every
  // change are for those who manage it.
  const manages = useCan()("MANAGE_SETTINGS");

  // What the providers know is shown here for adding it to the library; everyone else finds in
  // Discover what they may ask for.
  const metadata = useQuery({ ...metadataMediaTypesQuery(), enabled: manages });
  const sources = type === undefined || !manages ? undefined : (metadata.data ?? []).find((candidate) => candidate.id === type.id);
  const [look, setLook] = useLook(area, type?.sortKeys[0]?.id ?? "name");
  const sortBy = type?.sortKeys.some((key) => key.id === look.sortBy) ? look.sortBy : (type?.sortKeys[0]?.id ?? "name");
  const filterable = (type?.titleFields ?? []).filter((field) => field.sortable && field.choices.length > 0);
  const filter = filterable.some((field) => look.filter.startsWith(`${field.key}:`)) ? look.filter : "";
  const listView = { search: view.q, sortBy, descending: look.descending, monitored: look.monitored, filter };
  const mediaType = type?.id ?? "";
  const rows = usePagedRows<Title>({
    key: ["title", "list", mediaType, listView],
    fetch: (page, pageSize, signal) =>
      apiGet<Page<Title>>(
        withQuery(`/library/${encodeURIComponent(mediaType)}`, {
          page,
          pageSize,
          search: listView.search,
          sortBy: listView.sortBy,
          descending: listView.descending ? "true" : undefined,
          monitored: listView.monitored,
          filter: listView.filter,
        }),
        signal,
      ),
    enabled: type !== undefined,
  });
  const addedKey = type?.sortKeys.some((key) => key.id === "added") ? "added" : undefined;
  const recent = useQuery({ ...libraryQuery(mediaType, { page: 1, search: "", sortBy: addedKey ?? "", descending: true, pageSize: 20 }), enabled: type !== undefined && addedKey !== undefined });
  const featured = (recent.data?.records ?? []).find((title) => pickDataImage(dataImages(title), "fanart", "banner") !== undefined);
  const stats = useQuery({ ...statsQuery(mediaType), enabled: type !== undefined && manages });
  const byTitle: Stats = stats.data && new Map(stats.data.map((stat) => [stat.titleId, stat]));
  // Ticked titles are dropped when a search or a filter changes which titles are shown, so that
  // nothing off the screen is edited or removed with those on it.
  const shown = JSON.stringify([view.q, look.monitored, filter]);
  const [ticked, setTicked] = useState(() => ({ shown, titles: new Set<string | number>() }));
  if (ticked.shown !== shown) setTicked({ shown, titles: new Set() });
  const selected = ticked.titles;
  const setSelected = (titles: Set<string | number>) => setTicked({ shown, titles });
  const [editing, setEditing] = useState(false);
  const layoutArrows = useArrowKeys("horizontal");
  usePageTitle(known && !type ? t("Not found") : type?.plural);

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;

  const resetKey = JSON.stringify(listView);
  const total = rows.total;
  const narrowed = look.monitored !== "" || filter !== "";
  const selectable = type.api !== "" && manages;

  return (
    <>
      <AreaHero
        type={type}
        featured={view.q === "" ? featured : undefined}
        total={view.q === "" && !narrowed ? total : undefined}
        q={view.q}
        onSearch={(q) => void navigate({ search: { q } })}
        hasMetadata={sources !== undefined}
        manages={manages}
      />
      {view.q === "" ? <RecentlyAdded type={type} recent={recent.data?.records ?? []} /> : sources ? <ProviderMatches type={type} sources={sources} term={view.q} /> : null}

      <section aria-labelledby="library-all">
        <div className="mb-4 flex flex-wrap items-end justify-between gap-3">
          <h2 id="library-all" className="text-xl font-semibold tracking-tight">
            {view.q ? t("In your library: “{q}”", { q: view.q }) : t("All {plural}", { plural: type.plural.toLowerCase() })}
            {total !== undefined ? <span className="ms-2 text-base font-normal text-ink-muted">{formatNumber(total)}</span> : null}
          </h2>
          <div className="flex flex-wrap items-end gap-3">
            <div ref={layoutArrows} role="group" aria-label={t("Show as")} className="flex gap-1 rounded-lg border border-line p-1">
              {LAYOUTS.map(([value, name, icon]) => (
                <button
                  key={value}
                  type="button"
                  aria-pressed={look.layout === value}
                  title={name()}
                  onClick={() => setLook({ layout: value })}
                  className="inline-flex min-h-9 min-w-9 items-center justify-center gap-2 rounded-md px-2 text-sm aria-pressed:bg-accent aria-pressed:text-on-accent"
                >
                  <Icon name={icon} className="size-4" />
                  <span className="max-sm:sr-only">{name()}</span>
                </button>
              ))}
            </div>
            <div className="w-40">
              <SelectField label={t("Sort by")} value={sortBy} onChange={(event) => setLook({ sortBy: event.target.value })}>
                {type.sortKeys.map((key) => (
                  <option key={key.id} value={key.id}>
                    {key.label}
                  </option>
                ))}
              </SelectField>
            </div>
            <div className="w-36">
              <SelectField label={t("Order")} value={look.descending ? "desc" : "asc"} onChange={(event) => setLook({ descending: event.target.value === "desc" })}>
                <option value="asc">{t("Ascending")}</option>
                <option value="desc">{t("Descending")}</option>
              </SelectField>
            </div>
            <div className="w-40">
              <SelectField label={t("Monitored")} value={look.monitored} onChange={(event) => setLook({ monitored: event.target.value as LibraryLook["monitored"] })}>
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
                  onChange={(event) => setLook({ filter: event.target.value ? `${field.key}:${event.target.value}` : "" })}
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
        </div>
        <QueryView query={rows.first} loading={t("Loading {plural}", { plural: type.plural.toLowerCase() })} failure={t("{plural} could not be loaded.", { plural: type.plural })}>
          {() =>
            total === 0 ? (
              narrowed ? (
                <EmptyState
                  icon="search"
                  title={t("Nothing matches the filter")}
                  action={<Button onClick={() => setLook({ monitored: "", filter: "" })}>{t("Show all")}</Button>}
                >
                  {view.q ? t("Nothing that matches “{q}” passes the filter.", { q: view.q }) : t("No {titleLabel} in the library passes the filter.", { titleLabel: type.titleLabel.toLowerCase() })}
                </EmptyState>
              ) : view.q ? (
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
                {selectable && selected.size > 0 ? (
                  <div role="region" aria-label={t("Chosen titles")} className="sticky top-2 z-20 mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface-raised p-3 shadow-lg">
                    <span className="text-sm" aria-live="polite">
                      {t("{size} chosen", { size: selected.size })}
                    </span>
                    <Button icon="edit" onClick={() => setEditing(true)}>
                      {t("Edit")}
                    </Button>
                    <Button variant="quiet" onClick={() => setSelected(new Set())}>
                      {t("Clear")}
                    </Button>
                  </div>
                ) : null}
                {look.layout === "table" ? (
                  <VirtualDataList
                    label={type.plural}
                    columns={columns(type, byTitle)}
                    count={total ?? 0}
                    rowAt={rows.rowAt}
                    onRange={rows.setRange}
                    rowKey={(title) => title.id}
                    resetKey={resetKey}
                    {...(selectable ? { selection: { selected, onChange: setSelected, label: (title: Title) => t("Choose {name}", { name: title.name }) } } : {})}
                  />
                ) : look.layout === "overview" ? (
                  <OverviewList type={type} count={total ?? 0} rowAt={rows.rowAt} stats={byTitle} onRange={rows.setRange} resetKey={resetKey} />
                ) : (
                  <PosterGrid type={type} count={total ?? 0} rowAt={rows.rowAt} stats={byTitle} onRange={rows.setRange} resetKey={resetKey} />
                )}
              </>
            )
          }
        </QueryView>
      </section>
      {editing ? <TitleEditor type={type} ids={[...selected].map(Number)} onClose={() => setEditing(false)} onDone={() => setSelected(new Set())} /> : null}
    </>
  );
}
