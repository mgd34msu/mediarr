import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { PathField } from "@/app/components/PathField";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import { mediaTypesQuery, rootFolderQuery, rootFoldersQuery } from "@/lib/queries";
import type { MediaTypeDescriptor, RootFolder } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["rootFolder"];
const card = "rounded-xl border border-line bg-surface";

function AddForm({ types, initialType, onClose }: { types: MediaTypeDescriptor[]; initialType: string; onClose: () => void }) {
  const [mediaType, setMediaType] = useState(initialType);
  const [path, setPath] = useState("");
  const [name, setName] = useState("");
  const add = useAction(() => apiPost<RootFolder>("/rootfolder", { mediaType, path: path.trim(), ...(name.trim() ? { name: name.trim() } : {}) }), {
    refresh: REFRESH,
    done: (folder) => t("{path} was added", { path: folder.path }),
    failed: t("The folder was not added."),
    onDone: onClose,
  });
  const formId = "root-folder-form";
  const ready = path.trim() !== "" && mediaType !== "";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) add.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("Add a root folder")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={add.isPending} disabled={!ready}>
            {t("Add folder")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <SelectField label={t("Holds")} value={mediaType} onChange={(event) => setMediaType(event.target.value)}>
          {types.map((type) => (
            <option key={type.id} value={type.id}>
              {type.plural}
            </option>
          ))}
        </SelectField>
        <PathField
          label={t("Path")}
          value={path}
          onChange={(event) => setPath(event.target.value)}
          help={t("The full path of a folder that exists on the machine Mediarr runs on, for example /data/media/movies. Folders on the server are offered as you type.")}
          required
        />
        <TextField label={t("Name")} value={name} onChange={(event) => setName(event.target.value)} help={t("What to call it in lists. The last part of the path when left empty.")} autoComplete="off" />
      </form>
    </Dialog>
  );
}

function RenameForm({ folder, onClose }: { folder: RootFolder; onClose: () => void }) {
  const [name, setName] = useState(folder.name);
  const rename = useAction(() => apiPut<RootFolder>(`/rootfolder/${folder.id}`, { name: name.trim() }), {
    refresh: REFRESH,
    done: (renamed) => t("The folder is now called {name}", { name: renamed.name }),
    failed: t("The folder was not renamed."),
    onDone: onClose,
  });
  const formId = "root-folder-rename-form";
  const ready = name.trim() !== "" && name.trim() !== folder.name;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) rename.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("Rename the root folder")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={rename.isPending} disabled={!ready}>
            {t("Rename")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField label={t("Name")} value={name} onChange={(event) => setName(event.target.value)} help={t("What {path} is called in lists. The path stays as it is.", { path: folder.path })} autoComplete="off" required />
      </form>
    </Dialog>
  );
}

function Folder({ folder, onRemove }: { folder: RootFolder; onRemove: () => void }) {
  const [renaming, setRenaming] = useState(false);
  // The list of root folders does not say what is inside each; that is asked folder by folder.
  const inside = useQuery(rootFolderQuery(folder.id));
  return (
    <li className="px-4 py-3" data-testid="root-folder">
      <div className="flex items-start justify-between gap-2">
        <div className="min-w-0 flex-1">
          <p className="font-medium">{folder.name}</p>
          <p className="text-sm wrap-anywhere text-ink-muted">{folder.path}</p>
          <p className="mt-1.5 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
            {folder.accessible ? (
              folder.freeSpace !== null && folder.totalSpace !== null ? (
                <span>
                  {t("{bytes} free of {bytes2}", { bytes: formatBytes(folder.freeSpace), bytes2: formatBytes(folder.totalSpace) })}
                </span>
              ) : null
            ) : (
              <Badge tone="danger">{t("Cannot be reached")}</Badge>
            )}
          </p>
        </div>
        <IconButton icon="edit" label={t("Rename {path}", { path: folder.path })} onClick={() => setRenaming(true)} />
        <IconButton icon="trash" label={t("Remove {path}", { path: folder.path })} onClick={onRemove} />
      </div>
      {renaming ? <RenameForm folder={folder} onClose={() => setRenaming(false)} /> : null}
      {/* Nothing is said only once it is known that there is nothing to say. */}
      {inside.data?.unmappedFolders.length === 0 && !inside.isError ? null : (
        <div className="mt-2">
          <QueryView query={inside} loading={t("Looking at what is in it")} failure={t("What is in this folder could not be read.")} compact>
            {({ unmappedFolders: unmapped }) =>
              unmapped.length > 0 ? (
                <details className="group">
                  <summary className="flex min-h-11 cursor-pointer list-none items-center gap-2 text-sm text-accent [&::-webkit-details-marker]:hidden">
                    <Icon name="more" className="size-4 shrink-0 transition-transform group-open:rotate-90" />
                    {unmapped.length === 1 ? t("1 folder in it belongs to nothing in the library") : t("{length} folders in it belong to nothing in the library", { length: unmapped.length.toLocaleString(locale()) })}
                  </summary>
                  <ul className="mt-1 ms-6 flex flex-col gap-1 text-sm text-ink-muted">
                    {unmapped.map((folderInside) => (
                      <li key={folderInside.path}>{folderInside.name}</li>
                    ))}
                  </ul>
                </details>
              ) : null
            }
          </QueryView>
        </div>
      )}
    </li>
  );
}

export function RootFoldersPage() {
  const types = useQuery(mediaTypesQuery());
  const folders = useQuery(rootFoldersQuery());
  const [adding, setAdding] = useState<string | null>(null);
  const [removing, setRemoving] = useState<RootFolder | null>(null);
  const remove = useAction((folder: RootFolder) => apiDelete(`/rootfolder/${folder.id}`), {
    refresh: REFRESH,
    done: (_, folder) => t("{path} was removed", { path: folder.path }),
    failed: t("The folder was not removed."),
    onDone: () => setRemoving(null),
  });

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">{t("A root folder is where one kind of media lives. Everything added to the library goes into a folder of its own inside one.")}</p>
      <QueryView query={types} loading={t("Loading")} failure={t("The media types could not be loaded.")}>
        {(typeList) => (
          <QueryView query={folders} loading={t("Loading root folders")} failure={t("The root folders could not be loaded.")}>
            {(list) => (
              <div className="flex flex-col gap-8">
                {typeList.map((type) => {
                  const own = list.filter((folder) => folder.mediaType === type.id);
                  return (
                    <section key={type.id} aria-labelledby={`folders-${type.id}`} data-testid={`folders-${type.area}`}>
                      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
                        <h2 id={`folders-${type.id}`} className="flex items-center gap-2 text-lg font-semibold">
                          <Icon name={type.icon} className="size-5 text-ink-muted" />
                          {type.plural}
                        </h2>
                        <Button icon="plus" onClick={() => setAdding(type.id)}>
                          {t("Add folder")}
                          {/* Said after what the button shows, so that speaking what is seen finds it. */}
                          <span className="sr-only">{" "}{t("for {plural}", { plural: type.plural.toLowerCase() })}</span>
                        </Button>
                      </div>
                      {own.length === 0 ? (
                        <p className={`${card} p-4 text-sm text-ink-muted`}>{t("No root folder for {plural} yet.", { plural: type.plural.toLowerCase() })}</p>
                      ) : (
                        <ul className={`${card} divide-y divide-line`}>
                          {own.map((folder) => (
                            <Folder key={folder.id} folder={folder} onRemove={() => setRemoving(folder)} />
                          ))}
                        </ul>
                      )}
                    </section>
                  );
                })}
              </div>
            )}
          </QueryView>
        )}
      </QueryView>
      {adding !== null ? <AddForm types={types.data ?? []} initialType={adding} onClose={() => setAdding(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this root folder?")}
        confirmLabel={t("Remove folder")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Mediarr stops putting new additions into {path}. The folder and everything in it stay on disk, and what is already in the library keeps its place.", { path: removing?.path })}
      </ConfirmDialog>
    </>
  );
}
