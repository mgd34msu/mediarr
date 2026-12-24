import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { Album, Artist, Credit, Episode, Freshness, Image, MediaTypeDescriptor, Movie, Rating, Release, Series } from "@/lib/api-types";
import { formatDateTime, formatRuntime } from "@/lib/format";
import { useCan } from "@/lib/auth";
import { duration, imageSrc, metadataAlbumQuery, metadataMediaTypesQuery, metadataTitleQuery, pickImage, primaryId, staleNote } from "@/lib/metadata";
import { titleQuery } from "@/lib/queries";
import { usePageTitle } from "@/lib/usePageTitle";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { Button, buttonClass } from "@/ui/Button";
import { Icon } from "@/ui/Icon";
import { AddAlbumDialog } from "./AddAlbum";
import { AddToLibraryDialog } from "./AddToLibrary";
import { AreaUnknown, useArea } from "./Library";
import { Artwork } from "./MetadataSearch";
import { NotFound } from "./NotFound";
import { useInLibrary } from "./useInLibrary";
import { t, tn } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";

function ratingText(rating: Rating): string {
  const votes = rating.votes ? ` (${tn("One vote", "{count} votes", rating.votes)})` : "";
  return `${rating.source} ${rating.value.toFixed(1)}${votes}`;
}

/** The top of a detail page: the backdrop across the width, the poster and what the title is. */
function Hero({
  images,
  icon,
  square,
  title,
  facts,
  badges,
  children,
}: {
  images: Image[];
  icon: string;
  square: boolean;
  title: string;
  facts: (string | number | null | undefined)[];
  badges: string[];
  children?: ReactNode;
}) {
  const backdrop = pickImage(images, "fanart", "banner");
  const poster = pickImage(images, square ? "cover" : "poster", "poster", "cover", "thumb");
  const logo = pickImage(images, "logo");
  const line = facts.filter((fact) => fact !== null && fact !== undefined && fact !== "").join(" · ");
  return (
    <header className="relative -mx-4 mb-8 overflow-hidden sm:-mx-6 sm:rounded-2xl">
      {backdrop ? (
        <>
          <img src={imageSrc(backdrop)} alt="" className="absolute inset-0 size-full object-cover" />
          <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/85 to-canvas/40" />
        </>
      ) : (
        <div className="absolute inset-0 bg-surface" />
      )}
      <div className="relative flex flex-col gap-6 px-4 pt-24 pb-6 sm:flex-row sm:items-end sm:px-6 sm:pt-40">
        <Artwork src={poster ? imageSrc(poster, 500) : undefined} alt="" icon={icon} className={`w-36 shrink-0 shadow-xl sm:w-48 ${square ? "aspect-square" : "aspect-[2/3]"}`} />
        <div className="min-w-0 flex-1">
          {logo ? <img src={imageSrc(logo, 70)} alt="" className="mb-3 h-12 w-auto max-w-full object-contain object-left sm:h-16" /> : null}
          <h1 className="text-3xl font-semibold tracking-tight sm:text-4xl">{title}</h1>
          {line ? <p className="mt-2 text-ink-muted">{line}</p> : null}
          {badges.length > 0 ? (
            <p className="mt-3 flex flex-wrap gap-1.5">
              {badges.map((badge) => (
                <Badge key={badge}>{badge}</Badge>
              ))}
            </p>
          ) : null}
          {children}
        </div>
      </div>
    </header>
  );
}

function Overview({ text, tagline }: { text: string | null | undefined; tagline?: string | null | undefined }) {
  if (!text && !tagline) return null;
  return (
    <section className="mb-8 max-w-3xl">
      {tagline ? <p className="mb-2 text-lg text-ink-muted italic">{tagline}</p> : null}
      {text ? <p className="leading-relaxed whitespace-pre-line">{text}</p> : null}
    </section>
  );
}

function Facts({ rows }: { rows: [string, ReactNode][] }) {
  const shown = rows.filter(([, value]) => value !== null && value !== undefined && value !== "");
  if (shown.length === 0) return null;
  return (
    <dl className={`${card} mb-8 grid gap-x-6 gap-y-3 p-4 sm:grid-cols-2 lg:grid-cols-3`}>
      {shown.map(([label, value]) => (
        <div key={label} className="min-w-0">
          <dt className="text-sm text-ink-muted">{label}</dt>
          <dd className="wrap-anywhere">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** People, as a row that scrolls sideways. */
function People({ credits }: { credits: Credit[] }) {
  const cast = credits.filter((credit) => credit.kind === "cast").slice(0, 30);
  if (cast.length === 0) return null;
  return (
    <section aria-labelledby="detail-cast" className="mb-8">
      <h2 id="detail-cast" className="mb-3 text-lg font-semibold">
        {t("Cast")}
      </h2>
      <ul className="-mx-4 flex snap-x gap-3 overflow-x-auto px-4 pb-2 sm:-mx-6 sm:px-6">
        {cast.map((credit, index) => {
          const face = pickImage(credit.images, "headshot", "poster", "thumb");
          return (
            <li key={`${credit.name}-${index}`} className="w-28 shrink-0 snap-start">
              <Artwork src={face ? imageSrc(face, 250) : undefined} alt="" icon="info" className="aspect-[2/3]" />
              <p className="mt-1.5 truncate text-sm font-medium">{credit.name}</p>
              {credit.character ? <p className="truncate text-sm text-ink-muted">{credit.character}</p> : null}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function Sources({ freshness, sources }: { freshness: Freshness; sources: string[] }) {
  const stale = staleNote(freshness);
  return (
    <div className="mb-6 flex flex-col gap-3">
      {stale ? <Banner tone="warn" title={t("Shown from the cache")}>{stale}</Banner> : null}
      <p className="flex flex-wrap items-center gap-1.5 text-sm text-ink-muted">
        {t("From")}
        {sources.map((source) => (
          <Badge key={source}>{source}</Badge>
        ))}
        {freshness.fetchedAt ? <span>{t("· asked {dateTime}", { dateTime: formatDateTime(freshness.fetchedAt) })}</span> : null}
      </p>
    </div>
  );
}

function Identifiers({ ids }: { ids: Record<string, string> }) {
  const entries = Object.entries(ids);
  if (entries.length === 0) return null;
  return (
    <span className="flex flex-wrap gap-1.5">
      {entries.map(([scheme, value]) => (
        <Badge key={scheme}>
          {scheme} {value}
        </Badge>
      ))}
    </span>
  );
}

// ----- kinds ----------------------------------------------------------------------------------

function MovieDetail({ movie, type, freshness }: { movie: Movie; type: MediaTypeDescriptor; freshness: Freshness }) {
  const certification = movie.certifications.find((entry) => entry.country === "US") ?? movie.certifications[0];
  return (
    <>
      <Hero
        images={movie.images}
        icon={type.icon}
        square={false}
        title={movie.title}
        facts={[movie.year, movie.runtime ? formatRuntime(movie.runtime) : null, certification?.rating, movie.status]}
        badges={movie.genres}
      />
      <Sources freshness={freshness} sources={movie.sources} />
      <Overview text={movie.overview} tagline={movie.tagline} />
      <Facts
        rows={[
          [t("Original title"), movie.originalTitle !== movie.title ? movie.originalTitle : null],
          [t("In cinemas"), movie.inCinemas],
          [t("Digital release"), movie.digitalRelease],
          [t("Physical release"), movie.physicalRelease],
          [t("Studios"), movie.studios.map((studio) => studio.name).join(", ")],
          [t("Collection"), movie.collection?.title],
          [t("Ratings"), movie.ratings.map(ratingText).join(", ")],
          [t("Identifiers"), <Identifiers key="ids" ids={movie.ids} />],
          [
            t("Website"),
            movie.website ? (
              <a href={movie.website} target="_blank" rel="noreferrer noopener" className="text-accent underline-offset-4 hover:underline">
                {movie.website}
              </a>
            ) : null,
          ],
        ]}
      />
      <People credits={movie.credits} />
    </>
  );
}

function EpisodeRow({ episode }: { episode: Episode }) {
  const still = pickImage(episode.images, "screenshot", "thumb");
  return (
    <li className="flex gap-3 px-4 py-3">
      <Artwork src={still ? imageSrc(still, 180) : undefined} alt="" icon="tv" className="hidden aspect-video w-32 shrink-0 sm:block" />
      <div className="min-w-0 flex-1">
        <p className="font-medium">
          <span className="text-ink-muted tabular-nums">{episode.number}.</span> {episode.title ?? t("Episode {number}", { number: episode.number })}
          {episode.finale ? (
            <span className="ms-2">
              <Badge tone="accent">{t("{finale} finale", { finale: episode.finale })}</Badge>
            </span>
          ) : null}
        </p>
        <p className="text-sm text-ink-muted">
          {[episode.airDate, episode.runtime ? formatRuntime(episode.runtime) : null, episode.absoluteNumber ? t("absolute {number}", { number: String(episode.absoluteNumber) }) : null].filter(Boolean).join(" · ")}
        </p>
        {episode.overview ? <p className="mt-1 line-clamp-3 text-sm">{episode.overview}</p> : null}
      </div>
    </li>
  );
}

function SeriesDetail({ series, type, freshness }: { series: Series; type: MediaTypeDescriptor; freshness: Freshness }) {
  const numbers = [...new Set([...series.seasons.map((season) => season.number), ...series.episodes.map((episode) => episode.season)])].sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b));
  const [open, setOpen] = useState<number | null>(numbers.find((number) => number > 0) ?? numbers[0] ?? null);
  const certification = series.certifications.find((entry) => entry.country === "US") ?? series.certifications[0];
  const years = series.year ? `${series.year}${series.lastAired && series.status?.toLowerCase() === "ended" ? `–${series.lastAired.slice(0, 4)}` : ""}` : null;
  return (
    <>
      <Hero
        images={series.images}
        icon={type.icon}
        square={false}
        title={series.title}
        facts={[years, series.networks[0]?.name, series.runtime ? formatRuntime(series.runtime) : null, certification?.rating, series.status]}
        badges={series.genres}
      />
      <Sources freshness={freshness} sources={series.sources} />
      <Overview text={series.overview} />
      <Facts
        rows={[
          [t("Original title"), series.originalTitle !== series.title ? series.originalTitle : null],
          [t("First aired"), series.firstAired],
          [t("Last aired"), series.lastAired],
          [t("Airs"), series.airTime ? (series.airDays.length > 0 ? t("{days} at {time}", { days: series.airDays.join(", "), time: series.airTime }) : series.airTime) : series.airDays.join(", ")],
          [t("Networks"), series.networks.map((network) => network.name).join(", ")],
          [t("Ratings"), series.ratings.map(ratingText).join(", ")],
          [t("Identifiers"), <Identifiers key="ids" ids={series.ids} />],
        ]}
      />
      <section aria-labelledby="detail-seasons" className="mb-8">
        <h2 id="detail-seasons" className="mb-3 text-lg font-semibold">
          {t("Seasons")}
        </h2>
        {numbers.length === 0 ? (
          <EmptyState icon="tv" title={t("No seasons are known")}>
            {t("The providers have not listed any episodes for this series.")}
          </EmptyState>
        ) : (
          <div className="flex flex-col gap-3">
            {numbers.map((number) => {
              const season = series.seasons.find((entry) => entry.number === number);
              const episodes = series.episodes.filter((episode) => episode.season === number).sort((a, b) => a.number - b.number);
              const expanded = open === number;
              const panel = `season-${number}`;
              return (
                <div key={number} className={card}>
                  <button type="button" aria-expanded={expanded} aria-controls={panel} onClick={() => setOpen(expanded ? null : number)} className="flex min-h-12 w-full items-center gap-3 px-4 text-start">
                    <Icon name="chevronDown" className={`size-5 shrink-0 transition-transform ${expanded ? "" : "-rotate-90"}`} />
                    <span className="flex-1 font-medium">{number === 0 ? t("Specials") : (season?.title ?? t("Season {number}", { number }))}</span>
                    <span className="text-sm text-ink-muted">
                      {tn("One episode", "{count} episodes", episodes.length || season?.episodeCount || 0)}
                      {season?.airDate ? ` · ${season.airDate.slice(0, 4)}` : ""}
                    </span>
                  </button>
                  {expanded ? (
                    <ul id={panel} className="divide-y divide-line border-t border-line">
                      {episodes.length === 0 ? <li className="px-4 py-3 text-sm text-ink-muted">{t("No episodes are listed.")}</li> : episodes.map((episode) => <EpisodeRow key={`${episode.season}-${episode.number}`} episode={episode} />)}
                    </ul>
                  ) : null}
                </div>
              );
            })}
          </div>
        )}
      </section>
      <People credits={series.credits} />
    </>
  );
}

function AlbumCard({ album, type }: { album: Album; type: MediaTypeDescriptor }) {
  const cover = pickImage(album.images, "cover", "poster");
  const target = primaryId("musicbrainz", album.ids);
  const body = (
    <>
      <Artwork src={cover ? imageSrc(cover, 250) : undefined} alt="" icon={type.icon} className="aspect-square" />
      <p className="mt-1.5 line-clamp-2 text-sm font-medium">{album.title}</p>
      <p className="truncate text-sm text-ink-muted">{[album.releaseDate?.slice(0, 4), album.kind, ...album.secondaryTypes].filter(Boolean).join(" · ")}</p>
    </>
  );
  return (
    <li>
      {target ? (
        <Link to="/$area/album/$source/$id" params={{ area: type.area, source: target.source, id: target.id }} className="block rounded-lg focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent">
          {body}
        </Link>
      ) : (
        body
      )}
    </li>
  );
}

function ArtistDetail({ artist, type, freshness }: { artist: Artist; type: MediaTypeDescriptor; freshness: Freshness }) {
  const groups = new Map<string, Album[]>();
  for (const album of [...artist.albums].sort((a, b) => (b.releaseDate ?? "").localeCompare(a.releaseDate ?? ""))) {
    const key = album.secondaryTypes[0] ?? album.kind ?? t("Other");
    groups.set(key, [...(groups.get(key) ?? []), album]);
  }
  const active = [artist.begin, artist.ended ? artist.end : null].filter(Boolean).join("–");
  return (
    <>
      <Hero images={artist.images} icon={type.icon} square title={artist.name} facts={[artist.disambiguation, artist.kind, artist.country ?? artist.area, active]} badges={artist.genres.slice(0, 8)} />
      <Sources freshness={freshness} sources={artist.sources} />
      <Overview text={artist.overview} />
      <Facts
        rows={[
          [t("Sort name"), artist.sortName !== artist.name ? artist.sortName : null],
          [t("Also known as"), artist.aliases.map((alias) => alias.title).slice(0, 10).join(", ")],
          [t("Ratings"), artist.ratings.map(ratingText).join(", ")],
          [t("Identifiers"), <Identifiers key="ids" ids={artist.ids} />],
          [
            t("Links"),
            artist.links.length > 0 ? (
              <span className="flex flex-wrap gap-x-3">
                {artist.links.slice(0, 12).map((link) => (
                  <a key={link.url} href={link.url} target="_blank" rel="noreferrer noopener" className="text-accent underline-offset-4 hover:underline">
                    {link.kind}
                  </a>
                ))}
              </span>
            ) : null,
          ],
        ]}
      />
      {[...groups].map(([group, albums]) => (
        <section key={group} aria-label={group} className="mb-8">
          <h2 className="mb-3 text-lg font-semibold">{group}</h2>
          <ul className="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-6">
            {albums.map((album) => (
              <AlbumCard key={album.title + (album.ids.musicbrainz ?? album.releaseDate ?? "")} album={album} type={type} />
            ))}
          </ul>
        </section>
      ))}
    </>
  );
}

function ReleaseTracks({ release }: { release: Release }) {
  return (
    <div className="flex flex-col gap-4">
      {release.media.map((medium) => (
        <div key={medium.position}>
          {release.media.length > 1 || medium.title ? (
            <h4 className="mb-1 text-sm font-medium text-ink-muted">{[medium.format ?? t("Disc"), medium.position, medium.title].filter(Boolean).join(" ")}</h4>
          ) : null}
          <ol className="divide-y divide-line">
            {medium.tracks.map((track) => (
              <li key={`${medium.position}-${track.position}`} className="flex min-h-10 items-center gap-3 py-1.5">
                <span className="w-8 text-end text-sm text-ink-muted tabular-nums">{track.number}</span>
                <span className="min-w-0 flex-1 truncate">{track.title}</span>
                <span className="text-sm text-ink-muted tabular-nums">{duration(track.durationMs)}</span>
              </li>
            ))}
          </ol>
        </div>
      ))}
    </div>
  );
}

function AlbumDetail({ album, type, freshness }: { album: Album; type: MediaTypeDescriptor; freshness: Freshness }) {
  const official = album.releases.filter((release) => release.status?.toLowerCase() === "official");
  const releases = official.length > 0 ? official : album.releases;
  const [chosen, setChosen] = useState(0);
  const release = releases[chosen] ?? releases[0];
  const credit = album.artists.map((artist) => `${artist.name}${artist.joinPhrase}`).join("");
  return (
    <>
      <Hero images={album.images} icon={type.icon} square title={album.title} facts={[credit, album.releaseDate, album.kind, ...album.secondaryTypes]} badges={album.genres.slice(0, 8)} />
      <Sources freshness={freshness} sources={album.sources} />
      <Overview text={album.overview} />
      <Facts
        rows={[
          [t("Disambiguation"), album.disambiguation],
          [t("Ratings"), album.ratings.map(ratingText).join(", ")],
          [t("Identifiers"), <Identifiers key="ids" ids={album.ids} />],
        ]}
      />
      <section aria-labelledby="detail-tracks" className={`${card} mb-8 p-4`}>
        <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
          <h2 id="detail-tracks" className="text-lg font-semibold">
            {t("Tracks")}
          </h2>
          {releases.length > 1 ? (
            <label className="flex items-center gap-2 text-sm">
              <span className="text-ink-muted">{t("Release")}</span>
              <select value={chosen} onChange={(event) => setChosen(Number(event.target.value))} className="min-h-10 max-w-72 rounded-lg border border-line bg-canvas px-2">
                {releases.map((entry, index) => (
                  <option key={entry.ids.musicbrainz ?? index} value={index}>
                    {[entry.title, entry.country, entry.releaseDate, entry.media.map((medium) => medium.format).filter(Boolean).join("+"), entry.disambiguation].filter(Boolean).join(" · ")}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
        </div>
        {release ? (
          <>
            <p className="mb-3 text-sm text-ink-muted">
              {[release.labels.map((label) => [label.name, label.catalogNumber].filter(Boolean).join(" ")).join(", "), release.barcode ? t("barcode {barcode}", { barcode: release.barcode }) : null, tn("One track", "{count} tracks", release.trackCount), release.durationMs ? duration(release.durationMs) : null]
                .filter(Boolean)
                .join(" · ")}
            </p>
            <ReleaseTracks release={release} />
          </>
        ) : (
          <p className="text-sm text-ink-muted">{t("No release of this album is listed.")}</p>
        )}
      </section>
    </>
  );
}

// ----- pages ----------------------------------------------------------------------------------

function useMetadataType(area: string) {
  const { type, known, types } = useArea(area);
  const metadata = useQuery(metadataMediaTypesQuery());
  const sources = type ? metadata.data?.find((candidate) => candidate.id === type.id) : undefined;
  return { type, known, types, metadataKnown: metadata.data !== undefined, sources };
}

function BackLink({ type }: { type: MediaTypeDescriptor }) {
  return (
    <p className="mb-4">
      <Link to="/$area/search" params={{ area: type.area }} search={{ q: "", scope: "title" }} className="text-sm text-accent underline-offset-4 hover:underline">
        {t("Find {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })}
      </Link>
    </p>
  );
}

/** A title as the metadata providers know it, before it is in the library. */
export function MetadataTitlePage() {
  const params = useParams({ from: "/$area/metadata/$source/$id" });
  // Another title is another page: an open Add dialog or season does not go along.
  return <MetadataTitle key={`${params.area}:${params.source}:${params.id}`} {...params} />;
}

function MetadataTitle({ area, source, id }: { area: string; source: string; id: string }) {
  const { type, known, types, metadataKnown, sources } = useMetadataType(area);
  const answer = useQuery({ ...metadataTitleQuery(type?.id ?? "", source, id), enabled: sources !== undefined });
  const data = answer.data;
  const [adding, setAdding] = useState(false);
  usePageTitle(known && !type ? t("Not found") : (data?.movie?.title ?? data?.series?.title ?? data?.artist?.name ?? type?.titleLabel));
  const library = useInLibrary(type?.id, data?.movie?.title ?? data?.series?.title ?? data?.artist?.name ?? "");
  const found = data?.movie ?? data?.series ?? data?.artist;
  const owned = found ? library.find(found.ids) : undefined;
  const manages = useCan()("MANAGE_SETTINGS");

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  if (metadataKnown && !sources) return <NotFound />;

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <BackLink type={type} />
        {owned !== undefined ? (
          <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(owned) }} className={buttonClass("primary")}>
            <Icon name="library" className="size-5" />
            {t("In the library")}
          </Link>
        ) : !data || library.pending ? null : manages ? (
          <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
            {t("Add to the library")}
          </Button>
        ) : (
          <Link to="/discover/title/$mediaType/$id" params={{ mediaType: type.id, id }} search={{ source }} className={buttonClass("primary")}>
            {t("To the request page")}
          </Link>
        )}
      </div>
      {adding && data && owned === undefined ? (
        <AddToLibraryDialog type={type} source={source} id={id} name={data.movie?.title ?? data.series?.title ?? data.artist?.name ?? type.titleLabel} onClose={() => setAdding(false)} />
      ) : null}
      <QueryView query={answer} loading={t("Asking the providers about this {titleLabel}", { titleLabel: type.titleLabel.toLowerCase() })} failure={t("The {titleLabel} could not be loaded.", { titleLabel: type.titleLabel.toLowerCase() })}>
        {(title) =>
          title.movie ? (
            <MovieDetail movie={title.movie} type={type} freshness={title.freshness} />
          ) : title.series ? (
            <SeriesDetail series={title.series} type={type} freshness={title.freshness} />
          ) : title.artist ? (
            <ArtistDetail artist={title.artist} type={type} freshness={title.freshness} />
          ) : (
            <NotFound />
          )
        }
      </QueryView>
    </>
  );
}

/** An album as the metadata providers know it. */
export function MetadataAlbumPage() {
  const params = useParams({ from: "/$area/album/$source/$id" });
  return <MetadataAlbum key={`${params.area}:${params.source}:${params.id}`} {...params} />;
}

function MetadataAlbum({ area, source, id }: { area: string; source: string; id: string }) {
  const { type, known, types, metadataKnown, sources } = useMetadataType(area);
  const answer = useQuery({ ...metadataAlbumQuery(type?.id ?? "", source, id), enabled: sources !== undefined });
  const album = answer.data?.album;
  // The library knows albums by their MusicBrainz id.
  const mbid = album?.ids.musicbrainz;
  const [adding, setAdding] = useState(false);
  usePageTitle(known && !type ? t("Not found") : (album?.title ?? t("Album")));
  const manages = useCan()("MANAGE_SETTINGS");
  // It is there as a part of its artist, whose other albums are listed as well: only one that is
  // monitored needs no adding.
  const artist = album?.artists[0];
  const library = useInLibrary(type?.id, artist?.name ?? "");
  const artistId = artist ? library.find(artist.ids) : undefined;
  const title = useQuery({ ...titleQuery(artistId ?? 0), enabled: artistId !== undefined });
  const owned = mbid !== undefined && title.data?.items.some((item) => item.kind === "album" && item.foreignId?.toLowerCase() === mbid.toLowerCase() && item.monitoredIn.length > 0);
  const pending = library.pending || (artistId !== undefined && title.isPending);

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  if (metadataKnown && !sources) return <NotFound />;

  return (
    <>
      <div className="flex flex-wrap items-start justify-between gap-3">
        <BackLink type={type} />
        {owned && artistId !== undefined ? (
          <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(artistId) }} className={buttonClass("primary")}>
            <Icon name="library" className="size-5" />
            {t("In the library")}
          </Link>
        ) : manages && mbid !== undefined && !pending ? (
          <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
            {t("Add to the library")}
          </Button>
        ) : null}
      </div>
      {adding && album && mbid !== undefined && !owned ? <AddAlbumDialog type={type} id={mbid} name={album.title} onClose={() => setAdding(false)} /> : null}
      <QueryView query={answer} loading={t("Asking the providers about this album")} failure={t("The album could not be loaded.")}>
        {(value) => <AlbumDetail album={value.album} type={type} freshness={value.freshness} />}
      </QueryView>
    </>
  );
}
