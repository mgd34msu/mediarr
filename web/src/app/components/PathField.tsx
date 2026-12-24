import { keepPreviousData, queryOptions, useQuery } from "@tanstack/react-query";
import { useId } from "react";
import { apiGet } from "@/lib/api";
import type { FileSystemListing } from "@/lib/api-types";
import { TextField, type TextFieldProps } from "@/ui/form";

// How a Windows path begins: a drive letter, or the two backslashes of a share.
const WINDOWS = /^(?:[A-Za-z]:|\\\\)/;

/**
 * The folder whose subfolders are offered for what is typed: everything up to the last slash,
 * or "" while there is no folder to look into. A backslash ends a folder in Windows paths
 * only; elsewhere it is part of a name.
 */
function folderOf(text: string): string {
  const windows = WINDOWS.test(text);
  const cut = windows ? Math.max(text.lastIndexOf("/"), text.lastIndexOf("\\")) : text.lastIndexOf("/");
  if (cut < 0 || (!windows && !text.startsWith("/"))) return "";
  const folder = text.slice(0, cut);
  // The root of a drive, and of everything, keeps its slash.
  if (folder === "" || /^[A-Za-z]:$/.test(folder)) return text.slice(0, cut + 1);
  // A share is listed by its own name, not by the server's alone.
  return folder === "\\" ? "" : folder;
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
  const listing = useQuery({ ...fileSystemQuery(folder), enabled: folder !== "", placeholderData: keepPreviousData });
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
