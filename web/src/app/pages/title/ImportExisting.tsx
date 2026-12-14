import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { MediaTypeDescriptor, MovieImportCandidate, TitleDetail } from "@/lib/api-types";
import { movieImportQuery } from "@/lib/library";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { defaultsOf, VersionFieldInput } from "../AddToLibrary";
import { AreaUnknown, useArea } from "../Library";
import { NotFound } from "../NotFound";
import { qualityProfilesQuery } from "../settings/profiles/common";

function Candidates({ type, rootFolderId }: { type: MediaTypeDescriptor; rootFolderId: number }) {
  const candidates = useQuery(movieImportQuery(rootFolderId));
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [profile, setProfile] = useState("");
  const [monitor, setMonitor] = useState("movieOnly");
  const [search, setSearch] = useState(false);
  const [data, setData] = useState<Record<string, unknown>>(() => defaultsOf(type.versionFields));
  const profileId = Number(profile || profiles.data?.[0]?.id || 0);
  const tmdbOf = (candidate: MovieImportCandidate): string | undefined => picked[candidate.name] ?? candidate.matches[0]?.ids.tmdb;
  const chosen = (candidates.data ?? []).filter((candidate) => selected.has(candidate.name) && tmdbOf(candidate) !== undefined && candidate.existingTitleId === null);
  const run = useAction(
    () =>
      apiPost<TitleDetail[]>(
        "/movie/import",
        chosen.map((candidate) => ({
          rootFolderId,
          folder: candidate.name,
          tmdbId: Number(tmdbOf(candidate)),
          profileId: profileId || null,
          monitored: monitor !== "none",
          minimumAvailability: typeof data.minimumAvailability === "string" ? data.minimumAvailability : "released",
          tags: [],
          search,
          monitor,
        })),
      ),
    {
      refresh: ["title", "rootFolder", "collection"],
      done: (added) => `${added.length} ${added.length === 1 ? "movie was" : "movies were"} added`,
      failed: "The folders were not imported.",
      onDone: () => setSelected(new Set()),
    },
  );
  const columns: Column<MovieImportCandidate>[] = [
    { id: "folder", header: "Folder", primary: true, cell: (candidate) => <span className="wrap-anywhere">{candidate.name}</span> },
    {
      id: "match",
      header: "Movie",
      cell: (candidate) =>
        candidate.existingTitleId !== null ? (
          <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(candidate.existingTitleId) }} className="text-accent underline-offset-4 hover:underline">
            Already in the library
          </Link>
        ) : candidate.matches.length === 0 ? (
          <Badge tone="warn">No match found</Badge>
        ) : (
          <select
            aria-label={`Movie for ${candidate.name}`}
            className="min-h-11 w-full rounded-lg border border-line bg-surface px-2"
            value={tmdbOf(candidate) ?? ""}
            onChange={(event) => setPicked({ ...picked, [candidate.name]: event.target.value })}
          >
            {candidate.matches
              .filter((hit) => hit.ids.tmdb !== undefined)
              .map((hit) => (
                <option key={hit.ids.tmdb} value={hit.ids.tmdb}>
                  {hit.title}
                  {hit.year ? ` (${hit.year})` : ""}
                </option>
              ))}
          </select>
        ),
    },
  ];
  return (
    <>
      <div className="mb-4 grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <SelectField label="Quality profile" value={String(profileId)} onChange={(event) => setProfile(event.target.value)}>
          {(profiles.data ?? []).map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
        <SelectField label="Monitor" value={monitor} onChange={(event) => setMonitor(event.target.value)}>
          <option value="movieOnly">The movie</option>
          <option value="movieAndCollection">The movie and its collection</option>
          <option value="none">Nothing</option>
        </SelectField>
        {type.versionFields.map((field) => (
          <VersionFieldInput key={field.key} field={field} value={data[field.key]} onChange={(value) => setData({ ...data, [field.key]: value })} />
        ))}
        <Switch label="Search for missing files" checked={search} onChange={setSearch} />
      </div>
      <QueryView query={candidates} loading="Reading the folder and looking up its films" failure="The folder could not be read.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="folder" title="Every folder is in the library">
              No folder of this root folder is without a movie.
            </EmptyState>
          ) : (
            <>
              <div className="mb-3 flex justify-end">
                <Button variant="primary" icon="plus" busy={run.isPending} disabled={chosen.length === 0} onClick={() => run.mutate(undefined)}>
                  Import {chosen.length > 0 ? chosen.length : ""}
                </Button>
              </div>
              <DataList
                label="Folders"
                columns={columns}
                rows={list}
                rowKey={(candidate) => candidate.name}
                selection={{ selected, onChange: setSelected, label: (candidate) => `Import ${candidate.name}` }}
              />
            </>
          )
        }
      </QueryView>
    </>
  );
}

/** Folders already on disk, taken in as movies of the library. */
export function ImportExistingPage() {
  const { area } = useParams({ from: "/$area/import" });
  const { type, known, types } = useArea(area);
  const folders = useQuery(rootFoldersQuery());
  const [root, setRoot] = useState("");
  usePageTitle(known && type?.id !== "movie" ? "Not found" : "Import existing", type?.plural);
  if (known && type?.id !== "movie") return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const rootFolderId = Number(root || mine[0]?.id || 0);
  return (
    <>
      <PageHeader title={`Import existing ${type.titlePlural.toLowerCase()}`} />
      <QueryView query={folders} loading="Loading root folders" failure="The root folders could not be loaded.">
        {() =>
          mine.length === 0 ? (
            <EmptyState icon="folder" title="No root folder yet">
              Add one under{" "}
              <Link to="/settings/root-folders" className="text-accent underline-offset-4 hover:underline">
                Settings, Root folders
              </Link>
              .
            </EmptyState>
          ) : (
            <>
              <div className="mb-4 sm:max-w-md">
                <SelectField label="Root folder" value={String(rootFolderId)} onChange={(event) => setRoot(event.target.value)}>
                  {mine.map((folder) => (
                    <option key={folder.id} value={folder.id}>
                      {folder.path}
                    </option>
                  ))}
                </SelectField>
              </div>
              <Candidates key={rootFolderId} type={type} rootFolderId={rootFolderId} />
            </>
          )
        }
      </QueryView>
    </>
  );
}
