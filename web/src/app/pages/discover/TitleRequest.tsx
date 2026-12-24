import { useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import { authStatusQuery, useCan, useMe } from "@/lib/auth";
import { mediaTypesQuery } from "@/lib/queries";
import {
  AVAILABILITY_LABEL,
  AVAILABILITY_TONE,
  discoverTitleQuery,
  myWatchlistQuery,
  pictureOf,
  requestable,
} from "@/lib/requests";
import type { Album, Credit, DiscoverPartStatus, DiscoverTitle, ExternalRatings, MediaRequestPreview, Image, MediaAvailability, MediaRequestView, Season, UserDetail } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { useToast } from "@/ui/toast";
import { ReportIssueDialog } from "../requests/Issues";
import { type Placement, PlacementFields, RequestCard } from "../requests/RequestCard";
import { useUserChoices } from "../requests/useUserChoices";
import { PosterShelf, Shelf } from "./Cards";
import { t, tn } from "@/lib/i18n";
import { formatRuntime } from "@/lib/format";

interface Shown {
  name: string;
  overview: string | null;
  tagline: string | null;
  images: Image[];
  facts: string[];
  genres: string[];
  credits: Credit[];
  seasons: Season[];
  albums: Album[];
  trailer: string | null;
  collection: { id: string; name: string } | null;
}

function shownOf(title: DiscoverTitle): Shown {
  if (title.movie) {
    const movie = title.movie;
    const collectionId = movie.collection ? (movie.collection.ids.tmdb ?? Object.values(movie.collection.ids)[0]) : undefined;
    return {
      name: movie.title,
      overview: movie.overview,
      tagline: movie.tagline,
      images: movie.images,
      facts: [movie.year ? String(movie.year) : "", movie.runtime ? formatRuntime(movie.runtime) : "", movie.certifications[0]?.rating ?? "", movie.status ?? ""].filter(Boolean),
      genres: movie.genres,
      credits: movie.credits,
      seasons: [],
      albums: [],
      trailer: movie.trailer,
      collection: movie.collection && collectionId ? { id: collectionId, name: movie.collection.title } : null,
    };
  }
  if (title.series) {
    const series = title.series;
    return {
      name: series.title,
      overview: series.overview,
      tagline: null,
      images: series.images,
      facts: [
        series.year ? String(series.year) : "",
        series.networks[0]?.name ?? "",
        tn("One season", "{count} seasons", series.seasons.filter((season) => season.number > 0).length),
        series.status ?? "",
      ].filter(Boolean),
      genres: series.genres,
      credits: series.credits,
      seasons: series.seasons,
      albums: [],
      trailer: null,
      collection: null,
    };
  }
  const artist = title.artist;
  return {
    name: artist?.name ?? title.foreignId,
    overview: artist?.overview ?? null,
    tagline: artist?.disambiguation ?? null,
    images: artist?.images ?? [],
    facts: [artist?.kind ?? "", artist?.country ?? "", artist?.begin ? `${artist.begin}${artist.end ? `–${artist.end}` : ""}` : ""].filter(Boolean),
    genres: artist?.genres ?? [],
    credits: [],
    seasons: [],
    albums: artist?.albums ?? [],
    trailer: null,
    collection: null,
  };
}

function partOf(parts: DiscoverPartStatus[], season?: number, album?: string): DiscoverPartStatus | undefined {
  return parts.find((part) => (season !== undefined ? part.number === season : part.foreignId === album));
}

/** Whether the request settings let specials be asked for; undefined when the answer does not say. */
function allowsSpecials(title: DiscoverTitle): boolean | undefined {
  return (title as DiscoverTitle & { allowSpecials?: boolean }).allowSpecials;
}

/** Whether seasons can be asked for one by one; they can when the answer does not say. */
function allowsSeasonChoice(title: DiscoverTitle): boolean {
  return (title as DiscoverTitle & { partialRequests?: boolean }).partialRequests !== false;
}

/** A version of a title in the library, and whether it is the one 4K requests go to. */
interface LibraryVersion {
  name: string;
  is4k: boolean;
}

/**
 * The versions the library has of a title. The answer names them when the server can delete the
 * files of some of them alone; undefined means that they go together or not at all.
 */
function libraryVersions(title: DiscoverTitle): LibraryVersion[] | undefined {
  return (title as DiscoverTitle & { libraryVersions?: LibraryVersion[] }).libraryVersions;
}

/**
 * Whether a server has the title in 4K and in no other form. An answer that does not tell of
 * other forms says only that there is one in 4K.
 */
function only4k(presence: DiscoverTitle["presence"][number]): boolean {
  return presence.is4k && (presence as typeof presence & { hasStandard?: boolean }).hasStandard !== true;
}

/**
 * Whether anything of a title can still be asked for: the title itself, or a season or album
 * nobody asked for yet. Specials count only where the settings let them be asked for.
 */
function canAskFor(title: DiscoverTitle, fourK = false): boolean {
  const specials = allowsSpecials(title);
  if (specials === true && title.parts.some((part) => part.number === 0 && (fourK ? part.availability4k : part.availability) === "unknown")) return true;
  const parts = specials === false ? title.parts.filter((part) => part.number !== 0) : title.parts;
  return requestable(title.status, fourK, parts);
}

function AvailabilityBadge({ availability, label }: { availability: MediaAvailability; label?: string }) {
  if (availability === "unknown") return null;
  return (
    <Badge tone={AVAILABILITY_TONE[availability]}>
      {label ? `${label}: ` : ""}
      {AVAILABILITY_LABEL[availability]}
    </Badge>
  );
}

/** What the request rules give this request when nothing is chosen by hand. */
function RulePreview({ title, fourK, userId }: { title: DiscoverTitle; fourK: boolean; userId: number | null }) {
  const preview = useQuery({
    queryKey: ["mediaRequest", "preview", title.mediaType, title.source, title.foreignId, fourK, userId],
    queryFn: () =>
      apiPost<MediaRequestPreview>("/request/preview", {
        mediaType: title.mediaType,
        source: title.source,
        foreignId: title.foreignId,
        is4k: fourK,
        ...(userId !== null ? { userId } : {}),
      }),
    retry: false,
  });
  const found = preview.data;
  if (!found) return null;
  return (
    <p className="text-sm text-ink-muted" role="status">
      {found.rule ? t("The rule “{name}” applies to this request.", { name: found.rule.name }) : t("No request rule applies to this request.")}{" "}
      {found.autoApprove ? t("It is approved at once.") : null}
    </p>
  );
}

/** Asking for a title: which seasons or albums, which version, and (for those who may) where it goes. */
function RequestDialog({ title, shown, fourK, onClose }: { title: DiscoverTitle; shown: Shown; fourK: boolean; onClose: () => void }) {
  const can = useCan();
  const advanced = can("REQUEST_ADVANCED", "MANAGE_REQUESTS");
  const manage = can("MANAGE_REQUESTS");
  const me = useMe();
  // Read anew each time the dialog opens: what is used of a limit changes with every request.
  const profile = useQuery({ queryKey: ["myProfile"], queryFn: ({ signal }) => apiGet<UserDetail>("/me/profile", signal), staleTime: 0 });
  const availabilityOf = (part: DiscoverPartStatus | undefined) => (part ? (fourK ? part.availability4k : part.availability) : "unknown");
  const open = (availability: MediaAvailability) => availability === "unknown";
  // One season that may not be requested makes the server refuse the whole request. Specials are
  // not offered when the settings refuse them, and only by hand when it is not known whether they do.
  const specials = allowsSpecials(title);
  const listed = shown.seasons.filter((season) => season.number !== 0 || specials !== false);
  const seasons = listed.filter((season) => (season.number !== 0 || specials === true) && open(availabilityOf(partOf(title.parts, season.number))));
  const albums = shown.albums.filter((album) => {
    const id = album.ids.musicbrainz;
    return id !== undefined && open(availabilityOf(partOf(title.parts, undefined, id)));
  });
  const [picked, setChosenSeasons] = useState<Set<number>>(() => new Set(seasons.filter((season) => season.number > 0).map((season) => season.number)));
  // Without a choice of seasons the server takes every one that is left.
  const choice = allowsSeasonChoice(title);
  const chosenSeasons = choice ? picked : new Set(seasons.map((season) => season.number));
  const [chosenAlbums, setChosenAlbums] = useState<Set<string>>(
    () => new Set(albums.filter((album) => (album.kind ?? "album").toLowerCase() === "album" && album.secondaryTypes.length === 0).map((album) => album.ids.musicbrainz ?? "")),
  );
  const [placement, setPlacement] = useState<Placement>({ rootFolderId: null, profileId: null, tags: [] });
  const [userId, setUserId] = useState<number | null>(null);
  const choices = useUserChoices(manage);
  const isSeries = title.mediaType === "series" || title.series !== null;
  const isArtist = title.artist !== null;
  const everySeason = seasons.every((season) => chosenSeasons.has(season.number));
  const nothing = (isSeries && chosenSeasons.size === 0) || (isArtist && chosenAlbums.size === 0);
  // The server holds a request to the requester's limit only when it is for oneself: a request
  // manager asking for someone else is not held to it.
  const quota = userId === null || userId === me.user.id ? profile.data?.quotas.find((one) => one.mediaType === title.mediaType && one.limit > 0) : undefined;
  const adding = isSeries ? chosenSeasons.size : isArtist ? chosenAlbums.size : 1;
  const left = quota ? Math.max(0, quota.limit - quota.used) : 0;
  const overQuota = quota !== undefined && Math.max(adding, 1) > left;

  const toast = useToast();
  const send = useAction(
    () =>
      apiPost<MediaRequestView>("/request", {
        mediaType: title.mediaType,
        source: title.source,
        foreignId: title.foreignId,
        is4k: fourK,
        seasons: isSeries && choice ? [...chosenSeasons].sort((a, b) => a - b) : [],
        albums: isArtist ? [...chosenAlbums] : [],
        ...(userId !== null ? { userId } : {}),
        ...(advanced ? { rootFolderId: placement.rootFolderId, profileId: placement.profileId, tags: placement.tags.length > 0 ? placement.tags : null } : {}),
      }),
    {
      refresh: ["mediaRequest", "discover"],
      done: (request) =>
        request.status === "failed" ? undefined : request.status === "pending" ? t("{name} was requested", { name: shown.name }) : t("{name} was requested and approved", { name: shown.name }),
      failed: t("{name} was not requested.", { name: shown.name }),
      onDone: (request) => {
        // Approved at once, but the library did not take it: the request is there and says why.
        if (request.status === "failed") toast.show("danger", [t("{name} was requested, but could not be added to the library.", { name: shown.name }), request.note].filter(Boolean).join(" "));
        onClose();
      },
    },
  );

  const toggle = <T,>(set: Set<T>, value: T, on: boolean) => {
    const next = new Set(set);
    if (on) next.add(value);
    else next.delete(value);
    return next;
  };

  return (
    <Dialog
      open
      title={fourK ? t("Request {name} in 4K", { name: shown.name }) : t("Request {name}", { name: shown.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" icon="inbox" busy={send.isPending} disabled={nothing || overQuota} onClick={() => send.mutate(undefined)}>
            {t("Request")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        <p className="text-sm text-ink-muted">{t("Into the version “{version}”.", { version: fourK ? title.fourKVersionName : title.versionName })}</p>
        {isSeries ? (
          <fieldset>
            <div className="mb-2 flex items-center justify-between gap-2">
              <legend className="text-sm font-medium">{t("Seasons")}</legend>
              {choice && seasons.length > 0 ? (
                <Button
                  variant="quiet"
                  onClick={() => setChosenSeasons(everySeason ? new Set() : new Set([...chosenSeasons, ...seasons.map((season) => season.number)]))}
                >
                  {everySeason ? t("None") : t("All")}
                </Button>
              ) : null}
            </div>
            {choice ? null : <p className="mb-2 text-sm text-ink-muted">{t("The whole series is requested: seasons cannot be chosen one by one.")}</p>}
            <ul className="divide-y divide-line rounded-lg border border-line">
              {listed.map((season) => {
                const part = partOf(title.parts, season.number);
                const availability = availabilityOf(part);
                const free = open(availability);
                return (
                  <li key={season.number}>
                    <label className="flex min-h-12 items-center gap-3 px-3 text-sm">
                      <input
                        type="checkbox"
                        className="size-5 accent-(--color-accent)"
                        disabled={!free || !choice}
                        checked={free && chosenSeasons.has(season.number)}
                        onChange={(event) => setChosenSeasons(toggle(chosenSeasons, season.number, event.target.checked))}
                      />
                      <span className="flex-1">
                        {season.number === 0 ? t("Specials") : (season.title ?? t("Season {number}", { number: season.number }))}
                        {season.episodeCount ? <span className="text-ink-muted">{" "}{tn("· one episode", "· {count} episodes", season.episodeCount)}</span> : null}
                      </span>
                      <AvailabilityBadge availability={availability} />
                    </label>
                  </li>
                );
              })}
            </ul>
          </fieldset>
        ) : null}
        {isArtist ? (
          <fieldset>
            <legend className="mb-2 text-sm font-medium">{t("Albums")}</legend>
            <ul className="max-h-80 divide-y divide-line overflow-y-auto rounded-lg border border-line">
              {shown.albums.map((album) => {
                const id = album.ids.musicbrainz ?? "";
                const availability = availabilityOf(partOf(title.parts, undefined, id));
                const free = id !== "" && open(availability);
                return (
                  <li key={id || album.title}>
                    <label className="flex min-h-12 items-center gap-3 px-3 text-sm">
                      <input
                        type="checkbox"
                        className="size-5 accent-(--color-accent)"
                        disabled={!free}
                        checked={free && chosenAlbums.has(id)}
                        onChange={(event) => setChosenAlbums(toggle(chosenAlbums, id, event.target.checked))}
                      />
                      <span className="flex-1">
                        {album.title}
                        <span className="text-ink-muted"> · {[album.releaseDate?.slice(0, 4), album.kind, ...album.secondaryTypes].filter(Boolean).join(" · ")}</span>
                      </span>
                      <AvailabilityBadge availability={availability} />
                    </label>
                  </li>
                );
              })}
            </ul>
          </fieldset>
        ) : null}
        {manage ? (
          <SelectField label={t("Request for")} help={choices.note} value={userId === null ? "" : String(userId)} onChange={(event) => setUserId(event.target.value === "" ? null : Number(event.target.value))}>
            <option value="">{t("Myself")}</option>
            {choices.users.map((user) => (
              <option key={user.id} value={user.id}>
                {user.displayName}
              </option>
            ))}
          </SelectField>
        ) : null}
        {quota ? (
          <div className="text-sm">
            <p className="text-ink-muted">
              {t("{used} of {limit} in {days} days used.", { used: quota.used, limit: quota.limit, days: quota.days })}
              {isSeries ? " " + t("Each season counts as one.") : isArtist ? " " + t("Each album counts as one.") : ""}
            </p>
            {overQuota ? (
              <p className="mt-1 text-danger" role="alert">
                {left === 0 ? t("The limit is reached: nothing more can be requested for now.") : t("Too many are chosen: {adding} chosen, {left} left.", { adding, left })}
              </p>
            ) : null}
          </div>
        ) : null}
        {advanced ? (
          <details className="rounded-lg border border-line p-3">
            <summary className="min-h-8 cursor-pointer text-sm font-medium">{t("Where it goes")}</summary>
            <div className="mt-3 flex flex-col gap-3">
              <RulePreview title={title} fourK={fourK} userId={userId} />
              <PlacementFields mediaType={title.mediaType} value={placement} onChange={setPlacement} />
            </div>
          </details>
        ) : null}
      </div>
    </Dialog>
  );
}

function CastShelf({ credits }: { credits: Credit[] }) {
  const cast = credits.filter((credit) => credit.kind === "cast").slice(0, 24);
  if (cast.length === 0) return null;
  return (
    <Shelf title={t("Cast")}>
      {cast.map((credit) => {
        const id = credit.ids.tmdb ?? Object.values(credit.ids)[0];
        const picture = pictureOf(credit.images, 250, "headshot");
        const body = (
          <>
            <div className="aspect-square overflow-hidden rounded-full bg-surface-raised">
              {picture ? <img src={picture} alt="" loading="lazy" className="size-full object-cover" /> : <Icon name="user" className="m-auto mt-6 size-10 text-ink-muted" />}
            </div>
            <p className="mt-2 line-clamp-2 text-sm font-medium">{credit.name}</p>
            {credit.character ? <p className="line-clamp-2 text-xs text-ink-muted">{credit.character}</p> : null}
          </>
        );
        return id ? (
          <Link key={`${credit.name}:${credit.character ?? ""}`} to="/discover/person/$id" params={{ id }} className="w-24 shrink-0 snap-start text-center sm:w-28">
            {body}
          </Link>
        ) : (
          <div key={`${credit.name}:${credit.character ?? ""}`} className="w-24 shrink-0 snap-start text-center sm:w-28">
            {body}
          </div>
        );
      })}
    </Shelf>
  );
}

function Watchlist({ title, name }: { title: DiscoverTitle; name: string }) {
  const watchlist = useQuery(myWatchlistQuery());
  const entry = watchlist.data?.find((one) => one.mediaType === title.mediaType && one.foreignId === title.foreignId);
  const add = useAction(() => apiPost("/me/watchlist", { mediaType: title.mediaType, source: title.source, foreignId: title.foreignId, title: name }), {
    refresh: ["userWatchlist"],
    done: () => t("{name} is on your watchlist", { name }),
    failed: t("{name} was not put on your watchlist.", { name }),
  });
  const remove = useAction((id: number) => apiDelete(`/me/watchlist/${id}`), {
    refresh: ["userWatchlist"],
    done: () => t("{name} is off your watchlist", { name }),
    failed: t("{name} was not taken off your watchlist.", { name }),
  });
  if (!watchlist.data) return null;
  return entry ? (
    <Button icon="star" busy={remove.isPending} onClick={() => remove.mutate(entry.id)}>
      {t("On your watchlist")}
    </Button>
  ) : (
    <Button icon="star" busy={add.isPending} onClick={() => add.mutate(undefined)}>
      {t("Watchlist")}
    </Button>
  );
}

/** Where a trailer opens: the YouTube address of the settings, followed by the video id. */
function trailerUrl(trailer: string, youtube: string): string {
  const id = /^https?:\/\//.test(trailer) ? (/(?:v=|youtu\.be\/|embed\/)([\w-]{6,})/.exec(trailer)?.[1] ?? null) : trailer;
  if (id === null) return trailer;
  return `${youtube || "https://www.youtube.com/watch?v="}${id}`;
}

const RATING_SOURCE: Record<string, string> = { imdb: t("IMDb"), rottenTomatoes: t("Rotten Tomatoes"), metacritic: t("Metacritic") };

/** The ratings of a film or series on IMDb, Rotten Tomatoes and Metacritic, when the metadata settings have an OMDb key. */
function Ratings({ title }: { title: DiscoverTitle }) {
  const ratings = useQuery({
    queryKey: ["discover", "ratings", title.mediaType, title.source, title.foreignId],
    queryFn: ({ signal }) =>
      apiGet<ExternalRatings>(`/discover/title/${encodeURIComponent(title.mediaType)}/${encodeURIComponent(title.foreignId)}/ratings?source=${encodeURIComponent(title.source)}`, signal),
    retry: false,
    staleTime: 60 * 60_000,
  });
  const found = ratings.data?.ratings ?? [];
  if (found.length === 0) return null;
  return (
    <div className="rounded-xl border border-line bg-surface p-4">
      <h2 className="mb-2 font-medium">{t("Ratings")}</h2>
      <ul className="flex flex-col gap-1">
        {found.map((rating) => (
          <li key={rating.source} className="flex items-center justify-between gap-3">
            {rating.url ? (
              <a href={rating.url} target="_blank" rel="noreferrer noopener" className="text-accent hover:underline">
                {RATING_SOURCE[rating.source] ?? rating.source}
              </a>
            ) : (
              <span>{RATING_SOURCE[rating.source] ?? rating.source}</span>
            )}
            <span className="font-medium">{rating.value}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

const MARKS: MediaAvailability[] = ["available", "partiallyAvailable", "processing", "pending", "deleted"];

/** For those who manage requests: the status set by hand, clearing what is known, deleting the files. */
function ManageTitle({ title, name, inLibrary }: { title: DiscoverTitle; name: string; inLibrary: boolean }) {
  const [status, setStatus] = useState<MediaAvailability>("available");
  const [fourK, setFourK] = useState(false);
  const [confirm, setConfirm] = useState<"clear" | "files" | null>(null);
  // What deleting the files takes and leaves, when the server tells the versions apart.
  const held = libraryVersions(title);
  const namesOf = (is4k: boolean) => (held ?? []).filter((one) => one.is4k === is4k).map((one) => one.name).join(", ");
  const going = namesOf(fourK);
  const staying = namesOf(!fourK);
  const target = { mediaType: title.mediaType, source: title.source, foreignId: title.foreignId };
  const query = new URLSearchParams({ ...target, is4k: String(fourK) }).toString();
  const mark = useAction((to: MediaAvailability) => apiPost("/media/status", { ...target, status: to, is4k: fourK }), {
    refresh: ["discover", "mediaStatusMark"],
    done: (_, to) => (to === "unknown" ? t("The status set by hand was cleared") : t("{name} is marked {status}", { name, status: AVAILABILITY_LABEL[to] })),
    failed: t("The status was not set."),
  });
  const clear = useAction(() => apiDelete(`/media?${query}`), {
    refresh: ["discover", "mediaRequest", "mediaStatusMark"],
    done: () => t("What was known of {name} was cleared", { name }),
    failed: t("It was not cleared."),
  });
  const files = useAction((of: { is4k: boolean; versions: string | null }) => apiDelete(`/media/file?${new URLSearchParams({ ...target, is4k: String(of.is4k) }).toString()}`), {
    refresh: ["discover", "mediaStatusMark"],
    done: (_, of) => (of.versions !== null ? t("The files of {name} ({versions}) were deleted", { name, versions: of.versions }) : t("The files of {name} were deleted", { name })),
    failed: t("The files were not deleted."),
  });
  return (
    <section className="rounded-xl border border-line bg-surface p-4">
      <h2 className="mb-2 font-medium">{t("Manage")}</h2>
      <div className="flex flex-col gap-3">
        <SelectField label={t("Mark as")} value={status} onChange={(event) => setStatus(event.target.value as MediaAvailability)}>
          {MARKS.map((one) => (
            <option key={one} value={one}>
              {AVAILABILITY_LABEL[one]}
            </option>
          ))}
        </SelectField>
        {title.fourKVersionName !== null || held?.some((one) => one.is4k) ? (
          <label className="flex min-h-11 items-center gap-3">
            <input type="checkbox" className="size-5 accent-(--color-accent)" checked={fourK} onChange={(event) => setFourK(event.target.checked)} />
            {t("The 4K version")}
          </label>
        ) : null}
        <div className="flex flex-wrap gap-2">
          <Button busy={mark.isPending} onClick={() => mark.mutate(status)}>
            {t("Mark")}
          </Button>
          <Button variant="quiet" onClick={() => mark.mutate("unknown")}>
            {t("Clear the mark")}
          </Button>
        </div>
        <Button variant="quiet" icon="trash" busy={clear.isPending} onClick={() => setConfirm("clear")}>
          {t("Clear requests and marks")}
        </Button>
        {inLibrary ? (
          <Button variant="danger" icon="trash" busy={files.isPending} disabled={held !== undefined && going === ""} onClick={() => setConfirm("files")}>
            {t("Delete the files")}
          </Button>
        ) : null}
      </div>
      <ConfirmDialog
        open={confirm !== null}
        title={confirm !== "files" ? t("Clear requests and marks?") : held === undefined || staying !== "" ? t("Delete the files?") : t("Delete the files of every version?")}
        confirmLabel={confirm === "files" ? t("Delete") : t("Clear")}
        destructive
        onConfirm={() => {
          if (confirm === "files") files.mutate({ is4k: fourK, versions: staying !== "" ? going : null });
          else clear.mutate(undefined);
          setConfirm(null);
        }}
        onClose={() => setConfirm(null)}
      >
        <p>
          {confirm !== "files"
            ? t("Every request for {name} and every status set by hand are removed. The library and the blocklist stay.", { name })
            : staying !== ""
              ? t("This part of {name} is deleted from the library with its files and no longer tracked: {versions}. This stays: {others}.", { name, versions: going, others: staying })
              : held === undefined
                ? t("The files of {name} are deleted from the library, and it is no longer tracked. Its versions cannot be deleted one by one here: either all of them go, or nothing is deleted.", { name })
                : t("The files of {name} are deleted from the library in every version, and it is no longer tracked.", { name })}
        </p>
      </ConfirmDialog>
    </section>
  );
}

function TitleView({ title }: { title: DiscoverTitle }) {
  const me = useMe();
  const can = useCan();
  const status = useQuery(authStatusQuery());
  const shown = shownOf(title);
  usePageTitle(shown.name, t("Discover"));
  const [dialog, setDialog] = useState<"request" | "request4k" | "issue" | null>(null);
  const mediaTypes = useQuery(mediaTypesQuery());
  const area = mediaTypes.data?.find((type) => type.id === title.mediaType)?.area;
  const kind = title.movie ? "MOVIE" : title.series ? "TV" : "MUSIC";
  const mayRequest =
    kind === "MOVIE" ? can("REQUEST", "REQUEST_MOVIE") : kind === "TV" ? can("REQUEST", "REQUEST_TV") : can("REQUEST", "REQUEST_MUSIC");
  const mayRequest4k = title.fourKVersionName !== null && (kind === "MOVIE" ? can("REQUEST_4K", "REQUEST_4K_MOVIE") : kind === "TV" ? can("REQUEST_4K", "REQUEST_4K_TV") : false);
  const backdrop = pictureOf(shown.images, undefined, "fanart", "banner");
  const poster = pictureOf(shown.images, 500, title.artist ? "thumb" : "poster", "poster", "cover", "thumb");
  const logo = pictureOf(shown.images, 70, "logo");
  const available = title.status.availability === "available" || title.status.availability === "partiallyAvailable";
  const block = useAction(() => apiPost("/request/blocklist", { mediaType: title.mediaType, source: title.source, foreignId: title.foreignId, title: shown.name }), {
    refresh: ["mediaRequestBlock", "discover"],
    done: () => t("{name} is on the request blocklist", { name: shown.name }),
    failed: t("{name} was not put on the request blocklist.", { name: shown.name }),
  });
  const playable = title.presence.filter((presence) => presence.link);
  const isMovieOrSeries = title.movie !== null || title.series !== null;
  const tmdb = title.source === "tmdb" ? title.foreignId : (title.movie?.ids.tmdb ?? title.series?.ids.tmdb);
  const media = title.movie ? "movie" : "series";

  return (
    <article>
      <header className="relative -mx-4 -mt-6 mb-8 overflow-hidden sm:-mx-6">
        {backdrop ? <img src={backdrop} alt="" className="absolute inset-0 size-full object-cover" /> : <div className="absolute inset-0 bg-surface" />}
        <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/80 to-canvas/20" />
        <div className="relative flex flex-col gap-6 px-4 pt-28 pb-6 sm:flex-row sm:items-end sm:px-6 sm:pt-56">
          {poster ? (
            <img src={poster} alt="" className={`w-36 shrink-0 rounded-xl object-cover shadow-2xl ring-1 ring-line sm:w-52 ${title.artist ? "aspect-square" : "aspect-[2/3]"}`} />
          ) : null}
          <div className="min-w-0 flex-1">
            <div className="mb-2 flex flex-wrap gap-2">
              <AvailabilityBadge availability={title.status.availability} />
              {title.fourKVersionName ? <AvailabilityBadge availability={title.status.availability4k} label={t("4K")} /> : null}
              {title.blocklisted ? <Badge tone="danger">{t("On the request blocklist")}</Badge> : null}
              {title.openIssues > 0 ? <Badge tone="warn">{title.openIssues === 1 ? t("1 open issue") : t("{openIssues} open issues", { openIssues: title.openIssues })}</Badge> : null}
            </div>
            {logo ? <img src={logo} alt="" className="mb-2 h-14 w-auto max-w-full object-contain object-left sm:h-20" /> : null}
            <h1 className={logo ? "sr-only" : "text-3xl font-bold tracking-tight sm:text-5xl"}>{shown.name}</h1>
            {shown.facts.length > 0 ? <p className="mt-2 text-ink-muted">{shown.facts.join(" · ")}</p> : null}
            {shown.genres.length > 0 ? <p className="mt-1 text-sm text-ink-muted">{shown.genres.join(", ")}</p> : null}
            <div className="mt-5 flex flex-wrap gap-2">
              {playable.map((presence) => (
                <a
                  key={`${presence.serverId}:${presence.is4k}`}
                  href={presence.link ?? undefined}
                  target="_blank"
                  rel="noreferrer noopener"
                  className="inline-flex min-h-11 items-center gap-2 rounded-lg bg-ok px-4 text-sm font-semibold text-canvas hover:opacity-90"
                >
                  <Icon name="play" className="size-5" />
                  {t("Play on {serverName}", { serverName: presence.serverName })}
                  {only4k(presence) ? " " + t("(4K)") : ""}
                </a>
              ))}
              {mayRequest && !title.blocklisted && canAskFor(title) ? (
                <Button variant="primary" icon="inbox" onClick={() => setDialog("request")}>
                  {title.status.availability === "unknown" || title.status.availability === "deleted" ? t("Request") : t("Request more")}
                </Button>
              ) : null}
              {mayRequest4k && !title.blocklisted && canAskFor(title, true) ? (
                <Button icon="inbox" onClick={() => setDialog("request4k")}>
                  {t("Request in 4K")}
                </Button>
              ) : null}
              {can("CREATE_ISSUES") && (available || title.presence.length > 0 || title.status.titleId !== null) ? (
                <Button icon="flag" onClick={() => setDialog("issue")}>
                  {t("Report an issue")}
                </Button>
              ) : null}
              <Watchlist title={title} name={shown.name} />
              {title.status.titleId !== null && area && can("MANAGE_SETTINGS") ? (
                <Link
                  to="/$area/$titleId"
                  params={{ area, titleId: String(title.status.titleId) }}
                  className="inline-flex min-h-11 items-center gap-2 rounded-lg border border-line bg-surface-raised px-4 text-sm hover:bg-line"
                >
                  <Icon name="library" className="size-5" />
                  {t("In the library")}
                </Link>
              ) : null}
              {can("MANAGE_BLOCKLIST") && !title.blocklisted ? (
                <Button variant="quiet" icon="shield" busy={block.isPending} onClick={() => block.mutate(undefined)}>
                  {t("Blocklist")}
                </Button>
              ) : null}
            </div>
          </div>
        </div>
      </header>

      {title.stale ? <Banner tone="warn" title={t("Some of this is from the cache: the provider could not be reached.")} /> : null}

      <div className="grid gap-8 lg:grid-cols-[1fr_18rem]">
        <div className="min-w-0">
          {shown.tagline ? <p className="mb-2 text-lg text-ink-muted italic">{shown.tagline}</p> : null}
          {shown.overview ? <p className="max-w-3xl whitespace-pre-line">{shown.overview}</p> : <p className="text-ink-muted">{t("There is no overview.")}</p>}
          {title.requests.length > 0 ? (
            <section className="mt-8">
              <h2 className="mb-3 text-lg font-semibold">{t("Requests")}</h2>
              <div className="flex flex-col gap-3">
                {title.requests.map((request) => (
                  <RequestCard key={request.id} request={request} showTitle={false} />
                ))}
              </div>
            </section>
          ) : null}
        </div>
        <aside className="flex flex-col gap-4 text-sm">
          {shown.collection ? (
            <Link to="/discover/collection/$id" params={{ id: shown.collection.id }} className="rounded-xl border border-line bg-surface p-4 hover:border-accent">
              <span className="text-xs text-ink-muted uppercase">{t("Part of")}</span>
              <span className="block font-medium">{shown.collection.name}</span>
            </Link>
          ) : null}
          {shown.trailer ? (
            <a href={trailerUrl(shown.trailer, status.data?.youtubeUrl ?? "")} target="_blank" rel="noreferrer noopener" className="inline-flex items-center gap-2 text-accent hover:underline">
              <Icon name="play" className="size-4" />
              {t("Trailer")}
            </a>
          ) : null}
          {isMovieOrSeries ? <Ratings title={title} /> : null}
          {title.presence.length > 0 ? (
            <div className="rounded-xl border border-line bg-surface p-4">
              <h2 className="mb-2 font-medium">{t("On the media servers")}</h2>
              <ul className="flex flex-col gap-2">
                {title.presence.map((presence) => (
                  <li key={`${presence.serverId}:${presence.externalId}`}>
                    {presence.serverName}
                    {only4k(presence) ? " " + t("(4K)") : ""}
                    <span className="text-ink-muted">{presence.playCount > 0 ? " " + t("· played {playCount}×", { playCount: presence.playCount }) : ""}</span>
                  </li>
                ))}
              </ul>
            </div>
          ) : null}
          {me.user.permissions === 0 ? <p className="text-ink-muted">{t("Your account may not request anything yet.")}</p> : null}
          {can("MANAGE_REQUESTS") ? <ManageTitle title={title} name={shown.name} inLibrary={title.status.titleId !== null} /> : null}
        </aside>
      </div>

      {shown.seasons.length > 0 ? (
        <section className="mt-10">
          <h2 className="mb-3 text-lg font-semibold">{t("Seasons")}</h2>
          <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
            {shown.seasons.map((season) => {
              const part = partOf(title.parts, season.number);
              return (
                <li key={season.number} className="flex min-h-12 flex-wrap items-center gap-3 px-4 py-2">
                  <span className="flex-1 font-medium">{season.number === 0 ? t("Specials") : (season.title ?? t("Season {number}", { number: season.number }))}</span>
                  <span className="text-sm text-ink-muted">
                    {[season.airDate?.slice(0, 4), season.episodeCount ? tn("One episode", "{count} episodes", season.episodeCount) : null].filter(Boolean).join(" · ")}
                  </span>
                  {part ? <AvailabilityBadge availability={part.availability} /> : null}
                  {part && title.fourKVersionName ? <AvailabilityBadge availability={part.availability4k} label={t("4K")} /> : null}
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      {shown.albums.length > 0 ? (
        <section className="mt-10">
          <h2 className="mb-3 text-lg font-semibold">{t("Albums")}</h2>
          <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
            {shown.albums.map((album) => {
              const part = partOf(title.parts, undefined, album.ids.musicbrainz);
              return (
                <li key={album.ids.musicbrainz ?? album.title} className="flex min-h-12 flex-wrap items-center gap-3 px-4 py-2">
                  <span className="flex-1 font-medium">{album.title}</span>
                  <span className="text-sm text-ink-muted">{[album.releaseDate?.slice(0, 4), album.kind, ...album.secondaryTypes].filter(Boolean).join(" · ")}</span>
                  {part ? <AvailabilityBadge availability={part.availability} /> : null}
                </li>
              );
            })}
          </ul>
        </section>
      ) : null}

      <div className="mt-10 flex flex-col gap-10">
        <CastShelf credits={shown.credits} />
        {isMovieOrSeries && tmdb ? (
          <>
            <PosterShelf title={t("Recommended")} params={{ media, list: "recommendations", id: tmdb }} />
            <PosterShelf title={t("Similar")} params={{ media, list: "similar", id: tmdb }} />
          </>
        ) : null}
      </div>

      {dialog === "request" || dialog === "request4k" ? <RequestDialog title={title} shown={shown} fourK={dialog === "request4k"} onClose={() => setDialog(null)} /> : null}
      {dialog === "issue" ? (
        <ReportIssueDialog
          mediaType={title.mediaType}
          source={title.source}
          foreignId={title.foreignId}
          name={shown.name}
          seasons={shown.seasons.map((season) => season.number)}
          fourK={title.fourKVersionName !== null}
          onClose={() => setDialog(null)}
        />
      ) : null}
    </article>
  );
}

/** A title's request page: everything about it, what of it is there, and asking for it. */
export function TitleRequestPage() {
  const { mediaType, id } = useParams({ from: "/discover/title/$mediaType/$id" });
  const { source } = useSearch({ from: "/discover/title/$mediaType/$id" });
  const title = useQuery(discoverTitleQuery(mediaType, id, source || undefined));
  // Another title is another view: the router keeps the component, and with it the open dialog
  // and what was chosen there.
  return (
    <QueryView query={title} loading={t("Loading the title")} failure={t("The title could not be loaded.")}>
      {(data) => <TitleView key={`${mediaType}:${source}:${id}`} title={data} />}
    </QueryView>
  );
}

