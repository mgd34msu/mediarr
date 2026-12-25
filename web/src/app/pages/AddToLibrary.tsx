import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagPicker } from "@/app/TagPicker";
import { apiPost } from "@/lib/api";
import type { MediaTypeDescriptor, SettingField, TitleDetail } from "@/lib/api-types";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { SelectField, Switch, TextField } from "@/ui/form";
import { qualityProfilesQuery } from "./settings/profiles/common";
import { defaultMetadataProfile, metadataProfilesQuery } from "./settings/profiles/MetadataProfiles";
import { t } from "@/lib/i18n";

/** A setting a media type gives each version, as a form control. */
export function VersionFieldInput({ field, value, onChange }: { field: SettingField; value: unknown; onChange: (value: unknown) => void }) {
  // An artist's metadata profile is chosen by name among those there are.
  if (field.key === "metadataProfileId") return <MetadataProfileSelect help={field.help} value={value} onChange={onChange} />;
  const kind = field.kind;
  switch (kind.type) {
    case "boolean":
      return <Switch label={field.label} help={field.help} checked={value === true} onChange={onChange} />;
    case "oneOf":
      return (
        <SelectField label={field.label} help={field.help} value={typeof value === "string" ? value : String(field.default ?? "")} onChange={(event) => onChange(event.target.value)}>
          {kind.options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
      );
    case "integer":
      return (
        <TextField
          label={field.label}
          help={field.help}
          type="number"
          min={kind.min}
          max={kind.max}
          value={typeof value === "number" ? value : ""}
          onChange={(event) => onChange(event.target.value === "" ? null : Number(event.target.value))}
        />
      );
    case "text":
      return <TextField label={field.label} help={field.help} maxLength={kind.maxLength} value={typeof value === "string" ? value : ""} onChange={(event) => onChange(event.target.value)} />;
  }
}

export function defaultsOf(fields: SettingField[]): Record<string, unknown> {
  return Object.fromEntries(fields.map((field) => [field.key, field.default]));
}

/** The metadata profile an artist is added with: which of its albums and releases are kept. */
export function MetadataProfileSelect({ help, value, onChange }: { help?: string; value: unknown; onChange: (value: number) => void }) {
  const profiles = useQuery(metadataProfilesQuery());
  const list = profiles.data ?? [];
  const chosen = typeof value === "number" && list.some((profile) => profile.id === value) ? value : (defaultMetadataProfile(list)?.id ?? 0);
  return (
    <SelectField label={t("Metadata profile")} help={help} value={String(chosen)} onChange={(event) => onChange(Number(event.target.value))}>
      {list.map((profile) => (
        <option key={profile.id} value={profile.id}>
          {profile.name}
        </option>
      ))}
    </SelectField>
  );
}

/** Adds a title the metadata providers know to the library. */
export function AddToLibraryDialog({ type, source, id, name, onClose }: { type: MediaTypeDescriptor; source: string; id: string; name: string; onClose: () => void }) {
  const navigate = useNavigate();
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const [folder, setFolder] = useState("");
  const [profile, setProfile] = useState("");
  const [monitored, setMonitored] = useState(true);
  const [options, setOptions] = useState<Record<string, unknown>>(() => defaultsOf([...type.addOptions, ...type.titleSettings]));
  const [search, setSearch] = useState(true);
  const [tags, setTags] = useState<number[]>([]);
  const [data, setData] = useState<Record<string, unknown>>(() => defaultsOf(type.versionFields));
  const rootFolderId = Number(folder || mine[0]?.id || 0);
  const profileId = Number(profile || profiles.data?.[0]?.id || 0);
  const monitor = typeof options.monitor === "string" ? options.monitor : "";
  const choosesMonitor = type.addOptions.some((field) => field.key === "monitor");
  const add = useAction(
    () =>
      apiPost<TitleDetail>("/title/from-source", {
        mediaType: type.id,
        source,
        id,
        rootFolderId,
        profileId: profileId || null,
        monitored: monitored && monitor !== "none",
        versionData: data,
        tags,
        search,
        options,
      }),
    {
      refresh: ["title", "collection"],
      done: (title) => t("{name} was added to the library", { name: title.name }),
      failed: t("{name} was not added.", { name }),
      onDone: (title) => void navigate({ to: "/$area/$titleId", params: { area: type.area, titleId: String(title.id) } }),
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (rootFolderId) add.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("Add {name}", { name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form="add-to-library" busy={add.isPending} disabled={!rootFolderId}>
            {t("Add {titleLabel}", { titleLabel: type.titleLabel.toLowerCase() })}
          </Button>
        </>
      }
    >
      <QueryView query={folders} loading={t("Loading root folders")} failure={t("The root folders could not be loaded.")} compact>
        {() =>
          mine.length === 0 ? (
            <p className="text-sm text-ink-muted">
              {t("{plural} need a root folder to live in. Add one under", { plural: type.plural })}{" "}
              <Link to="/settings/root-folders" className="text-accent underline-offset-4 hover:underline">
                {t("Settings, Root folders")}
              </Link>
              .
            </p>
          ) : (
            <form id="add-to-library" onSubmit={submit} className="flex flex-col gap-4">
              <SelectField label={t("Root folder")} value={String(rootFolderId)} onChange={(event) => setFolder(event.target.value)}>
                {mine.map((root) => (
                  <option key={root.id} value={root.id}>
                    {root.path}
                  </option>
                ))}
              </SelectField>
              <SelectField label={t("Quality profile")} value={String(profileId)} onChange={(event) => setProfile(event.target.value)}>
                {(profiles.data ?? []).map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>
                    {candidate.name}
                  </option>
                ))}
              </SelectField>
              {choosesMonitor ? null : <Switch label={t("Monitored")} checked={monitored} onChange={setMonitored} />}
              {[...type.addOptions, ...type.titleSettings].map((field) => (
                <VersionFieldInput key={field.key} field={field} value={options[field.key]} onChange={(value) => setOptions({ ...options, [field.key]: value })} />
              ))}
              {type.versionFields.map((field) => (
                <VersionFieldInput key={field.key} field={field} value={data[field.key]} onChange={(value) => setData({ ...data, [field.key]: value })} />
              ))}
              <TagPicker value={tags} onChange={setTags} />
              <Switch label={t("Search for it once added")} checked={search} onChange={setSearch} />
            </form>
          )
        }
      </QueryView>
    </Dialog>
  );
}
