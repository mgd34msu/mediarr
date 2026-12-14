import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useDeferredValue, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagLabels, TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { IndexerTestResult } from "@/lib/api-types";
import { formatDateTime, formatRelative } from "@/lib/format";
import {
  type AppProfile,
  appProfilesQuery,
  type BulkChange,
  filterSchema,
  type IndexerResource,
  type IndexerSchema,
  indexerSchemaQuery,
  indexersQuery,
  PRIVACY_LABEL,
  PROTOCOL_LABEL,
  type TagChange,
  type TestOutcome,
} from "@/lib/indexers";
import { tagListQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { useToast } from "@/ui/toast";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, Loading } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { IndexerForm } from "./IndexerForm";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["indexer", "indexerStatus"];
/** The schema list is long; this many are shown before the search has to narrow it. */
const SHOWN = 100;

function SchemaPicker({ onPick, onClose }: { onPick: (schema: IndexerSchema) => void; onClose: () => void }) {
  const schema = useQuery(indexerSchemaQuery());
  const [text, setText] = useState("");
  const [protocol, setProtocol] = useState<"" | "torrent" | "usenet">("");
  const [privacy, setPrivacy] = useState<"" | "public" | "semiPrivate" | "private">("");
  const needle = useDeferredValue(text);
  const list = filterSchema(schema.data ?? [], needle, protocol, privacy);
  return (
    <Dialog open title={t("Add an indexer")} onClose={onClose}>
      <div className="flex flex-col gap-3">
        <TextField label={t("Search")} type="search" value={text} onChange={(event) => setText(event.target.value)} autoComplete="off" autoCapitalize="none" placeholder={t("Name, description or language")} />
        <div className="grid grid-cols-2 gap-3">
          <SelectField label={t("Protocol")} value={protocol} onChange={(event) => setProtocol(event.target.value as typeof protocol)}>
            <option value="">{t("Any")}</option>
            <option value="torrent">{t("Torrent")}</option>
            <option value="usenet">{t("Usenet")}</option>
          </SelectField>
          <SelectField label={t("Privacy")} value={privacy} onChange={(event) => setPrivacy(event.target.value as typeof privacy)}>
            <option value="">{t("Any")}</option>
            <option value="public">{t("Public")}</option>
            <option value="semiPrivate">{t("Semi-private")}</option>
            <option value="private">{t("Private")}</option>
          </SelectField>
        </div>
        {schema.isPending ? (
          <Loading label={t("Loading what can be added")} compact />
        ) : schema.isError ? (
          <p role="alert" className="text-sm text-danger">
            {t("What can be added could not be loaded: {message}", { message: schema.error.message })}
          </p>
        ) : (
          <>
            <p className="text-sm text-ink-muted" aria-live="polite">
              {list.length.toLocaleString(locale())} {list.length === 1 ? t("indexer") : t("indexers")}
              {list.length > SHOWN ? t("; the first {sHOWN} are shown", { sHOWN: SHOWN }) : ""}
            </p>
            <ul className="flex flex-col gap-1" aria-label={t("Indexers that can be added")}>
              {list.slice(0, SHOWN).map((item) => (
                <li key={`${item.implementation}:${item.definition ?? item.name}`}>
                  <button
                    type="button"
                    onClick={() => onPick(item)}
                    className="flex min-h-11 w-full flex-col items-start gap-1 rounded-lg px-3 py-2 text-start hover:bg-canvas focus-visible:outline-2 focus-visible:outline-accent"
                  >
                    <span className="flex w-full flex-wrap items-center gap-2">
                      <span className="font-medium">{item.name}</span>
                      <Badge tone="accent">{PROTOCOL_LABEL[item.protocol] ?? item.protocol}</Badge>
                      <Badge>{PRIVACY_LABEL[item.privacy] ?? item.privacy}</Badge>
                      {item.language ? <Badge>{item.language}</Badge> : null}
                    </span>
                    {item.description ? <span className="line-clamp-2 text-sm text-ink-muted">{item.description}</span> : null}
                  </button>
                </li>
              ))}
            </ul>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** Whether the indexer is in use, outdated or backing off after failures, and why. */
function StatusCell({ indexer }: { indexer: IndexerResource }) {
  const status = indexer.status ?? null;
  const until = status?.disabledTill ?? null;
  const backingOff = until !== null && new Date(until) > new Date();
  const failing = status !== null && status.escalationLevel > 0;
  return (
    <div className="flex flex-col items-start gap-1 max-md:items-end">
      <span className="flex flex-wrap gap-1 max-md:justify-end">
        {indexer.enable ? <Badge tone={backingOff || indexer.definitionMissing ? "warn" : "ok"}>{t("Enabled")}</Badge> : <Badge>{t("Disabled")}</Badge>}
        {indexer.definitionMissing ? <Badge tone="danger">{t("Outdated")}</Badge> : null}
        {backingOff ? <Badge tone="warn">{t("Backing off")}</Badge> : failing ? <Badge tone="warn">{t("Failed recently")}</Badge> : null}
      </span>
      {indexer.definitionMissing ? <span className="text-xs text-ink-muted">{t("Its definition is no longer available; it is not used until added again.")}</span> : null}
      {backingOff && until ? (
        <span className="text-xs text-ink-muted">
          {t("Not used until {dateTime} ({relative}), after", { dateTime: formatDateTime(until), relative: formatRelative(until) })}{" "}{status?.escalationLevel ?? 0} {status?.escalationLevel === 1 ? t("failure") : t("failures")}{" "}{t("in a row.")}
        </span>
      ) : failing && status?.mostRecentFailure ? (
        <span className="text-xs text-ink-muted">{t("Last failed {relative}.", { relative: formatRelative(status.mostRecentFailure) })}</span>
      ) : null}
      {status?.message && (backingOff || failing) ? <span className="line-clamp-2 text-xs text-ink-muted wrap-anywhere">{status.message}</span> : null}
    </div>
  );
}

type TagMode = "" | TagChange;

/** Changes the priority, app profile or tags of the chosen indexers at once. */
function BulkEdit({ ids, profiles, onClose, onDone }: { ids: number[]; profiles: AppProfile[]; onClose: () => void; onDone: () => void }) {
  const [priority, setPriority] = useState("");
  const [profile, setProfile] = useState("");
  const [mode, setMode] = useState<TagMode>("");
  const [tags, setTags] = useState<number[]>([]);
  const priorityText = priority.trim();
  const priorityNumber = Number(priorityText);
  const priorityError = priorityText !== "" && (!Number.isInteger(priorityNumber) || priorityNumber < 1 || priorityNumber > 50) ? t("A whole number from 1 to 50.") : undefined;
  const change: BulkChange = { ids };
  if (priorityText !== "" && !priorityError) change.priority = priorityNumber;
  if (profile !== "") change.appProfileId = Number(profile);
  if (mode !== "") {
    change.tags = tags;
    change.applyTags = mode;
  }
  const changes = Object.keys(change).length > 1;
  const save = useAction(() => apiPut<IndexerResource[]>("/indexer/bulk", change), {
    refresh: ["indexer", "tag"],
    done: (saved) => t("{length} {value} changed", { length: saved.length.toLocaleString(locale()), value: saved.length === 1 ? "indexer was" : "indexers were" }),
    failed: t("The indexers were not changed."),
    onDone,
  });
  const formId = "indexer-bulk-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (changes && !priorityError) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("Change {length} {value}", { length: ids.length.toLocaleString(locale()), value: ids.length === 1 ? "indexer" : "indexers" })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!changes || priorityError !== undefined}>
            {t("Apply")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <p className="text-sm text-ink-muted">{t("What is left unchanged here stays as each indexer has it.")}</p>
        <TextField
          label={t("Priority")}
          type="number"
          inputMode="numeric"
          min={1}
          max={50}
          placeholder={t("Unchanged")}
          error={priorityError}
          value={priority}
          onChange={(event) => setPriority(event.target.value)}
        />
        <SelectField label={t("App profile")} value={profile} onChange={(event) => setProfile(event.target.value)}>
          <option value="">{t("Unchanged")}</option>
          {profiles.map((item) => (
            <option key={item.id} value={item.id}>
              {item.name}
            </option>
          ))}
        </SelectField>
        <SelectField label={t("Tags")} value={mode} onChange={(event) => setMode(event.target.value as TagMode)}>
          <option value="">{t("Unchanged")}</option>
          <option value="add">{t("Add these tags")}</option>
          <option value="remove">{t("Remove these tags")}</option>
          <option value="replace">{t("Replace the tags with these")}</option>
        </SelectField>
        {mode !== "" ? <TagPicker label={mode === "add" ? t("Tags to add") : mode === "remove" ? t("Tags to remove") : t("The tags the indexers will carry")} value={tags} onChange={setTags} /> : null}
      </form>
    </Dialog>
  );
}

/** The indexers that failed a test of all of them, with what each said. */
function TestFailures({ outcomes, names, onClose }: { outcomes: TestOutcome[]; names: Map<number, string>; onClose: () => void }) {
  return (
    <Dialog
      open
      title={t("Indexers that failed the test")}
      onClose={onClose}
      footer={
        <Button variant="primary" onClick={onClose}>
          {t("Close")}
        </Button>
      }
    >
      <ul className="flex flex-col gap-3">
        {outcomes.map((outcome) => (
          <li key={outcome.id} className="rounded-lg border border-line p-3">
            <p className="font-medium">{names.get(outcome.id) ?? t("Indexer {id}", { id: outcome.id })}</p>
            <p className="text-sm text-ink-muted wrap-anywhere">{outcome.message}</p>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

export function IndexersPage() {
  const indexers = useQuery(indexersQuery());
  const profiles = useQuery(appProfilesQuery());
  const tags = useQuery(tagListQuery());
  const toast = useToast();
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<IndexerSchema | IndexerResource | null>(null);
  const [removing, setRemoving] = useState<IndexerResource | null>(null);
  const [testing, setTesting] = useState<number | null>(null);
  const [selected, setSelected] = useState<ReadonlySet<string | number>>(new Set());
  const [bulkEditing, setBulkEditing] = useState(false);
  const [bulkRemoving, setBulkRemoving] = useState(false);
  const [failures, setFailures] = useState<TestOutcome[] | null>(null);

  const list = indexers.data ?? [];
  // Only indexers still there count as chosen: one deleted elsewhere drops out by itself.
  const chosen = list.filter((indexer) => selected.has(indexer.id)).map((indexer) => indexer.id);
  const names = new Map(list.map((indexer) => [indexer.id, indexer.name]));
  const profileNames = new Map((profiles.data ?? []).map((profile) => [profile.id, profile.name]));

  const remove = useAction((indexer: IndexerResource) => apiDelete(`/indexer/${indexer.id}`), {
    refresh: REFRESH,
    done: (_, indexer) => t("{name} was deleted", { name: indexer.name }),
    failed: t("The indexer was not deleted."),
    onDone: () => setRemoving(null),
  });
  const test = useAction(
    (indexer: IndexerResource) => {
      setTesting(indexer.id);
      return apiPost<IndexerTestResult>(`/indexer/${indexer.id}/test`);
    },
    {
      refresh: ["indexerStatus", "indexer"],
      failed: t("The indexer could not be tested."),
      onDone: (result, indexer) => {
        setTesting(null);
        toast.show(result.ok ? "ok" : "danger", `${indexer.name}: ${result.message}`);
      },
    },
  );
  const testAll = useAction(() => apiPost<TestOutcome[]>("/indexer/testall"), {
    refresh: ["indexerStatus", "indexer"],
    done: (results) => {
      const failed = results.filter((result) => !result.ok).length;
      return failed === 0 ? t("All {count} enabled indexers work", { count: results.length.toLocaleString(locale()) }) : undefined;
    },
    failed: t("The indexers could not be tested."),
    onDone: (results) => {
      const failed = results.filter((result) => !result.ok);
      if (failed.length > 0) {
        toast.show("danger", t("{length} of {length2} indexers failed the test", { length: failed.length.toLocaleString(locale()), length2: results.length.toLocaleString(locale()) }));
        setFailures(failed);
      }
    },
  });
  const setEnabled = useAction((enable: boolean) => apiPut<IndexerResource[]>("/indexer/bulk", { ids: chosen, enable } satisfies BulkChange), {
    refresh: REFRESH,
    done: (saved, enable) => `${saved.length.toLocaleString(locale())} ${saved.length === 1 ? "indexer was" : "indexers were"} ${enable ? "enabled" : "disabled"}`,
    failed: t("The indexers were not changed."),
  });
  const removeAll = useAction((ids: number[]) => apiDelete("/indexer/bulk", { ids }), {
    refresh: [...REFRESH, "tag"],
    done: (_, ids) => t("{length} {value} deleted", { length: ids.length.toLocaleString(locale()), value: ids.length === 1 ? "indexer was" : "indexers were" }),
    failed: t("The indexers were not deleted."),
    onDone: () => {
      setBulkRemoving(false);
      setSelected(new Set());
    },
  });

  const columns: Column<IndexerResource>[] = [
    { id: "name", header: t("Indexer"), primary: true, cell: (indexer) => indexer.name },
    { id: "status", header: t("Status"), cell: (indexer) => <StatusCell indexer={indexer} /> },
    { id: "protocol", header: t("Protocol"), cell: (indexer) => PROTOCOL_LABEL[indexer.protocol] ?? indexer.protocol },
    { id: "privacy", header: t("Privacy"), cell: (indexer) => PRIVACY_LABEL[indexer.privacy] ?? indexer.privacy, wideOnly: true },
    { id: "priority", header: t("Priority"), align: "end", cell: (indexer) => indexer.priority },
    { id: "profile", header: t("App profile"), cell: (indexer) => profileNames.get(indexer.appProfileId) ?? `Profile ${indexer.appProfileId}`, wideOnly: true },
    { id: "tags", header: t("Tags"), cell: (indexer) => <TagLabels ids={indexer.tags} tags={tags.data} />, wideOnly: true },
    { id: "added", header: t("Added"), cell: (indexer) => formatDateTime(indexer.added), wideOnly: true },
  ];

  return (
    <>
      <div className="mb-4 flex flex-wrap justify-end gap-2">
        {list.length > 0 ? (
          <Button icon="check" busy={testAll.isPending} onClick={() => testAll.mutate(undefined)}>
            {t("Test all")}
          </Button>
        ) : null}
        <Button variant="primary" icon="plus" onClick={() => setPicking(true)}>
          {t("Add indexer")}
        </Button>
      </div>
      {chosen.length > 0 ? (
        <div role="toolbar" aria-label={t("Act on the chosen indexers")} className="sticky top-0 z-10 mb-4 flex flex-wrap items-center gap-2 rounded-xl border border-line bg-surface-raised p-3 shadow-lg">
          <p className="me-auto text-sm font-medium" aria-live="polite">
            {chosen.length.toLocaleString(locale())} {chosen.length === 1 ? t("indexer") : t("indexers")}{" "}{t("chosen")}
          </p>
          <Button busy={setEnabled.isPending && setEnabled.variables === true} onClick={() => setEnabled.mutate(true)}>
            {t("Enable")}
          </Button>
          <Button busy={setEnabled.isPending && setEnabled.variables === false} onClick={() => setEnabled.mutate(false)}>
            {t("Disable")}
          </Button>
          <Button icon="edit" onClick={() => setBulkEditing(true)}>
            {t("Change")}
          </Button>
          <Button variant="danger" icon="trash" onClick={() => setBulkRemoving(true)}>
            {t("Delete")}
          </Button>
          <Button variant="quiet" onClick={() => setSelected(new Set())}>
            {t("Clear")}
          </Button>
        </div>
      ) : null}
      <QueryView query={indexers} loading={t("Loading indexers")} failure={t("The indexers could not be loaded.")}>
        {(rows) =>
          rows.length === 0 ? (
            <EmptyState icon="indexer" title={t("No indexers yet")} action={<Button onClick={() => setPicking(true)}>{t("Add indexer")}</Button>}>
              {t("Indexers are the sites releases are searched on: torrent trackers, and Usenet indexers through Newznab.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("Indexers")}
              columns={columns}
              rows={rows}
              rowKey={(indexer) => indexer.id}
              selection={{ selected, onChange: setSelected, label: (indexer) => t("Select {name}", { name: indexer.name }) }}
              actions={(indexer) => (
                <>
                  <IconButton icon="check" label={t("Test {name}", { name: indexer.name })} busy={test.isPending && testing === indexer.id} onClick={() => test.mutate(indexer)} />
                  <IconButton icon="edit" label={t("Edit {name}", { name: indexer.name })} onClick={() => setEditing(indexer)} />
                  <IconButton icon="trash" label={t("Delete {name}", { name: indexer.name })} onClick={() => setRemoving(indexer)} />
                </>
              )}
            />
          )
        }
      </QueryView>
      {picking ? (
        <SchemaPicker
          onClose={() => setPicking(false)}
          onPick={(schema) => {
            setPicking(false);
            setEditing(schema);
          }}
        />
      ) : null}
      {editing ? <IndexerForm source={editing} onClose={() => setEditing(null)} /> : null}
      {bulkEditing ? <BulkEdit ids={chosen} profiles={profiles.data ?? []} onClose={() => setBulkEditing(false)} onDone={() => setBulkEditing(false)} /> : null}
      {failures ? <TestFailures outcomes={failures} names={names} onClose={() => setFailures(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete {value}?", { value: removing?.name ?? "this indexer" })}
        confirmLabel={t("Delete indexer")}
        destructive
        busy={remove.isPending}
        onConfirm={() => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        {t("Its history goes with it.")}
      </ConfirmDialog>
      <ConfirmDialog
        open={bulkRemoving}
        title={t("Delete {length} {value}?", { length: chosen.length.toLocaleString(locale()), value: chosen.length === 1 ? "indexer" : "indexers" })}
        confirmLabel={t("Delete indexers")}
        destructive
        busy={removeAll.isPending}
        onConfirm={() => removeAll.mutate(chosen)}
        onClose={() => setBulkRemoving(false)}
      >
        {t("{map}. Their history goes with them.", { map: chosen.map((id) => names.get(id) ?? `Indexer ${id}`).join(", ") })}
      </ConfirmDialog>
    </>
  );
}
