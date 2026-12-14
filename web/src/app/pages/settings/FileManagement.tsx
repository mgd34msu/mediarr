import { useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import { settingsQuery } from "@/lib/queries";
import type { Command, MediaManagementSettings } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { SelectField, Switch, TextField } from "@/ui/form";

const SECTION = "mediaManagement";

/** The numbers of the form, as the text being typed. */
interface Draft extends Omit<MediaManagementSettings, "recycleBinCleanupDays" | "minimumFreeSpaceWhenImporting"> {
  recycleBinCleanupDays: string;
  minimumFreeSpaceWhenImporting: string;
}

function toDraft(stored: MediaManagementSettings): Draft {
  return { ...stored, recycleBinCleanupDays: String(stored.recycleBinCleanupDays), minimumFreeSpaceWhenImporting: String(stored.minimumFreeSpaceWhenImporting) };
}

function whole(text: string): number | undefined {
  const number = Number(text.trim());
  return text.trim() !== "" && Number.isInteger(number) && number >= 0 ? number : undefined;
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="flex flex-col gap-4 rounded-xl border border-line bg-surface p-4">
      <legend className="px-1 text-base font-semibold">{title}</legend>
      {children}
    </fieldset>
  );
}

function Form({ stored }: { stored: MediaManagementSettings }) {
  const [edited, setEdited] = useState<Draft | null>(null);
  const draft = edited ?? toDraft(stored);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setEdited({ ...draft, [key]: value });
  const days = whole(draft.recycleBinCleanupDays);
  const space = whole(draft.minimumFreeSpaceWhenImporting);
  const valid = days !== undefined && space !== undefined;
  const save = useAction(
    () => {
      return apiPut<MediaManagementSettings>(`/settings/${SECTION}`, { ...draft, recycleBinCleanupDays: days ?? 0, minimumFreeSpaceWhenImporting: space ?? 0 });
    },
    {
      refresh: [`settings/${SECTION}`],
      done: () => "File management settings were saved",
      failed: "File management settings were not saved.",
      onDone: () => setEdited(null),
    },
  );
  const cleanUp = useAction(() => apiPost<Command>("/command", { name: "CleanUpRecycleBin" }), {
    refresh: ["command"],
    done: () => "The recycle bin is being cleaned up",
    failed: "The recycle bin was not cleaned up.",
  });
  const [emptying, setEmptying] = useState(false);
  const empty = useAction(() => apiPost<Command>("/command", { name: "EmptyRecycleBin" }), {
    refresh: ["command"],
    done: () => "The recycle bin is being emptied",
    failed: "The recycle bin was not emptied.",
    onDone: () => setEmptying(false),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const binSet = draft.recycleBin.trim() !== "";

  return (
    <form onSubmit={submit} className="flex max-w-3xl flex-col gap-6" noValidate>
      <Group title="Importing">
        <Switch label="Import extra files" help="Files that came with a download besides the media files, such as subtitles." checked={draft.importExtraFiles} onChange={(value) => set("importExtraFiles", value)} />
        {draft.importExtraFiles ? (
          <TextField label="Extra file extensions" help="Separated by commas, for example srt,nfo." value={draft.extraFileExtensions} onChange={(event) => set("extraFileExtensions", event.target.value)} autoComplete="off" />
        ) : null}
        <Switch label="Use hardlinks instead of copy" help="Where the download and the library are on one disk, a file is linked and takes no space twice." checked={draft.copyUsingHardlinks} onChange={(value) => set("copyUsingHardlinks", value)} />
        <Switch label="Skip the free space check" help="Import without looking at the free space of the destination first." checked={draft.skipFreeSpaceCheckWhenImporting} onChange={(value) => set("skipFreeSpaceCheckWhenImporting", value)} />
        <TextField
          label="Minimum free space, in megabytes"
          help="That much must stay free on the disk of a root folder after an import."
          inputMode="numeric"
          disabled={draft.skipFreeSpaceCheckWhenImporting}
          value={draft.minimumFreeSpaceWhenImporting}
          error={space === undefined ? "A whole number." : undefined}
          onChange={(event) => set("minimumFreeSpaceWhenImporting", event.target.value)}
        />
        <Switch label="Import using a script" help="A script of yours moves, copies or links the file instead of Mediarr." checked={draft.useScriptImport} onChange={(value) => set("useScriptImport", value)} />
        {draft.useScriptImport ? (
          <TextField label="Script path" help="The whole path of the script." value={draft.scriptImportPath} onChange={(event) => set("scriptImportPath", event.target.value)} autoComplete="off" />
        ) : null}
      </Group>

      <Group title="File management">
        <Switch label="Create empty title folders" help="Make a folder for every title when it is added, even before it has files." checked={draft.createEmptyFolders} onChange={(value) => set("createEmptyFolders", value)} />
        <Switch label="Delete empty title folders" help="Remove a title's folder when its last file was deleted or moved away." checked={draft.deleteEmptyFolders} onChange={(value) => set("deleteEmptyFolders", value)} />
        <Switch label="Rename folders automatically" help="Rename a title's folder when its name format gives another name." checked={draft.autoRenameFolders} onChange={(value) => set("autoRenameFolders", value)} />
        <Switch label="Unmonitor deleted files" help="Unmonitor a title or item when its file is deleted from disk outside Mediarr." checked={draft.autoUnmonitorPreviouslyDownloaded} onChange={(value) => set("autoUnmonitorPreviouslyDownloaded", value)} />
        <SelectField label="Change file date" help="Which date imported files are given." value={draft.fileDate} onChange={(event) => set("fileDate", event.target.value as Draft["fileDate"])}>
          <option value="none">None</option>
          <option value="localAirDate">Local air date or in cinemas</option>
          <option value="release">Release date</option>
        </SelectField>
        <SelectField
          label="Rescan folders after refresh"
          help="When a title's folder is scanned again after its metadata was refreshed."
          value={draft.rescanAfterRefresh}
          onChange={(event) => set("rescanAfterRefresh", event.target.value as Draft["rescanAfterRefresh"])}
        >
          <option value="always">Always</option>
          <option value="afterManual">After a manual refresh</option>
          <option value="never">Never</option>
        </SelectField>
        <Switch label="Analyse media files" help="Read what is inside media files (codecs, resolution, languages) with ffprobe." checked={draft.enableMediaInfo} onChange={(value) => set("enableMediaInfo", value)} />
        <TextField label="ffprobe path" help="Where ffprobe is: the program or its folder. Empty looks for it on the PATH." value={draft.ffprobePath} onChange={(event) => set("ffprobePath", event.target.value)} autoComplete="off" />
        <TextField label="Recycle bin" help="Deleted files go here instead of being removed. Empty removes them. The whole path of a folder." value={draft.recycleBin} onChange={(event) => set("recycleBin", event.target.value)} autoComplete="off" />
        <TextField
          label="Days before the recycle bin is cleaned up"
          help="Files in it older than this are removed. 0 keeps them."
          inputMode="numeric"
          disabled={!binSet}
          value={draft.recycleBinCleanupDays}
          error={days === undefined ? "A whole number." : undefined}
          onChange={(event) => set("recycleBinCleanupDays", event.target.value)}
        />
        <div className="flex flex-wrap gap-2">
          <Button disabled={!binSet || edited !== null} busy={cleanUp.isPending} onClick={() => cleanUp.mutate(undefined)}>
            Clean up recycle bin
          </Button>
          <Button variant="danger" icon="trash" disabled={!binSet || edited !== null} onClick={() => setEmptying(true)}>
            Empty recycle bin
          </Button>
        </div>
        {edited !== null ? <p className="text-sm text-ink-muted">Save the settings first: the recycle bin buttons use what is saved.</p> : null}
      </Group>

      <Group title="Permissions">
        <Switch label="Set permissions" help="Change the permissions of imported files and folders (Linux and macOS)." checked={draft.setPermissionsLinux} onChange={(value) => set("setPermissionsLinux", value)} />
        <TextField
          label="chmod folder"
          help="Octal mode given to folders, such as 755. Files get the same without the execute bits."
          disabled={!draft.setPermissionsLinux}
          value={draft.chmodFolder}
          onChange={(event) => set("chmodFolder", event.target.value)}
          autoComplete="off"
        />
        <TextField label="chown group" help="Group, by name or id, given to imported files and folders. Empty leaves it." disabled={!draft.setPermissionsLinux} value={draft.chownGroup} onChange={(event) => set("chownGroup", event.target.value)} autoComplete="off" />
      </Group>

      <div className="flex justify-end gap-2">
        {edited !== null ? <Button onClick={() => setEdited(null)}>Discard</Button> : null}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={edited === null || !valid}>
          Save
        </Button>
      </div>
      <ConfirmDialog open={emptying} title="Empty the recycle bin?" confirmLabel="Empty recycle bin" destructive busy={empty.isPending} onConfirm={() => empty.mutate(undefined)} onClose={() => setEmptying(false)}>
        Everything in the recycle bin is removed for good.
      </ConfirmDialog>
    </form>
  );
}

/** How the library's files are handled: importing, file management, permissions. */
export function FileManagement() {
  const settings = useQuery(settingsQuery<MediaManagementSettings>(SECTION));
  return (
    <section aria-labelledby="file-management" className="flex flex-col gap-3">
      <h2 id="file-management" className="text-lg font-semibold">
        Files
      </h2>
      <QueryView query={settings} loading="Loading the file settings" failure="The file settings could not be loaded.">
        {(stored) => <Form stored={stored} />}
      </QueryView>
    </section>
  );
}
