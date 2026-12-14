import { keepPreviousData, queryOptions, useQuery } from "@tanstack/react-query";
import { useId } from "react";
import { apiGet } from "@/lib/api";
import type { FileSystemListing } from "@/lib/api-types";
import { TextField, type TextFieldProps } from "@/ui/form";

/** The folder whose subfolders are offered for what is typed: everything up to the last slash. */
function folderOf(text: string): string {
  const cut = text.lastIndexOf("/");
  if (cut < 0) return "";
  return cut === 0 ? "/" : text.slice(0, cut);
}

export const fileSystemQuery = (path: string) =>
  queryOptions({
    queryKey: ["filesystem", path],
    queryFn: ({ signal }) => apiGet<FileSystemListing>(`/filesystem?path=${encodeURIComponent(path)}`, signal),
    staleTime: 30_000,
    retry: false,
  });

/** A text field for a folder on the server, offering the subfolders of what is typed so far. */
export function PathField({ value, ...rest }: Omit<TextFieldProps, "value" | "list"> & { value: string }) {
  const listId = useId();
  const folder = folderOf(value);
  const listing = useQuery({ ...fileSystemQuery(folder), enabled: folder.startsWith("/"), placeholderData: keepPreviousData });
  const folders = (listing.data?.directories ?? []).filter((entry) => entry.type === "folder");
  return (
    <>
      <TextField {...rest} value={value} list={listId} autoComplete="off" autoCapitalize="none" spellCheck={false} />
      <datalist id={listId}>
        {folders.map((entry) => (
          <option key={entry.path} value={entry.path} />
        ))}
      </datalist>
    </>
  );
}
