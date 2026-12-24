import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { Hit, MediaSources, MediaTypeDescriptor } from "@/lib/api-types";
import { imageSrc, metadataMediaTypesQuery, metadataSearchQuery, pickImage, primaryId, staleNote } from "@/lib/metadata";
import { usePageTitle } from "@/lib/usePageTitle";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { SearchBox } from "@/ui/SearchBox";
import { AreaUnknown, useArea } from "./Library";
import { useInLibrary } from "./useInLibrary";
import { NotFound } from "./NotFound";
import { t, tn } from "@/lib/i18n";
import { moduleOf } from "@/app/media/registry";

/** A poster, cover or picture of a person, or the media type's sign where there is none. */
export function Artwork({ src, alt, icon, className }: { src: string | undefined; alt: string; icon: string; className?: string }) {
  // It may still come: a picture that failed is asked for again (`askAgainForPictures`).
  const [failed, setFailed] = useState<string>();
  return (
    <div className={`relative overflow-hidden rounded-lg bg-line/40 ${className ?? ""}`}>
      {src ? (
        <img
          src={src}
          alt={alt}
          loading="lazy"
          decoding="async"
          onError={() => setFailed(src)}
          onLoad={() => setFailed(undefined)}
          className="absolute inset-0 size-full object-cover"
        />
      ) : null}
      {!src || failed === src ? (
        <div className="absolute inset-0 flex items-center justify-center text-ink-muted">
          <Icon name={icon} className="size-10" />
        </div>
      ) : null}
    </div>
  );
}

/**
 * One answer of the providers, as a picture with its name, leading to all they know of it, or
 * to the title in the library when it is there already.
 */
export function HitCard({ hit, type, album, titleId, className = "flex flex-col" }: { hit: Hit; type: MediaTypeDescriptor; album: boolean; titleId?: number | undefined; className?: string }) {
  const target = primaryId(hit.source, hit.ids);
  const poster = pickImage(hit.images, "poster", "cover", "thumb", "fanart");
  const square = moduleOf(type).artwork === "square";
  const line = [hit.year ?? hit.date, hit.artist, hit.kind, hit.country].filter((part) => part !== null && part !== undefined && part !== "").join(" · ");
  const body = (
    <>
      <Artwork src={poster ? imageSrc(poster, 360) : undefined} alt="" icon={type.icon} className={square ? "aspect-square" : "aspect-[2/3]"} />
      <div className="mt-2 min-w-0">
        <p className="line-clamp-2 font-medium">{hit.title}</p>
        {hit.disambiguation ? <p className="truncate text-sm text-ink-muted">{hit.disambiguation}</p> : null}
        {line ? <p className="truncate text-sm text-ink-muted">{line}</p> : null}
        {titleId !== undefined ? (
          <p className="mt-1">
            <Badge tone="ok">{t("In the library")}</Badge>
          </p>
        ) : null}
      </div>
    </>
  );
  if (titleId !== undefined) {
    return (
      <li className={className}>
        <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(titleId) }} className="group rounded-lg focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent">
          {body}
        </Link>
      </li>
    );
  }
  if (!target) return <li className={className}>{body}</li>;
  return (
    <li className={className}>
      {album ? (
        <Link
          to="/$area/album/$source/$id"
          params={{ area: type.area, source: target.source, id: target.id }}
          className="group rounded-lg focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent"
        >
          {body}
        </Link>
      ) : (
        <Link
          to="/$area/metadata/$source/$id"
          params={{ area: type.area, source: target.source, id: target.id }}
          className="group rounded-lg focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-accent"
        >
          {body}
        </Link>
      )}
    </li>
  );
}

function Results({ type, sources, term, scope }: { type: MediaTypeDescriptor; sources: MediaSources; term: string; scope: "title" | "item" }) {
  const results = useQuery({ ...metadataSearchQuery(sources.id, { term, scope }), enabled: term !== "" });
  // The library holds artists, not albums, so only a search for titles is looked up there.
  const library = useInLibrary(scope === "title" ? type.id : undefined, term);
  if (term === "") {
    return (
      <EmptyState icon="search" title={t("Find {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })}>
        {t("Search the providers of {plural} by name. What they know is kept, so it can be shown when they cannot be reached.", { plural: type.plural.toLowerCase() })}
      </EmptyState>
    );
  }
  return (
    <QueryView query={results} loading={t("Asking the providers about “{term}”", { term })} failure={t("The providers could not be searched.")}>
      {(hits) => {
        const stale = staleNote(hits.freshness);
        return (
          <div className="flex flex-col gap-4">
            {stale ? <Banner tone="warn" title={t("Shown from the cache")}>{stale}</Banner> : null}
            {hits.results.length === 0 ? (
              <EmptyState icon="search" title={t("Nothing found for “{term}”", { term })}>
                {t("Check the spelling, or search for less.")}
              </EmptyState>
            ) : (
              <>
                <p className="text-sm text-ink-muted">
                  {tn("One result", "{count} results", hits.results.length)}
                  {hits.freshness.sources
                    .filter((report) => report.outcome === "used")
                    .map((report) => report.provider)
                    .map((provider) => (
                      <span key={provider} className="ms-2">
                        <Badge>{provider}</Badge>
                      </span>
                    ))}
                </p>
                <ul className="grid grid-cols-2 gap-x-4 gap-y-6 sm:grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6">
                  {hits.results.map((hit, index) => (
                    <HitCard key={`${hit.source}-${Object.values(hit.ids).join("-")}-${index}`} hit={hit} type={type} album={scope === "item"} titleId={library.find(hit.ids)} />
                  ))}
                </ul>
              </>
            )}
          </div>
        );
      }}
    </QueryView>
  );
}

/** Searches the metadata providers of one media type, for titles that are not in the library yet. */
export function MetadataSearchPage() {
  const { area } = useParams({ from: "/$area/search" });
  const view = useSearch({ from: "/$area/search" });
  const navigate = useNavigate({ from: "/$area/search" });
  const { type, known, types } = useArea(area);
  const metadata = useQuery(metadataMediaTypesQuery());
  usePageTitle(known && !type ? t("Not found") : type ? t("Find {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() }) : undefined);

  if (known && !type) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;

  const sources = metadata.data?.find((candidate) => candidate.id === type.id);
  const music = sources?.kind === "music";
  const scope = music && view.scope === "item" ? "item" : "title";

  return (
    <>
      <PageHeader
        title={t("Find {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })}
        description={
          <Link to="/$area" params={{ area: type.area }} className="text-accent underline-offset-4 hover:underline">
            {t("Back to {plural}", { plural: type.plural.toLowerCase() })}
          </Link>
        }
      />
      <div className="mb-6 flex flex-wrap items-center gap-3">
        <SearchBox
          key={`${view.q}-${scope}`}
          label={scope === "item" ? t("Search albums") : t("Search for {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })}
          value={view.q}
          onSearch={(q) => void navigate({ search: { q, scope } })}
          className="w-full sm:max-w-md"
        />
        {music ? (
          <div role="group" aria-label={t("What to search")} className="flex gap-1 rounded-lg border border-line p-1">
            {(["title", "item"] as const).map((option) => (
              <button
                key={option}
                type="button"
                aria-pressed={scope === option}
                onClick={() => void navigate({ search: { q: view.q, scope: option } })}
                className="min-h-9 rounded-md px-3 text-sm aria-pressed:bg-accent aria-pressed:text-on-accent"
              >
                {option === "title" ? t("Artists") : t("Albums")}
              </button>
            ))}
          </div>
        ) : null}
      </div>
      <QueryView query={metadata} loading={t("Loading the providers")} failure={t("The providers could not be loaded.")}>
        {() =>
          sources ? (
            <Results type={type} sources={sources} term={view.q} scope={scope} />
          ) : (
            <EmptyState icon={type.icon} title={t("{plural} take no metadata", { plural: type.plural })}>
              {t("This media type does not get its titles from metadata providers.")}
            </EmptyState>
          )
        }
      </QueryView>
    </>
  );
}
