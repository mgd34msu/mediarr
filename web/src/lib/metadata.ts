// Reads of the metadata gateway: the providers, their order, the cache, and what the providers
// know about titles. The first part of each key is the resource the realtime channel names
// when it changes (see `keysFor` in queries.ts).

import { keepPreviousData, queryOptions } from "@tanstack/react-query";
import { apiGet, urlBase } from "./api";
import type {
  AlbumAnswer,
  CacheStatistics,
  CreditsAnswer,
  Freshness,
  Hits,
  Image,
  ImageKind,
  MediaSources,
  MappingsAnswer,
  MetadataConsumer,
  ProviderStatus,
  SettingsView,
  TitleAnswer,
} from "./api-types";
import { locale, t } from "@/lib/i18n";

export const metadataProvidersQuery = () =>
  queryOptions({ queryKey: ["metadataProvider", "list"], queryFn: ({ signal }) => apiGet<ProviderStatus[]>("/metadata/provider", signal) });

export const metadataMediaTypesQuery = () =>
  queryOptions({
    queryKey: ["metadataSettings", "mediaTypes"],
    queryFn: ({ signal }) => apiGet<MediaSources[]>("/metadata/mediatype", signal),
    // Which media types have metadata, and from whom, is fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const metadataSettingsQuery = () =>
  queryOptions({ queryKey: ["metadataSettings", "document"], queryFn: ({ signal }) => apiGet<SettingsView>("/metadata/settings", signal) });

export const metadataConsumersQuery = () =>
  queryOptions({ queryKey: ["metadataConsumer", "list"], queryFn: ({ signal }) => apiGet<MetadataConsumer[]>("/metadata/consumer", signal) });

export const metadataCacheQuery = () =>
  queryOptions({ queryKey: ["metadataCache"], queryFn: ({ signal }) => apiGet<CacheStatistics>("/metadata/cache", signal) });

function part(value: string): string {
  return encodeURIComponent(value);
}

export interface MetadataSearch {
  term: string;
  /** `item` searches what is below titles: albums. */
  scope: "title" | "item";
  year?: number | undefined;
}

export const metadataSearchQuery = (mediaType: string, search: MetadataSearch) =>
  queryOptions({
    queryKey: ["metadataSearch", mediaType, search],
    queryFn: ({ signal }) => {
      const query = new URLSearchParams({ term: search.term, scope: search.scope, limit: "40" });
      if (search.year !== undefined) query.set("year", String(search.year));
      return apiGet<Hits>(`/metadata/${part(mediaType)}/search?${query.toString()}`, signal);
    },
    placeholderData: keepPreviousData,
    // Answers come from the gateway's cache; asking again within minutes is not needed.
    staleTime: 5 * 60_000,
    retry: false,
  });

export const metadataTitleQuery = (mediaType: string, source: string, id: string) =>
  queryOptions({
    queryKey: ["metadataTitle", mediaType, source, id],
    queryFn: ({ signal }) => apiGet<TitleAnswer>(`/metadata/${part(mediaType)}/title/${part(source)}/${part(id)}`, signal),
    staleTime: 5 * 60_000,
    retry: false,
  });

export const metadataAlbumQuery = (mediaType: string, source: string, id: string) =>
  queryOptions({
    queryKey: ["metadataAlbum", mediaType, source, id],
    queryFn: ({ signal }) => apiGet<AlbumAnswer>(`/metadata/${part(mediaType)}/album/${part(source)}/${part(id)}`, signal),
    staleTime: 5 * 60_000,
    retry: false,
  });

export const metadataCreditsQuery = (mediaType: string, source: string, id: string) =>
  queryOptions({
    queryKey: ["metadataCredits", mediaType, source, id],
    queryFn: ({ signal }) => apiGet<CreditsAnswer>(`/metadata/${part(mediaType)}/credits/${part(source)}/${part(id)}`, signal),
    staleTime: 5 * 60_000,
    retry: false,
  });

export const metadataMappingsQuery = (mediaType: string, source: string, id: string) =>
  queryOptions({
    queryKey: ["metadataMappings", mediaType, source, id],
    queryFn: ({ signal }) => apiGet<MappingsAnswer>(`/metadata/${part(mediaType)}/mapping/${part(source)}/${part(id)}`, signal),
    staleTime: 5 * 60_000,
    retry: false,
  });

/** The heights the server keeps resized copies at. */
export type ImageHeight = 70 | 180 | 250 | 360 | 500;

/** The address of a picture as Mediarr serves it from its own store: the browser never asks a provider. */
export function imageSrc(image: Image, height?: ImageHeight): string {
  const base = `${urlBase()}/api/v1/${image.local}`;
  return height === undefined ? base : `${base}&height=${height}`;
}

/** The best picture of a kind: the highest scored, the first when none is scored. */
export function pickImage(images: readonly Image[], ...kinds: ImageKind[]): Image | undefined {
  for (const kind of kinds) {
    const candidates = images.filter((image) => image.kind === kind && image.season === null);
    if (candidates.length === 0) continue;
    return candidates.reduce((best, next) => ((next.score ?? 0) > (best.score ?? 0) ? next : best));
  }
  return undefined;
}

/** The identifier a title is best opened by: the one of the provider that found it. */
export function primaryId(source: string, ids: Record<string, string>): { source: string; id: string } | undefined {
  const own = ids[source];
  if (own !== undefined) return { source, id: own };
  const first = Object.entries(ids)[0];
  return first ? { source: first[0], id: first[1] } : undefined;
}

/** "Served from the cache, as of …" when what is shown is not current, and nothing otherwise. */
export function staleNote(freshness: Freshness): string | undefined {
  if (!freshness.stale) return undefined;
  const since = freshness.staleSince ? new Date(freshness.staleSince).toLocaleString(locale()) : undefined;
  return since
    ? t("The providers could not be asked, so this is what was kept from them; it has been out of date since {since}.", { since })
    : t("The providers could not be asked, so this is what was kept from them.");
}

/** Milliseconds as minutes and seconds: 3:07. */
export function duration(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return "";
  const seconds = Math.round(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export const KIND_LABEL: Record<string, string> = { movie: t("Films"), series: t("Series"), music: t("Music") };

export const CAPABILITY_LABEL: Record<string, string> = {
  search: t("Search"),
  lookup: t("Lookup"),
  details: t("Details"),
  credits: t("People"),
  artwork: t("Artwork"),
  crossReferences: t("Identifiers"),
  sceneMappings: t("Scene numbering"),
  animeMappings: t("Anime mappings"),
  discovery: t("Discovery"),
};

export const CLASS_LABEL: Record<string, string> = {
  search: t("Searches"),
  details: t("Details"),
  children: t("Seasons, episodes and albums"),
  artwork: t("Artwork"),
  crossReference: t("Identifiers"),
  sceneMapping: t("Scene numbering"),
  animeList: t("Anime lists"),
};
