import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { TitleStats } from "@/lib/api-types";
import { formatBytes, formatRelative } from "@/lib/format";
import { statsQuery } from "@/lib/library";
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
import { MovieEditor } from "./movies/MovieEditor";
import { NotFound } from "./NotFound";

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
        <PageHeader title="Library" />
      </div>
      <QueryView query={types} loading="Loading the library" failure="The media types could not be loaded, so this part of the library cannot be shown.">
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
    { id: "year", header: "Year", cell: (title) => title.year ?? "" },
    {
      id: "versions",
      header: "Versions",
      cell: (title) => (
        <span className="flex flex-wrap justify-end gap-1 md:justify-start">
          {title.versions.map((version) => (
            <Badge key={version.id} tone={version.monitored ? "accent" : "neutral"}>
              {version.name}
              <span className="sr-only">{version.monitored ? ", monitored" : ", not monitored"}</span>
            </Badge>
          ))}
        </span>
      ),
    },
    {
      id: "files",
      header: "On disk",
      wideOnly: true,
      cell: (title) => {
        const stat = stats.get(title.id);
        return stat && stat.fileCount > 0 ? `${stat.fileCount} ${stat.fileCount === 1 ? "file" : "files"} · ${formatBytes(stat.sizeOnDisk)}` : <Badge tone="warn">Missing</Badge>;
      },
    },
    { id: "added", header: "Added", wideOnly: true, cell: (title) => formatRelative(title.addedAt) },
  ];
}

/** The library of one media type. What it is called and how it reads comes from the type's own description. */
export function LibraryPage() {
  const { area } = useParams({ from: "/$area" });
  const view = useSearch({ from: "/$area" });
  const navigate = useNavigate({ from: "/$area" });
  const { type, known, types } = useArea(area);

  const metadata = useQuery(metadataMediaTypesQuery());
  const hasMetadata = type !== undefined && (metadata.data ?? []).some((candidate) => candidate.id === type.id);
  const list = useQuery({ ...libraryQuery(type?.id ?? "", { page: view.page, search: view.q }), enabled: type !== undefined });
  const stats = useQuery({ ...statsQuery(type?.id ?? ""), enabled: type !== undefined });
  const byTitle = new Map((stats.data ?? []).map((stat) => [stat.titleId, stat]));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [editing, setEditing] = useState(false);
  usePageTitle(known && !type ? "Not found" : type?.plural);
  usePageWithinRange(list, view.page, (page) => void navigate({ search: { page, q: view.q }, replace: true }));

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;

  return (
    <>
      <PageHeader
        title={type.plural}
        description={list.data ? `${list.data.total.toLocaleString()} ${list.data.total === 1 ? type.titleLabel.toLowerCase() : type.titlePlural.toLowerCase()}` : undefined}
        actions={
          <>
            {type.id === "movie" ? (
              <>
                <Link to="/$area/collections" params={{ area: type.area }} className={secondaryLink}>
                  <Icon name="library" className="size-4" />
                  Collections
                </Link>
                <Link to="/$area/import" params={{ area: type.area }} className={secondaryLink}>
                  <Icon name="folder" className="size-4" />
                  Import existing
                </Link>
              </>
            ) : null}
            {hasMetadata ? (
              <Link
                to="/$area/search"
                params={{ area: type.area }}
                search={{ q: view.q, scope: "title" }}
                className="inline-flex min-h-11 items-center gap-2 rounded-lg bg-accent px-4 text-sm font-medium text-on-accent"
              >
                <Icon name="search" className="size-4" />
                Find {type.titlePlural.toLowerCase()}
              </Link>
            ) : null}
          </>
        }
      />
      <SearchBox
        key={view.q}
        label={`Search ${type.plural.toLowerCase()}`}
        value={view.q}
        onSearch={(q) => void navigate({ search: { page: 1, q } })}
        className="mb-4 sm:max-w-sm"
      />
      <QueryView query={list} loading={`Loading ${type.plural.toLowerCase()}`} failure={`${type.plural} could not be loaded.`}>
        {(page) =>
          page.total > 0 && page.records.length === 0 ? (
            // A page past the end; the last page there is is on its way.
            <Loading label={`Loading ${type.plural.toLowerCase()}`} />
          ) : page.records.length === 0 ? (
            view.q ? (
              <EmptyState icon="search" title={`Nothing matches “${view.q}”`}>
                Check the spelling, or search for less.
              </EmptyState>
            ) : (
              <EmptyState icon={type.icon} title={`No ${type.titlePlural.toLowerCase()} yet`}>
                {type.titlePlural} that are added to the library are listed here.
              </EmptyState>
            )
          ) : (
            <>
              {type.id === "movie" && selected.size > 0 ? (
                <div className="mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface p-3">
                  <span className="text-sm">{selected.size} chosen</span>
                  <Button icon="edit" onClick={() => setEditing(true)}>
                    Edit
                  </Button>
                  <Button variant="quiet" onClick={() => setSelected(new Set())}>
                    Clear
                  </Button>
                </div>
              ) : null}
              <DataList
                label={type.plural}
                columns={columns(type, byTitle)}
                rows={page.records}
                rowKey={(title) => title.id}
                {...(type.id === "movie" ? { selection: { selected, onChange: setSelected, label: (title: Title) => `Choose ${title.name}` } } : {})}
              />
              <Pagination page={page.page} pageSize={PAGE_SIZE} total={page.total} onPage={(next) => void navigate({ search: { page: next, q: view.q } })} />
            </>
          )
        }
      </QueryView>
      {editing ? <MovieEditor type={type} ids={[...selected].map(Number)} onClose={() => setEditing(false)} onDone={() => setSelected(new Set())} /> : null}
    </>
  );
}
