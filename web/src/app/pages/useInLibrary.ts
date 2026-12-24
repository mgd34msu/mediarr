import { useQueries, useQuery } from "@tanstack/react-query";
import type { Hit } from "@/lib/api-types";
import { useCan } from "@/lib/auth";
import { libraryQuery, titleQuery } from "@/lib/queries";

/**
 * Which titles the providers answer with are in the library already, found among those whose
 * name contains `name` by their ids. Only someone who may see the library is told; to others,
 * and when it could not be read, nothing is known to be there.
 */
export function useInLibrary(mediaType: string | undefined, name: string): { pending: boolean; find: (ids: Record<string, string>) => number | undefined } {
  const can = useCan();
  const enabled = can("MANAGE_SETTINGS", "MANAGE_REQUESTS") && mediaType !== undefined && name !== "";
  const titles = useQuery({ ...libraryQuery(mediaType ?? "", { page: 1, search: name, sortBy: "name", pageSize: 1000 }), enabled });
  const find = (ids: Record<string, string>) => {
    const wanted = Object.entries(ids).map(([scheme, id]) => [scheme, id.toLowerCase()] as const);
    return titles.data?.records.find((title) => wanted.some(([scheme, id]) => title.links[scheme]?.toLowerCase() === id || title.foreignId.toLowerCase() === `${scheme}:${id}`))?.id;
  };
  return { pending: enabled && titles.isPending, find };
}

/** A name as names are compared here: without capitals, accents and punctuation. */
function plain(name: string): string {
  return name.normalize("NFD").toLowerCase().replace(/[^\p{L}\p{N}]/gu, "") || name;
}

// What stands between the names of artists who made an album together.
const JOINED = /[,;]| (?:&|\+|\/|x|and|with|feat\.?|ft\.?|featuring|vs\.?) /i;

/**
 * Which of the albums the providers answer with are in the library, by the title they belong
 * to. The library holds an album as a part of its artist, so the artists the albums name are
 * looked up and read. All albums of an artist are listed there: one counts as being there when
 * it is monitored, as on the page of the album.
 */
export function useAlbumsInLibrary(mediaType: string | undefined, hits: Hit[]): (ids: Record<string, string>) => number | undefined {
  const can = useCan();
  const enabled = can("MANAGE_SETTINGS", "MANAGE_REQUESTS") && mediaType !== undefined;
  // Several artists are written as one name; the album is with the first of them then. Whether
  // "Simon & Garfunkel" are one artist or two cannot be seen, so both are asked for.
  const credited = enabled ? hits.flatMap((hit) => (hit.artist ? [hit.artist, hit.artist.split(JOINED)[0] ?? ""] : [])) : [];
  const names = [...new Map(credited.filter((name) => name.trim() !== "").map((name) => [plain(name), name.trim()])).entries()];
  const found = useQueries({
    // A refresh of the library announces changes all the time; so many reads are not made for each.
    queries: names.map(([, name]) => ({ ...libraryQuery(mediaType ?? "", { page: 1, search: name, sortBy: "name", pageSize: 1000 }), meta: { everyMs: 10_000 } })),
  });
  // The search finds every name that contains the one looked for.
  const artists = new Set(found.flatMap((read, index) => (read.data?.records ?? []).filter((title) => plain(title.name) === names[index]?.[0]).map((title) => title.id)));
  const titles = useQueries({ queries: [...artists].map((id) => titleQuery(id)) });
  const owned = new Map<string, number>();
  for (const title of titles) {
    for (const item of title.data?.items ?? []) {
      if (item.kind === "album" && item.foreignId && item.monitoredIn.length > 0) owned.set(item.foreignId.toLowerCase(), item.titleId);
    }
  }
  // The library knows albums by their MusicBrainz id.
  return (ids) => (ids.musicbrainz ? owned.get(ids.musicbrainz.toLowerCase()) : undefined);
}
