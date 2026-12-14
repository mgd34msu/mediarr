import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { ImportFileResult, ImportMode, ManualImportCandidate, Title } from "@/lib/api-types";
import { formatBytes } from "@/lib/format";
import { manualImportQuery } from "@/lib/library";
import { libraryQuery, mediaTypesQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { SearchBox } from "@/ui/SearchBox";

/** A title of the library, picked by searching for it. */
function TitlePicker({ onPick, onClose }: { onPick: (title: Title) => void; onClose: () => void }) {
  const types = useQuery(mediaTypesQuery());
  const [mediaType, setMediaType] = useState("");
  const [search, setSearch] = useState("");
  const chosenType = mediaType || types.data?.[0]?.id || "";
  const titles = useQuery({ ...libraryQuery(chosenType, { page: 1, search }), enabled: chosenType !== "" && search !== "" });
  return (
    <Dialog open title="Which title is this?" onClose={onClose} footer={<Button onClick={onClose}>Cancel</Button>}>
      <div className="flex flex-col gap-3">
        {(types.data?.length ?? 0) > 1 ? (
          <SelectField label="Media type" value={chosenType} onChange={(event) => setMediaType(event.target.value)}>
            {types.data?.map((type) => (
              <option key={type.id} value={type.id}>
                {type.plural}
              </option>
            ))}
          </SelectField>
        ) : null}
        <SearchBox label="Search the library" value={search} onSearch={setSearch} />
        {search === "" ? null : (
          <QueryView query={titles} loading="Searching" failure="The library could not be searched." compact>
            {(page) =>
              page.records.length === 0 ? (
                <p className="text-sm text-ink-muted">Nothing in the library matches.</p>
              ) : (
                <ul className="flex flex-col">
                  {page.records.map((title) => (
                    <li key={title.id}>
                      <button type="button" className="flex min-h-11 w-full cursor-pointer items-center rounded-lg px-2 text-left hover:bg-line/40" onClick={() => onPick(title)}>
                        {title.name}
                        {title.year ? <span className="ml-1 text-ink-muted">({title.year})</span> : null}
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

/** Files of a folder or a download, imported by hand into the titles they are of. */
export function ManualImportPage() {
  const view = useSearch({ from: "/wanted/manual-import" });
  const navigate = useNavigate({ from: "/wanted/manual-import" });
  const [folder, setFolder] = useState(view.folder);
  const [filterExisting, setFilterExisting] = useState(true);
  const candidates = useQuery(manualImportQuery({ folder: view.folder, downloadId: view.downloadId, filterExistingFiles: filterExisting }));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [choices, setChoices] = useState<Record<string, Choice>>({});
  const [picking, setPicking] = useState<string | null>(null);
  const [mode, setMode] = useState<ImportMode>("auto");
  const [results, setResults] = useState<ImportFileResult[] | null>(null);

  const choiceOf = (candidate: ManualImportCandidate): Choice => choices[candidate.path] ?? { titleId: candidate.titleId, titleName: candidate.titleName };
  const chosen = (candidates.data ?? []).filter((candidate) => selected.has(candidate.path) && choiceOf(candidate).titleId !== null);
  const run = useAction(
    () =>
      apiPost<ImportFileResult[]>("/manualimport", {
        importMode: mode,
        files: chosen.map((candidate) => {
          const choice = choiceOf(candidate);
          const changed = choice.titleId !== candidate.titleId;
          return {
            path: candidate.path,
            folderName: candidate.folderName,
            titleId: choice.titleId,
            versionId: changed ? null : candidate.versionId,
            itemIds: changed ? null : candidate.itemIds,
            quality: candidate.quality,
            languages: candidate.languages,
            releaseGroup: candidate.releaseGroup,
            edition: candidate.edition,
            downloadId: candidate.downloadId,
          };
        }),
      }),
    {
      refresh: ["title", "mediaFile", "history", "queue"],
      done: (list) => `${list.filter((result) => result.imported).length} of ${list.length} imported`,
      failed: "The files were not imported.",
      onDone: (list) => {
        setResults(list);
        setSelected(new Set());
      },
    },
  );

  const columns: Column<ManualImportCandidate>[] = [
    {
      id: "file",
      header: "File",
      primary: true,
      cell: (candidate) => (
        <span className="min-w-0">
          <span className="block wrap-anywhere">{candidate.relativePath}</span>
          {candidate.rejections.map((rejection) => (
            <span key={rejection.reason + rejection.message} className={`block text-sm ${rejection.kind === "permanent" ? "text-danger" : "text-warn"}`}>
              {rejection.message}
            </span>
          ))}
        </span>
      ),
    },
    {
      id: "title",
      header: "Title",
      cell: (candidate) => {
        const choice = choiceOf(candidate);
        return (
          <Button variant="quiet" onClick={() => setPicking(candidate.path)}>
            {choice.titleName ?? "Choose a title"}
          </Button>
        );
      },
    },
    { id: "quality", header: "Quality", cell: (candidate) => <Badge tone="accent">{candidate.qualityName}</Badge> },
    { id: "languages", header: "Languages", wideOnly: true, cell: (candidate) => candidate.languages.join(", ") },
    { id: "group", header: "Group", wideOnly: true, cell: (candidate) => candidate.releaseGroup ?? "" },
    { id: "size", header: "Size", align: "end", cell: (candidate) => formatBytes(candidate.size) },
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
          <TextField label="Folder or file" help="A whole path on this machine." value={folder} onChange={(event) => setFolder(event.target.value)} autoComplete="off" />
        </div>
        <Button variant="primary" type="submit" icon="folder" disabled={folder.trim() === ""}>
          Look in it
        </Button>
      </form>
      {view.folder === "" && view.downloadId === "" ? (
        <EmptyState icon="folder" title="Pick a folder">
          The files in it are listed with the title each one is likely of, and what would keep it from being imported.
        </EmptyState>
      ) : (
        <QueryView query={candidates} loading="Reading the folder" failure="The folder could not be read.">
          {(list) => (
            <>
              <div className="mb-4 flex flex-wrap items-end gap-4">
                <div className="sm:w-72">
                  <Switch label="Leave out files already in the library" checked={filterExisting} onChange={setFilterExisting} />
                </div>
                <div className="w-full sm:w-56">
                  <SelectField label="How" value={mode} onChange={(event) => setMode(event.target.value as ImportMode)}>
                    <option value="auto">As the download client allows</option>
                    <option value="move">Move</option>
                    <option value="copy">Copy or hard link</option>
                  </SelectField>
                </div>
                <div className="ml-auto">
                  <Button variant="primary" icon="download" busy={run.isPending} disabled={chosen.length === 0} onClick={() => run.mutate(undefined)}>
                    Import {chosen.length > 0 ? chosen.length : ""}
                  </Button>
                </div>
              </div>
              {list.length === 0 ? (
                <EmptyState icon="folder" title="No media files here">
                  Nothing in this folder looks like a file of the library.
                </EmptyState>
              ) : (
                <DataList
                  label="Files"
                  columns={columns}
                  rows={list}
                  rowKey={(candidate) => candidate.path}
                  selection={{ selected, onChange: setSelected, label: (candidate) => `Import ${candidate.name}` }}
                />
              )}
              {results ? (
                <ul className="mt-6 flex flex-col gap-2">
                  {results.map((result) => (
                    <li key={result.path} className="text-sm">
                      <Badge tone={result.imported ? "ok" : "danger"}>{result.imported ? "Imported" : "Not imported"}</Badge>{" "}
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
