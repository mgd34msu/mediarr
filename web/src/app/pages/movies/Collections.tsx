import { hasPage } from "@/app/media/registry";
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
import { SearchBox } from "@/ui/SearchBox";
import { useWindowVirtual } from "@/ui/virtual";
import { AreaUnknown, useArea } from "../Library";
import { Artwork } from "../../components/Artwork";
import { NotFound } from "../NotFound";
import { qualityProfilesQuery } from "../settings/profiles/common";
import { t, tn } from "@/lib/i18n";

const REFRESH = ["collection", "title"];

function CollectionEditor({ collection, type, onClose }: { collection: MovieCollection; type: MediaTypeDescriptor; onClose: () => void }) {
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const [monitored, setMonitored] = useState(collection.monitored);
  const [chosenRoot, setChosenRoot] = useState(collection.rootFolderId);
  const [chosenProfile, setChosenProfile] = useState(collection.profileId);
  // The first ones stand in for what was never chosen, once the lists are here: the boxes show them.
  const rootFolderId = chosenRoot ?? mine[0]?.id ?? null;
  const profileId = chosenProfile ?? profiles.data?.[0]?.id ?? null;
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
    { refresh: REFRESH, done: () => t("{title} was saved", { title: collection.title }), failed: t("The collection was not saved."), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={collection.title}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} disabled={monitored && rootFolderId === null} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Switch label={t("Monitored")} help={t("The films of a monitored collection that are not in the library are added by themselves.")} checked={monitored} onChange={setMonitored} />
        <SelectField label={t("Root folder")} value={rootFolderId === null ? "" : String(rootFolderId)} onChange={(event) => setChosenRoot(Number(event.target.value))}>
          {mine.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </SelectField>
        <SelectField label={t("Quality profile")} value={profileId === null ? "" : String(profileId)} onChange={(event) => setChosenProfile(Number(event.target.value))}>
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
        <Switch label={t("Search for films when they are added")} checked={searchOnAdd} onChange={setSearchOnAdd} />
        <TagPicker value={tags} onChange={setTags} />
      </div>
    </Dialog>
  );
}

function CollectionRow({ collection, type, onEdit }: { collection: MovieCollection; type: MediaTypeDescriptor; onEdit: (collection: MovieCollection) => void }) {
  const refresh = useAction(() => apiPost<MovieCollection>(`/collection/${collection.id}/refresh`), {
    refresh: REFRESH,
    done: () => t("{title} was refreshed", { title: collection.title }),
    failed: t("The collection was not refreshed."),
  });
  const monitor = useAction((monitored: boolean) => apiPut<MovieCollection>(`/collection/${collection.id}`, { monitored }), {
    refresh: REFRESH,
    failed: t("Monitoring was not changed."),
  });
  const owned = collection.movies.length - collection.missing;
  return (
    <section className="relative overflow-hidden rounded-2xl border border-line bg-surface">
      {collection.fanart ? (
        <>
          <img src={pictureSrc(collection.fanart, 360)} alt="" loading="lazy" decoding="async" className="absolute inset-0 size-full object-cover opacity-25" />
          <div className="absolute inset-0 bg-linear-to-r from-surface via-surface/90 to-surface/60 rtl:bg-linear-to-l" />
        </>
      ) : null}
      <div className="relative flex flex-col gap-4 p-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0">
            <h2 className="text-xl font-semibold">{collection.title}</h2>
            <p className="mt-1 flex flex-wrap items-center gap-1.5 text-sm text-ink-muted">
              <Badge tone={collection.missing === 0 ? "ok" : "warn"}>
                {t("{owned} of {length}", { owned, length: collection.movies.length })}
              </Badge>
              {collection.monitored ? <Badge tone="accent">{t("Monitored")}</Badge> : null}
            </p>
            {collection.overview ? <p className="mt-2 line-clamp-2 max-w-3xl text-sm">{collection.overview}</p> : null}
          </div>
          <div className="flex flex-wrap gap-2">
            <Switch label={t("Monitored")} checked={collection.monitored} busy={monitor.isPending} onChange={(value) => monitor.mutate(value)} />
            <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
              {t("Refresh")}
            </Button>
            <Button icon="edit" onClick={() => onEdit(collection)}>
              {t("Edit")}
            </Button>
          </div>
        </div>
        <ul className="-mx-4 flex snap-x gap-3 overflow-x-auto px-4 pb-2">
          {collection.movies.map((movie) => {
            const art = <Artwork src={movie.poster ? pictureSrc(movie.poster, 360) : undefined} alt="" icon={type.icon} className={`aspect-[2/3] ${movie.titleId === null ? "opacity-50" : ""}`} />;
            return (
              <li key={movie.tmdbId} className="w-32 shrink-0 snap-start">
                {movie.titleId !== null ? (
                  <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(movie.titleId) }} aria-label={movie.title}>
                    {art}
                  </Link>
                ) : (
                  <Link to="/$area/metadata/$source/$id" params={{ area: type.area, source: "tmdb", id: String(movie.tmdbId) }} aria-label={movie.title}>
                    {art}
                  </Link>
                )}
                <p className="mt-1.5 truncate text-sm font-medium" title={movie.title}>
                  {movie.title}
                </p>
                <p className="text-xs text-ink-muted">
                  {movie.year ?? ""} {movie.titleId === null ? t("· not in the library") : movie.hasFile ? t("· on disk") : t("· missing")}
                </p>
              </li>
            );
          })}
        </ul>
      </div>
    </section>
  );
}

/** Any number of collections: only those near what is in sight are on the page, with their pictures. */
function CollectionList({ list, type, resetKey, onEdit }: { list: MovieCollection[]; type: MediaTypeDescriptor; resetKey: string; onEdit: (collection: MovieCollection) => void }) {
  const { attach, items, before, after, measure } = useWindowVirtual({ count: list.length, estimate: 408, overscan: 3, resetKey });
  return (
    <ul ref={attach} aria-label={t("Collections")} style={{ paddingTop: before, paddingBottom: after }}>
      {items.map(({ index }) => {
        const collection = list[index];
        return collection ? (
          <li key={collection.id} data-index={index} ref={measure} aria-setsize={list.length} aria-posinset={index + 1} className="pb-6">
            <CollectionRow collection={collection} type={type} onEdit={onEdit} />
          </li>
        ) : null;
      })}
    </ul>
  );
}

/** Whether a collection, or a film in it, has a name with the words looked for. */
function matches(collection: MovieCollection, words: string): boolean {
  return [collection.title, ...collection.movies.map((movie) => movie.title)].some((name) => name.toLocaleLowerCase().includes(words));
}

/** The collections the movies of the library belong to. */
export function CollectionsPage() {
  const { area } = useParams({ from: "/$area/collections" });
  const { type, known, types } = useArea(area);
  const collections = useQuery({ ...collectionsQuery(), enabled: type !== undefined && hasPage(type, "/$area/collections") });
  const refreshAll = useAction(() => apiPost("/command", { name: "RefreshCollections" }), {
    refresh: ["command"],
    done: () => t("Refreshing every collection"),
    failed: t("The collections were not refreshed."),
  });
  const [search, setSearch] = useState("");
  // Kept here and not in its row: the page behind the editor can still be scrolled, and a row
  // out of sight is taken off the page with all that is in it.
  const [editing, setEditing] = useState<MovieCollection | null>(null);
  const offered = type !== undefined && hasPage(type, "/$area/collections");
  usePageTitle(known && !offered ? t("Not found") : t("Collections"), type?.plural);
  if (known && !offered) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  return (
    <>
      <PageHeader
        title={t("Collections")}
        description={collections.data ? tn("{count} collection", "{length} collections", collections.data.length, { length: collections.data.length }) : undefined}
        actions={
          <Button icon="refresh" busy={refreshAll.isPending} onClick={() => refreshAll.mutate(undefined)}>
            {t("Refresh all")}
          </Button>
        }
      />
      <QueryView query={collections} loading={t("Loading collections")} failure={t("The collections could not be loaded.")}>
        {(all) => {
          if (all.length === 0) {
            return (
              <EmptyState icon="library" title={t("No collections yet")}>
                {t("A collection appears here when a movie of the library belongs to one.")}
              </EmptyState>
            );
          }
          const words = search.toLocaleLowerCase();
          const list = words === "" ? all : all.filter((collection) => matches(collection, words));
          return (
            <>
              <SearchBox label={t("Search the collections and their films")} value={search} onSearch={setSearch} className="mb-4 sm:max-w-sm" shortcut />
              {list.length === 0 ? (
                <EmptyState icon="search" title={t("Nothing matches “{q}”", { q: search })}>
                  {t("Check the spelling, or search for less.")}
                </EmptyState>
              ) : (
                <CollectionList list={list} type={type} resetKey={search} onEdit={setEditing} />
              )}
            </>
          );
        }}
      </QueryView>
      {editing ? <CollectionEditor collection={editing} type={type} onClose={() => setEditing(null)} /> : null}
    </>
  );
}
