import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPut } from "@/lib/api";
import type { MediaTypeDescriptor, Title } from "@/lib/api-types";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { SelectField, Switch } from "@/ui/form";
import { qualityProfilesQuery } from "../settings/profiles/common";

const KEEP = "";

/** Changes several movies at once, or removes them (upstream's movie editor). */
export function MovieEditor({ type, ids, onClose, onDone }: { type: MediaTypeDescriptor; ids: number[]; onClose: () => void; onDone: () => void }) {
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const availability = type.versionFields.find((field) => field.key === "minimumAvailability");
  const [monitored, setMonitored] = useState(KEEP);
  const [profile, setProfile] = useState(KEEP);
  const [minimum, setMinimum] = useState(KEEP);
  const [root, setRoot] = useState(KEEP);
  const [moveFiles, setMoveFiles] = useState(true);
  const [tags, setTags] = useState<number[]>([]);
  const [applyTags, setApplyTags] = useState(KEEP);
  const [removing, setRemoving] = useState(false);
  const [deleteFiles, setDeleteFiles] = useState(false);
  const [exclude, setExclude] = useState(false);
  const finish = () => {
    onDone();
    onClose();
  };
  const save = useAction(
    () =>
      apiPut<Title[]>("/movie/editor", {
        titleIds: ids,
        monitored: monitored === KEEP ? null : monitored === "yes",
        profileId: profile === KEEP ? null : Number(profile),
        minimumAvailability: minimum === KEEP ? null : minimum,
        rootFolderId: root === KEEP ? null : Number(root),
        moveFiles,
        tags: applyTags === KEEP ? null : tags,
        applyTags: applyTags === KEEP ? null : applyTags,
      }),
    { refresh: ["title", "mediaFile"], done: (list) => `${list.length} movies were changed`, failed: "The movies were not changed.", onDone: finish },
  );
  const remove = useAction(() => apiDelete("/movie/editor", { titleIds: ids, deleteFiles, addImportExclusion: exclude }), {
    refresh: ["title", "mediaFile"],
    done: () => `${ids.length} movies were removed`,
    failed: "The movies were not removed.",
    onDone: finish,
  });
  if (removing) {
    return (
      <Dialog
        open
        title={`Remove ${ids.length} movies?`}
        onClose={() => setRemoving(false)}
        footer={
          <>
            <Button onClick={() => setRemoving(false)}>Back</Button>
            <Button variant="danger" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
              Remove movies
            </Button>
          </>
        }
      >
        <div className="flex flex-col gap-3">
          <Switch label="Delete their folders" help="Into the recycle bin when one is set." checked={deleteFiles} onChange={setDeleteFiles} />
          <Switch label="Keep import lists from adding them again" checked={exclude} onChange={setExclude} />
        </div>
      </Dialog>
    );
  }
  return (
    <Dialog
      open
      title={`Edit ${ids.length} movies`}
      onClose={onClose}
      footer={
        <>
          <Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>
            Remove
          </Button>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <SelectField label="Monitored" value={monitored} onChange={(event) => setMonitored(event.target.value)}>
          <option value={KEEP}>No change</option>
          <option value="yes">Monitored</option>
          <option value="no">Not monitored</option>
        </SelectField>
        <SelectField label="Quality profile" value={profile} onChange={(event) => setProfile(event.target.value)}>
          <option value={KEEP}>No change</option>
          {(profiles.data ?? []).map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
        {availability && availability.kind.type === "oneOf" ? (
          <SelectField label={availability.label} value={minimum} onChange={(event) => setMinimum(event.target.value)}>
            <option value={KEEP}>No change</option>
            {availability.kind.options.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </SelectField>
        ) : null}
        <SelectField label="Root folder" value={root} onChange={(event) => setRoot(event.target.value)}>
          <option value={KEEP}>No change</option>
          {mine.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </SelectField>
        {root !== KEEP ? <Switch label="Move the files too" checked={moveFiles} onChange={setMoveFiles} /> : null}
        <SelectField label="Tags" value={applyTags} onChange={(event) => setApplyTags(event.target.value)}>
          <option value={KEEP}>No change</option>
          <option value="add">Add these</option>
          <option value="remove">Remove these</option>
          <option value="replace">Replace with these</option>
        </SelectField>
        {applyTags !== KEEP ? <TagPicker value={tags} onChange={setTags} /> : null}
      </div>
    </Dialog>
  );
}
