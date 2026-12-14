import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { urlBase } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import { categoriesQuery, categoryNames, indexersQuery, PROTOCOL_LABEL, type ReleaseResource, releaseAge, type SearchView, searchQuery } from "@/lib/indexers";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, Banner, EmptyState, ErrorState, Loading } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";

const TYPES: { value: SearchView["type"]; label: string }[] = [
  { value: "search", label: "Anything" },
  { value: "tvsearch", label: "TV" },
  { value: "movie", label: "Movies" },
  { value: "music", label: "Music" },
  { value: "book", label: "Books" },
];

type Sort = "seeders" | "age" | "size" | "title";

function sorted(list: ReleaseResource[], sort: Sort): ReleaseResource[] {
  const copy = [...list];
  switch (sort) {
    case "seeders":
      return copy.sort((a, b) => (b.seeders ?? -1) - (a.seeders ?? -1));
    case "age":
      return copy.sort((a, b) => a.ageHours - b.ageHours);
    case "size":
      return copy.sort((a, b) => (b.size ?? 0) - (a.size ?? 0));
    case "title":
      return copy.sort((a, b) => (a.title ?? "").localeCompare(b.title ?? ""));
  }
}

function Results({ view }: { view: SearchView }) {
  const results = useQuery(searchQuery(view));
  const [sort, setSort] = useState<Sort>("seeders");
  if (results.isPending) return <Loading label="Searching the indexers" />;
  if (results.isError) return <ErrorState title="The search could not be made." error={results.error} onRetry={() => void results.refetch()} />;
  const failures = results.data.indexers.filter((outcome) => outcome.error);
  const columns: Column<ReleaseResource>[] = [
    {
      id: "title",
      header: "Release",
      primary: true,
      cell: (release) =>
        release.infoUrl ? (
          <a href={release.infoUrl} target="_blank" rel="noreferrer noopener" className="text-accent underline-offset-2 hover:underline">
            {release.title}
          </a>
        ) : (
          release.title
        ),
    },
    { id: "indexer", header: "Indexer", cell: (release) => release.indexer },
    { id: "age", header: "Age", cell: (release) => releaseAge(release.ageHours) },
    { id: "size", header: "Size", align: "end", cell: (release) => (release.size ? formatBytes(release.size) : "") },
    {
      id: "peers",
      header: "Peers",
      align: "end",
      cell: (release) => (release.protocol === "torrent" ? `${release.seeders ?? "?"} / ${release.leechers ?? "?"}` : PROTOCOL_LABEL.usenet),
    },
    { id: "categories", header: "Categories", cell: (release) => categoryNames(release), wideOnly: true },
  ];
  return (
    <div className="flex flex-col gap-3">
      {failures.length > 0 ? (
        <Banner tone="warn" title={`${failures.length} ${failures.length === 1 ? "indexer" : "indexers"} could not be searched`}>
          <ul>
            {failures.map((outcome) => (
              <li key={outcome.indexerId}>
                {outcome.indexer}: {outcome.error}
              </li>
            ))}
          </ul>
        </Banner>
      ) : null}
      <div className="flex flex-wrap items-end justify-between gap-3">
        <p className="text-sm text-ink-muted" aria-live="polite">
          {results.data.releases.length.toLocaleString()} {results.data.releases.length === 1 ? "release" : "releases"} from {results.data.indexers.length.toLocaleString()}{" "}
          {results.data.indexers.length === 1 ? "indexer" : "indexers"}
        </p>
        <div className="w-48">
          <SelectField label="Sort by" value={sort} onChange={(event) => setSort(event.target.value as Sort)}>
            <option value="seeders">Seeders</option>
            <option value="age">Newest</option>
            <option value="size">Largest</option>
            <option value="title">Title</option>
          </SelectField>
        </div>
      </div>
      {results.data.releases.length === 0 ? (
        <EmptyState icon="search" title="Nothing found">
          No indexer had a release for this search.
        </EmptyState>
      ) : (
        <DataList
          label="Releases"
          columns={columns}
          rows={sorted(results.data.releases, sort)}
          rowKey={(release) => `${release.indexerId}:${release.guid ?? release.title ?? ""}`}
          actions={(release) =>
            release.proxiedDownloadUrl ? (
              <a
                href={`${urlBase()}/api/v1/${release.proxiedDownloadUrl}`}
                className="inline-flex size-11 items-center justify-center rounded-lg text-ink-muted hover:bg-canvas hover:text-ink"
                aria-label={`Download ${release.title ?? "the release"}`}
                download
              >
                <svg viewBox="0 0 24 24" className="size-5" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                  <path d="M12 4v11M7 11l5 5 5-5M5 20h14" />
                </svg>
              </a>
            ) : (
              <Badge>No link</Badge>
            )
          }
        />
      )}
    </div>
  );
}

export function SearchPage() {
  const indexers = useQuery(indexersQuery());
  const categories = useQuery(categoriesQuery());
  const [text, setText] = useState("");
  const [type, setType] = useState<SearchView["type"]>("search");
  const [category, setCategory] = useState("");
  const [indexer, setIndexer] = useState("");
  const [view, setView] = useState<SearchView | null>(null);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setView({ query: text.trim(), type, categories: category ? [Number(category)] : [], indexers: indexer ? [Number(indexer)] : [] });
  };
  const enabled = (indexers.data ?? []).filter((item) => item.enable);
  return (
    <div className="flex flex-col gap-4">
      <form role="search" aria-label="Search the indexers" onSubmit={submit} className="grid gap-3 sm:grid-cols-2 lg:grid-cols-[2fr_1fr_1fr_1fr_auto] lg:items-end">
        <TextField label="Search for" type="search" value={text} onChange={(event) => setText(event.target.value)} enterKeyHint="search" autoComplete="off" />
        <SelectField label="Kind" value={type} onChange={(event) => setType(event.target.value as SearchView["type"])}>
          {TYPES.map((item) => (
            <option key={item.value} value={item.value}>
              {item.label}
            </option>
          ))}
        </SelectField>
        <SelectField label="Category" value={category} onChange={(event) => setCategory(event.target.value)}>
          <option value="">All</option>
          {(categories.data ?? []).map((parent) => (
            <optgroup key={parent.id} label={parent.name}>
              <option value={parent.id}>{parent.name}, all</option>
              {(parent.subCategories ?? []).map((child) => (
                <option key={child.id} value={child.id}>
                  {child.name}
                </option>
              ))}
            </optgroup>
          ))}
        </SelectField>
        <SelectField label="Indexer" value={indexer} onChange={(event) => setIndexer(event.target.value)}>
          <option value="">Every enabled indexer</option>
          {enabled.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </SelectField>
        <Button variant="primary" icon="search" type="submit">
          Search
        </Button>
      </form>
      {view ? (
        <Results view={view} />
      ) : indexers.data && enabled.length === 0 ? (
        <EmptyState icon="indexer" title="No indexer to search">
          Add an indexer, or enable one, on the Indexers page first.
        </EmptyState>
      ) : (
        <EmptyState icon="search" title="Search every indexer at once">
          Leave the search empty to see what the indexers added most recently.
        </EmptyState>
      )}
    </div>
  );
}
