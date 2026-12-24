import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { type FormEvent, useId, useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { useCan } from "@/lib/auth";
import { rootFoldersQuery, tagsQuery, titleQuery } from "@/lib/queries";
import type { MediaFile, MediaHistoryRecord, ScanResult, Title } from "@/lib/api-types";
import { formatBytes, formatDateTime } from "@/lib/format";
import { EVENT_LABEL, titleFilesQuery, titleHistoryQuery } from "@/lib/library";
import type {
  Item,
  MediaTypeDescriptor,
  TitleDetail,
  Version,
} from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { defaultsOf, VersionFieldInput } from "./AddToLibrary";
import { AreaUnknown, useArea } from "./Library";
import { NotFound } from "./NotFound";
import { isOut, releaseOf } from "./releaseDay";
import { ReleaseSearch } from "./ReleaseSearch";
import { qualityProfilesQuery } from "./settings/profiles/common";
import { TitleSubtitles } from "./subtitles/TitleSubtitles";
import { hasChosenItems, MusicAlbums } from "./title/Music";
import { DeleteTitleDialog, RenameDialog, scanText, TitleAlternateTitles, TitleCast, TitleFacts, TitleFiles, TitleHero, TitleHistory } from "./title/LibraryTitle";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["title"];

/** The tags a title carries, by their labels. Asked for only when the title carries any. */
function TitleTags({ ids }: { ids: number[] }) {
  const tags = useQuery(tagsQuery());
  return (
    <QueryView
      query={tags}
      loading={t("Loading tags")}
      failure={t("The tags could not be loaded.")}
      compact
    >
      {(all) => {
        const labels = new Map(all.map((tag) => [tag.id, tag.label]));
        return (
          <span className="flex flex-wrap items-center gap-2">
            {ids.map((id) => (
              <Badge key={id}>{labels.get(id) ?? t("Tag {id}", { id })}</Badge>
            ))}
          </span>
        );
      }}
    </QueryView>
  );
}

function TagsEditor({
  title,
  onClose,
}: {
  title: TitleDetail;
  onClose: () => void;
}) {
  // The dialog asks for the tags itself: until they are here it says so, and does not claim
  // that there are none.
  const tags = useQuery(tagsQuery());
  const [chosen, setChosen] = useState(() => new Set(title.tags));
  const save = useAction(
    (ids: number[]) =>
      apiPut<TitleDetail>(`/title/${title.id}/tags`, { tags: ids }),
    {
      refresh: REFRESH,
      failed: t("The tags were not saved."),
      onDone: onClose,
    },
  );
  return (
    <Dialog
      open
      title={t("Tags of {name}", { name: title.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            variant="primary"
            busy={save.isPending}
            disabled={tags.data === undefined}
            onClick={() => save.mutate([...chosen])}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <QueryView
        query={tags}
        loading={t("Loading tags")}
        failure={t("The tags could not be loaded.")}
        compact
      >
        {(all) =>
          all.length === 0 ? (
            <p className="text-sm text-ink-muted">
              {t("There are no tags yet. They are made under")}{" "}
              <Link
                to="/settings/tags"
                className="text-accent underline-offset-4 hover:underline"
              >
                {t("Settings, Tags")}
              </Link>
              .
            </p>
          ) : (
            <ul className="flex flex-col">
              {all.map((tag) => (
                <li key={tag.id}>
                  <label className="flex min-h-11 cursor-pointer items-center gap-3">
                    <input
                      type="checkbox"
                      className="size-5 shrink-0 accent-(--color-accent)"
                      checked={chosen.has(tag.id)}
                      onChange={(event) => {
                        const next = new Set(chosen);
                        if (event.target.checked) next.add(tag.id);
                        else next.delete(tag.id);
                        setChosen(next);
                      }}
                    />
                    <span className="min-w-0">{tag.label}</span>
                  </label>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </Dialog>
  );
}

/** The settings of a version that its media type declares; those of a new one are the defaults. */
function versionSettings(
  type: MediaTypeDescriptor,
  version: Version | undefined,
): Record<string, unknown> {
  const stored = version?.data;
  return {
    ...defaultsOf(type.versionFields),
    ...(stored !== null && typeof stored === "object" ? stored : {}),
  };
}

function VersionForm({
  title,
  type,
  version,
  onClose,
}: {
  title: TitleDetail;
  type: MediaTypeDescriptor;
  /** The version to change; a new one is made when there is none. */
  version: Version | undefined;
  onClose: () => void;
}) {
  const [name, setName] = useState(version?.name ?? "");
  // A new version needs a root folder of this media type. The form asks for them itself:
  // until they are here it says so, and does not claim that there is none.
  const allFolders = useQuery({
    ...rootFoldersQuery(),
    enabled: version === undefined,
  });
  const folders = (allFolders.data ?? []).filter(
    (candidate) => candidate.mediaType === type.id,
  );
  // The first folder until another is chosen; the folders may arrive after the form opened.
  const [picked, setPicked] = useState("");
  const folder = picked || (folders[0] ? String(folders[0].id) : "");
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const [pickedProfile, setPickedProfile] = useState<number | null>(null);
  // A version without a profile is held to the media type's first.
  const profileId =
    pickedProfile ?? version?.profileId ?? profiles.data?.[0]?.id ?? null;
  const [data, setData] = useState(() => versionSettings(type, version));
  const taken = title.versions.some(
    (other) =>
      other.id !== version?.id &&
      other.name.trim().toLowerCase() === name.trim().toLowerCase(),
  );
  const save = useAction(
    () =>
      version
        ? apiPut<Version>(`/version/${version.id}`, {
            name: name.trim(),
            profileId,
            data,
          })
        : apiPost<Version>(`/title/${title.id}/version`, {
            name: name.trim(),
            rootFolderId: Number(folder),
            profileId,
            data,
            monitored: true,
          }),
    {
      refresh: REFRESH,
      failed: version
        ? t("The version was not changed.")
        : t("The version was not added."),
      onDone: onClose,
    },
  );
  const formId = "version-form";
  // A new version waits for the profiles: added without one it would get the media type's
  // first, whatever that allows, and nobody would have seen it.
  const ready =
    name.trim() !== "" &&
    !taken &&
    (version !== undefined || (folder !== "" && profiles.data !== undefined));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate();
  };
  return (
    <Dialog
      open
      title={
        version ? t("Edit {name}", { name: version.name }) : t("Add a version of {name}", { name: title.name })
      }
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            variant="primary"
            type="submit"
            form={formId}
            busy={save.isPending}
            disabled={!ready}
          >
            {version ? t("Save") : t("Add version")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField
          label={t("Name")}
          value={name}
          onChange={(event) => setName(event.target.value)}
          error={taken ? t("Another version of this has that name.") : undefined}
          help={
            version
              ? undefined
              : t("Each version is kept as its own files, for example “{defaultVersionName}” and one more.", { defaultVersionName: type.defaultVersionName })
          }
          autoComplete="off"
          required
        />
        {version ? null : (
          <QueryView
            query={allFolders}
            loading={t("Loading root folders")}
            failure={t("The root folders could not be loaded.")}
            compact
          >
            {() =>
              folders.length === 0 ? (
                <p className="text-sm text-ink-muted">
                  {t("A version needs a root folder to live in, and there is none for {plural} yet. Add one under", { plural: type.plural.toLowerCase() })}{" "}
                  <Link
                    to="/settings/root-folders"
                    className="text-accent underline-offset-4 hover:underline"
                  >
                    {t("Settings, Root folders")}
                  </Link>
                  .
                </p>
              ) : (
                <SelectField
                  label={t("Root folder")}
                  value={folder}
                  onChange={(event) => setPicked(event.target.value)}
                >
                  {folders.map((root) => (
                    <option key={root.id} value={root.id}>
                      {root.name} ({root.path})
                    </option>
                  ))}
                </SelectField>
              )
            }
          </QueryView>
        )}
        <QueryView
          query={profiles}
          loading={t("Loading quality profiles")}
          failure={t("The quality profiles could not be loaded.")}
          compact
        >
          {(list) => (
            <SelectField
              label={t("Quality profile")}
              value={profileId ?? ""}
              onChange={(event) => setPickedProfile(Number(event.target.value))}
            >
              {list.map((profile) => (
                <option key={profile.id} value={profile.id}>
                  {profile.name}
                </option>
              ))}
            </SelectField>
          )}
        </QueryView>
        {type.versionFields.map((field) => (
          <VersionFieldInput
            key={field.key}
            field={field}
            value={data[field.key]}
            onChange={(value) => setData({ ...data, [field.key]: value })}
          />
        ))}
      </form>
    </Dialog>
  );
}

/** The name of the quality profile a version is held to. */
function VersionProfile({ version, mediaType }: { version: Version; mediaType: string }) {
  const profiles = useQuery(qualityProfilesQuery(mediaType));
  return (
    <QueryView
      query={profiles}
      loading={t("Loading quality profiles")}
      failure={t("The quality profiles could not be loaded.")}
      compact
    >
      {(list) => {
        // A version without a profile is held to the media type's first.
        const profile =
          version.profileId === null
            ? list[0]
            : list.find((candidate) => candidate.id === version.profileId);
        return profile ? (
          <p className="mt-1 text-sm">{t("Quality profile: {name}", { name: profile.name })}</p>
        ) : null;
      }}
    </QueryView>
  );
}

function Versions({
  title,
  type,
}: {
  title: TitleDetail;
  type: MediaTypeDescriptor;
}) {
  const [editing, setEditing] = useState<Version | "new" | null>(null);
  const [removing, setRemoving] = useState<Version | null>(null);
  const monitor = useAction(
    ({ version, monitored }: { version: Version; monitored: boolean }) =>
      apiPut<Version>(`/version/${version.id}`, { monitored }),
    {
      refresh: REFRESH,
      failed: t("Monitoring was not changed."),
    },
  );
  const remove = useAction(
    (version: Version) => apiDelete(`/version/${version.id}`),
    {
      refresh: REFRESH,
      done: (_, version) => t("{name} was removed", { name: version.name }),
      failed: t("The version was not removed."),
      onDone: () => setRemoving(null),
    },
  );

  return (
    <section aria-labelledby="title-versions" className="mb-8">
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 id="title-versions" className="text-lg font-semibold">
          {t("Versions")}
        </h2>
        <Button icon="plus" onClick={() => setEditing("new")}>
          {t("Add version")}
        </Button>
      </div>
      <ul className="grid gap-3 lg:grid-cols-2">
        {title.versions.map((version) => (
          <li
            key={version.id}
            className={`${card} p-4`}
            data-testid={`version-${version.name}`}
          >
            <div className="flex items-start justify-between gap-2">
              <div className="min-w-0 flex-1">
                <h3 className="font-medium">{version.name}</h3>
                <p className="mt-1 text-sm wrap-anywhere text-ink-muted">
                  {version.path}
                </p>
                <VersionProfile version={version} mediaType={type.id} />
              </div>
              <div className="flex shrink-0">
                <IconButton
                  icon="edit"
                  label={t("Edit {name}", { name: version.name })}
                  onClick={() => setEditing(version)}
                />
                <IconButton
                  icon="trash"
                  label={t("Remove {name}", { name: version.name })}
                  disabled={title.versions.length === 1}
                  onClick={() => setRemoving(version)}
                />
              </div>
            </div>
            <div className="mt-2 border-t border-line pt-2">
              <Switch
                label={t("Monitored")}
                help={t("New {value} are looked for", { value: type.itemKinds.at(-1)?.plural.toLowerCase() ?? t("releases") })}
                checked={version.monitored}
                busy={monitor.isPending}
                onChange={(monitored) => monitor.mutate({ version, monitored })}
              />
            </div>
          </li>
        ))}
      </ul>
      {editing ? (
        <VersionForm
          title={title}
          type={type}
          version={editing === "new" ? undefined : editing}
          onClose={() => setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove {value}?", { value: removing?.name ?? t("this version") })}
        confirmLabel={t("Remove version")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Mediarr forgets this version and what it monitors. Files on disk are left as they are.")}
      </ConfirmDialog>
    </section>
  );
}

function byNumberThenName(a: Item, b: Item): number {
  if (a.number !== null && b.number !== null && a.number !== b.number)
    return a.number - b.number;
  if ((a.number === null) !== (b.number === null))
    return a.number === null ? 1 : -1;
  return a.name.localeCompare(b.name, undefined, { numeric: true });
}

/** A value of an item's data, as text. */
function itemText(item: Item, key: string): string | undefined {
  const data = item.data;
  if (data === null || typeof data !== "object" || Array.isArray(data)) return undefined;
  const value = (data as Record<string, unknown>)[key];
  return typeof value === "string" && value !== "" ? value : typeof value === "number" ? String(value) : undefined;
}

/** What an item is called: its kind and number, as "Episode 3". */
function itemLabel(item: Item, type: MediaTypeDescriptor): string {
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  return kind?.numbered && item.number !== null ? `${kind.label} ${item.number}` : (kind?.label ?? item.kind);
}

/** Whether an item is out, by the rule of the calendar, or has no day it comes out on. */
function hasCome(item: Item, type: MediaTypeDescriptor): boolean {
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  const dateField = kind?.fields.find((field) => field.kind === "date");
  const day = dateField ? itemText(item, dateField.key) : undefined;
  return day === undefined || isOut(releaseOf(day, itemText(item, "airDateUtc")));
}

function ItemRow({
  item,
  tree,
  type,
  version,
  busy,
  files,
  onMonitor,
  onOpen,
  onSearch,
}: {
  item: Item;
  /** Every item of the title, by the item it belongs to. */
  tree: Map<number | null, Item[]>;
  type: MediaTypeDescriptor;
  version: Version;
  busy: boolean;
  /** The file holding each item in the version shown. */
  files: Map<number, MediaFile>;
  onMonitor: (item: Item, monitored: boolean, withDescendants: boolean) => void;
  onOpen: (item: Item) => void;
  onSearch: (item: Item) => void;
}) {
  const below = tree.get(item.id) ?? [];
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  const monitored = item.monitoredIn.includes(version.id);
  const label = itemLabel(item, type);
  // A numbered thing called nothing but its number is not named twice.
  const name = item.name && item.name !== label ? item.name : "";
  const listed = (kind?.fields ?? []).filter((field) => field.inList).flatMap((field) => {
    const value = itemText(item, field.key);
    return value ? [field.kind === "date" ? value.slice(0, 10) : value] : [];
  });
  const file = files.get(item.id);
  // Of the items below that hold files, how many have one.
  const leaves = below.filter((child) => (tree.get(child.id) ?? []).length === 0);
  const held = leaves.filter((child) => files.has(child.id)).length;
  const status =
    below.length > 0 ? (
      leaves.length > 0 ? (
        <Badge tone={held === leaves.length ? "ok" : held > 0 ? "warn" : "neutral"}>
          {held}/{leaves.length}
        </Badge>
      ) : null
    ) : file ? (
      <Badge tone="ok">{file.qualityName}</Badge>
    ) : monitored && hasCome(item, type) ? (
      <Badge tone="warn">{t("Missing")}</Badge>
    ) : monitored ? (
      <Badge tone="neutral">{t("Not yet")}</Badge>
    ) : null;
  const what = (
    <span className="min-w-0 flex-1">
      <span className="font-medium">{label}</span>
      {name ? <span className="text-ink-muted"> · <bdi>{name}</bdi></span> : null}
      {listed.length > 0 ? <span className="block text-xs text-ink-muted">{listed.join(" · ")}</span> : null}
    </span>
  );
  const tools = (
    <span className="ms-auto flex max-w-full flex-wrap items-center justify-end gap-1">
      {status}
      {below.length === 0 ? <IconButton icon="info" label={t("About {label}{value}", { label, value: name ? `, ${name}` : "" })} onClick={() => onOpen(item)} /> : null}
      <IconButton icon="search" label={t("Search for {label}{value}", { label, value: name ? `, ${name}` : "" })} onClick={() => onSearch(item)} />
    </span>
  );
  const monitor = (
    <label className="flex min-h-11 shrink-0 cursor-pointer items-center gap-2 text-sm text-ink-muted max-sm:min-w-11 max-sm:justify-center">
      <input
        type="checkbox"
        className="size-5 shrink-0 accent-(--color-accent) aria-disabled:opacity-50"
        checked={monitored}
        // Not switched off while a change is made, which would take the keyboard from it:
        // the change is not taken, and the box shows what it showed before.
        aria-disabled={busy || undefined}
        onChange={(event) => {
          if (!busy) onMonitor(item, event.target.checked, below.length > 0);
        }}
        aria-label={t("Monitor {label}{value} in {name}", { label, value: name ? `, ${name},` : "", name: version.name })}
      />
      <span aria-hidden="true" className="max-sm:hidden">
        {t("Monitor")}
      </span>
    </label>
  );
  // A long list starts folded, so that the page is not all of it.
  const [open, setOpen] = useState(below.length <= 30);
  const belowId = useId();
  if (below.length === 0)
    return (
      // On a phone the name has a line to itself: beside the badge and the buttons there is
      // no room left to read it in.
      <li className="flex min-h-11 flex-wrap items-center gap-x-3 px-4 sm:flex-nowrap">
        <span className="flex min-w-0 basis-full max-sm:pt-2 sm:flex-1 sm:basis-0">{what}</span>
        {tools}
        {monitor}
      </li>
    );
  // The checkbox sits beside the button that folds the list, not inside it: a control inside
  // another cannot be reached by everyone.
  return (
    <li>
      <div className="flex items-center gap-3 px-4">
        <button
          type="button"
          className="flex min-h-11 min-w-0 flex-1 cursor-pointer items-center gap-2 text-start"
          aria-expanded={open}
          aria-controls={belowId}
          onClick={() => setOpen(!open)}
        >
          <Icon
            name="more"
            className={`size-4 shrink-0 text-ink-muted transition-transform ${open ? "rotate-90" : ""}`}
          />
          {what}
        </button>
        {tools}
        {monitor}
      </div>
      <ul
        id={belowId}
        hidden={!open}
        className="ms-6 divide-y divide-line border-s border-line"
      >
        {below.map((child) => (
          <ItemRow
            key={child.id}
            item={child}
            tree={tree}
            type={type}
            version={version}
            busy={busy}
            files={files}
            onMonitor={onMonitor}
            onOpen={onOpen}
            onSearch={onSearch}
          />
        ))}
      </ul>
    </li>
  );
}

/** One item on its own: what it is, its file, what happened to it, and the search for it (upstream's episode details). */
function ItemDialog({ item, title, type, file, onClose }: { item: Item; title: TitleDetail; type: MediaTypeDescriptor; file: MediaFile | undefined; onClose: () => void }) {
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  const label = itemLabel(item, type);
  const parent = title.items.find((candidate) => candidate.id === item.parentId);
  const history = useQuery(titleHistoryQuery(title.id));
  const overview = itemText(item, "overview");
  const facts = (kind?.fields ?? []).flatMap((field) => {
    const value = itemText(item, field.key);
    return value && field.inDetail ? [[field.label, field.kind === "date" ? value.slice(0, 10) : value] as const] : [];
  });
  return (
    <Dialog open title={`${parent ? `${itemLabel(parent, type)} · ` : ""}${label}${item.name && item.name !== label ? ` · ${item.name}` : ""}`} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <div className="flex flex-col gap-4">
        {overview ? <p className="leading-relaxed">{overview}</p> : null}
        {facts.length > 0 ? (
          <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
            {facts.map(([name, value]) => (
              <div key={name} className="contents">
                <dt className="text-ink-muted">{name}</dt>
                <dd>{value}</dd>
              </div>
            ))}
          </dl>
        ) : null}
        <section aria-label={t("File")}>
          <h3 className="mb-1 font-semibold">{t("File")}</h3>
          {file ? (
            <p className="text-sm wrap-anywhere">
              {file.relativePath} · <Badge tone="accent">{file.qualityName}</Badge> · {formatBytes(file.size)}
              {file.releaseGroup ? ` · ${file.releaseGroup}` : ""}
            </p>
          ) : (
            <p className="text-sm text-ink-muted">{t("Nothing is on disk for this yet.")}</p>
          )}
        </section>
        <section aria-label={t("History")}>
          <h3 className="mb-1 font-semibold">{t("History")}</h3>
          <QueryView query={history} loading={t("Loading the history")} failure={t("The history could not be loaded.")} compact>
            {(page) => {
              const mine = page.records.filter((record: MediaHistoryRecord) => record.itemIds.includes(item.id));
              return mine.length === 0 ? (
                <p className="text-sm text-ink-muted">{t("Nothing has happened to this yet.")}</p>
              ) : (
                <ul className="divide-y divide-line text-sm">
                  {mine.map((record) => (
                    <li key={record.id} className="py-1">
                      <span className="font-medium">{EVENT_LABEL[record.eventType] ?? record.eventType}</span> · {record.sourceTitle} ·{" "}
                      <span className="text-ink-muted">{formatDateTime(record.date)}</span>
                    </li>
                  ))}
                </ul>
              );
            }}
          </QueryView>
        </section>
        <ReleaseSearch title={title} itemId={item.id} />
      </div>
    </Dialog>
  );
}

function Items({
  title,
  type,
}: {
  title: TitleDetail;
  type: MediaTypeDescriptor;
}) {
  const [versionId, setVersionId] = useState(title.versions[0]?.id);
  const version =
    title.versions.find((candidate) => candidate.id === versionId) ??
    title.versions[0];
  const tree = useMemo(() => {
    const map = new Map<number | null, Item[]>();
    for (const item of title.items) {
      const list = map.get(item.parentId) ?? [];
      list.push(item);
      map.set(item.parentId, list);
    }
    for (const list of map.values()) list.sort(byNumberThenName);
    return map;
  }, [title.items]);
  const monitor = useAction(
    ({
      item,
      monitored,
      withDescendants,
    }: {
      item: Item;
      monitored: boolean;
      withDescendants: boolean;
    }) =>
      apiPut(`/version/${version?.id ?? 0}/monitored`, {
        itemIds: [item.id],
        monitored,
        withDescendants,
      }),
    { refresh: REFRESH, failed: t("Monitoring was not changed.") },
  );

  const files = useQuery(titleFilesQuery(title.id));
  const byItem = useMemo(() => {
    const map = new Map<number, MediaFile>();
    for (const file of files.data ?? []) {
      if (file.versionId !== version?.id) continue;
      for (const id of file.itemIds) map.set(id, file);
    }
    return map;
  }, [files.data, version?.id]);
  const [open, setOpen] = useState<Item | null>(null);
  const search = useAction(
    (item: Item) => apiPost("/release/search/automatic", { titleId: title.id, versionId: version?.id ?? null, itemIds: [item.id] }),
    { refresh: ["queue", "history"], done: (_, item) => t("Searched for {itemLabel}", { itemLabel: itemLabel(item, type) }), failed: t("The search did not run.") },
  );

  const outermost = type.itemKinds[0];
  if (!outermost || !version) return null;
  const roots = tree.get(null) ?? [];

  return (
    <section aria-labelledby="title-items" className="mb-8">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="title-items" className="text-lg font-semibold">
          {outermost.plural}
        </h2>
        {title.versions.length > 1 ? (
          <div className="w-full sm:w-64">
            <SelectField
              label={t("Monitoring shown for")}
              value={String(version.id)}
              onChange={(event) => setVersionId(Number(event.target.value))}
            >
              {title.versions.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>
                  {candidate.name}
                </option>
              ))}
            </SelectField>
          </div>
        ) : null}
      </div>
      {roots.length === 0 ? (
        <p className={`${card} p-4 text-sm text-ink-muted`}>
          {t("No {plural} are known for this yet.", { plural: outermost.plural.toLowerCase() })}
        </p>
      ) : (
        <ul className={`${card} divide-y divide-line`}>
          {roots.map((item) => (
            <ItemRow
              key={item.id}
              item={item}
              tree={tree}
              type={type}
              version={version}
              busy={monitor.isPending}
              files={byItem}
              onMonitor={(target, monitored, withDescendants) =>
                monitor.mutate({ item: target, monitored, withDescendants })
              }
              onOpen={setOpen}
              onSearch={(target) => search.mutate(target)}
            />
          ))}
        </ul>
      )}
      {open ? <ItemDialog item={open} title={title} type={type} file={byItem.get(open.id)} onClose={() => setOpen(null)} /> : null}
    </section>
  );
}

function Detail({
  title,
  type,
}: {
  title: TitleDetail;
  type: MediaTypeDescriptor;
}) {
  const navigate = useNavigate();
  // Those who only manage requests may read what a title is; its files, its history and every
  // change are for those who manage the library.
  const manages = useCan()("MANAGE_SETTINGS");
  const [editingTags, setEditingTags] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const refreshable = type.api !== "";
  const refresh = useAction(() => apiPost<Title>(`/${type.api}/${title.id}/refresh`), {
    refresh: REFRESH,
    done: () => t("{name} was refreshed", { name: title.name }),
    failed: t("{name} was not refreshed.", { name: title.name }),
  });
  const rescan = useAction(() => apiPost<ScanResult[]>(`/title/${title.id}/rescan`), {
    refresh: [...REFRESH, "mediaFile"],
    done: (results) => scanText(results),
    failed: t("The folders were not scanned."),
  });
  // Once for each version that is monitored, or for each when none is: a search that names no
  // version looks for the first one only.
  const searchVersions = async () => {
    const monitored = title.versions.filter((version) => version.monitored);
    let failure: unknown = null;
    for (const version of monitored.length > 0 ? monitored : title.versions) {
      try {
        await apiPost("/release/search/automatic", { titleId: title.id, versionId: version.id });
      } catch (error) {
        // The other versions are still looked for.
        failure ??= error;
      }
    }
    if (failure !== null) throw failure;
  };
  const search = useAction(searchVersions, {
    refresh: ["queue", "history"],
    done: () => t("Searched for {name}", { name: title.name }),
    failed: t("The search did not run."),
  });
  return (
    <>
      <p className="mb-2 text-sm">
        <Link
          to="/$area"
          params={{ area: type.area }}
          search={{ q: "" }}
          className="text-accent underline-offset-4 hover:underline"
        >
          {type.plural}
        </Link>
      </p>
      <TitleHero
        title={title}
        type={type}
        actions={
          manages ? (
            <>
              <Button variant="primary" icon="search" busy={search.isPending} onClick={() => search.mutate(undefined)}>
                {t("Search")}
              </Button>
              {refreshable ? (
                <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
                  {t("Refresh")}
                </Button>
              ) : null}
              <Button icon="folder" busy={rescan.isPending} onClick={() => rescan.mutate(undefined)}>
                {t("Rescan")}
              </Button>
              <Button icon="edit" onClick={() => setRenaming(true)}>
                {t("Rename files")}
              </Button>
              <Button variant="quiet" icon="tag" onClick={() => setEditingTags(true)}>
                {t("Edit tags")}
              </Button>
              <Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>
                {t("Remove")}
              </Button>
            </>
          ) : null
        }
      >
        {title.tags.length > 0 ? (
          <div className="mt-3">
            <TitleTags ids={title.tags} />
          </div>
        ) : null}
      </TitleHero>
      {title.overview ? (
        <p className="mb-6 max-w-3xl leading-relaxed text-ink">{title.overview}</p>
      ) : null}
      <TitleFacts title={title} type={type} area={type.area} />

      {manages ? (
        <>
          <TitleFiles title={title} />
          <TitleSubtitles titleId={title.id} mediaType={title.mediaType} />
          <Versions title={title} type={type} />
          {hasChosenItems(type) ? <MusicAlbums title={title} type={type} /> : <Items title={title} type={type} />}
          <ReleaseSearch title={title} />
          <TitleHistory titleId={title.id} />
          <TitleAlternateTitles title={title} type={type} />
        </>
      ) : null}
      <TitleCast title={title} />

      {editingTags ? (
        <TagsEditor title={title} onClose={() => setEditingTags(false)} />
      ) : null}
      {renaming ? <RenameDialog title={title} onClose={() => setRenaming(false)} /> : null}
      {removing ? (
        <DeleteTitleDialog
          title={title}
          type={type}
          onClose={() => setRemoving(false)}
          onDeleted={() =>
            void navigate({
              to: "/$area",
              params: { area: type.area },
              search: { q: "" },
            })
          }
        />
      ) : null}
    </>
  );
}

/** One title of any media type. */
export function TitleDetailPage() {
  const { area, titleId } = useParams({ from: "/$area/$titleId" });
  const { type, known, types } = useArea(area);
  const id = Number(titleId);
  const valid = Number.isSafeInteger(id) && id > 0;
  const title = useQuery({
    ...titleQuery(id),
    enabled: valid && type !== undefined,
  });
  const missing =
    title.error !== null &&
    "status" in title.error &&
    title.error.status === 404;
  // Nothing of this media type is at this address: no such area, no such number, or a title
  // that lives in another area.
  const nowhere =
    !valid ||
    (known && !type) ||
    (title.data !== undefined &&
      type !== undefined &&
      title.data.mediaType !== type.id);
  usePageTitle(
    nowhere || missing ? t("Not found") : title.data?.name,
    nowhere ? undefined : type?.plural,
  );

  if (nowhere) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  if (missing) {
    return (
      <>
        <PageHeader title={t("Not found")} />
        <EmptyState
          icon="search"
          title={t("This {titleLabel} is not in the library", { titleLabel: type.titleLabel.toLowerCase() })}
          action={
            <Link
              to="/$area"
              params={{ area: type.area }}
              search={{ q: "" }}
              className="text-sm font-medium text-accent underline-offset-4 hover:underline"
            >
              {t("Back to {plural}", { plural: type.plural.toLowerCase() })}
            </Link>
          }
        >
          {t("It may have been removed.")}
        </EmptyState>
      </>
    );
  }
  return (
    <>
      {title.data === undefined ? (
        // Until the title is here its name is not known: the heading says what kind of page
        // this is, for those who find their way by headings.
        <div data-unknown="">
          <PageHeader title={type.titleLabel} />
        </div>
      ) : null}
      <QueryView
        query={title}
        loading={t("Loading the {titleLabel}", { titleLabel: type.titleLabel.toLowerCase() })}
        failure={t("The {titleLabel} could not be loaded.", { titleLabel: type.titleLabel.toLowerCase() })}
      >
        {(detail) => <Detail title={detail} type={type} />}
      </QueryView>
    </>
  );
}
