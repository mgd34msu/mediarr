import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type FormEvent, useEffect, useState } from "react";
import { Artwork } from "@/app/components/Artwork";
import { hasAny, useMe } from "@/lib/auth";
import {
  AVAILABILITY_LABEL,
  discoverCatalogQuery,
  discoverListQuery,
  type DiscoverListParams,
  localSrc,
  myWatchlistQuery,
  NETWORKS,
  pictureOf,
  recentlyAddedQuery,
  REQUEST_STATUS_LABEL,
  REQUEST_STATUS_TONE,
  requestsQuery,
  SLIDER_LABEL,
  slidersQuery,
  STUDIOS,
} from "@/lib/requests";
import type { DiscoverEntry, DiscoverSlider } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Badge, ErrorState } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { EntryLink, NameTile, PosterShelf, Shelf } from "./Cards";
import { t } from "@/lib/i18n";

const HERO_MS = 8000;

/** The top of Discover: what is trending, one title at a time, across the width. */
function Hero() {
  const trending = useQuery(discoverListQuery({ list: "trending" }));
  const entries = (trending.data?.results ?? []).filter((entry) => entry.media !== "person" && pictureOf(entry.images, undefined, "fanart")).slice(0, 6);
  const [shown, setShown] = useState(0);
  // The title being read or about to be pressed stays: under a mouse pointer, or with the
  // keyboard in the banner.
  const [pointed, setPointed] = useState(false);
  const [focused, setFocused] = useState(false);
  const held = pointed || focused;
  useEffect(() => {
    if (held || entries.length < 2 || window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const timer = window.setInterval(() => setShown((index) => (index + 1) % entries.length), HERO_MS);
    return () => window.clearInterval(timer);
  }, [held, entries.length]);
  const entry: DiscoverEntry | undefined = entries[shown % Math.max(entries.length, 1)];
  if (!entry) {
    // Without a list, or without a picture in it, there is no banner and nothing to wait for.
    if (!trending.isPending) return null;
    return <div className="-mx-4 -mt-6 mb-8 h-64 animate-pulse bg-surface-raised sm:-mx-6 sm:h-96" aria-hidden="true" />;
  }
  const backdrop = pictureOf(entry.images, undefined, "fanart");
  const logo = pictureOf(entry.images, 70, "logo");
  const status = entry.status.availability !== "unknown" ? AVAILABILITY_LABEL[entry.status.availability] : null;
  return (
    <section
      aria-label={t("Trending now")}
      className="relative -mx-4 -mt-6 mb-8 overflow-hidden sm:-mx-6"
      // A finger leaves no pointer resting over the banner, so only a mouse holds it.
      onPointerEnter={(event) => setPointed(event.pointerType === "mouse")}
      onPointerLeave={() => setPointed(false)}
      onFocus={(event) => setFocused(event.target.matches(":focus-visible"))}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false);
      }}
    >
      <div className="relative h-[22rem] sm:h-[30rem]">
        {backdrop ? <img key={backdrop} src={backdrop} alt="" className="absolute inset-0 size-full object-cover" /> : null}
        <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/60 to-transparent" />
        <div className="absolute inset-0 bg-linear-to-r from-canvas/90 via-canvas/30 to-transparent rtl:bg-linear-to-l" />
        <div className="absolute inset-x-0 bottom-0 flex flex-col gap-3 px-4 pb-8 sm:max-w-2xl sm:px-10">
          <p className="text-xs font-semibold tracking-[0.2em] text-accent uppercase">{entry.media === "series" ? t("Trending series") : t("Trending film")}</p>
          {logo ? <img src={logo} alt={entry.title} className="peer h-14 w-auto max-w-full object-contain object-left data-missing:hidden sm:h-20" /> : null}
          <h2 className={cn("text-3xl font-bold tracking-tight sm:text-5xl", logo && "hidden peer-data-missing:block")}>{entry.title}</h2>
          <p className="text-sm text-ink-muted">
            {[entry.year, entry.voteAverage ? `★ ${entry.voteAverage.toFixed(1)}` : null, status].filter(Boolean).join(" · ")}
          </p>
          {entry.overview ? <p className="line-clamp-3 text-sm sm:text-base">{entry.overview}</p> : null}
          <div className="flex flex-wrap gap-2">
            <EntryLink
              hit={entry}
              status={entry.status}
              className="inline-flex min-h-11 items-center gap-2 rounded-lg bg-accent px-5 text-sm font-semibold text-on-accent hover:bg-accent-strong"
            >
              <Icon name="info" className="size-5" />
              {t("More about it")}
            </EntryLink>
          </div>
        </div>
      </div>
      {entries.length > 1 ? (
        <div className="absolute end-4 bottom-4 flex gap-1.5 sm:end-10">
          {entries.map((one, index) => (
            <button
              key={one.title}
              type="button"
              aria-label={t("Show {title}", { title: one.title })}
              aria-current={index === shown % entries.length || undefined}
              onClick={() => setShown(index)}
              className="flex size-6 items-center justify-center"
            >
              <span className={index === shown % entries.length ? "h-1.5 w-5 rounded-full bg-accent" : "size-1.5 rounded-full bg-ink-muted"} />
            </button>
          ))}
        </div>
      ) : null}
    </section>
  );
}

function SeeAll({ params, title }: { params: DiscoverListParams; title: string }) {
  return (
    <Link to="/discover/list" search={{ ...params, title }} className="inline-flex min-h-11 items-center px-2 text-sm text-accent hover:underline">
      {t("See all")}
    </Link>
  );
}

function ListRow({ title, params }: { title: string; params: DiscoverListParams }) {
  return <PosterShelf title={title} params={params} link={<SeeAll params={params} title={title} />} />;
}

function GenreRow({ title, media }: { title: string; media: "movie" | "series" }) {
  const genres = useQuery(discoverCatalogQuery("genres", media));
  const sample = useQuery(discoverListQuery({ media, list: "popular" }));
  if (genres.isError) return null;
  const pictures = (sample.data?.results ?? []).map((entry) => pictureOf(entry.images, 250, "fanart")).filter(Boolean);
  return (
    <Shelf title={title} busy={genres.isFetching && !genres.data}>
      {(genres.data ?? []).map((genre, index) => (
        <NameTile
          key={genre.id}
          name={genre.name}
          picture={pictures[index % Math.max(pictures.length, 1)]}
          to={
            <Link
              to="/discover/list"
              search={{ media, list: "genre", id: genre.id, title: media === "movie" ? t("{genre} films", { genre: genre.name }) : t("{genre} series", { genre: genre.name }) }}
              className="absolute inset-0"
              aria-label={genre.name}
            />
          }
        />
      ))}
    </Shelf>
  );
}

function CompanyRow({ title, companies, media, list }: { title: string; companies: [number, string][]; media: "movie" | "series"; list: "studio" | "network" }) {
  return (
    <Shelf title={title}>
      {companies.map(([id, name]) => (
        <NameTile key={id} name={name} to={<Link to="/discover/list" search={{ media, list, id: String(id), title: name }} className="absolute inset-0" aria-label={name} />} />
      ))}
    </Shelf>
  );
}

function RecentlyAddedRow({ title }: { title: string }) {
  const recent = useQuery(recentlyAddedQuery());
  if (recent.isError || (recent.data && recent.data.length === 0)) return null;
  return (
    <Shelf title={title} busy={!recent.data}>
      {(recent.data ?? []).map((item) => (
        <Link
          key={`${item.serverName}:${item.foreignId}`}
          to="/discover/title/$mediaType/$id"
          params={{ mediaType: item.mediaType, id: item.foreignId }}
          search={{ source: item.source }}
          className="flex w-56 shrink-0 snap-start flex-col justify-between gap-2 rounded-xl border border-line bg-surface p-3 hover:border-accent"
        >
          <span className="line-clamp-2 font-medium">{item.title}</span>
          <span className="text-xs text-ink-muted">
            {[item.year, item.serverName].filter(Boolean).join(" · ")}
          </span>
        </Link>
      ))}
    </Shelf>
  );
}

function RecentRequestsRow({ title, all }: { title: string; all: boolean }) {
  const me = useMe();
  const requests = useQuery(requestsQuery({ page: 1, filter: "all", sort: "added", mine: !all }, me.user.id));
  const records = requests.data?.records ?? [];
  if (requests.isError || (requests.data && records.length === 0)) return null;
  return (
    <Shelf
      title={title}
      busy={!requests.data}
      link={
        <Link to="/requests" className="inline-flex min-h-11 items-center px-2 text-sm text-accent hover:underline">
          {t("See all")}
        </Link>
      }
    >
      {records.map((request) => (
        <Link
          key={request.id}
          to="/discover/title/$mediaType/$id"
          params={{ mediaType: request.mediaType, id: request.foreignId }}
          search={{ source: request.source }}
          className="relative flex h-36 w-72 shrink-0 snap-start overflow-hidden rounded-xl border border-line bg-surface hover:border-accent"
        >
          {request.backdrop ? <img src={localSrc(request.backdrop, 250)} alt="" loading="lazy" className="absolute inset-0 size-full object-cover opacity-30" /> : null}
          <div className="relative flex min-w-0 flex-1 gap-3 p-3">
            {request.poster ? <Artwork src={localSrc(request.poster, 250)} alt="" icon="film" className="aspect-[2/3] h-full shrink-0" /> : null}
            <div className="flex min-w-0 flex-col justify-between">
              <div>
                <p className="line-clamp-2 font-medium">{request.title}</p>
                <p className="line-clamp-2 text-xs text-ink-muted">
                  {[request.year, request.requestedBy.displayName].filter(Boolean).join(" · ")}
                </p>
              </div>
              <span>
                <Badge tone={REQUEST_STATUS_TONE[request.status]}>{REQUEST_STATUS_LABEL[request.status]}</Badge>
              </span>
            </div>
          </div>
        </Link>
      ))}
    </Shelf>
  );
}

function WatchlistRow({ title }: { title: string }) {
  const watchlist = useQuery(myWatchlistQuery());
  const entries = watchlist.data ?? [];
  if (watchlist.isError || (watchlist.data && entries.length === 0)) return null;
  return (
    <Shelf title={title} busy={!watchlist.data}>
      {entries.map((entry) => (
        <Link
          key={entry.id}
          to="/discover/title/$mediaType/$id"
          params={{ mediaType: entry.mediaType, id: entry.foreignId }}
          search={{ source: entry.source }}
          className="flex h-24 w-56 shrink-0 snap-start items-center gap-3 rounded-xl border border-line bg-surface p-3 hover:border-accent"
        >
          <Icon name="star" className="size-5 shrink-0 text-accent" />
          <span className="line-clamp-3 font-medium">{entry.title}</span>
        </Link>
      ))}
    </Shelf>
  );
}

/** One row of Discover, as the slider settings say. */
function SliderRow({ slider }: { slider: DiscoverSlider }) {
  const me = useMe();
  const permissions = me.user.permissions;
  const title = slider.title || SLIDER_LABEL[slider.kind];
  const data = slider.data ?? "";
  switch (slider.kind) {
    case "recentlyAdded":
      return hasAny(permissions, "RECENT_VIEW", "MANAGE_REQUESTS") ? <RecentlyAddedRow title={title} /> : null;
    case "recentRequests":
      return <RecentRequestsRow title={title} all={hasAny(permissions, "MANAGE_REQUESTS", "REQUEST_VIEW")} />;
    case "plexWatchlist":
      return <WatchlistRow title={title} />;
    case "trending":
      return <ListRow title={title} params={{ list: "trending" }} />;
    case "popularMovies":
      return <ListRow title={title} params={{ media: "movie", list: "popular" }} />;
    case "upcomingMovies":
      return <ListRow title={title} params={{ media: "movie", list: "upcoming" }} />;
    case "popularSeries":
      return <ListRow title={title} params={{ media: "series", list: "popular" }} />;
    case "upcomingSeries":
      return <ListRow title={title} params={{ media: "series", list: "upcoming" }} />;
    case "movieGenres":
      return <GenreRow title={title} media="movie" />;
    case "seriesGenres":
      return <GenreRow title={title} media="series" />;
    case "studios":
      return <CompanyRow title={title} companies={STUDIOS} media="movie" list="studio" />;
    case "networks":
      return <CompanyRow title={title} companies={NETWORKS} media="series" list="network" />;
    case "movieKeyword":
      return <ListRow title={title} params={{ media: "movie", list: "keyword", id: data }} />;
    case "seriesKeyword":
      return <ListRow title={title} params={{ media: "series", list: "keyword", id: data }} />;
    case "movieGenre":
      return <ListRow title={title} params={{ media: "movie", list: "genre", id: data }} />;
    case "seriesGenre":
      return <ListRow title={title} params={{ media: "series", list: "genre", id: data }} />;
    case "studio":
      return <ListRow title={title} params={{ media: "movie", list: "studio", id: data }} />;
    case "network":
      return <ListRow title={title} params={{ media: "series", list: "network", id: data }} />;
    case "search":
      return <ListRow title={title} params={{ list: "search", term: data }} />;
    case "movieStreaming":
    case "seriesStreaming": {
      const [region = "", provider = ""] = data.split(":");
      return <ListRow title={title} params={{ media: slider.kind === "movieStreaming" ? "movie" : "series", list: "watchProvider", id: provider, region }} />;
    }
  }
}

/** The search at the top of Discover: films, series, people and, separately, music. */
function DiscoverSearchBox() {
  const navigate = useNavigate();
  const [text, setText] = useState("");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const term = text.trim();
    if (term) void navigate({ to: "/discover/search", search: { q: term } });
  };
  return (
    <form role="search" onSubmit={submit} className="relative z-10 -mt-2 mb-8 flex gap-2">
      <label className="sr-only" htmlFor="discover-search">
        {t("Search films, series, people and music")}
      </label>
      <input
        id="discover-search"
        type="search"
        value={text}
        onChange={(event) => setText(event.target.value)}
        placeholder={t("Search films, series, people and music")}
        className="min-h-12 w-full min-w-0 flex-1 rounded-xl border border-line bg-surface px-4 text-base shadow-sm placeholder:text-ink-muted"
      />
      <Button variant="primary" type="submit" icon="search">
        {t("Search")}
      </Button>
    </form>
  );
}

/** The home of requesting: a hero, then the rows the settings list, like a streaming service. */
export function DiscoverPage() {
  usePageTitle(t("Discover"));
  const sliders = useQuery(slidersQuery());
  return (
    <div>
      <Hero />
      <DiscoverSearchBox />
      {sliders.error && !sliders.data ? <ErrorState title={t("The rows of Discover could not be loaded.")} error={sliders.error} onRetry={() => void sliders.refetch()} /> : null}
      <div className="flex flex-col gap-10">
        {(sliders.data ?? [])
          .filter((slider) => slider.enabled)
          .map((slider) => (
            <SliderRow key={slider.id} slider={slider} />
          ))}
      </div>
    </div>
  );
}

