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
import { t } from "@/lib/i18n";
import { useUnsaved } from "./unsaved";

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
      done: () => t("File management settings were saved"),
      failed: t("File management settings were not saved."),
      onDone: () => setEdited(null),
    },
  );
  const cleanUp = useAction(() => apiPost<Command>("/command", { name: "CleanUpRecycleBin" }), {
    refresh: ["command"],
    done: () => t("The recycle bin is being cleaned up"),
    failed: t("The recycle bin was not cleaned up."),
  });
  const [emptying, setEmptying] = useState(false);
  const empty = useAction(() => apiPost<Command>("/command", { name: "EmptyRecycleBin" }), {
    refresh: ["command"],
    done: () => t("The recycle bin is being emptied"),
    failed: t("The recycle bin was not emptied."),
    onDone: () => setEmptying(false),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const binSet = draft.recycleBin.trim() !== "";
  const leaving = useUnsaved(edited !== null);

  return (
    <form onSubmit={submit} className="flex max-w-3xl flex-col gap-6" noValidate>
      <Group title={t("Importing")}>
        <Switch label={t("Import extra files")} help={t("Files that came with a download besides the media files, such as subtitles.")} checked={draft.importExtraFiles} onChange={(value) => set("importExtraFiles", value)} />
        {draft.importExtraFiles ? (
          <TextField label={t("Extra file extensions")} help={t("Separated by commas, for example srt,nfo.")} value={draft.extraFileExtensions} onChange={(event) => set("extraFileExtensions", event.target.value)} autoComplete="off" />
        ) : null}
        <Switch label={t("Use hardlinks instead of copy")} help={t("Where the download and the library are on one disk, a file is linked and takes no space twice.")} checked={draft.copyUsingHardlinks} onChange={(value) => set("copyUsingHardlinks", value)} />
        <Switch label={t("Skip the free space check")} help={t("Import without looking at the free space of the destination first.")} checked={draft.skipFreeSpaceCheckWhenImporting} onChange={(value) => set("skipFreeSpaceCheckWhenImporting", value)} />
        <TextField
          label={t("Minimum free space, in megabytes")}
          help={t("That much must stay free on the disk of a root folder after an import.")}
          inputMode="numeric"
          disabled={draft.skipFreeSpaceCheckWhenImporting}
          value={draft.minimumFreeSpaceWhenImporting}
          error={space === undefined ? t("A whole number.") : undefined}
          onChange={(event) => set("minimumFreeSpaceWhenImporting", event.target.value)}
        />
        <Switch label={t("Import using a script")} help={t("A script of yours moves, copies or links the file instead of Mediarr.")} checked={draft.useScriptImport} onChange={(value) => set("useScriptImport", value)} />
        {draft.useScriptImport ? (
          <TextField
            label={t("Script path")}
            help={[t("The whole path of the script."), t("It must not wait for Mediarr to scan or rename the same title: that is only possible when the import is over.")].join(" ")}
            value={draft.scriptImportPath}
            onChange={(event) => set("scriptImportPath", event.target.value)}
            autoComplete="off"
          />
        ) : null}
      </Group>

      <Group title={t("File management")}>
        <Switch label={t("Create empty title folders")} help={t("Make a folder for every title when it is added, even before it has files.")} checked={draft.createEmptyFolders} onChange={(value) => set("createEmptyFolders", value)} />
        <Switch label={t("Delete empty title folders")} help={t("Remove a title's folder when its last file was deleted or moved away.")} checked={draft.deleteEmptyFolders} onChange={(value) => set("deleteEmptyFolders", value)} />
        <Switch label={t("Rename folders automatically")} help={t("Rename a title's folder when its name format gives another name.")} checked={draft.autoRenameFolders} onChange={(value) => set("autoRenameFolders", value)} />
        <Switch
          label={t("Keep title folders as added")}
          help={t("Titles stay in the folder they were added with, even when folders are renamed automatically. Renaming a folder by hand still moves it.")}
          checked={draft.pathsDefaultStatic}
          onChange={(value) => set("pathsDefaultStatic", value)}
        />
        <Switch
          label={t("Watch the library for changes")}
          help={t("Scan a title again once files in its folder were added, changed or removed outside Mediarr. Linux only.")}
          checked={draft.watchLibraryForChanges}
          onChange={(value) => set("watchLibraryForChanges", value)}
        />
        <Switch label={t("Unmonitor deleted files")} help={t("When a file is deleted from disk outside Mediarr, what it held stops being monitored, so that it is not grabbed again.")} checked={draft.autoUnmonitorPreviouslyDownloaded} onChange={(value) => set("autoUnmonitorPreviouslyDownloaded", value)} />
        <SelectField label={t("Change file date")} help={t("Which date imported files are given.")} value={draft.fileDate} onChange={(event) => set("fileDate", event.target.value as Draft["fileDate"])}>
          <option value="none">{t("None")}</option>
          <option value="localAirDate">{t("Local air date or in cinemas")}</option>
          <option value="release">{t("Release date")}</option>
        </SelectField>
        <SelectField
          label={t("Rescan folders after refresh")}
          help={t("When a title's folder is scanned again after its metadata was refreshed.")}
          value={draft.rescanAfterRefresh}
          onChange={(event) => set("rescanAfterRefresh", event.target.value as Draft["rescanAfterRefresh"])}
        >
          <option value="always">{t("Always")}</option>
          <option value="afterManual">{t("After a manual refresh")}</option>
          <option value="never">{t("Never")}</option>
        </SelectField>
        <Switch label={t("Analyse media files")} help={t("Read what is inside media files (codecs, resolution, languages) with ffprobe.")} checked={draft.enableMediaInfo} onChange={(value) => set("enableMediaInfo", value)} />
        <TextField label={t("ffprobe path")} help={t("Where ffprobe is: the program or its folder. Empty looks for it on the PATH.")} value={draft.ffprobePath} onChange={(event) => set("ffprobePath", event.target.value)} autoComplete="off" />
        <TextField label={t("Recycle bin")} help={t("Deleted files go here instead of being removed. Empty removes them. The whole path of a folder.")} value={draft.recycleBin} onChange={(event) => set("recycleBin", event.target.value)} autoComplete="off" />
        <TextField
          label={t("Days before the recycle bin is cleaned up")}
          help={t("Files in it older than this are removed. 0 keeps them.")}
          inputMode="numeric"
          disabled={!binSet}
          value={draft.recycleBinCleanupDays}
          error={days === undefined ? t("A whole number.") : undefined}
          onChange={(event) => set("recycleBinCleanupDays", event.target.value)}
        />
        <div className="flex flex-wrap gap-2">
          <Button disabled={!binSet || edited !== null} busy={cleanUp.isPending} onClick={() => cleanUp.mutate(undefined)}>
            {t("Clean up recycle bin")}
          </Button>
          <Button variant="danger" icon="trash" disabled={!binSet || edited !== null} onClick={() => setEmptying(true)}>
            {t("Empty recycle bin")}
          </Button>
        </div>
        {edited !== null ? <p className="text-sm text-ink-muted">{t("Save the settings first: the recycle bin buttons use what is saved.")}</p> : null}
      </Group>

      <Group title={t("Permissions")}>
        <Switch label={t("Set permissions")} help={t("Change the permissions of imported files and folders (Linux and macOS).")} checked={draft.setPermissionsLinux} onChange={(value) => set("setPermissionsLinux", value)} />
        <TextField
          label={t("chmod folder")}
          help={t("Octal mode given to folders, such as 755. Files get the same without the execute bits.")}
          disabled={!draft.setPermissionsLinux}
          value={draft.chmodFolder}
          onChange={(event) => set("chmodFolder", event.target.value)}
          autoComplete="off"
        />
        <TextField label={t("chown group")} help={t("Group, by name or id, given to imported files and folders. Empty leaves it.")} disabled={!draft.setPermissionsLinux} value={draft.chownGroup} onChange={(event) => set("chownGroup", event.target.value)} autoComplete="off" />
      </Group>

      <div className="flex flex-wrap justify-end gap-2">
        {edited !== null ? <Button onClick={() => setEdited(null)}>{t("Discard")}</Button> : null}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={edited === null || !valid}>
          {t("Save")}
        </Button>
      </div>
      <ConfirmDialog open={emptying} title={t("Empty the recycle bin?")} confirmLabel={t("Empty recycle bin")} destructive busy={empty.isPending} onConfirm={() => empty.mutate(undefined)} onClose={() => setEmptying(false)}>
        {t("Everything in the recycle bin is removed for good.")}
      </ConfirmDialog>
      {leaving}
    </form>
  );
}

/** How the library's files are handled: importing, file management, permissions. */
export function FileManagement() {
  const settings = useQuery(settingsQuery<MediaManagementSettings>(SECTION));
  return (
    <section aria-labelledby="file-management" className="flex flex-col gap-3">
      <h2 id="file-management" className="text-lg font-semibold">
        {t("Files")}
      </h2>
      <QueryView query={settings} loading={t("Loading the file settings")} failure={t("The file settings could not be loaded.")}>
        {(stored) => <Form stored={stored} />}
      </QueryView>
    </section>
  );
}
