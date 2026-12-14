import { useQuery } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagPicker } from "@/app/TagPicker";
import { apiPost, apiPut } from "@/lib/api";
import type { MediaTypeDescriptor, MovieCollection } from "@/lib/api-types";
import { collectionsQuery, pictureSrc } from "@/lib/library";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { AreaUnknown, useArea } from "../Library";
import { Artwork } from "../MetadataSearch";
import { NotFound } from "../NotFound";
import { qualityProfilesQuery } from "../settings/profiles/common";

const REFRESH = ["collection", "title"];

function CollectionEditor({ collection, type, onClose }: { collection: MovieCollection; type: MediaTypeDescriptor; onClose: () => void }) {
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const [monitored, setMonitored] = useState(collection.monitored);
  const [rootFolderId, setRootFolderId] = useState(collection.rootFolderId ?? mine[0]?.id ?? null);
  const [profileId, setProfileId] = useState(collection.profileId ?? profiles.data?.[0]?.id ?? null);
  const [availability, setAvailability] = useState(collection.minimumAvailability);
  const [searchOnAdd, setSearchOnAdd] = useState(collection.searchOnAdd);
  const [tags, setTags] = useState(collection.tags);
  const availabilityField = type.versionFields.find((field) => field.key === "minimumAvailability");
  const save = useAction(
    () =>
      apiPut<MovieCollection>(`/collection/${collection.id}`, {
        monitored,
        rootFolderId: rootFolderId ?? undefined,
        profileId: profileId ?? undefined,
        minimumAvailability: availability,
        searchOnAdd,
        tags,
      }),
    { refresh: REFRESH, done: () => `${collection.title} was saved`, failed: "The collection was not saved.", onDone: onClose },
  );
  return (
    <Dialog
      open
      title={collection.title}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={monitored && rootFolderId === null} onClick={() => save.mutate(undefined)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Switch label="Monitored" help="The films of a monitored collection that are not in the library are added by themselves." checked={monitored} onChange={setMonitored} />
        <SelectField label="Root folder" value={rootFolderId === null ? "" : String(rootFolderId)} onChange={(event) => setRootFolderId(Number(event.target.value))}>
          {mine.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </SelectField>
        <SelectField label="Quality profile" value={profileId === null ? "" : String(profileId)} onChange={(event) => setProfileId(Number(event.target.value))}>
          {(profiles.data ?? []).map((profile) => (
            <option key={profile.id} value={profile.id}>
              {profile.name}
            </option>
          ))}
        </SelectField>
        {availabilityField && availabilityField.kind.type === "oneOf" ? (
          <SelectField label={availabilityField.label} value={availability} onChange={(event) => setAvailability(event.target.value)}>
            {availabilityField.kind.options.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </SelectField>
        ) : null}
        <Switch label="Search for films when they are added" checked={searchOnAdd} onChange={setSearchOnAdd} />
        <TagPicker value={tags} onChange={setTags} />
      </div>
    </Dialog>
  );
}

function CollectionRow({ collection, type }: { collection: MovieCollection; type: MediaTypeDescriptor }) {
  const [editing, setEditing] = useState(false);
  const refresh = useAction(() => apiPost<MovieCollection>(`/collection/${collection.id}/refresh`), {
    refresh: REFRESH,
    done: () => `${collection.title} was refreshed`,
    failed: "The collection was not refreshed.",
  });
  const monitor = useAction((monitored: boolean) => apiPut<MovieCollection>(`/collection/${collection.id}`, { monitored }), {
    refresh: REFRESH,
    failed: "Monitoring was not changed.",
  });
  const owned = collection.movies.length - collection.missing;
  return (
    <section className="relative overflow-hidden rounded-2xl border border-line bg-surface">
      {collection.fanart ? (
        <>
          <img src={pictureSrc(collection.fanart, 360)} alt="" className="absolute inset-0 size-full object-cover opacity-25" />
          <div className="absolute inset-0 bg-gradient-to-r from-surface via-surface/90 to-surface/60" />
        </>
      ) : null}
      <div className="relative flex flex-col gap-4 p-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-xl font-semibold">{collection.title}</h2>
            <p className="mt-1 flex flex-wrap items-center gap-1.5 text-sm text-ink-muted">
              <Badge tone={collection.missing === 0 ? "ok" : "warn"}>
                {owned} of {collection.movies.length}
              </Badge>
              {collection.monitored ? <Badge tone="accent">Monitored</Badge> : null}
            </p>
            {collection.overview ? <p className="mt-2 line-clamp-2 max-w-3xl text-sm">{collection.overview}</p> : null}
          </div>
          <div className="flex flex-wrap gap-2">
            <Switch label="Monitored" checked={collection.monitored} busy={monitor.isPending} onChange={(value) => monitor.mutate(value)} />
            <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
              Refresh
            </Button>
            <Button icon="edit" onClick={() => setEditing(true)}>
              Edit
            </Button>
          </div>
        </div>
        <ul className="-mx-4 flex snap-x gap-3 overflow-x-auto px-4 pb-2">
          {collection.movies.map((movie) => {
            const art = <Artwork src={movie.poster ? pictureSrc(movie.poster, 360) : undefined} alt="" icon={type.icon} className={`aspect-[2/3] ${movie.titleId === null ? "opacity-50" : ""}`} />;
            return (
              <li key={movie.tmdbId} className="w-32 shrink-0 snap-start">
                {movie.titleId !== null ? (
                  <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(movie.titleId) }}>
                    {art}
                  </Link>
                ) : (
                  <Link to="/$area/metadata/$source/$id" params={{ area: type.area, source: "tmdb", id: String(movie.tmdbId) }}>
                    {art}
                  </Link>
                )}
                <p className="mt-1.5 truncate text-sm font-medium" title={movie.title}>
                  {movie.title}
                </p>
                <p className="text-xs text-ink-muted">
                  {movie.year ?? ""} {movie.titleId === null ? "· not in the library" : movie.hasFile ? "· on disk" : "· missing"}
                </p>
              </li>
            );
          })}
        </ul>
      </div>
      {editing ? <CollectionEditor collection={collection} type={type} onClose={() => setEditing(false)} /> : null}
    </section>
  );
}

/** The collections the movies of the library belong to. */
export function CollectionsPage() {
  const { area } = useParams({ from: "/$area/collections" });
  const { type, known, types } = useArea(area);
  const collections = useQuery({ ...collectionsQuery(), enabled: type?.id === "movie" });
  const refreshAll = useAction(() => apiPost("/command", { name: "RefreshCollections" }), {
    refresh: ["command"],
    done: () => "Refreshing every collection",
    failed: "The collections were not refreshed.",
  });
  usePageTitle(known && type?.id !== "movie" ? "Not found" : "Collections", type?.plural);
  if (known && type?.id !== "movie") return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  return (
    <>
      <PageHeader
        title="Collections"
        description={collections.data ? `${collections.data.length} collections` : undefined}
        actions={
          <Button icon="refresh" busy={refreshAll.isPending} onClick={() => refreshAll.mutate(undefined)}>
            Refresh all
          </Button>
        }
      />
      <QueryView query={collections} loading="Loading collections" failure="The collections could not be loaded.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="library" title="No collections yet">
              A collection appears here when a movie of the library belongs to one.
            </EmptyState>
          ) : (
            <div className="flex flex-col gap-6">
              {list.map((collection) => (
                <CollectionRow key={collection.id} collection={collection} type={type} />
              ))}
            </div>
          )
        }
      </QueryView>
    </>
  );
}
