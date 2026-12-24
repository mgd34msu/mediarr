import { cn } from "@/ui/cn";
import { moduleOf } from "@/app/media/registry";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { MediaFile, MediaHistoryRecord, MediaTypeDescriptor, RenamePreview, ScanResult, Title, TitleDetail } from "@/lib/api-types";
import { formatBytes, formatDateTime, formatRelative, formatRuntime } from "@/lib/format";
import {
  dataCollection,
  dataCredits,
  dataImages,
  dataList,
  dataRatings,
  dataText,
  EVENT_LABEL,
  pickDataImage,
  pictureSrc,
  renamePreviewQuery,
  titleFilesQuery,
  titleHistoryQuery,
} from "@/lib/library";
import { useCan } from "@/lib/auth";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { Switch } from "@/ui/form";
import { Artwork } from "../../components/Artwork";
import { fieldValueName, statusName } from "./status";
import { t, tn } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["title", "mediaFile", "history"];

/** The top of a title's page: its backdrop across the width, its poster, what it is, and what can be done with it. */
export function TitleHero({ title, type, actions, children }: { title: Title; type: MediaTypeDescriptor; actions: ReactNode; children?: ReactNode }) {
  const images = dataImages(title);
  const backdrop = pickDataImage(images, "fanart", "banner");
  const poster = pickDataImage(images, "poster", "cover", "thumb");
  const logo = pickDataImage(images, "clearlogo", "logo");
  const runtime = dataText(title, "runtime");
  const facts = [title.year, runtime ? formatRuntime(Number(runtime)) || t("{minutes} mins", { minutes: runtime }) : undefined, dataText(title, "certification"), statusName(dataText(title, "status"))].filter(
    (fact) => fact !== undefined && fact !== null && fact !== "",
  );
  const ratings = dataRatings(title);
  const genres = dataList(title, "genres");
  const tagline = dataText(title, "tagline");
  return (
    <header className="relative -mx-4 mb-8 overflow-hidden sm:-mx-6 sm:rounded-2xl">
      {backdrop ? (
        <>
          <img src={pictureSrc(backdrop.url)} alt="" className="absolute inset-0 size-full object-cover" />
          <div className="absolute inset-0 bg-linear-to-t from-canvas via-canvas/85 to-canvas/40" />
          <div className="absolute inset-0 bg-linear-to-r from-canvas/80 to-transparent rtl:bg-linear-to-l" />
        </>
      ) : (
        <div className="absolute inset-0 bg-linear-to-br from-accent/20 via-surface to-canvas rtl:bg-linear-to-bl" />
      )}
      <div className="relative flex flex-col gap-6 px-4 pt-24 pb-6 sm:flex-row sm:items-end sm:px-6 sm:pt-40">
        <Artwork src={poster ? pictureSrc(poster.url, 500) : undefined} alt="" icon={type.icon} className={cn(moduleOf(type).artwork === "square" ? "aspect-square w-40 sm:w-56" : "aspect-[2/3] w-36 sm:w-48", "shrink-0 shadow-xl")} />
        <div className="min-w-0 flex-1">
          {logo ? <img src={pictureSrc(logo.url, 70)} alt="" className="mb-3 h-12 w-auto max-w-full object-contain object-left data-missing:hidden sm:h-16 rtl:object-right" /> : null}
          <h1 className="text-3xl font-semibold tracking-tight sm:text-4xl">{title.name}</h1>
          {facts.length > 0 ? <p className="mt-2 text-ink-muted">{facts.join(" · ")}</p> : null}
          {tagline ? <p className="mt-2 text-ink-muted italic">{tagline}</p> : null}
          {genres.length > 0 || ratings.length > 0 ? (
            <p className="mt-3 flex flex-wrap gap-1.5">
              {ratings.map(([source, value]) => (
                <Badge key={source} tone="accent">
                  {source} {value.toFixed(1)}
                </Badge>
              ))}
              {genres.map((genre) => (
                <Badge key={genre}>{genre}</Badge>
              ))}
            </p>
          ) : null}
          {children}
          <div className="mt-4 flex flex-wrap gap-2">{actions}</div>
        </div>
      </div>
    </header>
  );
}

/** What the media type's descriptor says a title has, as the title has it. */
export function TitleFacts({ title, type, area }: { title: Title; type: MediaTypeDescriptor; area: string }) {
  const collection = dataCollection(title);
  const manages = useCan()("MANAGE_SETTINGS");
  const rows: [string, ReactNode][] = type.titleFields
    .map((field): [string, ReactNode] => [field.label, fieldValueName(field, dataText(title, field.key)) ?? null])
    .filter(([, value]) => value !== null);
  const original = dataText(title, "originalTitle");
  if (original && original !== title.name) rows.unshift([t("Original title"), original]);
  const language = dataText(title, "originalLanguage");
  if (language) rows.push([t("Original language"), language]);
  if (collection) {
    rows.push([
      t("Collection"),
      // Only those who manage the library may see its collections.
      manages ? (
        <Link key="collection" to="/$area/collections" params={{ area }} className="text-accent underline-offset-4 hover:underline">
          {collection.title}
        </Link>
      ) : (
        collection.title
      ),
    ]);
  }
  const ids = Object.entries(title.links);
  if (ids.length > 0) rows.push([t("Identifiers"), ids.map(([scheme, id]) => `${scheme} ${id}`).join(", ")]);
  if (rows.length === 0) return null;
  return (
    <dl className={`${card} mb-8 grid gap-x-6 gap-y-3 p-4 sm:grid-cols-2 lg:grid-cols-3`}>
      {rows.map(([label, value]) => (
        <div key={label} className="min-w-0">
          <dt className="text-sm text-ink-muted">{label}</dt>
          <dd className="wrap-anywhere">{value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** The people of a title, as a row that scrolls sideways. */
interface AlternateTitle {
  title: string;
  sourceType: string;
  country: string | null;
  language: string | null;
}

function alternateTitles(title: Title): AlternateTitle[] {
  const list = (title.data as Record<string, unknown>).alternateTitles;
  if (!Array.isArray(list)) return [];
  return list.flatMap((entry: unknown) => {
    if (typeof entry === "string") return [{ title: entry, sourceType: "tmdb", country: null, language: null }];
    if (typeof entry !== "object" || entry === null) return [];
    const one = entry as Record<string, unknown>;
    if (typeof one.title !== "string") return [];
    return [
      {
        title: one.title,
        sourceType: typeof one.sourceType === "string" ? one.sourceType : "tmdb",
        country: typeof one.country === "string" ? one.country : null,
        language: typeof one.language === "string" ? one.language : null,
      },
    ];
  });
}

/** The other names a movie goes by: TMDB's, and those given by hand, which can be changed. */
export function TitleAlternateTitles({ title, type }: { title: Title; type: MediaTypeDescriptor }) {
  const [editing, setEditing] = useState(false);
  if (type.api !== "movie") return null;
  const all = alternateTitles(title);
  const own = all.filter((one) => one.sourceType === "user");
  return (
    <section aria-labelledby="title-alternates" className="mb-8">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h2 id="title-alternates" className="text-lg font-semibold">
          {t("Also known as")}
        </h2>
        <Button icon="edit" onClick={() => setEditing(true)}>
          {t("Edit names given by hand")}
        </Button>
      </div>
      {all.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("No other names. Names given by hand count when releases and files are matched to the movie.")}</p>
      ) : (
        <ul className="flex flex-wrap gap-2">
          {all.map((one, index) => (
            <li key={`${one.title}-${index}`} className="flex items-center gap-1.5 rounded-lg border border-line px-2 py-1 text-sm">
              <span>{one.title}</span>
              {one.sourceType === "user" ? <Badge tone="accent">{t("By hand")}</Badge> : one.country ? <span className="text-xs text-ink-muted">{one.country}</span> : null}
            </li>
          ))}
        </ul>
      )}
      {editing ? <AlternateTitlesDialog titleId={title.id} names={own.map((one) => one.title)} onClose={() => setEditing(false)} /> : null}
    </section>
  );
}

function AlternateTitlesDialog({ titleId, names, onClose }: { titleId: number; names: string[]; onClose: () => void }) {
  const [text, setText] = useState(names.join("\n"));
  const save = useAction(
    () =>
      apiPut<Title>(`/movie/${titleId}/alternatetitles`, {
        titles: text
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
      }),
    {
      refresh: ["title", "titles"],
      done: () => t("The names were saved"),
      failed: t("The names were not saved."),
      onDone: onClose,
    },
  );
  return (
    <Dialog
      open
      title={t("Names given by hand")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-1.5">
        <label htmlFor="alternate-titles" className="text-sm font-medium">
          {t("One name a line")}
        </label>
        <textarea
          id="alternate-titles"
          aria-describedby="alternate-titles-help"
          rows={6}
          className="min-h-28 w-full rounded-lg border border-line bg-canvas px-3 py-2 text-base text-ink placeholder:text-ink-muted sm:text-sm"
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
        <p id="alternate-titles-help" className="text-xs text-ink-muted">
          {t("Names releases and files of this movie go by. Refreshing from TMDB keeps them.")}
        </p>
      </div>
    </Dialog>
  );
}

export function TitleCast({ title }: { title: Title }) {
  const cast = dataCredits(title).filter((credit) => credit.kind === "cast");
  if (cast.length === 0) return null;
  return (
    <section aria-labelledby="title-cast" className="mb-8">
      <h2 id="title-cast" className="mb-3 text-lg font-semibold">
        {t("Cast")}
      </h2>
      <ul className="-mx-4 flex snap-x gap-3 overflow-x-auto px-4 pb-2 sm:-mx-6 sm:px-6">
        {cast.map((credit, index) => (
          <li key={`${credit.name}-${index}`} className="w-28 shrink-0 snap-start">
            <Artwork src={credit.image ? pictureSrc(credit.image, 250) : undefined} alt="" icon="info" className="aspect-[2/3]" />
            <p className="mt-1.5 truncate text-sm font-medium">{credit.name}</p>
            {credit.character ? <p className="truncate text-sm text-ink-muted">{credit.character}</p> : null}
          </li>
        ))}
      </ul>
    </section>
  );
}

function mediaText(file: MediaFile): string {
  const info = file.mediaInfo;
  if (!info) return "";
  const parts = [
    info.width && info.height ? `${info.width}×${info.height}` : undefined,
    info.videoCodec ?? undefined,
    info.videoDynamicRangeType || undefined,
    info.audioCodec ? `${info.audioCodec}${info.audioChannels ? ` ${info.audioChannels}` : ""}` : undefined,
  ];
  return parts.filter(Boolean).join(" · ");
}

/** The files of a title on disk, across its versions. */
export function TitleFiles({ title }: { title: TitleDetail }) {
  const files = useQuery(titleFilesQuery(title.id));
  const [removing, setRemoving] = useState<MediaFile | null>(null);
  const remove = useAction((file: MediaFile) => apiDelete(`/file/${file.id}`), {
    refresh: REFRESH,
    done: (_, file) => t("{relativePath} was deleted", { relativePath: file.relativePath }),
    failed: t("The file was not deleted."),
    onDone: () => setRemoving(null),
  });
  const versions = new Map(title.versions.map((version) => [version.id, version.name]));
  const columns: Column<MediaFile>[] = [
    {
      id: "path",
      header: t("File"),
      primary: true,
      cell: (file) => (
        // Never narrower than this: the other columns would leave the name a letter a line.
        // The table scrolls sideways instead.
        <span className="block wrap-anywhere md:min-w-48">
          {file.relativePath}
          {title.versions.length > 1 ? <span className="text-ink-muted"> · <bdi>{versions.get(file.versionId)}</bdi></span> : null}
        </span>
      ),
    },
    { id: "quality", header: t("Quality"), cell: (file) => <Badge tone="accent">{file.qualityName}</Badge> },
    { id: "media", header: t("Media"), wideOnly: true, cell: mediaText },
    { id: "languages", header: t("Languages"), wideOnly: true, cell: (file) => file.languages.join(", ") },
    { id: "group", header: t("Group"), wideOnly: true, cell: (file) => file.releaseGroup ?? "" },
    { id: "score", header: t("Score"), wideOnly: true, cell: (file) => (file.customFormatScore === 0 ? "" : file.customFormatScore) },
    { id: "size", header: t("Size"), align: "end", cell: (file) => formatBytes(file.size) },
  ];
  return (
    <section aria-labelledby="title-files" className="mb-8">
      <h2 id="title-files" className="mb-3 text-lg font-semibold">
        {t("Files")}
      </h2>
      <QueryView query={files} loading={t("Loading the files")} failure={t("The files could not be loaded.")} compact>
        {(list) =>
          list.length === 0 ? (
            <p className={`${card} p-4 text-sm text-ink-muted`}>{t("Nothing is on disk for this yet.")}</p>
          ) : (
            // Cut off here: what the table hides for screen readers is placed out of its
            // scrolling box, and would make the whole page scroll sideways.
            <div className="relative overflow-x-clip">
              <DataList
                label={t("Files")}
                columns={columns}
                rows={list}
                rowKey={(file) => file.id}
                actions={(file) => <IconButton icon="trash" label={t("Delete {relativePath}", { relativePath: file.relativePath })} onClick={() => setRemoving(file)} />}
              />
            </div>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete this file?")}
        confirmLabel={t("Delete file")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("{path} is deleted from disk, into the recycle bin when one is set in Media management.", { path: removing?.path })}
      </ConfirmDialog>
    </section>
  );
}

function eventTone(record: MediaHistoryRecord) {
  switch (record.eventType) {
    case "downloadFolderImported":
    case "folderImported":
      return "ok" as const;
    case "downloadFailed":
      return "danger" as const;
    case "fileDeleted":
      return "warn" as const;
    default:
      return "neutral" as const;
  }
}

/** How many records of a title's history are shown at a time: a long series has hundreds. */
const HISTORY_STEP = 50;

/** What happened to a title: grabs, imports, failures, renames and deletions. */
export function TitleHistory({ titleId }: { titleId: number }) {
  const history = useQuery(titleHistoryQuery(titleId));
  const [open, setOpen] = useState<MediaHistoryRecord | null>(null);
  const [shown, setShown] = useState(HISTORY_STEP);
  const columns: Column<MediaHistoryRecord>[] = [
    { id: "event", header: t("Event"), cell: (record) => <Badge tone={eventTone(record)}>{EVENT_LABEL[record.eventType] ?? record.eventType}</Badge> },
    { id: "source", header: t("Release or file"), primary: true, cell: (record) => <span className="wrap-anywhere">{record.sourceTitle}</span> },
    { id: "quality", header: t("Quality"), wideOnly: true, cell: (record) => record.qualityName ?? "" },
    { id: "date", header: t("When"), cell: (record) => <time dateTime={record.date}>{formatRelative(record.date)}</time> },
  ];
  return (
    <section aria-labelledby="title-history" className="mb-8">
      <h2 id="title-history" className="mb-3 text-lg font-semibold">
        {t("History")}
      </h2>
      <QueryView query={history} loading={t("Loading the history")} failure={t("The history could not be loaded.")} compact>
        {(page) =>
          page.records.length === 0 ? (
            <p className={`${card} p-4 text-sm text-ink-muted`}>{t("Nothing has happened to this yet.")}</p>
          ) : (
            <>
              <DataList
                label={t("History")}
                columns={columns}
                rows={page.records.slice(0, shown)}
                rowKey={(record) => record.id}
                actions={(record) => <IconButton icon="info" label={t("Details of {sourceTitle}", { sourceTitle: record.sourceTitle })} onClick={() => setOpen(record)} />}
              />
              {page.records.length > shown ? (
                <div className="mt-2">
                  <Button variant="quiet" onClick={() => setShown(shown + HISTORY_STEP)}>
                    {t("Show more")}
                  </Button>
                </div>
              ) : null}
            </>
          )
        }
      </QueryView>
      {open ? (
        <Dialog open title={EVENT_LABEL[open.eventType] ?? open.eventType} onClose={() => setOpen(null)} footer={<Button onClick={() => setOpen(null)}>{t("Close")}</Button>}>
          <dl className="grid gap-3 text-sm">
            {(
              [
                [t("Release or file"), open.sourceTitle],
                [t("When"), formatDateTime(open.date)],
                [t("Quality"), open.qualityName],
                [t("Languages"), open.languages.join(", ")],
                [t("Custom formats"), open.customFormats.join(", ")],
                [t("Custom format score"), open.customFormatScore ? String(open.customFormatScore) : ""],
                [t("Download id"), open.downloadId],
                ...Object.entries(open.data),
              ] as [string, string | null][]
            )
              .filter(([, value]) => value)
              .map(([label, value]) => (
                <div key={label} className="min-w-0">
                  <dt className="text-ink-muted">{label}</dt>
                  <dd className="wrap-anywhere">{value}</dd>
                </div>
              ))}
          </dl>
        </Dialog>
      ) : null}
    </section>
  );
}

/** The files the naming settings would rename, and renaming them. */
export function RenameDialog({ title, onClose }: { title: TitleDetail; onClose: () => void }) {
  const preview = useQuery(renamePreviewQuery(title.id));
  const [skipped, setSkipped] = useState<Set<number>>(() => new Set());
  const rename = useAction((fileIds: number[]) => apiPost<number>(`/title/${title.id}/rename`, { fileIds }), {
    refresh: REFRESH,
    done: (count) => tn("One file was renamed", "{count} files were renamed", count),
    failed: t("The files were not renamed."),
    onDone: onClose,
  });
  const chosen = (preview.data ?? []).filter((entry) => !skipped.has(entry.fileId));
  return (
    <Dialog
      open
      title={t("Rename files of {name}", { name: title.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={rename.isPending} disabled={chosen.length === 0} onClick={() => rename.mutate(chosen.map((entry) => entry.fileId))}>
            {chosen.length > 0 ? t("Rename {count}", { count: chosen.length }) : t("Rename")}
          </Button>
        </>
      }
    >
      <QueryView query={preview} loading={t("Working out the new names")} failure={t("The new names could not be worked out.")} compact>
        {(entries: RenamePreview[]) =>
          entries.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Every file already has the name the naming settings give it.")}</p>
          ) : (
            <ul className="flex flex-col gap-3">
              {entries.map((entry) => (
                <li key={entry.fileId}>
                  <label className="flex cursor-pointer items-start gap-3" aria-label={t("Rename {existingPath}", { existingPath: entry.existingPath })}>
                    <input
                      type="checkbox"
                      className="mt-1 size-5 shrink-0 accent-(--color-accent)"
                      checked={!skipped.has(entry.fileId)}
                      onChange={(event) => {
                        const next = new Set(skipped);
                        if (event.target.checked) next.delete(entry.fileId);
                        else next.add(entry.fileId);
                        setSkipped(next);
                      }}
                    />
                    <span className="min-w-0 text-sm">
                      <span className="block wrap-anywhere text-ink-muted line-through">{entry.existingPath}</span>
                      <span className="block wrap-anywhere">{entry.newPath}</span>
                    </span>
                  </label>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </Dialog>
  );
}

/** Taking a title out of the library, with its files if asked. */
export function DeleteTitleDialog({ title, type, onClose, onDeleted }: { title: TitleDetail; type: MediaTypeDescriptor; onClose: () => void; onDeleted: () => void }) {
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [exclude, setExclude] = useState(false);
  // Some types are removed by their own routes, which also delete files and exclude.
  const ownRemoval = moduleOf(type).ownRemoval;
  const remove = useAction(
    () =>
      ownRemoval
        ? apiDelete(`/${type.api}/${title.id}?deleteFiles=${deleteFiles}&addImportExclusion=${exclude}`)
        : apiDelete(`/title/${title.id}`),
    {
      refresh: REFRESH,
      done: () => t("{name} was removed from the library", { name: title.name }),
      failed: t("{name} was not removed.", { name: title.name }),
      leave: onDeleted,
    },
  );
  return (
    <Dialog
      open
      title={t("Remove {name}?", { name: title.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            {t("Remove {titleLabel}", { titleLabel: type.titleLabel.toLowerCase() })}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm">{t("Mediarr forgets this {titleLabel}, its versions and what it monitors.", { titleLabel: type.titleLabel.toLowerCase() })}</p>
        {ownRemoval ? (
          <>
            <Switch
              label={t("Delete its folders")}
              help={t("The folders and every file in them are deleted, into the recycle bin when one is set.")}
              checked={deleteFiles}
              onChange={setDeleteFiles}
            />
            <Switch label={t("Keep import lists from adding it again")} help={t("It goes on the import list exclusions.")} checked={exclude} onChange={setExclude} />
          </>
        ) : (
          <p className="text-sm text-ink-muted">{t("Files on disk are left as they are.")}</p>
        )}
      </div>
    </Dialog>
  );
}

/** What a rescan found, said in a line. */
export function scanText(results: ScanResult[]): string {
  const added = results.reduce((sum, result) => sum + result.added.length, 0);
  const missing = results.reduce((sum, result) => sum + result.missing.length, 0);
  if (results.some((result) => result.folderMissing)) return t("The folder is not on disk");
  if (added === 0 && missing === 0) return t("Nothing changed on disk");
  return [added ? tn("One new file", "{count} new files", added) : "", missing ? tn("one gone", "{count} gone", missing) : ""].filter(Boolean).join(", ");
}
