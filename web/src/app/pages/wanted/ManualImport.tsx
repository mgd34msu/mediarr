import { useQueries, useQuery } from "@tanstack/react-query";
import { useLocation, useNavigate, useSearch } from "@tanstack/react-router";
import { type FormEvent, type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { ImportFileResult, ImportMode, ManualImportCandidate, MediaFile, Title } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { manualImportQuery, titleFilesQuery } from "@/lib/library";
import { libraryQuery, mediaTypesQuery, titleQuery } from "@/lib/queries";
import type { Item } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { SearchBox } from "@/ui/SearchBox";
import { t } from "@/lib/i18n";
import { FileDetails, itemsText, type Picked, type ReleaseChoice, topItem } from "./FileDetails";

declare module "@tanstack/react-router" {
  interface HistoryState {
    /** The version a download was grabbed for, given along by the queue when it opens this page. */
    grabbedVersion?: number;
  }
}

/** A title of the library, picked by searching for it. */
function TitlePicker({ onPick, onClose }: { onPick: (title: Title) => void; onClose: () => void }) {
  const types = useQuery(mediaTypesQuery());
  const [mediaType, setMediaType] = useState("");
  const [search, setSearch] = useState("");
  const chosenType = mediaType || types.data?.[0]?.id || "";
  const titles = useQuery({ ...libraryQuery(chosenType, { page: 1, search }), enabled: chosenType !== "" && search !== "" });
  return (
    <Dialog open title={t("Which title is this?")} onClose={onClose} footer={<Button onClick={onClose}>{t("Cancel")}</Button>}>
      <div className="flex flex-col gap-3">
        {(types.data?.length ?? 0) > 1 ? (
          <SelectField label={t("Media type")} value={chosenType} onChange={(event) => setMediaType(event.target.value)}>
            {types.data?.map((type) => (
              <option key={type.id} value={type.id}>
                {type.plural}
              </option>
            ))}
          </SelectField>
        ) : null}
        <SearchBox label={t("Search the library")} value={search} onSearch={setSearch} />
        {search === "" ? null : (
          <QueryView query={titles} loading={t("Searching")} failure={t("The library could not be searched.")} compact>
            {(page) =>
              page.records.length === 0 ? (
                <p className="text-sm text-ink-muted">{t("Nothing in the library matches.")}</p>
              ) : (
                <ul className="flex flex-col">
                  {page.records.map((title) => (
                    <li key={title.id}>
                      <button type="button" className="flex min-h-11 w-full cursor-pointer items-center rounded-lg px-2 text-start hover:bg-line/40" onClick={() => onPick(title)}>
                        {title.name}
                        {title.year ? <span className="ms-1 text-ink-muted">({title.year})</span> : null}
                      </button>
                    </li>
                  ))}
                </ul>
              )
            }
          </QueryView>
        )}
      </div>
    </Dialog>
  );
}

interface Choice {
  titleId: number | null;
  titleName: string | null;
  mediaType: string | null;
}

/** A version picked for a file. It counts for as long as the file has the title the version is of. */
interface VersionChoice {
  titleId: number;
  versionId: number;
}

/**
 * A file of the folder, with what the server made of it for each media type that could hold
 * it: it lists a video once for films and once for series.
 */
interface FileRow {
  path: string;
  readings: ManualImportCandidate[];
  /** The reading to start from: one that knows the title and what of it the file holds, if any does. */
  first: ManualImportCandidate;
}

function fileRows(list: ManualImportCandidate[]): FileRow[] {
  const byPath = new Map<string, ManualImportCandidate[]>();
  for (const candidate of list) byPath.set(candidate.path, [...(byPath.get(candidate.path) ?? []), candidate]);
  return [...byPath].flatMap(([path, readings]) => {
    const first =
      readings.find((reading) => reading.titleId !== null && !reading.rejections.some((rejection) => rejection.reason === "unknownItems")) ??
      readings.find((reading) => reading.titleId !== null) ??
      readings[0];
    return first ? [{ path, readings, first }] : [];
  });
}

/** The folder a file lies in. A backslash is part of a name, except on Windows. */
function folderOf(path: string): string {
  return path.slice(0, Math.max(path.lastIndexOf("/"), path.startsWith("/") ? -1 : path.lastIndexOf("\\"), 0));
}

/** The recording a track is of, which is the same on every release that has the song. */
function recordingOf(item: Item | undefined): string | undefined {
  const data = item?.data;
  const id = data !== null && typeof data === "object" && "recordingId" in data ? data.recordingId : undefined;
  return typeof id === "string" && id !== "" ? id : undefined;
}

/** An album as it lies in the folder of a file. */
function albumIn(path: string, album: number): string {
  return `${album} ${folderOf(path)}`;
}

/** Files of a folder or a download, imported by hand into the titles they are of. */
export function ManualImportPage() {
  const view = useSearch({ from: "/wanted/manual-import" });
  const grabbedVersion = useLocation({ select: (location) => location.state.grabbedVersion });
  const navigate = useNavigate({ from: "/wanted/manual-import" });
  const [folder, setFolder] = useState(view.folder);
  const [filterExisting, setFilterExisting] = useState(true);
  const candidates = useQuery(manualImportQuery({ folder: view.folder, downloadId: view.downloadId, filterExistingFiles: filterExisting }));
  const types = useQuery(mediaTypesQuery());
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  const [versionChoices, setVersionChoices] = useState<Record<string, VersionChoice>>({});
  const [picks, setPicks] = useState<Record<string, Picked>>({});
  // The files of an album in one folder are matched to one release, all of them together. So a
  // release is not chosen for a file, but for its album as it lies in that folder.
  const [releases, setReleases] = useState<ReadonlyMap<string, number>>(() => new Map());
  /** The files a title is being picked for, and those whose details are being set. */
  const [picking, setPicking] = useState<string[] | null>(null);
  const [setting, setSetting] = useState<string[] | null>(null);
  const [pickedMode, setMode] = useState<ImportMode | null>(null);
  // A download's client says whether its files must stay; nothing says so of a folder, so
  // whether they are moved or left there is for the person to say.
  const mode = view.downloadId !== "" ? (pickedMode ?? "auto") : pickedMode === "auto" ? null : pickedMode;
  const [results, setResults] = useState<ImportFileResult[] | null>(null);
  /** The files imported since the folder was read, by all the imports together. */
  const [imported, setImported] = useState<ReadonlySet<string>>(() => new Set());

  const rows = fileRows(candidates.data ?? []);
  const choiceOf = (row: FileRow): Choice =>
    choices[row.path] ?? { titleId: row.first.titleId, titleName: row.first.titleName, mediaType: row.first.titleId === null ? null : row.first.mediaType };
  const titleIds = [...new Set(rows.flatMap((row) => choiceOf(row).titleId ?? []))];
  const titles = useQueries({ queries: titleIds.map((id) => titleQuery(id)) });
  const titleOf = new Map(titleIds.map((id, index) => [id, titles[index]]));
  const itemsOf = new Map(titleIds.map((id, index) => [id, new Map((titles[index]?.data?.items ?? []).map((item) => [item.id, item]))]));

  /** What a file is taken to be: what a person set, else what the server read. */
  const resolve = (row: FileRow) => {
    const { titleId, titleName, mediaType } = choiceOf(row);
    // What the server read for the media type of the title; a film's quality is not a series'.
    const reading = row.readings.find((candidate) => candidate.mediaType === mediaType) ?? row.first;
    const sameType = mediaType === null || reading.mediaType === mediaType;
    const sameTitle = titleId !== null && reading.titleId === titleId;
    const picked = picks[row.path] ?? {};
    const title = titleId === null ? undefined : titleOf.get(titleId);
    const versions = title?.data?.versions ?? [];
    // The version a file goes to: the one picked, else the one the download was grabbed for,
    // else the one the server proposes, else the only one there is. Null when nobody has said
    // which of several it is, and while the versions are not known: an import takes the place
    // of the file a version has, so it is never guessed.
    const chosenVersion = versionChoices[row.path];
    const proposed = versions.find((version) => version.id === grabbedVersion)?.id ?? (sameTitle ? reading.versionId : null);
    const said = chosenVersion !== undefined && chosenVersion.titleId === titleId ? chosenVersion.versionId : proposed;
    const versionId = versions.some((version) => version.id === said) ? said : versions.length === 1 ? (versions[0]?.id ?? null) : null;
    // Never an empty list, which the server takes to be every file of the title: null has it
    // read the name, and refuse the file when the name does not say.
    const pickedItems = picked.items?.titleId === titleId ? picked.items?.ids : undefined;
    const known = pickedItems ?? (sameTitle ? reading.itemIds : []);
    const type = types.data?.find((candidate) => candidate.id === mediaType);
    // The album a file is of, for a media type whose files are matched album by album.
    const album = type?.itemKinds.some((kind) => kind.exclusive) && titleId !== null && known[0] !== undefined ? topItem(itemsOf.get(titleId) ?? new Map(), known[0]) : undefined;
    const release = album && releases.get(albumIn(row.path, album.id));
    // Tracks a person named hold, unless the album was said to be another release since.
    const tracksNamed =
      album !== undefined &&
      pickedItems !== undefined &&
      pickedItems.every((id) => {
        const parent = itemsOf.get(titleId ?? 0)?.get(id)?.parentId ?? null;
        return parent !== null && parent !== album.id && (release === undefined || parent === release);
      });
    const itemIds = album && release !== undefined && !tracksNamed ? [album.id, release] : known.length > 0 ? known : null;
    const pickedQuality = picked.quality !== undefined && picked.quality.mediaType === mediaType ? picked.quality : undefined;
    // Whether anything differs from what the server supposed when it listed the file. What it
    // said then, what the file holds and what is in its way, does not count any more.
    const changed = !sameTitle ? titleId !== null : (versionId !== null && versionId !== reading.versionId) || release !== undefined || Object.keys(picked).length > 0;
    return {
      path: row.path,
      name: reading.name,
      relativePath: reading.relativePath,
      size: reading.size,
      titleId,
      titleName,
      title,
      type,
      versionId,
      itemIds,
      /** Whether a person said what of its title the file holds, if only that its tags say it. */
      itemsPicked: pickedItems !== undefined,
      album,
      sameTitle,
      changed,
      picked,
      // The quality as chosen, or as read for the title's media type; null when neither is known.
      qualityId: pickedQuality?.id ?? (sameType ? reading.quality.quality : null),
      pickedQuality: pickedQuality === undefined ? null : { ...reading.quality, quality: pickedQuality.id },
      qualityName: pickedQuality?.name ?? (sameType ? reading.qualityName : t("From the file name")),
      languages: picked.languages ?? reading.languages,
      releaseGroup: picked.releaseGroup ?? reading.releaseGroup,
      rejections: reading.rejections,
      reading,
    };
  };
  type Resolved = ReturnType<typeof resolve>;
  const files = rows.map(resolve);
  // What the titles of the files that were set otherwise have already: nothing but this page
  // says that one of it goes, because an import by hand asks nobody whether the new file is better.
  const changedIds = [...new Set(files.flatMap((file) => (file.changed ? (file.titleId ?? []) : [])))];
  const recorded = useQueries({ queries: changedIds.map((id) => titleFilesQuery(id)) });
  const recordedOf = new Map(changedIds.map((id, index) => [id, recorded[index]]));
  const ticked = files.filter((file) => selected.has(file.path));
  const chosen = ticked.filter((file) => file.titleId !== null && file.versionId !== null);
  /**
   * The files to import, in the requests they are sent in. The server matches the files of one
   * folder that come in one request to a single album. So files of a folder that are of
   * different albums go in requests of their own, and all others in the first.
   */
  const requests = (): Resolved[][] => {
    const out: Resolved[][] = [];
    const albums = new Map<string, (number | undefined)[]>();
    for (const file of chosen) {
      const isWith = (other: Resolved) => other.titleId === file.titleId && folderOf(other.path) === folderOf(file.path);
      // A file nobody said anything about, and whose album is not known, stays with those it
      // was listed with: matched without them, it could take the place of one of them.
      const album = file.album ?? (file.itemsPicked ? undefined : files.find((other) => other.album && !other.itemsPicked && isWith(other))?.album);
      const folder = `${file.titleId} ${folderOf(file.path)}`;
      const seen = albums.get(folder) ?? [];
      if (!seen.includes(album?.id)) seen.push(album?.id);
      albums.set(folder, seen);
      const index = seen.indexOf(album?.id);
      (out[index] ??= []).push(file);
    }
    return out;
  };
  const send = (list: Resolved[]) =>
    apiPost<ImportFileResult[]>("/manualimport", {
      importMode: mode,
      files: list.map((file) => ({
        path: file.path,
        folderName: file.reading.folderName,
        titleId: file.titleId,
        versionId: file.versionId,
        itemIds: file.itemIds,
        // Only what a person set. The rest the server reads again, and knows more by then:
        // the quality of an audio file from the file itself, say.
        quality: file.pickedQuality,
        languages: file.picked.languages ?? null,
        releaseGroup: file.picked.releaseGroup ?? null,
        edition: file.reading.edition,
        downloadId: file.reading.downloadId,
      })),
    });
  const run = useAction(
    async () => {
      const all = requests();
      const list: ImportFileResult[] = [];
      for (const part of all) {
        try {
          list.push(...(await send(part)));
        } catch (error) {
          if (all.length === 1) throw error;
          // What the other requests did is done, and is shown beside what this one did not do.
          const message = error instanceof Error ? error.message : String(error);
          list.push(...part.map((file) => ({ path: file.path, imported: false, destination: null, fileId: null, rejections: [], errors: [message] })));
        }
      }
      return list;
    },
    {
      refresh: ["title", "mediaFile", "history", "queue"],
      done: (list) => t("{length} of {length2} imported", { length: list.filter((result) => result.imported).length, length2: list.length }),
      failed: t("The files were not imported."),
      onDone: (list) => {
        setResults(list);
        setImported((old) => new Set([...old, ...list.flatMap((result) => (result.imported ? [result.path] : []))]));
        setSelected(new Set());
      },
    },
  );

  /** What the details of the files in `setting` start from, and what they have in common. */
  const settingFiles = files.filter((file) => setting?.includes(file.path));
  const shared = <Value,>(value: (file: Resolved) => Value): Value | undefined => {
    const all = new Set(settingFiles.map(value));
    return all.size === 1 ? [...all][0] : undefined;
  };
  const apply = (changes: Map<string, Picked>, versionId: number | null, release: ReleaseChoice | null) => {
    setPicks((all) => {
      const next = { ...all };
      for (const [path, change] of changes) {
        if (Object.keys(change).length > 0) next[path] = { ...next[path], ...change };
      }
      return next;
    });
    if (versionId !== null) {
      const titleId = shared((file) => file.titleId);
      if (titleId !== undefined && titleId !== null) {
        setVersionChoices((all) => ({ ...all, ...Object.fromEntries(settingFiles.map((file) => [file.path, { titleId, versionId }])) }));
      }
    }
    if (release !== null) {
      setReleases((all) => {
        const next = new Map(all);
        for (const path of changes.keys()) {
          const key = albumIn(path, release.album);
          if (release.release === null) next.delete(key);
          else next.set(key, release.release);
        }
        return next;
      });
    }
    setSelected((all) => new Set([...all, ...changes.keys()]));
    setSetting(null);
  };

  /** What the library has already of what a file is now said to be, and loses to it. */
  const givingWay = (file: Resolved): ReactNode => {
    const { titleId, versionId, itemIds, type } = file;
    if (titleId === null || versionId === null || !type) return null;
    const there = recordedOf.get(titleId);
    if (there?.error) return <span className="block text-sm text-warn">{t("What the library has of it already could not be read, so it is not known what this file would replace.")}</span>;
    const folder = file.title?.data?.versions.find((version) => version.id === versionId)?.path ?? "";
    // One that lies in the title's own folder is only recorded, and nothing on the disk goes.
    if (!there?.data || (folder !== "" && (file.path.startsWith(`${folder}/`) || file.path.startsWith(`${folder}\\`)))) return null;
    const others = there.data.filter((other) => other.versionId === versionId && other.path !== file.path);
    const line = (other: MediaFile, text: string) => (
      <span key={other.id} className="block text-sm text-warn">
        {text}
      </span>
    );
    const items = itemsOf.get(titleId) ?? new Map<number, never>();
    const isFilm = type.itemKinds.length === 0;
    const kind = type.itemKinds.at(-1)?.id;
    if (!isFilm && !itemIds?.every((id) => items.get(id)?.kind === kind)) {
      // Which part of the title it is comes out only when the file is matched.
      const near = file.album === undefined ? others : others.filter((other) => other.itemIds.some((id) => topItem(items, id)?.id === file.album?.id));
      return near.length === 0 ? null : (
        <span className="block text-sm text-warn">{t("If the library has a file of the same already, this one takes its place, whatever the quality of either.")}</span>
      );
    }
    const same = isFilm ? others : others.filter((other) => other.itemIds.some((id) => itemIds?.includes(id)));
    // Each release of an album has tracks of its own; a song is the same recording on all of them.
    const songs = new Set((itemIds ?? []).flatMap((id) => recordingOf(items.get(id)) ?? []));
    const elsewhere = others.filter((other) => !same.includes(other) && other.itemIds.length > 0 && other.itemIds.every((id) => songs.has(recordingOf(items.get(id)) ?? "")));
    return (
      <>
        {same.map((other) => line(other, t("Takes the place of {relativePath} ({qualityName})", { relativePath: other.relativePath, qualityName: other.qualityName })))}
        {elsewhere.map((other) =>
          line(other, t("Can take the place of {relativePath} ({qualityName}), the same song of another release", { relativePath: other.relativePath, qualityName: other.qualityName })),
        )}
      </>
    );
  };

  // The column is there when a title among the files has several versions, or its versions could not be read.
  const asksVersion = titles.some((title) => (title.data ? title.data.versions.length > 1 : title.error !== null));
  const versionColumn: Column<Resolved> = {
    id: "version",
    header: t("Version"),
    cell: (file) => {
      const { titleId, title, versionId } = file;
      if (titleId === null) return null;
      const versions = title?.data?.versions;
      if (versions === undefined) {
        return title?.error ? (
          <span className="flex flex-col items-start text-sm text-danger">
            {t("The versions could not be loaded.")}
            <Button variant="quiet" icon="refresh" onClick={() => void title.refetch()}>
              {t("Try again")}
            </Button>
          </span>
        ) : null;
      }
      if (versions.length === 1) return versions[0]?.name;
      return (
        <select
          aria-label={t("{titleLabel} for {name}", { titleLabel: t("Version"), name: file.name })}
          aria-invalid={(selected.has(file.path) && versionId === null) || undefined}
          className="min-h-11 rounded-lg border border-line bg-surface px-2 aria-invalid:border-danger"
          value={versionId ?? ""}
          onChange={(event) => {
            setVersionChoices({ ...versionChoices, [file.path]: { titleId, versionId: Number(event.target.value) } });
            setSelected(new Set([...selected, file.path]));
          }}
        >
          {versionId === null ? (
            <option value="" disabled>
              {t("Choose a version")}
            </option>
          ) : null}
          {versions.map((version) => (
            <option key={version.id} value={version.id}>
              {version.name}
            </option>
          ))}
        </select>
      );
    },
  };
  // What of its title each file holds, for media types whose titles have parts.
  const kindsShown = [...new Set(files.flatMap((file) => (file.type && file.type.itemKinds.length > 0 ? [file.type] : [])))];
  const holdsColumn: Column<Resolved> = {
    id: "holds",
    header: kindsShown.length === 1 ? ((kindsShown[0]?.itemKinds.some((kind) => kind.exclusive) ? kindsShown[0].itemKinds[0]?.label : kindsShown[0]?.itemKinds.at(-1)?.plural) ?? "") : t("Holds"),
    cell: (file) => {
      const { type, itemIds } = file;
      if (!type || type.itemKinds.length === 0) return null;
      const unknown = file.sameTitle && file.rejections.some((rejection) => rejection.reason === "unknownItems");
      const text = itemIds === null ? "" : itemsText(file.title?.data?.items ?? [], itemIds, type);
      return (
        <Button variant="quiet" onClick={() => setSetting([file.path])} aria-label={t("Choose what {name} holds", { name: file.name })}>
          {text || (unknown ? t("Not known: choose") : t("From the file name"))}
        </Button>
      );
    },
  };
  const columns: Column<Resolved>[] = [
    {
      id: "file",
      header: t("File"),
      primary: true,
      cell: (file) => (
        // Never narrower than this; with many columns the table scrolls sideways instead.
        <span className="block md:min-w-48">
          <span className="block wrap-anywhere">{file.relativePath}</span>
          {/* What the library has of it is now this very file, until it is chosen once more. */}
          {imported.has(file.path) && !selected.has(file.path) ? (
            <Badge tone="ok">{t("Imported")}</Badge>
          ) : file.changed ? (
            <>
              {file.rejections.length > 0 ? <span className="block text-sm text-ink-muted">{t("What was said against it before does not count any more.")}</span> : null}
              {givingWay(file)}
            </>
          ) : (
            file.rejections.map((rejection) => (
              <span key={rejection.reason + rejection.message} className={`block text-sm ${rejection.kind === "permanent" ? "text-danger" : "text-warn"}`}>
                {rejection.message}
              </span>
            ))
          )}
        </span>
      ),
    },
    {
      id: "title",
      header: t("Title"),
      cell: (file) => (
        <Button variant="quiet" onClick={() => setPicking([file.path])}>
          {file.titleName ?? t("Choose a title")}
        </Button>
      ),
    },
    ...(kindsShown.length > 0 ? [holdsColumn] : []),
    ...(asksVersion ? [versionColumn] : []),
    { id: "quality", header: t("Quality"), cell: (file) => <Badge tone="accent">{file.qualityName}</Badge> },
    { id: "languages", header: t("Languages"), wideOnly: true, cell: (file) => file.languages.join(", ") },
    { id: "group", header: t("Group"), wideOnly: true, cell: (file) => file.releaseGroup ?? "" },
    { id: "size", header: t("Size"), align: "end", cell: (file) => formatBytes(file.size) },
  ];

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setResults(null);
    setImported(new Set());
    void navigate({ search: { folder: folder.trim(), downloadId: "" } });
  };

  return (
    <>
      <form onSubmit={submit} className="mb-6 flex flex-col gap-3 sm:flex-row sm:items-end">
        <div className="flex-1">
          <TextField label={t("Folder or file")} help={t("A whole path on this machine.")} value={folder} onChange={(event) => setFolder(event.target.value)} autoComplete="off" />
        </div>
        <Button variant="primary" type="submit" icon="folder" disabled={folder.trim() === ""}>
          {t("Look in it")}
        </Button>
      </form>
      {view.folder === "" && view.downloadId === "" ? (
        <EmptyState icon="folder" title={t("Pick a folder")}>
          {t("The files in it are listed with the title each one is likely of, and what would keep it from being imported.")}
        </EmptyState>
      ) : (
        <QueryView query={candidates} loading={t("Reading the folder")} failure={t("The folder could not be read.")}>
          {(list) => (
            <>
              <div className="mb-4 flex flex-wrap items-end gap-4">
                <div className="sm:w-72">
                  <Switch label={t("Leave out files already in the library")} checked={filterExisting} onChange={setFilterExisting} />
                </div>
                <div className="w-full sm:w-56">
                  <SelectField label={t("How")} value={mode ?? ""} onChange={(event) => setMode(event.target.value as ImportMode)}>
                    {mode === null ? (
                      <option value="" disabled>
                        {t("Choose: move or copy")}
                      </option>
                    ) : null}
                    {view.downloadId !== "" ? <option value="auto">{t("As the download client allows")}</option> : null}
                    <option value="move">{t("Move")}</option>
                    <option value="copy">{t("Copy or hard link")}</option>
                  </SelectField>
                </div>
                <div className="ms-auto">
                  <Button variant="primary" icon="download" busy={run.isPending} disabled={chosen.length === 0 || mode === null} onClick={() => run.mutate(undefined)}>
                    {chosen.length > 0 ? t("Import {count}", { count: chosen.length }) : t("Import")}
                  </Button>
                </div>
              </div>
              {ticked.length > 1 ? (
                <div role="region" aria-label={t("Chosen files")} className="mb-3 flex flex-wrap items-center gap-3 rounded-xl border border-line bg-surface-raised p-3">
                  <span className="text-sm">{t("{size} chosen", { size: ticked.length })}</span>
                  <Button onClick={() => setPicking(ticked.map((file) => file.path))}>{t("Choose a title")}</Button>
                  <Button icon="edit" onClick={() => setSetting(ticked.map((file) => file.path))}>
                    {t("Set for all of them")}
                  </Button>
                </div>
              ) : null}
              {list.length === 0 ? (
                <EmptyState icon="folder" title={t("No media files here")}>
                  {t("Nothing in this folder looks like a file of the library.")}
                </EmptyState>
              ) : (
                // Cut off here: what the table hides for screen readers is placed out of its
                // scrolling box, and would make the whole page scroll sideways.
                <div className="relative overflow-x-clip">
                  <DataList
                    label={t("Files")}
                    columns={columns}
                    rows={files}
                    rowKey={(file) => file.path}
                    selection={{ selected, onChange: setSelected, label: (file) => t("Import {name}", { name: file.name }) }}
                    actions={(file) => <IconButton icon="edit" label={t("Set what {name} is", { name: file.name })} disabled={file.titleId === null} onClick={() => setSetting([file.path])} />}
                  />
                </div>
              )}
              {results ? (
                <ul className="mt-6 flex flex-col gap-2">
                  {results.map((result) => (
                    <li key={result.path} className="text-sm">
                      <Badge tone={result.imported ? "ok" : "danger"}>{result.imported ? t("Imported") : t("Not imported")}</Badge>{" "}
                      <span className="wrap-anywhere">{result.destination ?? result.path}</span>
                      {[...result.errors, ...result.rejections.map((rejection) => rejection.message)].map((message) => (
                        <span key={message} className="block text-ink-muted">
                          {message}
                        </span>
                      ))}
                      {result.rejections.some((rejection) => rejection.reason === "unknownItems") && files.some((file) => file.path === result.path && file.album !== undefined) ? (
                        <span className="block">{t("Which track it is can be chosen with the pencil at the end of its row.")}</span>
                      ) : null}
                    </li>
                  ))}
                </ul>
              ) : null}
            </>
          )}
        </QueryView>
      )}
      {picking ? (
        <TitlePicker
          onClose={() => setPicking(null)}
          onPick={(title) => {
            setChoices({ ...choices, ...Object.fromEntries(picking.map((path) => [path, { titleId: title.id, titleName: title.name, mediaType: title.mediaType }])) });
            setSelected(new Set([...selected, ...picking]));
            setPicking(null);
          }}
        />
      ) : null}
      {setting && settingFiles.length > 0 ? (
        <FileDetails
          files={settingFiles.map((file) => ({
            path: file.path,
            name: file.name,
            itemIds: file.itemIds,
            versionId: file.versionId,
            qualityId: file.qualityId,
            languages: file.languages,
            releaseGroup: file.releaseGroup,
          }))}
          title={titleOf.get(shared((file) => file.titleId) ?? 0)?.data}
          type={shared((file) => file.type)}
          releaseOf={(path, album) => releases.get(albumIn(path, album))}
          onApply={apply}
          onClose={() => setSetting(null)}
        />
      ) : null}
    </>
  );
}
