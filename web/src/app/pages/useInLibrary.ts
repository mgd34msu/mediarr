import { useQuery } from "@tanstack/react-query";
import { useCan } from "@/lib/auth";
import { libraryQuery } from "@/lib/queries";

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
