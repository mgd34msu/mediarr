import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams } from "@tanstack/react-router";
import { type FormEvent, useId, useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { rootFoldersQuery, tagsQuery, titleQuery } from "@/lib/queries";
import type { ScanResult, Title } from "@/lib/api-types";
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
import { AreaUnknown, useArea } from "./Library";
import { NotFound } from "./NotFound";
import { ReleaseSearch } from "./ReleaseSearch";
import { TitleSubtitles } from "./subtitles/TitleSubtitles";
import { DeleteTitleDialog, RenameDialog, scanText, TitleCast, TitleFacts, TitleFiles, TitleHero, TitleHistory } from "./title/LibraryTitle";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["title"];

/** The tags a title carries, by their labels. Asked for only when the title carries any. */
function TitleTags({ ids }: { ids: number[] }) {
  const tags = useQuery(tagsQuery());
  return (
    <QueryView
      query={tags}
      loading="Loading tags"
      failure="The tags could not be loaded."
      compact
    >
      {(all) => {
        const labels = new Map(all.map((tag) => [tag.id, tag.label]));
        return (
          <span className="flex flex-wrap items-center gap-2">
            {ids.map((id) => (
              <Badge key={id}>{labels.get(id) ?? `Tag ${id}`}</Badge>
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
      failed: "The tags were not saved.",
      onDone: onClose,
    },
  );
  return (
    <Dialog
      open
      title={`Tags of ${title.name}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="primary"
            busy={save.isPending}
            disabled={tags.data === undefined}
            onClick={() => save.mutate([...chosen])}
          >
            Save
          </Button>
        </>
      }
    >
      <QueryView
        query={tags}
        loading="Loading tags"
        failure="The tags could not be loaded."
        compact
      >
        {(all) =>
          all.length === 0 ? (
            <p className="text-sm text-ink-muted">
              There are no tags yet. They are made under{" "}
              <Link
                to="/settings/tags"
                className="text-accent underline-offset-4 hover:underline"
              >
                Settings, Tags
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

function VersionForm({
  title,
  type,
  version,
  onClose,
}: {
  title: TitleDetail;
  type: MediaTypeDescriptor;
  /** The version to rename; a new one is made when there is none. */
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
  const taken = title.versions.some(
    (other) =>
      other.id !== version?.id &&
      other.name.trim().toLowerCase() === name.trim().toLowerCase(),
  );
  const save = useAction(
    () =>
      version
        ? apiPut<Version>(`/version/${version.id}`, { name: name.trim() })
        : apiPost<Version>(`/title/${title.id}/version`, {
            name: name.trim(),
            rootFolderId: Number(folder),
            monitored: true,
          }),
    {
      refresh: REFRESH,
      failed: version
        ? "The version was not renamed."
        : "The version was not added.",
      onDone: onClose,
    },
  );
  const formId = "version-form";
  const ready =
    name.trim() !== "" && !taken && (version !== undefined || folder !== "");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate();
  };
  return (
    <Dialog
      open
      title={
        version ? `Rename ${version.name}` : `Add a version of ${title.name}`
      }
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            variant="primary"
            type="submit"
            form={formId}
            busy={save.isPending}
            disabled={!ready}
          >
            {version ? "Rename" : "Add version"}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField
          label="Name"
          value={name}
          onChange={(event) => setName(event.target.value)}
          error={taken ? "Another version of this has that name." : undefined}
          help={
            version
              ? undefined
              : `Each version is kept as its own files, for example “${type.defaultVersionName}” and one more.`
          }
          autoComplete="off"
          required
        />
        {version ? null : (
          <QueryView
            query={allFolders}
            loading="Loading root folders"
            failure="The root folders could not be loaded."
            compact
          >
            {() =>
              folders.length === 0 ? (
                <p className="text-sm text-ink-muted">
                  A version needs a root folder to live in, and there is none
                  for {type.plural.toLowerCase()} yet. Add one under{" "}
                  <Link
                    to="/settings/root-folders"
                    className="text-accent underline-offset-4 hover:underline"
                  >
                    Settings, Root folders
                  </Link>
                  .
                </p>
              ) : (
                <SelectField
                  label="Root folder"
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
      </form>
    </Dialog>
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
      failed: "Monitoring was not changed.",
    },
  );
  const remove = useAction(
    (version: Version) => apiDelete(`/version/${version.id}`),
    {
      refresh: REFRESH,
      done: (_, version) => `${version.name} was removed`,
      failed: "The version was not removed.",
      onDone: () => setRemoving(null),
    },
  );

  return (
    <section aria-labelledby="title-versions" className="mb-8">
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 id="title-versions" className="text-lg font-semibold">
          Versions
        </h2>
        <Button icon="plus" onClick={() => setEditing("new")}>
          Add version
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
              </div>
              <div className="flex shrink-0">
                <IconButton
                  icon="edit"
                  label={`Rename ${version.name}`}
                  onClick={() => setEditing(version)}
                />
                <IconButton
                  icon="trash"
                  label={`Remove ${version.name}`}
                  disabled={title.versions.length === 1}
                  onClick={() => setRemoving(version)}
                />
              </div>
            </div>
            <div className="mt-2 border-t border-line pt-2">
              <Switch
                label="Monitored"
                help={`New ${type.itemKinds.at(-1)?.plural.toLowerCase() ?? "releases"} are looked for`}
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
        title={`Remove ${removing?.name ?? "this version"}?`}
        confirmLabel="Remove version"
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        Mediarr forgets this version and what it monitors. Files on disk are
        left as they are.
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

function ItemRow({
  item,
  tree,
  type,
  version,
  busy,
  onMonitor,
}: {
  item: Item;
  /** Every item of the title, by the item it belongs to. */
  tree: Map<number | null, Item[]>;
  type: MediaTypeDescriptor;
  version: Version;
  busy: boolean;
  onMonitor: (item: Item, monitored: boolean, withDescendants: boolean) => void;
}) {
  const below = tree.get(item.id) ?? [];
  const kind = type.itemKinds.find((candidate) => candidate.id === item.kind);
  const monitored = item.monitoredIn.includes(version.id);
  const label =
    kind?.numbered && item.number !== null
      ? `${kind.label} ${item.number}`
      : (kind?.label ?? item.kind);
  // A numbered thing called nothing but its number is not named twice.
  const name = item.name && item.name !== label ? item.name : "";
  const what = (
    <span className="min-w-0 flex-1">
      <span className="font-medium">{label}</span>
      {name ? <span className="text-ink-muted"> · {name}</span> : null}
    </span>
  );
  const monitor = (
    <label className="flex min-h-11 shrink-0 cursor-pointer items-center gap-2 text-sm text-ink-muted">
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
        aria-label={`Monitor ${label}${name ? `, ${name},` : ""} in ${version.name}`}
      />
      <span aria-hidden="true">Monitor</span>
    </label>
  );
  // A long list starts folded, so that the page is not all of it.
  const [open, setOpen] = useState(below.length <= 30);
  const belowId = useId();
  if (below.length === 0)
    return (
      <li className="flex min-h-11 items-center gap-3 px-4">
        {what}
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
          className="flex min-h-11 min-w-0 flex-1 cursor-pointer items-center gap-2 text-left"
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
        {monitor}
      </div>
      <ul
        id={belowId}
        hidden={!open}
        className="ml-6 divide-y divide-line border-l border-line"
      >
        {below.map((child) => (
          <ItemRow
            key={child.id}
            item={child}
            tree={tree}
            type={type}
            version={version}
            busy={busy}
            onMonitor={onMonitor}
          />
        ))}
      </ul>
    </li>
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
    { refresh: REFRESH, failed: "Monitoring was not changed." },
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
              label="Monitoring shown for"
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
          No {outermost.plural.toLowerCase()} are known for this yet.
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
              onMonitor={(target, monitored, withDescendants) =>
                monitor.mutate({ item: target, monitored, withDescendants })
              }
            />
          ))}
        </ul>
      )}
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
  const [editingTags, setEditingTags] = useState(false);
  const [removing, setRemoving] = useState(false);
  const [renaming, setRenaming] = useState(false);
  const movie = type.id === "movie";
  const refresh = useAction(() => apiPost<Title>(`/movie/${title.id}/refresh`), {
    refresh: REFRESH,
    done: () => `${title.name} was refreshed`,
    failed: `${title.name} was not refreshed.`,
  });
  const rescan = useAction(() => apiPost<ScanResult[]>(`/title/${title.id}/rescan`), {
    refresh: [...REFRESH, "mediaFile"],
    done: (results) => scanText(results),
    failed: "The folders were not scanned.",
  });
  const search = useAction(() => apiPost("/release/search/automatic", { titleId: title.id }), {
    refresh: ["queue", "history"],
    done: () => `Searched for ${title.name}`,
    failed: "The search did not run.",
  });
  return (
    <>
      <p className="mb-2 text-sm">
        <Link
          to="/$area"
          params={{ area: type.area }}
          search={{ page: 1, q: "" }}
          className="text-accent underline-offset-4 hover:underline"
        >
          {type.plural}
        </Link>
      </p>
      <TitleHero
        title={title}
        type={type}
        actions={
          <>
            <Button variant="primary" icon="search" busy={search.isPending} onClick={() => search.mutate(undefined)}>
              Search
            </Button>
            {movie ? (
              <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
                Refresh
              </Button>
            ) : null}
            <Button icon="folder" busy={rescan.isPending} onClick={() => rescan.mutate(undefined)}>
              Rescan
            </Button>
            <Button icon="edit" onClick={() => setRenaming(true)}>
              Rename files
            </Button>
            <Button variant="quiet" icon="tag" onClick={() => setEditingTags(true)}>
              Edit tags
            </Button>
            <Button variant="danger" icon="trash" onClick={() => setRemoving(true)}>
              Remove
            </Button>
          </>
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

      <TitleFiles title={title} />
      <TitleSubtitles titleId={title.id} mediaType={title.mediaType} />
      <Versions title={title} type={type} />
      <Items title={title} type={type} />
      <ReleaseSearch title={title} />
      <TitleHistory titleId={title.id} />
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
              search: { page: 1, q: "" },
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
    nowhere || missing ? "Not found" : title.data?.name,
    nowhere ? undefined : type?.plural,
  );

  if (nowhere) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  if (missing) {
    return (
      <>
        <PageHeader title="Not found" />
        <EmptyState
          icon="search"
          title={`This ${type.titleLabel.toLowerCase()} is not in the library`}
          action={
            <Link
              to="/$area"
              params={{ area: type.area }}
              search={{ page: 1, q: "" }}
              className="text-sm font-medium text-accent underline-offset-4 hover:underline"
            >
              Back to {type.plural.toLowerCase()}
            </Link>
          }
        >
          It may have been removed.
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
        loading={`Loading the ${type.titleLabel.toLowerCase()}`}
        failure={`The ${type.titleLabel.toLowerCase()} could not be loaded.`}
      >
        {(detail) => <Detail title={detail} type={type} />}
      </QueryView>
    </>
  );
}
