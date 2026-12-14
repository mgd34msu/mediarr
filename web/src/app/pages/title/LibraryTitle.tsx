import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import type { MediaFile, MediaHistoryRecord, MediaTypeDescriptor, RenamePreview, ScanResult, Title, TitleDetail } from "@/lib/api-types";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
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
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { Switch } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { Artwork } from "../MetadataSearch";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["title", "mediaFile", "history"];

/** The top of a title's page: its backdrop across the width, its poster, what it is, and what can be done with it. */
export function TitleHero({ title, type, actions, children }: { title: Title; type: MediaTypeDescriptor; actions: ReactNode; children?: ReactNode }) {
  const images = dataImages(title);
  const backdrop = pickDataImage(images, "fanart", "banner");
  const poster = pickDataImage(images, "poster", "cover", "thumb");
  const logo = pickDataImage(images, "clearlogo", "logo");
  const runtime = dataText(title, "runtime");
  const facts = [title.year, runtime ? `${runtime} min` : undefined, dataText(title, "certification"), dataText(title, "status")].filter(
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
          <div className="absolute inset-0 bg-gradient-to-t from-canvas via-canvas/85 to-canvas/40" />
        </>
      ) : (
        <div className="absolute inset-0 bg-surface" />
      )}
      <div className="relative flex flex-col gap-6 px-4 pt-24 pb-6 sm:flex-row sm:items-end sm:px-6 sm:pt-40">
        <Artwork src={poster ? pictureSrc(poster.url, 500) : undefined} alt="" icon={type.icon} className="aspect-[2/3] w-36 shrink-0 shadow-xl sm:w-48" />
        <div className="min-w-0 flex-1">
          {logo ? <img src={pictureSrc(logo.url, 70)} alt="" className="mb-3 h-12 w-auto max-w-full object-contain object-left sm:h-16" /> : null}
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
  const rows: [string, ReactNode][] = type.titleFields
    .map((field): [string, ReactNode] => [field.label, dataText(title, field.key) ?? null])
    .filter(([, value]) => value !== null);
  const original = dataText(title, "originalTitle");
  if (original && original !== title.name) rows.unshift(["Original title", original]);
  const language = dataText(title, "originalLanguage");
  if (language) rows.push(["Original language", language]);
  if (collection) {
    rows.push([
      "Collection",
      <Link key="collection" to="/$area/collections" params={{ area }} className="text-accent underline-offset-4 hover:underline">
        {collection.title}
      </Link>,
    ]);
  }
  const ids = Object.entries(title.links);
  if (ids.length > 0) rows.push(["Identifiers", ids.map(([scheme, id]) => `${scheme} ${id}`).join(", ")]);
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
export function TitleCast({ title }: { title: Title }) {
  const cast = dataCredits(title).filter((credit) => credit.kind === "cast");
  if (cast.length === 0) return null;
  return (
    <section aria-labelledby="title-cast" className="mb-8">
      <h2 id="title-cast" className="mb-3 text-lg font-semibold">
        Cast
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
    done: (_, file) => `${file.relativePath} was deleted`,
    failed: "The file was not deleted.",
    onDone: () => setRemoving(null),
  });
  const versions = new Map(title.versions.map((version) => [version.id, version.name]));
  const columns: Column<MediaFile>[] = [
    {
      id: "path",
      header: "File",
      primary: true,
      cell: (file) => (
        <span className="wrap-anywhere">
          {file.relativePath}
          {title.versions.length > 1 ? <span className="text-ink-muted"> · {versions.get(file.versionId)}</span> : null}
        </span>
      ),
    },
    { id: "quality", header: "Quality", cell: (file) => <Badge tone="accent">{file.qualityName}</Badge> },
    { id: "media", header: "Media", wideOnly: true, cell: mediaText },
    { id: "languages", header: "Languages", wideOnly: true, cell: (file) => file.languages.join(", ") },
    { id: "group", header: "Group", wideOnly: true, cell: (file) => file.releaseGroup ?? "" },
    { id: "score", header: "Score", wideOnly: true, cell: (file) => (file.customFormatScore === 0 ? "" : file.customFormatScore) },
    { id: "size", header: "Size", align: "end", cell: (file) => formatBytes(file.size) },
  ];
  return (
    <section aria-labelledby="title-files" className="mb-8">
      <h2 id="title-files" className="mb-3 text-lg font-semibold">
        Files
      </h2>
      <QueryView query={files} loading="Loading the files" failure="The files could not be loaded." compact>
        {(list) =>
          list.length === 0 ? (
            <p className={`${card} p-4 text-sm text-ink-muted`}>Nothing is on disk for this yet.</p>
          ) : (
            <DataList
              label="Files"
              columns={columns}
              rows={list}
              rowKey={(file) => file.id}
              actions={(file) => <IconButton icon="trash" label={`Delete ${file.relativePath}`} onClick={() => setRemoving(file)} />}
            />
          )
        }
      </QueryView>
      <ConfirmDialog
        open={removing !== null}
        title="Delete this file?"
        confirmLabel="Delete file"
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {removing?.path} is deleted from disk, into the recycle bin when one is set in Media management.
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

/** What happened to a title: grabs, imports, failures, renames and deletions. */
export function TitleHistory({ titleId }: { titleId: number }) {
  const history = useQuery(titleHistoryQuery(titleId));
  const [open, setOpen] = useState<MediaHistoryRecord | null>(null);
  const columns: Column<MediaHistoryRecord>[] = [
    { id: "event", header: "Event", cell: (record) => <Badge tone={eventTone(record)}>{EVENT_LABEL[record.eventType] ?? record.eventType}</Badge> },
    { id: "source", header: "Release or file", primary: true, cell: (record) => <span className="wrap-anywhere">{record.sourceTitle}</span> },
    { id: "quality", header: "Quality", wideOnly: true, cell: (record) => record.qualityName ?? "" },
    { id: "date", header: "When", cell: (record) => <time dateTime={record.date}>{formatRelative(record.date)}</time> },
  ];
  return (
    <section aria-labelledby="title-history" className="mb-8">
      <h2 id="title-history" className="mb-3 text-lg font-semibold">
        History
      </h2>
      <QueryView query={history} loading="Loading the history" failure="The history could not be loaded." compact>
        {(page) =>
          page.records.length === 0 ? (
            <p className={`${card} p-4 text-sm text-ink-muted`}>Nothing has happened to this yet.</p>
          ) : (
            <DataList
              label="History"
              columns={columns}
              rows={page.records}
              rowKey={(record) => record.id}
              actions={(record) => <IconButton icon="info" label={`Details of ${record.sourceTitle}`} onClick={() => setOpen(record)} />}
            />
          )
        }
      </QueryView>
      {open ? (
        <Dialog open title={EVENT_LABEL[open.eventType] ?? open.eventType} onClose={() => setOpen(null)} footer={<Button onClick={() => setOpen(null)}>Close</Button>}>
          <dl className="grid gap-3 text-sm">
            {(
              [
                ["Release or file", open.sourceTitle],
                ["When", formatDateTime(open.date)],
                ["Quality", open.qualityName],
                ["Languages", open.languages.join(", ")],
                ["Custom formats", open.customFormats.join(", ")],
                ["Custom format score", open.customFormatScore ? String(open.customFormatScore) : ""],
                ["Download id", open.downloadId],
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
    done: (count) => `${count} ${count === 1 ? "file was" : "files were"} renamed`,
    failed: "The files were not renamed.",
    onDone: onClose,
  });
  const chosen = (preview.data ?? []).filter((entry) => !skipped.has(entry.fileId));
  return (
    <Dialog
      open
      title={`Rename files of ${title.name}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={rename.isPending} disabled={chosen.length === 0} onClick={() => rename.mutate(chosen.map((entry) => entry.fileId))}>
            Rename {chosen.length > 0 ? chosen.length : ""}
          </Button>
        </>
      }
    >
      <QueryView query={preview} loading="Working out the new names" failure="The new names could not be worked out." compact>
        {(entries: RenamePreview[]) =>
          entries.length === 0 ? (
            <p className="text-sm text-ink-muted">Every file already has the name the naming settings give it.</p>
          ) : (
            <ul className="flex flex-col gap-3">
              {entries.map((entry) => (
                <li key={entry.fileId}>
                  <label className="flex cursor-pointer items-start gap-3">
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
  const movie = type.id === "movie";
  const remove = useAction(
    () =>
      movie
        ? apiDelete(`/movie/${title.id}?deleteFiles=${deleteFiles}&addImportExclusion=${exclude}`)
        : apiDelete(`/title/${title.id}`),
    {
      refresh: REFRESH,
      done: () => `${title.name} was removed from the library`,
      failed: `${title.name} was not removed.`,
      onDone: onDeleted,
    },
  );
  return (
    <Dialog
      open
      title={`Remove ${title.name}?`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            Remove {type.titleLabel.toLowerCase()}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm">Mediarr forgets this {type.titleLabel.toLowerCase()}, its versions and what it monitors.</p>
        {movie ? (
          <>
            <Switch
              label="Delete its folders"
              help="The folders and every file in them are deleted, into the recycle bin when one is set."
              checked={deleteFiles}
              onChange={setDeleteFiles}
            />
            <Switch label="Keep import lists from adding it again" help="It goes on the import list exclusions." checked={exclude} onChange={setExclude} />
          </>
        ) : (
          <p className="text-sm text-ink-muted">Files on disk are left as they are.</p>
        )}
      </div>
    </Dialog>
  );
}

/** What a rescan found, said in a line. */
export function scanText(results: ScanResult[]): string {
  const added = results.reduce((sum, result) => sum + result.added.length, 0);
  const missing = results.reduce((sum, result) => sum + result.missing.length, 0);
  if (results.some((result) => result.folderMissing)) return "The folder is not on disk";
  if (added === 0 && missing === 0) return "Nothing changed on disk";
  return [added ? `${added} new ${added === 1 ? "file" : "files"}` : "", missing ? `${missing} gone` : ""].filter(Boolean).join(", ");
}

export function NoFilesYet({ type }: { type: MediaTypeDescriptor }) {
  return (
    <EmptyState icon={type.icon} title="Nothing on disk yet">
      <span className="inline-flex items-center gap-1">
        <Icon name="search" className="size-4" /> Search for it, or import a file by hand.
      </span>
    </EmptyState>
  );
}
