import { useQueries } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useRef, useState } from "react";
import { AVAILABILITY_LABEL, type DiscoverListParams, discoverListQuery, mediaTypeOf, pictureOf } from "@/lib/requests";
import type { DiscoverEntry, DiscoverHit, DiscoverMediaStatus, DiscoverResults } from "@/lib/shapes";
import { IconButton, Spinner } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Icon } from "@/ui/Icon";
import { t } from "@/lib/i18n";

const AVAILABILITY_DOT: Record<string, string> = {
  pending: "bg-warn",
  processing: "bg-accent",
  partiallyAvailable: "bg-ok",
  available: "bg-ok",
  blocklisted: "bg-danger",
};

/** The mark on a poster: requested, processing, available. */
function StatusMark({ status }: { status: DiscoverMediaStatus }) {
  const availability = status.availability !== "unknown" ? status.availability : status.availability4k;
  if (availability === "unknown") return null;
  const label = AVAILABILITY_LABEL[availability];
  return (
    <span className="ms-auto inline-flex max-w-full items-center gap-1 rounded-full bg-black/75 px-2 py-0.5 text-xs font-medium text-white backdrop-blur" title={label}>
      <span className={cn("size-2 shrink-0 rounded-full", AVAILABILITY_DOT[availability])} />
      {availability === "available" ? <Icon name="check" className="size-3 shrink-0" /> : null}
      <span className={availability === "available" ? "sr-only" : "min-w-0 truncate"}>{label}</span>
    </span>
  );
}

/** Where an entry of Discover leads: a title's request page, a person, a collection. */
export function EntryLink({ hit, status, className, children }: { hit: DiscoverHit; status?: DiscoverMediaStatus; className?: string; children: ReactNode }) {
  const id = hit.ids[hit.source] ?? Object.values(hit.ids)[0] ?? "";
  if (hit.media === "person") {
    return (
      <Link to="/discover/person/$id" params={{ id }} className={className}>
        {children}
      </Link>
    );
  }
  if (hit.media === "collection") {
    return (
      <Link to="/discover/collection/$id" params={{ id }} className={className}>
        {children}
      </Link>
    );
  }
  const mediaType = mediaTypeOf(hit.media, status) ?? "movie";
  return (
    <Link to="/discover/title/$mediaType/$id" params={{ mediaType, id }} search={{ source: hit.source }} className={className}>
      {children}
    </Link>
  );
}

const MEDIA_LABEL: Record<string, string> = { movie: t("Film"), series: t("Series"), person: t("Person"), collection: t("Collection"), artist: t("Artist") };

/** One title as a poster, with its year, kind and marks. */
export function PosterCard({ entry, className }: { entry: DiscoverEntry; className?: string }) {
  const poster = pictureOf(entry.images, 360, entry.media === "person" ? "headshot" : "poster", "poster", "cover", "thumb", "headshot");
  return (
    <EntryLink hit={entry} status={entry.status} className={cn("group block shrink-0 snap-start focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent", className)}>
      <div className="relative aspect-[2/3] overflow-hidden rounded-xl bg-surface-raised shadow-md ring-1 ring-line transition group-hover:ring-2 group-hover:ring-accent">
        {poster ? <img src={poster} alt="" loading="lazy" className="peer size-full object-cover transition duration-300 group-hover:scale-105" /> : null}
        <div className={cn("absolute inset-0 items-center justify-center p-3 text-center text-sm text-ink-muted", poster ? "hidden peer-data-missing:flex" : "flex")}>{entry.title}</div>
        {/* What it is in one corner and how it stands in the other; below each other where a poster is too narrow for both. */}
        <div className="absolute inset-x-2 top-2 flex flex-wrap items-start gap-1">
          <span className="max-w-full truncate rounded-full bg-black/75 px-2 py-0.5 text-[0.7rem] font-medium tracking-wide text-white uppercase">{MEDIA_LABEL[entry.media] ?? entry.media}</span>
          <StatusMark status={entry.status} />
        </div>
        <div className="absolute inset-x-0 bottom-0 bg-linear-to-t from-black/90 via-black/60 to-transparent p-2 pt-8 opacity-0 transition group-hover:opacity-100 group-focus-visible:opacity-100">
          {entry.overview ? <p className="line-clamp-4 text-xs text-white/90">{entry.overview}</p> : null}
        </div>
      </div>
      <p className="mt-2 line-clamp-2 text-sm leading-tight font-medium">{entry.title}</p>
      <p className="text-xs text-ink-muted">{entry.year ?? entry.knownForDepartment ?? " "}</p>
    </EntryLink>
  );
}

/** A row that scrolls sideways, with buttons to page it on a wide screen. */
export function Shelf({ title, link, children, busy = false }: { title: string; link?: ReactNode; children: ReactNode; busy?: boolean }) {
  const strip = useRef<HTMLDivElement>(null);
  const page = (direction: 1 | -1) => {
    const element = strip.current;
    if (element) element.scrollBy({ left: direction * element.clientWidth * 0.85, behavior: "smooth" });
  };
  return (
    <section className="flex flex-col gap-3" aria-label={title}>
      <div className="flex items-center justify-between gap-3">
        <h2 className="flex items-center gap-2 text-lg font-semibold">
          {title}
          {busy ? <Spinner /> : null}
        </h2>
        <div className="flex items-center gap-1">
          {link}
          <span className="hidden sm:inline-flex">
            <IconButton icon="back" label={t("Back in {title}", { title })} onClick={() => page(-1)} />
            <IconButton icon="forward" label={t("On in {title}", { title })} onClick={() => page(1)} />
          </span>
        </div>
      </div>
      <div ref={strip} className="-mx-4 flex snap-x gap-3 overflow-x-auto scroll-px-4 px-4 pb-2 sm:-mx-6 sm:scroll-px-6 sm:px-6" data-scrolls-sideways="">
        {children}
      </div>
    </section>
  );
}

/** What an entry is known by among others: a film and a series may carry the same number. */
const keyOf = (entry: DiscoverEntry) => `${entry.media}:${entry.source}:${Object.values(entry.ids).join(",")}`;

/** The entries of the pages, each once, and how many pages at the end brought nothing new. */
export function gather(pages: DiscoverResults[]): { entries: DiscoverEntry[]; barren: number } {
  const seen = new Set<string>();
  const entries: DiscoverEntry[] = [];
  let barren = 0;
  for (const page of pages) {
    const before = entries.length;
    for (const entry of page.results) {
      const key = keyOf(entry);
      if (seen.has(key)) continue;
      seen.add(key);
      entries.push(entry);
    }
    barren = entries.length > before ? 0 : barren + 1;
  }
  return { entries, barren };
}

/** How many posters fill a row, and how many pages are read for them at most. */
const ROW_ENTRIES = 12;
const ROW_PAGES = 5;

/**
 * The entries of a row. The settings can leave out much of a page, or all of it, so the next
 * pages are read as well until there are enough to fill the row.
 */
function useRow(params: DiscoverListParams) {
  const [pages, setPages] = useState(1);
  const reads = useQueries({ queries: Array.from({ length: pages }, (_, index) => discoverListQuery(params, index + 1)) });
  const { entries } = gather(reads.flatMap((read) => (read.data ? [read.data] : [])));
  const last = reads[pages - 1]?.data;
  const goOn = last !== undefined && entries.length < ROW_ENTRIES && last.page < last.totalPages && pages < ROW_PAGES;
  if (goOn) setPages(pages + 1);
  const error = reads.find((read) => read.error && !read.data)?.error;
  return { entries, error, reading: goOn || reads.some((read) => read.isPending) };
}

/** A row of posters from one list. */
export function PosterShelf({
  title,
  params,
  link,
  empty,
}: {
  title: string;
  params: DiscoverListParams;
  link?: ReactNode;
  empty?: string;
}) {
  const { entries, error, reading } = useRow(params);
  if (entries.length === 0 && !reading) {
    // A row without entries says so when a page of it failed; otherwise there is nothing to show.
    const said = error ? t("This row could not be loaded: {message}", { message: error.message }) : empty;
    if (!said) return null;
    return (
      <Shelf title={title} link={link}>
        <p className="py-6 text-sm text-ink-muted">{said}</p>
      </Shelf>
    );
  }
  return (
    <Shelf title={title} link={link} busy={reading}>
      {entries.length > 0
        ? entries.map((entry) => <PosterCard key={keyOf(entry)} entry={entry} className="w-32 sm:w-40" />)
        : Array.from({ length: 8 }, (_, index) => <div key={index} className="aspect-[2/3] w-32 shrink-0 animate-pulse rounded-xl bg-surface-raised sm:w-40" />)}
    </Shelf>
  );
}

/** Posters in a grid that fills the width. */
export function PosterGrid({ entries }: { entries: DiscoverEntry[] }) {
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(8rem,1fr))] gap-4 sm:grid-cols-[repeat(auto-fill,minmax(10rem,1fr))]">
      {entries.map((entry) => (
        <PosterCard key={keyOf(entry)} entry={entry} />
      ))}
    </div>
  );
}

/** A tile with a name on it, for genres, studios and networks. */
export function NameTile({ name, picture, to }: { name: string; picture?: string | undefined; to: ReactNode }) {
  return (
    <div className="relative flex h-24 w-44 shrink-0 snap-start items-center justify-center overflow-hidden rounded-xl bg-linear-to-br from-accent/40 to-surface-raised ring-1 ring-line sm:h-28 sm:w-52">
      {picture ? <img src={picture} alt="" loading="lazy" className="absolute inset-0 size-full object-cover opacity-40" /> : null}
      <span className="relative px-3 text-center text-base font-semibold drop-shadow">{name}</span>
      {to}
    </div>
  );
}
