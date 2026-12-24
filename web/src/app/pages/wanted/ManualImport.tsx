import { useQueries, useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { ImportFileResult, ImportMode, ManualImportCandidate, Title } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { manualImportQuery } from "@/lib/library";
import { libraryQuery, mediaTypesQuery, titleQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { SearchBox } from "@/ui/SearchBox";
import { t } from "@/lib/i18n";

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
}

/** A version picked for a file. It counts for as long as the file has the title the version is of. */
interface VersionChoice {
  titleId: number;
  versionId: number;
}

/** Files of a folder or a download, imported by hand into the titles they are of. */
export function ManualImportPage() {
  const view = useSearch({ from: "/wanted/manual-import" });
  const navigate = useNavigate({ from: "/wanted/manual-import" });
  const [folder, setFolder] = useState(view.folder);
  const [filterExisting, setFilterExisting] = useState(true);
  const candidates = useQuery(manualImportQuery({ folder: view.folder, downloadId: view.downloadId, filterExistingFiles: filterExisting }));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  const [versionChoices, setVersionChoices] = useState<Record<string, VersionChoice>>({});
  const [picking, setPicking] = useState<string | null>(null);
  const [pickedMode, setMode] = useState<ImportMode | null>(null);
  // A download's client says whether its files must stay; nothing says so of a folder, so
  // whether they are moved or left there is for the person to say.
  const mode = view.downloadId !== "" ? (pickedMode ?? "auto") : pickedMode === "auto" ? null : pickedMode;
  const [results, setResults] = useState<ImportFileResult[] | null>(null);

  const choiceOf = (candidate: ManualImportCandidate): Choice => choices[candidate.path] ?? { titleId: candidate.titleId, titleName: candidate.titleName };
  const titleIds = [...new Set((candidates.data ?? []).flatMap((candidate) => choiceOf(candidate).titleId ?? []))];
  const titles = useQueries({ queries: titleIds.map((id) => titleQuery(id)) });
  const titleOf = new Map(titleIds.map((id, index) => [id, titles[index]]));
  /**
   * The version a file goes to: the one picked, else the one the server proposes, else the only
   * one there is. Null when nobody has said which of several it is, and while the versions are
   * not known: an import takes the place of the file a version has, so it is never guessed.
   */
  const versionOf = (candidate: ManualImportCandidate): number | null => {
    const { titleId } = choiceOf(candidate);
    const versions = (titleId === null ? undefined : titleOf.get(titleId)?.data?.versions) ?? [];
    const picked = versionChoices[candidate.path];
    const said = picked !== undefined && picked.titleId === titleId ? picked.versionId : titleId === candidate.titleId ? candidate.versionId : null;
    if (versions.some((version) => version.id === said)) return said;
    return versions.length === 1 ? (versions[0]?.id ?? null) : null;
  };
  /**
   * Whether the file goes somewhere else than the server supposed when it listed it. What it
   * said then, which items the file holds and what is in its way, does not count any more.
   */
  const changed = (candidate: ManualImportCandidate): boolean => {
    const versionId = versionOf(candidate);
    return choiceOf(candidate).titleId !== candidate.titleId || (versionId !== null && versionId !== candidate.versionId);
  };
  const chosen = (candidates.data ?? []).filter((candidate) => selected.has(candidate.path) && versionOf(candidate) !== null);
  const run = useAction(
    () =>
      apiPost<ImportFileResult[]>("/manualimport", {
        importMode: mode,
        files: chosen.map((candidate) => ({
          path: candidate.path,
          folderName: candidate.folderName,
          titleId: choiceOf(candidate).titleId,
          versionId: versionOf(candidate),
          // Never an empty list, which the server takes to be every file of the title: null has
          // it read the name, and refuse the file when the name does not say.
          itemIds: changed(candidate) || candidate.itemIds.length === 0 ? null : candidate.itemIds,
          quality: candidate.quality,
          languages: candidate.languages,
          releaseGroup: candidate.releaseGroup,
          edition: candidate.edition,
          downloadId: candidate.downloadId,
        })),
      }),
    {
      refresh: ["title", "mediaFile", "history", "queue"],
      done: (list) => t("{length} of {length2} imported", { length: list.filter((result) => result.imported).length, length2: list.length }),
      failed: t("The files were not imported."),
      onDone: (list) => {
        setResults(list);
        setSelected(new Set());
      },
    },
  );

  // The column is there when a title among the files has several versions, or its versions could not be read.
  const asksVersion = titles.some((title) => (title.data ? title.data.versions.length > 1 : title.error !== null));
  const versionColumn: Column<ManualImportCandidate> = {
    id: "version",
    header: t("Version"),
    cell: (candidate) => {
      const { titleId } = choiceOf(candidate);
      if (titleId === null) return null;
      const title = titleOf.get(titleId);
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
      const versionId = versionOf(candidate);
      if (versions.length === 1) return versions[0]?.name;
      return (
        <select
          aria-label={t("{titleLabel} for {name}", { titleLabel: t("Version"), name: candidate.name })}
          aria-invalid={(selected.has(candidate.path) && versionId === null) || undefined}
          className="min-h-11 rounded-lg border border-line bg-surface px-2 aria-invalid:border-danger"
          value={versionId ?? ""}
          onChange={(event) => {
            setVersionChoices({ ...versionChoices, [candidate.path]: { titleId, versionId: Number(event.target.value) } });
            setSelected(new Set([...selected, candidate.path]));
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
  const columns: Column<ManualImportCandidate>[] = [
    {
      id: "file",
      header: t("File"),
      primary: true,
      cell: (candidate) => (
        <span className="min-w-0">
          <span className="block wrap-anywhere">{candidate.relativePath}</span>
          {changed(candidate) ? (
            <span className="block text-sm text-ink-muted">{t("Checked again when it is imported.")}</span>
          ) : (
            candidate.rejections.map((rejection) => (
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
      cell: (candidate) => {
        const choice = choiceOf(candidate);
        return (
          <Button variant="quiet" onClick={() => setPicking(candidate.path)}>
            {choice.titleName ?? t("Choose a title")}
          </Button>
        );
      },
    },
    ...(asksVersion ? [versionColumn] : []),
    { id: "quality", header: t("Quality"), cell: (candidate) => <Badge tone="accent">{candidate.qualityName}</Badge> },
    { id: "languages", header: t("Languages"), wideOnly: true, cell: (candidate) => candidate.languages.join(", ") },
    { id: "group", header: t("Group"), wideOnly: true, cell: (candidate) => candidate.releaseGroup ?? "" },
    { id: "size", header: t("Size"), align: "end", cell: (candidate) => formatBytes(candidate.size) },
  ];

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setResults(null);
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
              {list.length === 0 ? (
                <EmptyState icon="folder" title={t("No media files here")}>
                  {t("Nothing in this folder looks like a file of the library.")}
                </EmptyState>
              ) : (
                <DataList
                  label={t("Files")}
                  columns={columns}
                  rows={list}
                  rowKey={(candidate) => candidate.path}
                  selection={{ selected, onChange: setSelected, label: (candidate) => t("Import {name}", { name: candidate.name }) }}
                />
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
            setChoices({ ...choices, [picking]: { titleId: title.id, titleName: title.name } });
            setSelected(new Set([...selected, picking]));
            setPicking(null);
          }}
        />
      ) : null}
    </>
  );
}
