import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { MediaTypeDescriptor, TitleDetail } from "@/lib/api-types";
import { type ImportCandidate, importCandidatesQuery } from "@/lib/library";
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
import { t, tn } from "@/lib/i18n";

/** The provider and id a match is added by: the first of the media type's providers it has. */
function idOf(type: MediaTypeDescriptor, ids: Record<string, string>): [string, string] | undefined {
  for (const scheme of type.idSchemes) {
    const id = ids[scheme];
    if (id) return [scheme, id];
  }
  return undefined;
}

function Candidates({ type, rootFolderId }: { type: MediaTypeDescriptor; rootFolderId: number }) {
  const candidates = useQuery(importCandidatesQuery(type.api, rootFolderId));
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [profile, setProfile] = useState("");
  const [search, setSearch] = useState(false);
  const [data, setData] = useState<Record<string, unknown>>(() => defaultsOf(type.versionFields));
  const [options, setOptions] = useState<Record<string, unknown>>(() => defaultsOf([...type.addOptions, ...type.titleSettings]));
  const profileId = Number(profile || profiles.data?.[0]?.id || 0);
  // A match is chosen by its key, "<provider>:<id>".
  const keyOf = (candidate: ImportCandidate): string | undefined => {
    if (picked[candidate.name]) return picked[candidate.name];
    const first = candidate.matches.map((hit) => idOf(type, hit.ids)).find((id) => id !== undefined);
    return first ? first.join(":") : undefined;
  };
  const chosen = (candidates.data ?? []).filter((candidate) => selected.has(candidate.name) && keyOf(candidate) !== undefined && candidate.existingTitleId === null);
  const monitor = typeof options.monitor === "string" ? options.monitor : "";
  const run = useAction(
    () =>
      apiPost<TitleDetail[]>(
        `/${type.api}/import`,
        chosen.map((candidate) => {
          const [source, ...rest] = (keyOf(candidate) ?? "").split(":");
          return {
            rootFolderId,
            folder: candidate.name,
            source,
            id: rest.join(":"),
            profileId: profileId || null,
            monitored: monitor !== "none",
            tags: [],
            search,
            ...data,
            ...options,
          };
        }),
      ),
    {
      refresh: ["title", "rootFolder", "collection"],
      done: (added) => tn("One {kind} was added", "{count} {kinds} were added", added.length, { kind: type.titleLabel.toLowerCase(), kinds: type.titlePlural.toLowerCase() }),
      failed: chosen.length === 1 ? t("The folder was not imported.") : t("Not all of the folders were imported."),
      onDone: () => setSelected(new Set()),
    },
  );
  const queryClient = useQueryClient();
  // One folder that fails does not keep the others from being taken in, and the list has to say so.
  const importFailed = () => {
    for (const key of ["title", "rootFolder", "collection"]) void queryClient.invalidateQueries({ queryKey: [key] });
  };
  const columns: Column<ImportCandidate>[] = [
    { id: "folder", header: t("Folder"), primary: true, cell: (candidate) => <span className="wrap-anywhere">{candidate.name}</span> },
    {
      id: "match",
      header: type.titleLabel,
      cell: (candidate) =>
        candidate.existingTitleId !== null ? (
          <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(candidate.existingTitleId) }} className="text-accent underline-offset-4 hover:underline">
            {t("Already in the library")}
          </Link>
        ) : candidate.matches.length === 0 ? (
          <Badge tone="warn">{t("No match found")}</Badge>
        ) : (
          <select
            aria-label={t("{titleLabel} for {name}", { titleLabel: type.titleLabel, name: candidate.name })}
            className="min-h-11 w-full rounded-lg border border-line bg-surface px-2"
            value={keyOf(candidate) ?? ""}
            onChange={(event) => setPicked({ ...picked, [candidate.name]: event.target.value })}
          >
            {candidate.matches
              .map((hit) => ({ hit, id: idOf(type, hit.ids) }))
              .filter((entry) => entry.id !== undefined)
              .map(({ hit, id }) => (
                <option key={id?.join(":")} value={id?.join(":")}>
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
        <SelectField label={t("Quality profile")} value={String(profileId)} onChange={(event) => setProfile(event.target.value)}>
          {(profiles.data ?? []).map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
        {[...type.addOptions, ...type.titleSettings].map((field) => (
          <VersionFieldInput key={field.key} field={field} value={options[field.key]} onChange={(value) => setOptions({ ...options, [field.key]: value })} />
        ))}
        {type.versionFields.map((field) => (
          <VersionFieldInput key={field.key} field={field} value={data[field.key]} onChange={(value) => setData({ ...data, [field.key]: value })} />
        ))}
        <Switch label={t("Search for missing files")} checked={search} onChange={setSearch} />
      </div>
      <QueryView query={candidates} loading={t("Reading the folder and looking up its {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })} failure={t("The folder could not be read.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="folder" title={t("Every folder is in the library")}>
              {t("No folder of this root folder is without a {titleLabel}.", { titleLabel: type.titleLabel.toLowerCase() })}
            </EmptyState>
          ) : (
            <>
              <div className="mb-3 flex justify-end">
                <Button variant="primary" icon="plus" busy={run.isPending} disabled={chosen.length === 0} onClick={() => run.mutate(undefined, { onError: importFailed })}>
                  {chosen.length > 0 ? t("Import {count}", { count: chosen.length }) : t("Import")}
                </Button>
              </div>
              <DataList
                label={t("Folders")}
                columns={columns}
                rows={list}
                rowKey={(candidate) => candidate.name}
                selection={{ selected, onChange: setSelected, label: (candidate) => t("Import {name}", { name: candidate.name }) }}
              />
            </>
          )
        }
      </QueryView>
    </>
  );
}

/** Folders already on disk, taken in as titles of the library, for media types that can. */
export function ImportExistingPage() {
  const { area } = useParams({ from: "/$area/import" });
  const { type, known, types } = useArea(area);
  const folders = useQuery(rootFoldersQuery());
  const [root, setRoot] = useState("");
  const unable = known && (!type || type.api === "");
  usePageTitle(unable ? t("Not found") : t("Import existing"), type?.plural);
  if (unable) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const rootFolderId = Number(root || mine[0]?.id || 0);
  return (
    <>
      <PageHeader title={t("Import existing {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })} />
      <QueryView query={folders} loading={t("Loading root folders")} failure={t("The root folders could not be loaded.")}>
        {() =>
          mine.length === 0 ? (
            <EmptyState icon="folder" title={t("No root folder yet")}>
              {t("Add one under")}{" "}
              <Link to="/settings/root-folders" className="text-accent underline-offset-4 hover:underline">
                {t("Settings, Root folders")}
              </Link>
              .
            </EmptyState>
          ) : (
            <>
              <div className="mb-4 sm:max-w-md">
                <SelectField label={t("Root folder")} value={String(rootFolderId)} onChange={(event) => setRoot(event.target.value)}>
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
