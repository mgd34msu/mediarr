import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagPicker } from "@/app/TagPicker";
import { apiPost } from "@/lib/api";
import type { AddAlbum, MediaTypeDescriptor, TitleDetail } from "@/lib/api-types";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { SelectField, Switch } from "@/ui/form";
import { qualityProfilesQuery } from "./settings/profiles/common";
import { t } from "@/lib/i18n";

/** Adds one album to the library: to its artist when the artist is there, else together with the artist. */
export function AddAlbumDialog({ type, id, name, onClose }: { type: MediaTypeDescriptor; id: string; name: string; onClose: () => void }) {
  const navigate = useNavigate();
  const folders = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const [folder, setFolder] = useState("");
  const [profile, setProfile] = useState("");
  const [tags, setTags] = useState<number[]>([]);
  const [search, setSearch] = useState(true);
  const rootFolderId = Number(folder || mine[0]?.id || 0);
  const profileId = Number(profile || profiles.data?.[0]?.id || 0);
  const add = useAction(
    () => apiPost<TitleDetail>("/album", { albumMbid: id, monitored: true, search, rootFolderId, profileId: profileId || null, tags } satisfies AddAlbum),
    {
      refresh: ["title"],
      done: () => t("{name} was added to the library", { name }),
      failed: t("{name} was not added.", { name }),
      onDone: (artist) => void navigate({ to: "/$area/$titleId", params: { area: type.area, titleId: String(artist.id) } }),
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
          <Button variant="primary" type="submit" form="add-album" busy={add.isPending} disabled={!rootFolderId}>
            {t("Add the album")}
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
            <form id="add-album" onSubmit={submit} className="flex flex-col gap-4">
              <p className="text-sm text-ink-muted">
                {t("An artist who is not in the library yet is added with the album, and only this album is monitored. The folder, the profile and the tags are for such an artist.")}
              </p>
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
              <TagPicker value={tags} onChange={setTags} />
              <Switch label={t("Search for it once added")} checked={search} onChange={setSearch} />
            </form>
          )
        }
      </QueryView>
    </Dialog>
  );
}
