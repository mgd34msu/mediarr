import { queryOptions, useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { AlbumStatistics, ArtistStatistics, FileTags, MediaFile, RetagOutcome, RetagPreview } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { pictureSrc, titleFilesQuery } from "@/lib/library";
import { type UiSettings, useUiSettings } from "@/lib/uiSettings";
import type { Item, MediaTypeDescriptor, TitleDetail, Version } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { MetadataProfileSelect } from "../AddToLibrary";
import { Artwork } from "../../components/Artwork";
import { ReleaseSearch } from "../ReleaseSearch";
import { defaultMetadataProfile, metadataProfilesQuery } from "../settings/profiles/MetadataProfiles";
import { t, tn } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["title", "mediaFile"];

/** Whether a media type's items are grouped as music's are: one of their kinds is chosen among its siblings (an album's releases). */
export function hasChosenItems(type: MediaTypeDescriptor): boolean {
  return type.itemKinds.some((kind) => kind.exclusive);
}

// Counted from the files, and so read again whenever they change.
const statisticsQuery = (titleId: number) =>
  queryOptions({
    queryKey: ["mediaFile", "artistStatistics", titleId],
    queryFn: ({ signal }) => apiGet<ArtistStatistics[]>(`/artist/${titleId}/statistics`, signal),
  });

const retagQuery = (artistId: number, albumId: number | null) =>
  queryOptions({
    queryKey: ["mediaFile", "retag", artistId, albumId],
    queryFn: ({ signal }) => apiGet<RetagPreview[]>(`/retag?artistId=${artistId}${albumId ? `&albumId=${albumId}` : ""}`, signal),
  });

const tagsQuery = (fileId: number) =>
  queryOptions({
    queryKey: ["mediaFile", "tags", fileId],
    queryFn: ({ signal }) => apiGet<FileTags>(`/trackfile/${fileId}/tags`, signal),
  });

/** A value of an item's data, as text. */
function text(item: Item, key: string): string {
  const data = item.data;
  if (data === null || typeof data !== "object" || Array.isArray(data)) return "";
  const value = (data as Record<string, unknown>)[key];
  if (typeof value === "string") return value;
  if (typeof value === "number") return String(value);
  if (Array.isArray(value)) return value.filter((entry) => typeof entry === "string").join(", ");
  return "";
}

function flag(item: Item, key: string): boolean {
  const data = item.data;
  return data !== null && typeof data === "object" && !Array.isArray(data) && (data as Record<string, unknown>)[key] === true;
}

/** Where the provider has a picture of an item, of a kind; shown through `pictureSrc`. */
function picture(item: Item, kind: string): string | undefined {
  const data = item.data;
  if (data === null || typeof data !== "object" || Array.isArray(data)) return undefined;
  const images = (data as Record<string, unknown>).images;
  if (!Array.isArray(images)) return undefined;
  for (const image of images) {
    if (image && typeof image === "object" && (image as Record<string, unknown>).kind === kind) {
      const url = (image as Record<string, unknown>).url;
      if (typeof url === "string") return url;
    }
  }
  return undefined;
}

function duration(seconds: string): string {
  const total = Number(seconds);
  if (!Number.isFinite(total) || total <= 0) return "";
  return `${Math.floor(total / 60)}:${String(Math.floor(total % 60)).padStart(2, "0")}`;
}

function byDate(a: Item, b: Item): number {
  return text(a, "releaseDate").localeCompare(text(b, "releaseDate")) || a.name.localeCompare(b.name);
}

/** Whether a group of an artist's albums starts open, as the UI settings say for its kind. */
function expandedByDefault(ui: UiSettings, group: string): boolean {
  const kind = group.split(" (")[0];
  switch (kind) {
    case "Album":
      return ui.expandAlbumByDefault;
    case "Single":
      return ui.expandSingleByDefault;
    case "EP":
      return ui.expandEPByDefault;
    case "Broadcast":
      return ui.expandBroadcastByDefault;
    default:
      return ui.expandOtherByDefault;
  }
}

/** A group's name as its heading says it: the kind in the reader's words where there are any. */
function groupHeading(group: string): string {
  return group.replace(/^Album(?=$| \()/, t("Album")).replace(/^Other(?=$| \()/, t("Other"));
}

/** The albums of an artist, grouped by their kind, as covers to open (upstream Lidarr's artist details). */
export function MusicAlbums({ title, type }: { title: TitleDetail; type: MediaTypeDescriptor }) {
  const [versionId, setVersionId] = useState(title.versions[0]?.id);
  const version = title.versions.find((candidate) => candidate.id === versionId) ?? title.versions[0];
  const statistics = useQuery(statisticsQuery(title.id));
  const files = useQuery(titleFilesQuery(title.id));
  const [open, setOpen] = useState<Item | null>(null);
  const [retagging, setRetagging] = useState(false);
  const [monitoring, setMonitoring] = useState(false);
  const [profiling, setProfiling] = useState(false);
  const albumKind = type.itemKinds[0];
  const ui = useUiSettings();
  const albums = useMemo(() => title.items.filter((item) => item.parentId === null).sort(byDate).reverse(), [title.items]);
  const groups = useMemo(() => {
    const map = new Map<string, Item[]>();
    for (const album of albums) {
      const kind = text(album, "albumType") || "Other";
      const secondary = text(album, "secondaryTypes");
      const group = secondary ? `${kind} (${secondary})` : kind;
      map.set(group, [...(map.get(group) ?? []), album]);
    }
    // The kinds as the items name them, which is not translated.
    const order = ["Album", "EP", "Single", "Broadcast", "Other"];
    return [...map.entries()].sort(([a], [b]) => {
      const rank = (name: string) => {
        const index = order.findIndex((kind) => name === kind || name.startsWith(`${kind} (`));
        return (index === -1 ? order.length : index) * 2 + (name.includes("(") ? 1 : 0);
      };
      return rank(a) - rank(b) || a.localeCompare(b);
    });
  }, [albums]);
  const figures = statistics.data?.find((entry) => entry.versionId === version?.id);
  const byAlbum = useMemo(() => new Map((figures?.albums ?? []).map((entry) => [entry.albumId, entry])), [figures]);
  const monitor = useAction(
    ({ album, monitored }: { album: Item; monitored: boolean }) => apiPut("/album/monitor", { albumIds: [album.id], monitored, versionId: version?.id ?? null }),
    { refresh: REFRESH, failed: t("Monitoring was not changed.") },
  );
  if (!version || !albumKind) return null;
  return (
    <section aria-labelledby="music-albums" className="mb-8">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 id="music-albums" className="text-lg font-semibold">
            {albumKind.plural}
          </h2>
          {figures ? (
            <p className="text-sm text-ink-muted">
              {t("{trackFileCount}/{totalTrackCount} tracks · {bytes}", { trackFileCount: figures.trackFileCount, totalTrackCount: figures.totalTrackCount, bytes: formatBytes(figures.sizeOnDisk) })}
            </p>
          ) : null}
        </div>
        <div className="flex flex-wrap items-end gap-2">
          {title.versions.length > 1 ? (
            <div className="w-full sm:w-64">
              <SelectField label={t("Monitoring shown for")} value={String(version.id)} onChange={(event) => setVersionId(Number(event.target.value))}>
                {title.versions.map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>
                    {candidate.name}
                  </option>
                ))}
              </SelectField>
            </div>
          ) : null}
          {type.addOptions.some((field) => field.key === "metadataProfileId") ? (
            <Button icon="library" onClick={() => setProfiling(true)}>
              {t("Metadata profile")}
            </Button>
          ) : null}
          <Button icon="check" onClick={() => setMonitoring(true)}>
            {t("Monitoring")}
          </Button>
          <Button icon="tag" onClick={() => setRetagging(true)}>
            {t("Retag")}
          </Button>
        </div>
      </div>
      {albums.length === 0 ? (
        <p className={`${card} p-4 text-sm text-ink-muted`}>{t("No {plural} are known for this yet. Refresh the artist to fetch them.", { plural: albumKind.plural.toLowerCase() })}</p>
      ) : (
        groups.map(([group, members]) => (
          <details key={group} aria-label={groupHeading(group)} className="mb-6" open={expandedByDefault(ui, group)}>
            <summary className="mb-2 min-h-11 cursor-pointer font-semibold">
              {groupHeading(group)} <span className="text-sm font-normal text-ink-muted">({members.length})</span>
            </summary>
            <ul className="grid grid-cols-2 gap-4 sm:grid-cols-3 lg:grid-cols-5">
              {members.map((album) => (
                <AlbumCard
                  key={album.id}
                  album={album}
                  version={version}
                  figures={byAlbum.get(album.id)}
                  busy={monitor.isPending}
                  onOpen={() => setOpen(album)}
                  onMonitor={(monitored) => monitor.mutate({ album, monitored })}
                />
              ))}
            </ul>
          </details>
        ))
      )}
      {open ? (
        <AlbumDialog
          album={title.items.find((item) => item.id === open.id) ?? open}
          title={title}
          version={version}
          files={(files.data ?? []).filter((file) => file.versionId === version.id)}
          figures={byAlbum.get(open.id)}
          onClose={() => setOpen(null)}
        />
      ) : null}
      {retagging ? <RetagDialog artistId={title.id} albumId={null} name={title.name} onClose={() => setRetagging(false)} /> : null}
      {monitoring ? <ArtistMonitorDialog title={title} version={version} onClose={() => setMonitoring(false)} /> : null}
      {profiling ? <MetadataProfileDialog title={title} onClose={() => setProfiling(false)} /> : null}
    </section>
  );
}

/** Which metadata profile the artist has, and with it which albums the library keeps. */
function MetadataProfileDialog({ title, onClose }: { title: TitleDetail; onClose: () => void }) {
  const profiles = useQuery(metadataProfilesQuery());
  const [picked, setPicked] = useState<number | null>(null);
  const data = title.data as { metadataProfileId?: unknown } | null;
  const current = typeof data?.metadataProfileId === "number" ? data.metadataProfileId : null;
  // An artist without a profile, or whose profile is gone, is held to the default one.
  const chosen = picked ?? (profiles.data?.some((profile) => profile.id === current) ? current : (defaultMetadataProfile(profiles.data ?? [])?.id ?? null));
  const save = useAction(
    async () => {
      await apiPut("/artist/editor", { titleIds: [title.id], metadataProfileId: chosen });
      // The albums follow the profile when the artist is read again.
      await apiPost("/command", { name: "RefreshArtist", body: { artistIds: [title.id] } });
    },
    { refresh: [...REFRESH, "command"], done: () => t("{name} is being refreshed", { name: title.name }), failed: t("{name} was not changed.", { name: title.name }), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={t("Metadata profile")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} disabled={chosen === null} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <QueryView query={profiles} loading={t("Loading the profiles")} failure={t("The profiles could not be loaded.")} compact>
        {() => (
          <MetadataProfileSelect help={t("Saving refreshes the artist. Albums the profile leaves out are then removed from the library, unless they have files or were added by hand.")} value={chosen} onChange={setPicked} />
        )}
      </QueryView>
    </Dialog>
  );
}

function AlbumCard({
  album,
  version,
  figures,
  busy,
  onOpen,
  onMonitor,
}: {
  album: Item;
  version: Version;
  figures: AlbumStatistics | undefined;
  busy: boolean;
  onOpen: () => void;
  onMonitor: (monitored: boolean) => void;
}) {
  const cover = picture(album, "cover");
  const monitored = album.monitoredIn.includes(version.id);
  const year = text(album, "releaseDate").slice(0, 4);
  const complete = figures && figures.totalTrackCount > 0 && figures.trackFileCount >= figures.totalTrackCount;
  return (
    <li className={`${card} flex flex-col overflow-hidden`}>
      <button type="button" className="group cursor-pointer text-start" onClick={onOpen}>
        <div className="relative aspect-square w-full bg-line/40">
          {cover ? <img src={pictureSrc(cover, 250)} alt="" loading="lazy" className="peer size-full object-cover transition-opacity group-hover:opacity-90" /> : null}
          <div className={cn("absolute inset-0 items-center justify-center text-ink-muted", cover ? "hidden peer-data-missing:flex" : "flex")}>
            <Icon name="music" className="size-10" />
          </div>
        </div>
        <div className="px-3 pt-2">
          <p className="truncate font-medium" title={album.name}>
            {album.name}
          </p>
          <p className="text-xs text-ink-muted">{year || t("Date unknown")}</p>
        </div>
      </button>
      <div className="mt-auto flex flex-wrap items-center justify-between gap-x-2 px-3 pb-2">
        {figures ? (
          <Badge tone={complete ? "ok" : figures.trackFileCount > 0 ? "warn" : monitored ? "danger" : "neutral"}>
            {figures.trackFileCount}/{figures.totalTrackCount || figures.trackCount}
          </Badge>
        ) : (
          <span />
        )}
        <label className="flex min-h-11 cursor-pointer items-center gap-2 text-sm text-ink-muted">
          <input
            type="checkbox"
            className="size-5 accent-(--color-accent) aria-disabled:opacity-50"
            checked={monitored}
            aria-disabled={busy || undefined}
            onChange={(event) => {
              if (!busy) onMonitor(event.target.checked);
            }}
            aria-label={t("Monitor {name}", { name: album.name })}
          />
          <span aria-hidden="true">{t("Monitor")}</span>
        </label>
      </div>
    </li>
  );
}

/** One album: its releases and the one its files are of, its tracks with their files, and its search (upstream Lidarr's album details). */
function AlbumDialog({
  album,
  title,
  version,
  files,
  figures,
  onClose,
}: {
  album: Item;
  title: TitleDetail;
  version: Version;
  files: MediaFile[];
  figures: AlbumStatistics | undefined;
  onClose: () => void;
}) {
  const releases = title.items.filter((item) => item.parentId === album.id);
  const chosen = releases.find((release) => release.monitoredIn.includes(version.id)) ?? releases[0];
  const [releaseId, setReleaseId] = useState(chosen?.id);
  const release = releases.find((candidate) => candidate.id === releaseId) ?? chosen;
  const tracks = release
    ? title.items
        .filter((item) => item.parentId === release.id)
        .sort((a, b) => (a.number ?? 0) - (b.number ?? 0))
    : [];
  const fileOf = (track: Item) => files.find((file) => file.itemIds.includes(track.id));
  const albumFiles = files.filter((file) => tracks.some((track) => file.itemIds.includes(track.id)));
  const [removing, setRemoving] = useState(false);
  const [retagging, setRetagging] = useState(false);
  const [inspecting, setInspecting] = useState<MediaFile | null>(null);
  const change = useAction((body: Record<string, unknown>) => apiPut(`/album/${album.id}`, { ...body, versionId: version.id }), {
    refresh: REFRESH,
    done: () => t("{name} was changed", { name: album.name }),
    failed: t("{name} was not changed.", { name: album.name }),
  });
  const refresh = useAction(() => apiPost(`/album/${album.id}/refresh`), {
    refresh: REFRESH,
    done: () => t("{name} was refreshed", { name: album.name }),
    failed: t("{name} was not refreshed.", { name: album.name }),
  });
  const search = useAction(() => apiPost("/release/search/automatic", { titleId: title.id, versionId: version.id, itemIds: [album.id] }), {
    refresh: ["queue", "history"],
    done: () => t("Searched for {name}", { name: album.name }),
    failed: t("The search did not run."),
  });
  const year = text(album, "releaseDate").slice(0, 10);
  const facts: [string, string][] = [
    [t("Released"), year],
    [t("Type"), [text(album, "albumType"), text(album, "secondaryTypes")].filter(Boolean).join(" · ")],
    [t("Genres"), text(album, "genres")],
    [t("Tracks"), figures ? tn("{trackFileCount} of {count} track on disk", "{trackFileCount} of {count} tracks on disk", figures.totalTrackCount, { trackFileCount: figures.trackFileCount }) : ""],
    [t("Size"), figures ? formatBytes(figures.sizeOnDisk) : ""],
  ].filter((entry): entry is [string, string] => entry[1] !== "");
  const overview = text(album, "overview");
  const cover = picture(album, "cover");
  return (
    <Dialog
      open
      title={album.name}
      onClose={onClose}
      footer={
        <>
          <Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>
            {t("Delete")}
          </Button>
          <Button icon="tag" onClick={() => setRetagging(true)}>
            {t("Retag")}
          </Button>
          <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
            {t("Refresh")}
          </Button>
          <Button variant="primary" icon="search" busy={search.isPending} onClick={() => search.mutate(undefined)}>
            {t("Search")}
          </Button>
          <Button onClick={onClose}>{t("Close")}</Button>
        </>
      }
    >
      <div className="flex flex-col gap-5">
        <div className="flex flex-col gap-4 sm:flex-row">
          {cover ? <Artwork src={pictureSrc(cover, 500)} alt="" icon="music" className="size-40 shrink-0" /> : null}
          <div className="flex min-w-0 flex-col gap-2">
            <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
              {facts.map(([name, value]) => (
                <div key={name} className="contents">
                  <dt className="text-ink-muted">{name}</dt>
                  <dd>{value}</dd>
                </div>
              ))}
            </dl>
            {overview ? <p className="text-sm leading-relaxed">{overview}</p> : null}
          </div>
        </div>
        <section aria-label={t("Release")} className="flex flex-col gap-3">
          <h3 className="font-semibold">{t("Release")}</h3>
          {releases.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("No releases are known for this album yet. Refresh it to fetch them.")}</p>
          ) : (
            <>
              <SelectField
                label={t("The release the files are of")}
                help={t("Files are matched against this release's tracks, and named by it.")}
                value={String(release?.id ?? "")}
                onChange={(event) => {
                  const id = Number(event.target.value);
                  setReleaseId(id);
                  change.mutate({ releaseId: id });
                }}
              >
                {releases.map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>
                    {[candidate.name, text(candidate, "format"), text(candidate, "trackCount") && tn("{count} track", "{count} tracks", Number(text(candidate, "trackCount"))), text(candidate, "country"), text(candidate, "releaseDate").slice(0, 4), text(candidate, "labels")]
                      .filter(Boolean)
                      .join(" · ")}
                  </option>
                ))}
              </SelectField>
              <Switch
                label={t("Any release is fine")}
                help={t("Take files of any release of the album, and choose the release that fits them best.")}
                checked={flag(album, "anyReleaseOk")}
                busy={change.isPending}
                onChange={(value) => change.mutate({ anyReleaseOk: value })}
              />
            </>
          )}
        </section>
        <section aria-label={t("Tracks")}>
          <h3 className="mb-1 font-semibold">{t("Tracks")}</h3>
          {tracks.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("The release has no tracks listed.")}</p>
          ) : (
            <ol className="divide-y divide-line text-sm">
              {tracks.map((track) => {
                const file = fileOf(track);
                return (
                  <li key={track.id} className="flex min-h-11 items-center gap-3">
                    <span className="w-12 shrink-0 text-ink-muted tabular-nums">
                      {text(track, "mediumNumber") && Number(text(track, "mediumNumber")) > 1 ? `${text(track, "mediumNumber")}-` : ""}
                      {text(track, "trackNumber") || track.number}
                    </span>
                    <span className="min-w-0 flex-1 truncate">{track.name}</span>
                    <span className="shrink-0 text-ink-muted tabular-nums">{duration(text(track, "duration"))}</span>
                    {file ? (
                      <button type="button" className="shrink-0 cursor-pointer" onClick={() => setInspecting(file)} aria-label={t("The file of {name}", { name: track.name })}>
                        <Badge tone="ok">{file.qualityName}</Badge>
                      </button>
                    ) : (
                      <Badge tone={album.monitoredIn.includes(version.id) ? "warn" : "neutral"}>{t("Missing")}</Badge>
                    )}
                  </li>
                );
              })}
            </ol>
          )}
        </section>
        <section aria-label={t("Files")}>
          <h3 className="mb-1 font-semibold">{t("Files")}</h3>
          {albumFiles.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Nothing is on disk for this album yet.")}</p>
          ) : (
            <ul className="divide-y divide-line text-sm">
              {albumFiles.map((file) => (
                <li key={file.id} className="flex min-h-11 items-center gap-3">
                  <span className="min-w-0 flex-1 wrap-anywhere">{file.relativePath}</span>
                  <Badge tone="accent">{file.qualityName}</Badge>
                  <span className="shrink-0 text-ink-muted">{formatBytes(file.size)}</span>
                  <IconButton icon="info" label={t("Details of {relativePath}", { relativePath: file.relativePath })} onClick={() => setInspecting(file)} />
                </li>
              ))}
            </ul>
          )}
        </section>
        <ReleaseSearch title={title} itemId={album.id} />
      </div>
      {inspecting ? <TrackFileDialog file={inspecting} onClose={() => setInspecting(null)} /> : null}
      {retagging ? <RetagDialog artistId={title.id} albumId={album.id} name={album.name} onClose={() => setRetagging(false)} /> : null}
      {removing ? <DeleteAlbumDialog album={album} onClose={() => setRemoving(false)} onDeleted={onClose} /> : null}
    </Dialog>
  );
}

function DeleteAlbumDialog({ album, onClose, onDeleted }: { album: Item; onClose: () => void; onDeleted: () => void }) {
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [exclude, setExclude] = useState(false);
  const remove = useAction(() => apiDelete(`/album/${album.id}?deleteFiles=${deleteFiles}&addImportExclusion=${exclude}`), {
    refresh: REFRESH,
    done: () => t("{name} was deleted", { name: album.name }),
    failed: t("{name} was not deleted.", { name: album.name }),
    onDone: () => {
      onClose();
      onDeleted();
    },
  });
  return (
    <ConfirmDialog open title={t("Delete {name}?", { name: album.name })} confirmLabel={t("Delete")} destructive busy={remove.isPending} onConfirm={() => remove.mutate(undefined)} onClose={onClose}>
      <div className="flex flex-col gap-3">
        <p>{t("The album leaves the library. A refresh of the artist brings it back unless it is excluded.")}</p>
        <Switch label={t("Delete its files")} help={t("The track files go to the recycle bin, or are deleted when there is none.")} checked={deleteFiles} onChange={setDeleteFiles} />
        <Switch label={t("Exclude it from import lists and refreshes")} checked={exclude} onChange={setExclude} />
      </div>
    </ConfirmDialog>
  );
}

/** The tags of a track file and what its file is (upstream Lidarr's track file details). */
function TrackFileDialog({ file, onClose }: { file: MediaFile; onClose: () => void }) {
  const tags = useQuery(tagsQuery(file.id));
  return (
    <Dialog open title={file.relativePath.split("/").pop() ?? file.relativePath} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <div className="flex flex-col gap-4 text-sm">
        <p className="wrap-anywhere text-ink-muted">{file.path}</p>
        <p>
          <Badge tone="accent">{file.qualityName}</Badge> · {formatBytes(file.size)}
          {file.releaseGroup ? ` · ${file.releaseGroup}` : ""}
        </p>
        <QueryView query={tags} loading={t("Reading the tags")} failure={t("The tags could not be read.")} compact>
          {(found) => {
            const rows: [string, string][] = [
              [t("Title"), found.title],
              [t("Artist"), found.artist],
              [t("Album artist"), found.albumArtist],
              [t("Album"), found.album],
              [t("Track"), found.trackNumber ? (found.trackTotal ? t("{number} of {total}", { number: String(found.trackNumber), total: String(found.trackTotal) }) : String(found.trackNumber)) : ""],
              [t("Disc"), found.discNumber ? (found.discTotal ? t("{number} of {total}", { number: String(found.discNumber), total: String(found.discTotal) }) : String(found.discNumber)) : ""],
              [t("Year"), found.year ? String(found.year) : ""],
              [t("Date"), found.date],
              [t("Original date"), found.originalDate],
              [t("Label"), found.label],
              [t("Catalog number"), found.catalogNumber],
              [t("Country"), found.country],
              [t("Media"), found.mediaFormat],
              [t("Genres"), found.genres.join(", ")],
              [t("MusicBrainz recording"), found.recordingMbid],
              [t("MusicBrainz track"), found.trackMbid],
              [t("Comment"), found.comment],
            ];
            const shown = rows.filter(([, value]) => value !== "");
            return shown.length === 0 ? (
              <p className="text-ink-muted">{t("The file carries no tags.")}</p>
            ) : (
              <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
                {shown.map(([name, value]) => (
                  <div key={name} className="contents">
                    <dt className="text-ink-muted">{name}</dt>
                    <dd className="wrap-anywhere">{value}</dd>
                  </div>
                ))}
              </dl>
            );
          }}
        </QueryView>
      </div>
    </Dialog>
  );
}

/** What writing the tags would change in each file, and the writing of it for the files chosen (upstream Lidarr's retag preview). */
export function RetagDialog({ artistId, albumId, name, onClose }: { artistId: number; albumId: number | null; name: string; onClose: () => void }) {
  const preview = useQuery(retagQuery(artistId, albumId));
  const [skipped, setSkipped] = useState<Set<number>>(new Set());
  const chosen = (preview.data ?? []).filter((entry) => !skipped.has(entry.fileId)).map((entry) => entry.fileId);
  const write = useAction(() => apiPost<RetagOutcome>("/retag", { artistId, fileIds: chosen }), {
    refresh: REFRESH,
    done: (outcome) => tn("The tags of one file were written", "The tags of {count} files were written", outcome.written),
    failed: t("The tags were not written."),
    onDone: onClose,
  });
  return (
    <Dialog
      open
      title={t("Retag {name}", { name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" icon="tag" busy={write.isPending} disabled={chosen.length === 0} onClick={() => write.mutate(undefined)}>
            {t("Write tags")}
          </Button>
        </>
      }
    >
      <QueryView query={preview} loading={t("Comparing the tags")} failure={t("The tags could not be compared.")} compact>
        {(entries) =>
          entries.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("The tags of every file already say what the library knows.")}</p>
          ) : (
            <ul className="flex flex-col gap-3">
              {entries.map((entry) => (
                <li key={entry.fileId} className={`${card} p-3`}>
                  <div className="flex items-start gap-3">
                    <input
                      type="checkbox"
                      aria-label={t("Write the tags of {value}", { value: entry.path.split("/").pop() ?? entry.path })}
                      className="mt-1 size-5 shrink-0 cursor-pointer accent-(--color-accent)"
                      checked={!skipped.has(entry.fileId)}
                      onChange={(event) => {
                        const next = new Set(skipped);
                        if (event.target.checked) next.delete(entry.fileId);
                        else next.add(entry.fileId);
                        setSkipped(next);
                      }}
                    />
                    <span className="min-w-0 flex-1">
                      <span className="block font-medium wrap-anywhere">{entry.path.split("/").pop()}</span>
                      <span className="mt-1 grid grid-cols-[auto_1fr_auto_1fr] items-baseline gap-x-2 gap-y-0.5 text-sm">
                        {entry.changes.map((difference) => (
                          <span key={difference.field} className="contents">
                            <span className="text-ink-muted">{difference.field}</span>
                            <span className="wrap-anywhere line-through decoration-ink-muted">{difference.old || "—"}</span>
                            <Icon name="chevronRight" className="size-3 text-ink-muted" />
                            <span className="wrap-anywhere">{difference.new || "—"}</span>
                          </span>
                        ))}
                      </span>
                    </span>
                  </div>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </Dialog>
  );
}

const MONITOR_OPTIONS: [string, string][] = [
  ["all", t("All albums")],
  ["future", t("Future albums")],
  ["missing", t("Missing albums")],
  ["existing", t("Existing albums")],
  ["first", t("Only the first album")],
  ["latest", t("Only the latest album")],
  ["none", t("None")],
];

/** Sets which albums of an artist are monitored, by one of the monitoring options. */
function ArtistMonitorDialog({ title, version, onClose }: { title: TitleDetail; version: Version; onClose: () => void }) {
  const [monitor, setMonitor] = useState("all");
  const apply = useAction(() => apiPut(`/artist/${title.id}/monitor`, { versionId: version.id, monitor }), {
    refresh: REFRESH,
    done: () => t("The albums of {name} that are monitored were changed", { name: title.name }),
    failed: t("Monitoring was not changed."),
    onDone: onClose,
  });
  return (
    <Dialog
      open
      title={t("Monitoring of {name}", { name: title.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={apply.isPending} onClick={() => apply.mutate(undefined)}>
            {t("Apply")}
          </Button>
        </>
      }
    >
      <SelectField label={t("Monitor")} help={t("For {name}. Albums are monitored or not as the option says.", { name: version.name })} value={monitor} onChange={(event) => setMonitor(event.target.value)}>
        {MONITOR_OPTIONS.map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </SelectField>
    </Dialog>
  );
}
