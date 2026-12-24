import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { Item, MediaTypeDescriptor, TitleDetail } from "@/lib/shapes";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { SelectField, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";
import { catalogQuery } from "../settings/profiles/common";

/** What a person set for a file, in place of what the server read from it. */
export interface Picked {
  /** The items, or the album or tracks of it, and the title they are of: they count only while the file has that title. */
  items?: { titleId: number; ids: number[] };
  quality?: { mediaType: string; id: number; name: string };
  languages?: string[];
  releaseGroup?: string;
}

/** What a file is taken to be at the moment, as the dialog starts from it. */
export interface FileNow {
  path: string;
  name: string;
  itemIds: number[] | null;
  versionId: number | null;
  qualityId: number | null;
  languages: string[];
  releaseGroup: string | null;
}

/** The release a person said an album is; null leaves it to the match. */
export interface ReleaseChoice {
  album: number;
  release: number | null;
}

/** The item at the top above an item, as the album a track is on; the item itself when it has none above it. */
export function topItem(byId: Map<number, Item>, id: number): Item | undefined {
  let item = byId.get(id);
  while (item && item.parentId !== null) {
    const parent = byId.get(item.parentId);
    if (!parent) break;
    item = parent;
  }
  return item;
}

/** What an item is called: its kind and number, as "Episode 3", or its name. */
function itemName(item: Item, type: MediaTypeDescriptor): string {
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  return kind?.numbered && item.number !== null ? `${kind.label} ${item.number}` : item.name;
}

/** What a list of items comes to, as "Season 1: Episode 2, Episode 3" or an album's name. */
export function itemsText(items: Item[], ids: number[], type: MediaTypeDescriptor): string {
  const byId = new Map(items.map((item) => [item.id, item]));
  const groups = new Map<number, { top: Item; below: Item[] }>();
  for (const id of ids) {
    const item = byId.get(id);
    const top = topItem(byId, id);
    if (!item || !top) continue;
    const group = groups.get(top.id) ?? { top, below: [] };
    if (top !== item) group.below.push(item);
    groups.set(top.id, group);
  }
  return [...groups.values()]
    .map(({ top, below }) => (below.length > 0 ? `${itemName(top, type)}: ${below.map((item) => itemName(item, type)).join(", ")}` : itemName(top, type)))
    .join("; ");
}

function byNumber(a: Item, b: Item): number {
  return (a.number ?? 0) - (b.number ?? 0) || a.name.localeCompare(b.name, undefined, { numeric: true });
}

const box = "size-5 shrink-0 cursor-pointer accent-(--color-accent)";

/**
 * Says what one file, or several, are: which episodes, or which album and tracks of it, which
 * version, what quality, languages and release group. What is left as it is stays as the server
 * read it.
 */
export function FileDetails({
  files,
  title,
  type,
  releaseOf,
  onApply,
  onClose,
}: {
  files: FileNow[];
  /** The title all the files are of; undefined when they are of several, or it is not loaded. */
  title: TitleDetail | undefined;
  /** The media type all the files are of; undefined when they are of several. */
  type: MediaTypeDescriptor | undefined;
  /** The release said to be the one of an album, for the file at a path. */
  releaseOf: (path: string, album: number) => number | undefined;
  onApply: (picks: Map<string, Picked>, versionId: number | null, release: ReleaseChoice | null) => void;
  onClose: () => void;
}) {
  const one = files.length === 1 ? files[0] : undefined;
  const catalog = useQuery({ ...catalogQuery(type?.id ?? ""), enabled: type !== undefined });
  const items = title?.items ?? [];
  const kinds = type?.itemKinds ?? [];
  // Music's way: an album, and among its releases one. Else a season, and episodes of it.
  const albums = kinds.some((kind) => kind.exclusive);
  const tops = items.filter((item) => item.parentId === null).sort(byNumber);
  const belowOf = (id: number | undefined) => items.filter((item) => item.parentId === id).sort(byNumber);

  const byId = new Map(items.map((item) => [item.id, item]));
  const startTop = topItem(byId, one?.itemIds?.[0] ?? 0);
  // Null until the person chooses; "" is the choice to leave the album to the file's tags.
  const [pickedTop, setPickedTop] = useState<string | null>(null);
  const top = pickedTop === null ? (startTop ?? (albums ? undefined : (tops.find((item) => (item.number ?? 0) > 0) ?? tops[0]))) : tops.find((item) => String(item.id) === pickedTop);
  const [leaves, setLeaves] = useState<number[] | null>(null);
  // Null until the person chooses, then a release or "" for the one that fits.
  const [pickedRelease, setRelease] = useState<string | null>(null);
  const named = albums && top ? [...new Set(files.map((file) => releaseOf(file.path, top.id)))] : [];
  const release = pickedRelease ?? (named.length === 1 ? String(named[0] ?? "") : "");

  const version = one?.versionId ?? null;
  const [versionId, setVersionId] = useState(one ? String(version ?? "") : "");
  // The tracks of an album are those of one of its releases: the one chosen, else the one the
  // file's tracks are of, else the one the version has monitored.
  const releases = albums ? belowOf(top?.id) : [];
  const trackRelease =
    releases.find((item) => String(item.id) === release) ??
    releases.find((item) => one?.itemIds?.some((id) => byId.get(id)?.parentId === item.id)) ??
    releases.find((item) => (versionId === "" ? item.monitoredIn.length > 0 : item.monitoredIn.includes(Number(versionId))));
  /** What the file can hold: the episodes of the season, or the tracks of the release. */
  const parts = belowOf(albums ? trackRelease?.id : top?.id);
  const chosenLeaves = leaves ?? (one?.itemIds ?? []).filter((id) => !albums || parts.some((part) => part.id === id));
  const startQuality = one?.qualityId === null || one === undefined ? "" : String(one.qualityId);
  const [quality, setQuality] = useState<string | null>(null);
  const [languages, setLanguages] = useState<string[] | null>(null);
  const chosenLanguages = languages ?? one?.languages ?? [];
  const unknown = catalog.data?.languages.find((language) => language.id === 0)?.name;
  // "Any" and "Original" have negative numbers: a profile or a custom format asks for them, no file is in them.
  const fileLanguages = (catalog.data?.languages ?? []).filter((language) => language.id >= 0);
  const [group, setGroup] = useState<string | null>(null);

  // Several files take one episode or track each, in the order of their names.
  const inTurn = files.length > 1;
  const wrongCount = inTurn && leaves !== null && leaves.length > 0 && leaves.length !== files.length;

  const apply = () => {
    const picks = new Map<string, Picked>();
    const ordered = [...files].sort((a, b) => a.path.localeCompare(b.path, undefined, { numeric: true }));
    const inOrder = parts.filter((item) => (leaves ?? []).includes(item.id));
    ordered.forEach((file, index) => {
      const picked: Picked = {};
      if (title) {
        if (albums && (leaves ?? []).length === 0) {
          // No track named: the file is matched within the album.
          if (pickedTop !== null || leaves !== null) picked.items = { titleId: title.id, ids: top ? [top.id] : [] };
        } else if (leaves !== null) {
          if (!inTurn) picked.items = { titleId: title.id, ids: leaves };
          else if (inOrder[index]) picked.items = { titleId: title.id, ids: [inOrder[index].id] };
        }
      }
      const found = catalog.data?.qualities.find((candidate) => String(candidate.id) === quality);
      if (type && found && quality !== startQuality) picked.quality = { mediaType: type.id, id: found.id, name: found.name };
      if (languages !== null && languages.length > 0) picked.languages = languages;
      if (group !== null && group.trim() !== "") picked.releaseGroup = group.trim();
      picks.set(file.path, picked);
    });
    onApply(
      picks,
      versionId !== "" && versionId !== String(version ?? "") ? Number(versionId) : null,
      pickedRelease !== null && top ? { album: top.id, release: pickedRelease === "" ? null : Number(pickedRelease) } : null,
    );
  };

  return (
    <Dialog
      open
      title={one ? one.name : t("Set for {count} files", { count: files.length })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={wrongCount} onClick={apply}>
            {t("Use these")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        {title && kinds.length > 0 ? (
          tops.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Nothing is known of this title to choose from. Refresh it on its page.")}</p>
          ) : (
            <>
              <SelectField
                label={kinds[0]?.label ?? ""}
                value={String(top?.id ?? "")}
                onChange={(event) => {
                  setPickedTop(event.target.value);
                  setRelease(null);
                  setLeaves(null);
                }}
              >
                {albums ? <option value="">{t("From the file's tags")}</option> : null}
                {tops.map((item) => (
                  <option key={item.id} value={item.id}>
                    {albums ? item.name : itemName(item, type as MediaTypeDescriptor)}
                  </option>
                ))}
              </SelectField>
              {albums ? (
                top ? (
                  <SelectField
                    label={kinds[1]?.label ?? ""}
                    help={t("Holds for every file of this album in the same folder.")}
                    value={release}
                    onChange={(event) => {
                      setRelease(event.target.value);
                      setLeaves(null);
                    }}
                  >
                    <option value="">{t("The one that fits")}</option>
                    {releases.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.name}
                      </option>
                    ))}
                  </SelectField>
                ) : null
              ) : null}
              {albums && parts.length === 0 ? null : (
                <fieldset className="flex flex-col">
                  <legend className="mb-1 text-sm font-medium">{kinds.at(-1)?.plural}</legend>
                  {albums ? <p className="mb-1 text-sm text-ink-muted">{t("With none ticked, the name and the tags of the file say which it is.")}</p> : null}
                  {inTurn ? (
                    <p className={`mb-1 text-sm ${wrongCount ? "text-danger" : "text-ink-muted"}`} role="status">
                      {t("Each file gets one, in the order of the file names: choose {count}.", { count: files.length })}
                    </p>
                  ) : null}
                  <div className="max-h-56 overflow-y-auto rounded-lg border border-line px-3">
                    {parts.map((item) => (
                      <label key={item.id} className="flex min-h-11 cursor-pointer items-center gap-3 text-sm">
                        <input
                          type="checkbox"
                          className={box}
                          checked={chosenLeaves.includes(item.id)}
                          onChange={(event) => setLeaves(event.target.checked ? [...chosenLeaves.filter((id) => parts.some((part) => part.id === id)), item.id] : chosenLeaves.filter((id) => id !== item.id))}
                        />
                        <span>
                          {itemName(item, type as MediaTypeDescriptor)}
                          {item.name && item.name !== itemName(item, type as MediaTypeDescriptor) ? <span className="text-ink-muted"> · <bdi>{item.name}</bdi></span> : null}
                        </span>
                      </label>
                    ))}
                  </div>
                </fieldset>
              )}
            </>
          )
        ) : null}
        {title && title.versions.length > 1 ? (
          <SelectField label={t("Version")} value={versionId} onChange={(event) => setVersionId(event.target.value)}>
            {versionId === "" ? <option value="">{one ? t("Choose a version") : t("Leave as it is")}</option> : null}
            {title.versions.map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {candidate.name}
              </option>
            ))}
          </SelectField>
        ) : null}
        {type ? (
          <QueryView query={catalog} loading={t("Loading the qualities")} failure={t("The qualities could not be loaded.")} compact>
            {(found) => (
              <>
                <SelectField label={t("Quality")} value={quality ?? startQuality} onChange={(event) => setQuality(event.target.value)}>
                  {startQuality === "" ? <option value="">{one ? t("From the file name") : t("Leave as it is")}</option> : null}
                  {found.qualities.map((candidate) => (
                    <option key={candidate.id} value={candidate.id}>
                      {candidate.name}
                    </option>
                  ))}
                </SelectField>
                <fieldset>
                  <legend className="mb-1 text-sm font-medium">{t("Languages")}</legend>
                  {one ? null : <p className="mb-1 text-sm text-ink-muted">{t("With none ticked, each file keeps its own.")}</p>}
                  <div className="grid max-h-40 grid-cols-2 overflow-y-auto rounded-lg border border-line px-3">
                    {fileLanguages.map((language) => (
                      <label key={language.id} className="flex min-h-11 cursor-pointer items-center gap-3 text-sm">
                        <input
                          type="checkbox"
                          className={box}
                          checked={chosenLanguages.includes(language.name)}
                          // "Unknown" (number 0) stands for no language at all, so it goes when one is ticked.
                          onChange={(event) =>
                            setLanguages(
                              event.target.checked
                                ? [...chosenLanguages.filter((name) => language.id !== 0 && name !== unknown), language.name]
                                : chosenLanguages.filter((name) => name !== language.name),
                            )
                          }
                        />
                        {language.name}
                      </label>
                    ))}
                  </div>
                </fieldset>
              </>
            )}
          </QueryView>
        ) : (
          <p className="text-sm text-ink-muted">{t("Quality and languages can be set for files of one media type at a time.")}</p>
        )}
        <TextField
          label={t("Release group")}
          help={one ? undefined : t("Left empty, each file keeps its own.")}
          value={group ?? one?.releaseGroup ?? ""}
          onChange={(event) => setGroup(event.target.value)}
        />
      </div>
    </Dialog>
  );
}
