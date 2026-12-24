import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { type FormEvent, useEffect, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import { useCan } from "@/lib/auth";
import { useAction } from "@/lib/useAction";
import { collectionQuery, type DiscoverListParams, discoverMusicQuery, personQuery, pictureOf } from "@/lib/requests";
import type { DiscoverEntry, DiscoverMedia, DiscoverResults, MediaRequestBlockBatch, PersonCredit } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { Banner, EmptyState, ErrorState, Loading } from "@/ui/feedback";
import { PageHeader } from "@/ui/PageHeader";
import { PosterGrid } from "./Cards";
import { t, tn } from "@/lib/i18n";
import { TabList } from "@/ui/Tabs";

const MEDIA: readonly string[] = ["movie", "series", "person", "collection", "artist"];

export interface BrowseSearch extends DiscoverListParams {
  title?: string | undefined;
}

function text(value: unknown): string | undefined {
  if (typeof value === "string" && value !== "") return value;
  if (typeof value === "number") return String(value);
  return undefined;
}

/** What an address says about a list, whatever was typed into it. */
export function browseSearchFrom(search: Record<string, unknown>): BrowseSearch {
  const media = text(search.media);
  return {
    media: media && MEDIA.includes(media) ? (media as DiscoverMedia) : undefined,
    list: text(search.list) ?? "trending",
    id: text(search.id),
    code: text(search.code),
    region: text(search.region),
    term: text(search.term),
    week: search.week === true || search.week === "true" ? true : undefined,
    title: text(search.title),
  };
}

function query(params: DiscoverListParams, page: number): string {
  const values = new URLSearchParams();
  for (const [name, value] of Object.entries({ ...params, page })) {
    if (value !== undefined && value !== "" && value !== false) values.set(name, String(value));
  }
  return `/discover/list?${values.toString()}`;
}

/** The entries of the pages, each once, and how many pages at the end brought nothing new. */
function gather(pages: DiscoverResults[]): { entries: DiscoverEntry[]; barren: number } {
  const seen = new Set<string>();
  const entries: DiscoverEntry[] = [];
  let barren = 0;
  for (const page of pages) {
    const before = entries.length;
    for (const entry of page.results) {
      const key = `${entry.media}:${entry.source}:${Object.values(entry.ids).join(",")}`;
      if (seen.has(key)) continue;
      seen.add(key);
      entries.push(entry);
    }
    barren = entries.length > before ? 0 : barren + 1;
  }
  return { entries, barren };
}

/** How many pages without anything new are read in a row before the reader has to ask for more. */
const EMPTY_PAGES = 5;

/** Results page after page, with a button for the next. */
function InfiniteResults({ params }: { params: DiscoverListParams }) {
  const pages = useInfiniteQuery({
    queryKey: ["discover", "browse", params],
    queryFn: ({ pageParam, signal }) => apiGet<DiscoverResults>(query(params, pageParam), signal),
    initialPageParam: 1,
    getNextPageParam: (last) => (last.page < last.totalPages ? last.page + 1 : undefined),
    staleTime: 5 * 60_000,
  });
  // The settings can hide everything on a page. The next is then read by itself, up to a point.
  const { entries, barren } = gather(pages.data?.pages ?? []);
  const goOn = pages.hasNextPage && !pages.isFetching && !pages.isError && barren % EMPTY_PAGES !== 0;
  const { fetchNextPage } = pages;
  useEffect(() => {
    if (goOn) void fetchNextPage();
  }, [goOn, fetchNextPage]);
  if (!pages.data) {
    if (pages.error) return <ErrorState title={t("This list could not be loaded.")} error={pages.error} onRetry={() => void pages.refetch()} />;
    return <Loading label={t("Loading the list")} />;
  }
  if (entries.length === 0 && (goOn || pages.isFetchingNextPage)) return <Loading label={t("Loading the list")} />;
  if (entries.length === 0 && !pages.hasNextPage) return <EmptyState icon="search" title={t("Nothing here")} />;
  return (
    <div className="flex flex-col gap-6">
      {pages.data.pages.some((page) => page.stale) ? <Banner tone="warn" title={t("Some of this is from the cache: the provider could not be reached.")} /> : null}
      {entries.length > 0 ? (
        <PosterGrid entries={entries} />
      ) : pages.error ? null : (
        <EmptyState icon="search" title={t("Nothing to show so far")}>
          {t("Everything on the pages read is hidden by the request settings. There are more pages.")}
        </EmptyState>
      )}
      {pages.error ? <ErrorState title={t("The next page could not be loaded.")} error={pages.error} onRetry={() => void pages.fetchNextPage()} /> : null}
      {pages.hasNextPage ? (
        <div className="flex justify-center">
          <Button busy={pages.isFetchingNextPage} onClick={() => void pages.fetchNextPage()}>
            {t("Show more")}
          </Button>
        </div>
      ) : null}
    </div>
  );
}

const LIST_TITLE: Record<string, string> = {
  trending: t("Trending"),
  popular: t("Popular"),
  upcoming: t("Upcoming"),
  topRated: t("Best rated"),
  nowPlaying: t("Now playing"),
  recommendations: t("Recommended"),
  similar: t("Similar"),
};

/** One Discover list as a whole page. */
export function DiscoverListPage() {
  const search = useSearch({ from: "/discover/list" });
  const { title, ...params } = search;
  const list = LIST_TITLE[params.list] ?? t("Discover");
  const heading = title ?? (params.media === "movie" ? t("{list} films", { list }) : params.media === "series" ? t("{list} series", { list }) : list);
  usePageTitle(heading, t("Discover"));
  return (
    <>
      <PageHeader title={heading} />
      <InfiniteResults params={params} />
    </>
  );
}

/** Searching Discover: films, series and people from the film database, artists from the music one. */
export function DiscoverSearchPage() {
  const { q } = useSearch({ from: "/discover/search" });
  const navigate = useNavigate();
  const [textValue, setTextValue] = useState(q);
  // Going back or forward changes the words searched for, and the field follows them.
  const [searched, setSearched] = useState(q);
  if (searched !== q) {
    setSearched(q);
    setTextValue(q);
  }
  const [tab, setTab] = useState<"titles" | "music">("titles");
  usePageTitle(q ? `“${q}”` : t("Search"), t("Discover"));
  const music = useQuery(discoverMusicQuery(tab === "music" ? q : ""));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void navigate({ to: "/discover/search", search: { q: textValue.trim() } });
  };
  return (
    <>
      <PageHeader title={t("Search")} />
      <form role="search" onSubmit={submit} className="mb-4 flex gap-2">
        <label className="sr-only" htmlFor="discover-search-page">
          {t("Search")}
        </label>
        <input
          id="discover-search-page"
          type="search"
          data-search-shortcut=""
          aria-keyshortcuts="/"
          value={textValue}
          onChange={(event) => setTextValue(event.target.value)}
          className="min-h-11 w-full min-w-0 flex-1 rounded-lg border border-edge bg-canvas px-3 text-base sm:text-sm"
        />
        <Button variant="primary" type="submit" icon="search">
          {t("Search")}
        </Button>
      </form>
      <TabList
        label={t("What to search")}
        className="mb-6 flex gap-1 border-b border-line"
        panelId="discover-search-results"
        tabs={[
          ["titles", t("Films, series and people")],
          ["music", t("Music")],
        ]}
        value={tab}
        onChange={setTab}
        tabClassName={(selected) => `min-h-11 border-b-2 px-3 text-sm ${selected ? "border-accent text-ink" : "border-transparent text-ink-muted hover:text-ink"}`}
      />
      <div id="discover-search-results" role="tabpanel">
      {q === "" ? (
        <EmptyState icon="search" title={t("Search for something to request")} />
      ) : tab === "titles" ? (
        <InfiniteResults key={q} params={{ list: "search", term: q }} />
      ) : (
        <QueryView query={music} loading={t("Searching music")} failure={t("Music could not be searched.")}>
          {(results) => (results.results.length === 0 ? <EmptyState icon="music" title={t("No artists found")} /> : <PosterGrid entries={results.results} />)}
        </QueryView>
      )}
      </div>
    </>
  );
}

/** The titles of credits, the best known first, each once however many parts or jobs it lists. */
function titlesOf(credits: PersonCredit[]): DiscoverEntry[] {
  const found = new Map<string, DiscoverEntry>();
  for (const { title } of [...credits].sort((a, b) => (b.title.popularity ?? 0) - (a.title.popularity ?? 0))) {
    // A film and a series may carry the same number, so the kind belongs to the key.
    const key = `${title.media}:${title.source}:${Object.values(title.ids).join(",")}`;
    // The marks of what is in the library or asked for, where the answer carries them.
    const status = (title as PersonCredit["title"] & { status?: DiscoverEntry["status"] }).status;
    found.set(key, { ...title, status: status ?? { availability: "unknown", availability4k: "unknown", titleId: null, mediaType: null } });
  }
  return [...found.values()];
}

function Credits({ title, credits }: { title: string; credits: PersonCredit[] }) {
  const entries = titlesOf(credits);
  if (entries.length === 0) return null;
  return (
    <section className="mt-10">
      <h2 className="mb-4 text-lg font-semibold">{title}</h2>
      <PosterGrid entries={entries} />
    </section>
  );
}

/** A person: who they are and what they were in. */
export function PersonPage() {
  const { id } = useParams({ from: "/discover/person/$id" });
  const person = useQuery(personQuery(id));
  usePageTitle(person.data?.name, t("Discover"));
  return (
    <QueryView query={person} loading={t("Loading the person")} failure={t("The person could not be loaded.")}>
      {(detail) => {
        const picture = pictureOf(detail.images, 500, "headshot", "poster");
        const facts = [
          detail.knownForDepartment,
          detail.birthday ? (detail.placeOfBirth ? t("Born {date} in {place}", { date: detail.birthday, place: detail.placeOfBirth }) : t("Born {date}", { date: detail.birthday })) : null,
          detail.deathday ? t("Died {date}", { date: detail.deathday }) : null,
        ].filter(Boolean);
        return (
          <article>
            <header className="flex flex-col gap-6 sm:flex-row">
              {picture ? <img src={picture} alt="" className="aspect-[2/3] w-40 shrink-0 rounded-2xl object-cover shadow-lg sm:w-56" /> : null}
              <div className="min-w-0">
                <h1 className="text-3xl font-semibold tracking-tight">{detail.name}</h1>
                {facts.length > 0 ? <p className="mt-2 text-ink-muted">{facts.join(" · ")}</p> : null}
                {detail.biography ? <p className="mt-4 max-w-3xl text-sm whitespace-pre-line">{detail.biography}</p> : null}
              </div>
            </header>
            <Credits title={t("Appearances")} credits={detail.cast} />
            <Credits title={t("Crew")} credits={detail.crew} />
          </article>
        );
      }}
    </QueryView>
  );
}

/** A collection of films, each with its marks. */
/** Puts every film of a collection on the blocklist, or takes them all off. */
function CollectionBlocklist({ id }: { id: string }) {
  const block = useAction(() => apiPost<MediaRequestBlockBatch>(`/request/blocklist/collection/${encodeURIComponent(id)}`), {
    refresh: ["discover", "mediaRequestBlock"],
    done: (batch) => t("{added} of {total} films were put on the blocklist", { added: batch.added, total: batch.total }),
    failed: t("The collection was not put on the blocklist."),
  });
  const unblock = useAction(() => apiDelete<MediaRequestBlockBatch>(`/request/blocklist/collection/${encodeURIComponent(id)}`), {
    refresh: ["discover", "mediaRequestBlock"],
    done: (batch) => t("{added} of {total} films were taken off the blocklist", { added: batch.added, total: batch.total }),
    failed: t("The collection was not taken off the blocklist."),
  });
  return (
    <div className="mt-4 flex flex-wrap gap-2">
      <Button icon="shield" busy={block.isPending} onClick={() => block.mutate(undefined)}>
        {t("Blocklist the collection")}
      </Button>
      <Button busy={unblock.isPending} onClick={() => unblock.mutate(undefined)}>
        {t("Take the collection off the blocklist")}
      </Button>
    </div>
  );
}

export function CollectionPage() {
  const { id } = useParams({ from: "/discover/collection/$id" });
  const can = useCan();
  const collection = useQuery(collectionQuery(id));
  usePageTitle(collection.data?.name, t("Discover"));
  return (
    <QueryView query={collection} loading={t("Loading the collection")} failure={t("The collection could not be loaded.")}>
      {(detail) => {
        const backdrop = pictureOf(detail.images, undefined, "fanart");
        return (
          <article>
            <header className="relative -mx-4 -mt-6 mb-8 overflow-hidden sm:-mx-6">
              {backdrop ? <img src={backdrop} alt="" className="absolute inset-0 size-full object-cover" /> : null}
              <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/80 to-canvas/30" />
              <div className="relative px-4 pt-32 pb-6 sm:px-6">
                <h1 className="text-3xl font-semibold tracking-tight sm:text-4xl">{detail.name}</h1>
                <p className="mt-1 text-ink-muted">{tn("One film", "{count} films", detail.parts.length)}</p>
                {detail.overview ? <p className="mt-3 max-w-3xl text-sm">{detail.overview}</p> : null}
                {can("MANAGE_BLOCKLIST") ? <CollectionBlocklist id={id} /> : null}
              </div>
            </header>
            <PosterGrid entries={detail.parts} />
            <p className="mt-6 text-sm text-ink-muted">
              <Link to="/discover" className="text-accent hover:underline">
                {t("Back to Discover")}
              </Link>
            </p>
          </article>
        );
      }}
    </QueryView>
  );
}
