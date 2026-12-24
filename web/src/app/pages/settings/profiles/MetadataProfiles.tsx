import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { MetadataProfile, MetadataProfileInput, ProfileEntry } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { SectionHeading } from "./common";
import { t } from "@/lib/i18n";

const REFRESH = ["metadataProfile"];

export const metadataProfilesQuery = () =>
  queryOptions({
    queryKey: ["metadataProfile", "list"],
    queryFn: ({ signal }) => apiGet<MetadataProfile[]>("/metadataprofile", signal),
  });

/** The profile an artist gets when none is chosen: the first that keeps something, as the server takes it. */
export const defaultMetadataProfile = (profiles: MetadataProfile[]): MetadataProfile | undefined => profiles.find((profile) => profile.name !== "None") ?? profiles[0];

const schemaQuery = () =>
  queryOptions({
    queryKey: ["metadataProfile", "schema"],
    queryFn: ({ signal }) => apiGet<MetadataProfile>("/metadataprofile/schema", signal),
  });

/** The allowed entries of a list, by name. */
function allowed(entries: ProfileEntry[]): string[] {
  return entries.filter((entry) => entry.allowed).map((entry) => entry.name);
}

function Checklist({ legend, help, entries, onChange }: { legend: string; help: string; entries: ProfileEntry[]; onChange: (entries: ProfileEntry[]) => void }) {
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">{legend}</legend>
      <p className="text-sm text-ink-muted">{help}</p>
      <div className="grid grid-cols-2 gap-x-4 sm:grid-cols-3">
        {entries.map((entry, index) => (
          <label key={entry.name} className="flex min-h-11 cursor-pointer items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="size-5 shrink-0 accent-(--color-accent)"
              checked={entry.allowed}
              onChange={(event) => onChange(entries.map((other, at) => (at === index ? { ...other, allowed: event.target.checked } : other)))}
            />
            {entry.name}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function MetadataProfileForm({ profile, schema, onClose }: { profile: MetadataProfile | null; schema: MetadataProfile; onClose: () => void }) {
  const start = profile ?? { ...schema, name: "" };
  const [name, setName] = useState(start.name);
  const [primary, setPrimary] = useState(start.primaryAlbumTypes);
  const [secondary, setSecondary] = useState(start.secondaryAlbumTypes);
  const [statuses, setStatuses] = useState(start.releaseStatuses);
  const input: MetadataProfileInput = { name: name.trim(), primaryAlbumTypes: primary, secondaryAlbumTypes: secondary, releaseStatuses: statuses };
  const save = useAction(
    () => (profile ? apiPut<MetadataProfile>(`/metadataprofile/${profile.id}`, input) : apiPost<MetadataProfile>("/metadataprofile", input)),
    { refresh: REFRESH, done: () => t("The metadata profile was saved"), failed: t("The metadata profile was not saved."), onDone: onClose },
  );
  const problem =
    input.name === ""
      ? t("The profile needs a name.")
      : allowed(primary).length === 0
        ? t("Allow at least one primary type.")
        : allowed(secondary).length === 0
          ? t("Allow at least one secondary type.")
          : allowed(statuses).length === 0
            ? t("Allow at least one release status.")
            : null;
  const formId = "metadata-profile-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem === null) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={profile ? t("Edit {name}", { name: profile.name }) : t("Add a metadata profile")}
      onClose={onClose}
      footer={
        <>
          {problem ? <span className="me-auto text-sm text-ink-muted">{problem}</span> : null}
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={problem !== null}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-5">
        <TextField label={t("Name")} required value={name} onChange={(event) => setName(event.target.value)} />
        <Checklist legend={t("Primary types")} help={t("Albums of these kinds are added with an artist.")} entries={primary} onChange={setPrimary} />
        <Checklist legend={t("Secondary types")} help={t("Albums with one of these are added; albums with none count as studio albums.")} entries={secondary} onChange={setSecondary} />
        <Checklist legend={t("Release statuses")} help={t("Releases with these statuses are known for each album.")} entries={statuses} onChange={setStatuses} />
      </form>
    </Dialog>
  );
}

/** Which albums and releases of an artist are kept (upstream Lidarr's metadata profiles). */
export function MetadataProfiles() {
  const profiles = useQuery(metadataProfilesQuery());
  const schema = useQuery(schemaQuery());
  const [editing, setEditing] = useState<MetadataProfile | "new" | null>(null);
  const [removing, setRemoving] = useState<MetadataProfile | null>(null);
  const remove = useAction((profile: MetadataProfile) => apiDelete(`/metadataprofile/${profile.id}`), {
    refresh: REFRESH,
    done: () => t("The metadata profile was removed"),
    failed: t("The metadata profile was not removed."),
    onDone: () => setRemoving(null),
  });
  return (
    <section aria-labelledby="metadata-profiles-heading" className="flex flex-col gap-3">
      <SectionHeading
        id="metadata-profiles-heading"
        title={t("Metadata profiles")}
        action={
          <Button icon="plus" disabled={schema.data === undefined} onClick={() => setEditing("new")}>
            {t("Add profile")}
          </Button>
        }
      >
        {t("Which albums of an artist are added, by their primary and secondary types, and which releases of them are known, by their status.")}
      </SectionHeading>
      <QueryView query={profiles} loading={t("Loading metadata profiles")} failure={t("The metadata profiles could not be loaded.")} compact>
        {(all) => (
          <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
            {all.map((profile) => (
              <li key={profile.id} className="flex items-start justify-between gap-3 px-4 py-3">
                <div className="flex min-w-0 flex-1 flex-col gap-1">
                  <span className="font-medium">{profile.name}</span>
                  <div className="flex flex-wrap gap-1">
                    {[...allowed(profile.primaryAlbumTypes), ...allowed(profile.secondaryAlbumTypes)].map((name) => (
                      <Badge key={name} tone="accent">
                        {name}
                      </Badge>
                    ))}
                    {allowed(profile.releaseStatuses).map((name) => (
                      <Badge key={name}>{name}</Badge>
                    ))}
                  </div>
                </div>
                <div className="flex shrink-0 gap-1">
                  <IconButton icon="edit" label={t("Edit {name}", { name: profile.name })} onClick={() => setEditing(profile)} />
                  <IconButton icon="trash" label={t("Remove {name}", { name: profile.name })} onClick={() => setRemoving(profile)} />
                </div>
              </li>
            ))}
          </ul>
        )}
      </QueryView>
      {editing && schema.data ? <MetadataProfileForm profile={editing === "new" ? null : editing} schema={schema.data} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove {value}?", { value: removing?.name ?? t("the profile") })}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onClose={() => setRemoving(null)}
      >
        {t("Artists that use it keep their albums; a profile artists use cannot be removed.")}
      </ConfirmDialog>
    </section>
  );
}
