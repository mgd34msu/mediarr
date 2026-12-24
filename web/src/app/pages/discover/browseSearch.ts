import type { DiscoverListParams } from "@/lib/requests";
import type { DiscoverMedia } from "@/lib/shapes";

// Apart from the page, which is loaded only when it is opened: the router reads the address first.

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
