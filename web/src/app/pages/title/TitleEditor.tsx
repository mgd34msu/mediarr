import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { TagPicker } from "@/app/TagPicker";
import { ApiError, apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { Command, MediaTypeDescriptor, Page, SettingField, Title } from "@/lib/api-types";
import { rootFoldersQuery, titleQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { SelectField, Switch } from "@/ui/form";
import { useToast } from "@/ui/toast";
import { qualityProfilesQuery } from "../settings/profiles/common";
import { metadataProfilesQuery } from "../settings/profiles/MetadataProfiles";
import { t, tn } from "@/lib/i18n";

const KEEP = "";

/** Which versions a change is for: the default one of each title, every one, or those of a name ("name:4K"). */
const DEFAULT_VERSION = "";
const ALL_VERSIONS = "all";

/** A setting of the editor, which leaves the value alone unless a new one is chosen. */
function KeepOrSet({ field, value, onChange }: { field: SettingField; value: string; onChange: (value: string) => void }) {
  const kind = field.kind;
  const options = kind.type === "oneOf" ? kind.options : kind.type === "boolean" ? [{ value: "true", label: t("Yes") }, { value: "false", label: t("No") }] : [];
  if (options.length === 0) return null;
  return (
    <SelectField label={field.label} value={value} onChange={(event) => onChange(event.target.value)}>
      <option value={KEEP}>{t("No change")}</option>
      {options.map((option) => (
        <option key={option.value} value={option.value}>
          {option.label}
        </option>
      ))}
    </SelectField>
  );
}

/** The commands that move the files of titles to another root folder, the newest first. */
async function bulkMoves(): Promise<Command[]> {
  const commands = await apiGet<Command[]>("/command");
  return commands.filter((command) => command.name.startsWith("BulkMove")).sort((a, b) => b.id - a.id);
}

function isUnderWay(command: Command): boolean {
  return command.status === "queued" || command.status === "started";
}

/** What a chosen value of a setting is sent as. */
function valueOf(field: SettingField, chosen: string): unknown {
  return field.kind.type === "boolean" ? chosen === "true" : chosen;
}

/**
 * The names the versions of the chosen titles have, each once; empty when none of the titles has
 * several. They are in the pages of the library still at hand, and read for titles that are not.
 */
function useVersionNames(type: MediaTypeDescriptor, ids: number[]): string[] {
  const queryClient = useQueryClient();
  const [atHand] = useState(() => {
    const out = new Map<number, string[]>();
    for (const [, page] of queryClient.getQueriesData<Page<Title>>({ queryKey: ["title", "list", type.id] })) {
      for (const title of page?.records ?? []) out.set(title.id, title.versions.map((version) => version.name));
    }
    return out;
  });
  const read = useQueries({ queries: ids.filter((id) => !atHand.has(id)).map((id) => titleQuery(id)) });
  const lists = [...ids.map((id) => atHand.get(id) ?? []), ...read.map((title) => (title.data?.versions ?? []).map((version) => version.name))];
  if (!lists.some((names) => names.length > 1)) return [];
  // A name counts whatever its capitals.
  return [...new Map(lists.flat().map((name) => [name.toLowerCase(), name])).values()].sort((a, b) => a.localeCompare(b));
}

/**
 * Changes several titles of a media type at once, or removes them (upstream's movie and series
 * editors): monitoring, profile, the settings of its versions and titles, root folder, tags.
 */
export function TitleEditor({ type, ids, onClose, onDone }: { type: MediaTypeDescriptor; ids: number[]; onClose: () => void; onDone: () => void }) {
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const settings = [...type.versionFields, ...type.titleSettings];
  const hasMetadataProfiles = type.addOptions.some((field) => field.key === "metadataProfileId");
  const metadataProfiles = useQuery({ ...metadataProfilesQuery(), enabled: hasMetadataProfiles });
  const [metadataProfile, setMetadataProfile] = useState(KEEP);
  const [monitored, setMonitored] = useState(KEEP);
  const [profile, setProfile] = useState(KEEP);
  const [chosen, setChosen] = useState<Record<string, string>>({});
  const [root, setRoot] = useState(KEEP);
  const [moveFiles, setMoveFiles] = useState(true);
  const [tags, setTags] = useState<number[]>([]);
  const [applyTags, setApplyTags] = useState(KEEP);
  const [removing, setRemoving] = useState(false);
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [exclude, setExclude] = useState(false);
  const versionNames = useVersionNames(type, ids);
  const [version, setVersion] = useState(DEFAULT_VERSION);
  // What is chosen here that each version of a title has for itself.
  const changesVersions = [monitored, profile, root, ...type.versionFields.map((field) => chosen[field.key] ?? KEEP)].some((value) => value !== KEEP);
  const plural = type.titlePlural.toLowerCase();
  const singular = type.titleLabel.toLowerCase();
  const one = ids.length === 1;
  const finish = () => {
    onDone();
    onClose();
  };
  const queryClient = useQueryClient();
  // The server does what it can: when it could not do it for some of the titles, others are
  // changed or gone, and the lists are read again.
  const readAgain = () => {
    for (const key of ["title", "mediaFile"]) void queryClient.invalidateQueries({ queryKey: [key] });
  };
  // Nothing stays chosen, so that the next try does not ask for titles that are gone.
  const removeFailed = () => {
    readAgain();
    finish();
  };
  const saveFailed = (error: Error) => {
    readAgain();
    // One of the titles is gone, and as long as it is chosen none of them can be changed.
    if (error instanceof ApiError && error.status === 404) finish();
  };
  const toast = useToast();
  const save = useAction(
    async () => {
      // Files may take hours to move, so the server may do that after its answer, in a command.
      // One that had ended before is not that command. One under way may be: the same move is not
      // queued twice.
      const moves = root !== KEEP && moveFiles;
      const before = moves ? (await bulkMoves()).filter((command) => !isUnderWay(command)).map((command) => command.id) : [];
      const changed = await apiPut<Title[]>(`/${type.api}/editor`, {
        titleIds: ids,
        ...(metadataProfile === KEEP ? {} : { metadataProfileId: Number(metadataProfile) }),
        monitored: monitored === KEEP ? null : monitored === "yes",
        profileId: profile === KEEP ? null : Number(profile),
        ...Object.fromEntries(settings.filter((field) => (chosen[field.key] ?? KEEP) !== KEEP).map((field) => [field.key, valueOf(field, chosen[field.key] ?? KEEP)])),
        rootFolderId: root === KEEP ? null : Number(root),
        moveFiles,
        ...(version === DEFAULT_VERSION ? {} : version === ALL_VERSIONS ? { allVersions: true } : { version: version.slice("name:".length) }),
        tags: applyTags === KEEP ? null : tags,
        applyTags: applyTags === KEEP ? null : applyTags,
      });
      // Which albums the library keeps follows the profile when the artists are read again.
      if (metadataProfile !== KEEP) await apiPost("/command", { name: "BulkRefreshArtist", body: { artistIds: ids } });
      const after = moves ? await bulkMoves().catch(() => []) : [];
      let move = after.find((command) => !before.includes(command.id));
      if (move && isUnderWay(move)) {
        // A move that cannot be done, as to a folder that cannot be written, fails within a moment.
        await new Promise((resolve) => setTimeout(resolve, 1000));
        move = await apiGet<Command>(`/command/${move.id}`).catch(() => move);
      }
      return { count: changed.length, move };
    },
    {
      refresh: ["title", "mediaFile", "command"],
      done: ({ count, move }) => {
        if (move?.status === "failed") return undefined;
        return move && isUnderWay(move)
          ? tn("{count} {titleLabel} was changed. Its files are being moved; System, Queue shows how far that is.", "{length} {plural} were changed. Their files are being moved; System, Queue shows how far that is.", count, {
              length: count,
              titleLabel: singular,
              plural,
            })
          : tn("{count} {titleLabel} was changed", "{length} {plural} were changed", count, { length: count, titleLabel: singular, plural });
      },
      failed: one ? t("The {titleLabel} was not changed.", { titleLabel: singular }) : t("Not all of the {plural} were changed.", { plural }),
      onDone: ({ move }) => {
        if (move?.status !== "failed") finish();
        else toast.show("danger", [t("Not all files were moved to the new root folder; any other change was saved."), move.message].filter(Boolean).join(" "));
      },
    },
  );
  const remove = useAction(() => apiDelete(`/${type.api}/editor`, { titleIds: ids, deleteFiles, addImportExclusion: exclude }), {
    refresh: ["title", "mediaFile"],
    done: () => tn("{count} {titleLabel} was removed", "{length} {plural} were removed", ids.length, { length: ids.length, titleLabel: singular, plural }),
    failed: one ? t("The {titleLabel} was not removed.", { titleLabel: singular }) : t("Not all of the {plural} were removed.", { plural }),
    onDone: finish,
  });
  if (removing) {
    return (
      <Dialog
        open
        title={tn("Remove {count} {titleLabel}?", "Remove {length} {plural}?", ids.length, { length: ids.length, titleLabel: singular, plural })}
        onClose={() => setRemoving(false)}
        footer={
          <>
            <Button onClick={() => setRemoving(false)}>{t("Back")}</Button>
            <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined, { onError: removeFailed })}>
              {one ? t("Remove {titleLabel}", { titleLabel: singular }) : t("Remove {plural}", { plural })}
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          <Switch label={t("Delete their folders")} help={t("Into the recycle bin when one is set.")} checked={deleteFiles} onChange={setDeleteFiles} />
          <Switch label={t("Keep import lists from adding them again")} checked={exclude} onChange={setExclude} />
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog
      open
      title={tn("Edit {count} {titleLabel}", "Edit {length} {plural}", ids.length, { length: ids.length, titleLabel: singular, plural })}
      onClose={onClose}
      footer={
        <>
          <Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>
            {t("Remove")}
          </Button>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined, { onError: saveFailed })}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <SelectField label={t("Monitored")} value={monitored} onChange={(event) => setMonitored(event.target.value)}>
          <option value={KEEP}>{t("No change")}</option>
          <option value="yes">{t("Monitored")}</option>
          <option value="no">{t("Not monitored")}</option>
        </SelectField>
        <SelectField label={t("Quality profile")} value={profile} onChange={(event) => setProfile(event.target.value)}>
          <option value={KEEP}>{t("No change")}</option>
          {(profiles.data ?? []).map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
        {hasMetadataProfiles ? (
          <SelectField
            label={t("Metadata profile")}
            help={t("The artists are refreshed. Albums the profile leaves out are removed from the library, unless they have files or were added by hand.")}
            value={metadataProfile}
            onChange={(event) => setMetadataProfile(event.target.value)}
          >
            <option value={KEEP}>{t("No change")}</option>
            {(metadataProfiles.data ?? []).map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {candidate.name}
              </option>
            ))}
          </SelectField>
        ) : null}
        {settings.map((field) => (
          <KeepOrSet key={field.key} field={field} value={chosen[field.key] ?? KEEP} onChange={(value) => setChosen({ ...chosen, [field.key]: value })} />
        ))}
        <SelectField label={t("Root folder")} value={root} onChange={(event) => setRoot(event.target.value)}>
          <option value={KEEP}>{t("No change")}</option>
          {mine.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </SelectField>
        {root !== KEEP ? <Switch label={t("Move the files too")} checked={moveFiles} onChange={setMoveFiles} /> : null}
        {changesVersions && versionNames.length > 0 ? (
          <SelectField
            label={t("Version")}
            help={
              version === ALL_VERSIONS
                ? t("Every version of a title gets the changes above.")
                : version !== DEFAULT_VERSION
                  ? t("A title without this version keeps the profile, the monitoring and the folder it has.")
                  : monitored === "no"
                    ? t("The other versions keep what they have, but none of them stays monitored.")
                    : t("The other versions keep what they have.")
            }
            value={version}
            onChange={(event) => setVersion(event.target.value)}
          >
            <option value={DEFAULT_VERSION}>{t("The default version of each")}</option>
            {versionNames.map((name) => (
              <option key={name} value={`name:${name}`}>
                {name}
              </option>
            ))}
            <option value={ALL_VERSIONS}>{t("All versions")}</option>
          </SelectField>
        ) : null}
        <SelectField label={t("Tags")} value={applyTags} onChange={(event) => setApplyTags(event.target.value)}>
          <option value={KEEP}>{t("No change")}</option>
          <option value="add">{t("Add these")}</option>
          <option value="remove">{t("Remove these")}</option>
          <option value="replace">{t("Replace with these")}</option>
        </SelectField>
        {applyTags !== KEEP ? <TagPicker value={tags} onChange={setTags} /> : null}
      </div>
    </Dialog>
  );
}
