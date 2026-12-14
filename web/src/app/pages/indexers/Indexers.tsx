import { useQuery } from "@tanstack/react-query";
import { useDeferredValue, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import type { TestResult } from "@/lib/api-types";
import { formatDateTime } from "@/lib/format";
import {
  filterSchema,
  type IndexerResource,
  type IndexerSchema,
  indexerSchemaQuery,
  indexersQuery,
  PRIVACY_LABEL,
  PROTOCOL_LABEL,
} from "@/lib/indexers";
import { useAction } from "@/lib/useAction";
import { useToast } from "@/ui/toast";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, Loading } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { IndexerForm } from "./IndexerForm";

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
    <Dialog open title="Add an indexer" onClose={onClose}>
      <div className="flex flex-col gap-3">
        <TextField label="Search" type="search" value={text} onChange={(event) => setText(event.target.value)} autoComplete="off" autoCapitalize="none" placeholder="Name, description or language" />
        <div className="grid grid-cols-2 gap-3">
          <SelectField label="Protocol" value={protocol} onChange={(event) => setProtocol(event.target.value as typeof protocol)}>
            <option value="">Any</option>
            <option value="torrent">Torrent</option>
            <option value="usenet">Usenet</option>
          </SelectField>
          <SelectField label="Privacy" value={privacy} onChange={(event) => setPrivacy(event.target.value as typeof privacy)}>
            <option value="">Any</option>
            <option value="public">Public</option>
            <option value="semiPrivate">Semi-private</option>
            <option value="private">Private</option>
          </SelectField>
        </div>
        {schema.isPending ? (
          <Loading label="Loading what can be added" compact />
        ) : schema.isError ? (
          <p role="alert" className="text-sm text-danger">
            What can be added could not be loaded: {schema.error.message}
          </p>
        ) : (
          <>
            <p className="text-sm text-ink-muted" aria-live="polite">
              {list.length.toLocaleString()} {list.length === 1 ? "indexer" : "indexers"}
              {list.length > SHOWN ? `; the first ${SHOWN} are shown` : ""}
            </p>
            <ul className="flex flex-col gap-1" aria-label="Indexers that can be added">
              {list.slice(0, SHOWN).map((item) => (
                <li key={`${item.implementation}:${item.definition ?? item.name}`}>
                  <button
                    type="button"
                    onClick={() => onPick(item)}
                    className="flex min-h-11 w-full flex-col items-start gap-1 rounded-lg px-3 py-2 text-left hover:bg-canvas focus-visible:outline-2 focus-visible:outline-accent"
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

function StatusBadge({ indexer }: { indexer: IndexerResource }) {
  if (!indexer.enable) return <Badge>Disabled</Badge>;
  if (indexer.definitionMissing) return <Badge tone="danger">Definition missing</Badge>;
  const until = indexer.status?.disabledTill;
  if (until && new Date(until) > new Date()) return <Badge tone="warn">Failing until {formatDateTime(until)}</Badge>;
  return <Badge tone="ok">Enabled</Badge>;
}

export function IndexersPage() {
  const indexers = useQuery(indexersQuery());
  const toast = useToast();
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<IndexerSchema | IndexerResource | null>(null);
  const [removing, setRemoving] = useState<IndexerResource | null>(null);
  const [testing, setTesting] = useState<number | null>(null);

  const remove = useAction((indexer: IndexerResource) => apiDelete(`/indexer/${indexer.id}`), {
    refresh: REFRESH,
    done: (_, indexer) => `${indexer.name} was deleted`,
    failed: "The indexer was not deleted.",
    onDone: () => setRemoving(null),
  });
  const test = useAction(
    (indexer: IndexerResource) => {
      setTesting(indexer.id);
      return apiPost<TestResult>(`/indexer/${indexer.id}/test`);
    },
    {
      refresh: ["indexerStatus", "indexer"],
      failed: "The indexer could not be tested.",
      onDone: (result, indexer) => {
        setTesting(null);
        toast.show(result.ok ? "ok" : "danger", `${indexer.name}: ${result.message}`);
      },
    },
  );
  const testAll = useAction(() => apiPost<{ id: number; ok: boolean }[]>("/indexer/testall"), {
    refresh: ["indexerStatus", "indexer"],
    done: (results) => {
      const failed = results.filter((result) => !result.ok).length;
      return failed === 0 ? `All ${results.length.toLocaleString()} enabled indexers work` : `${failed.toLocaleString()} of ${results.length.toLocaleString()} indexers failed the test`;
    },
    failed: "The indexers could not be tested.",
  });

  const columns: Column<IndexerResource>[] = [
    { id: "name", header: "Indexer", primary: true, cell: (indexer) => indexer.name },
    { id: "status", header: "Status", cell: (indexer) => <StatusBadge indexer={indexer} /> },
    { id: "protocol", header: "Protocol", cell: (indexer) => PROTOCOL_LABEL[indexer.protocol] ?? indexer.protocol },
    { id: "privacy", header: "Privacy", cell: (indexer) => PRIVACY_LABEL[indexer.privacy] ?? indexer.privacy, wideOnly: true },
    { id: "priority", header: "Priority", align: "end", cell: (indexer) => indexer.priority },
    { id: "added", header: "Added", cell: (indexer) => formatDateTime(indexer.added), wideOnly: true },
  ];

  return (
    <>
      <div className="mb-4 flex flex-wrap justify-end gap-2">
        {indexers.data && indexers.data.length > 0 ? (
          <Button icon="check" busy={testAll.isPending} onClick={() => testAll.mutate(undefined)}>
            Test all
          </Button>
        ) : null}
        <Button variant="primary" icon="plus" onClick={() => setPicking(true)}>
          Add indexer
        </Button>
      </div>
      <QueryView query={indexers} loading="Loading indexers" failure="The indexers could not be loaded.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="indexer" title="No indexers yet" action={<Button onClick={() => setPicking(true)}>Add indexer</Button>}>
              Indexers are the sites releases are searched on: torrent trackers, and Usenet indexers through Newznab.
            </EmptyState>
          ) : (
            <DataList
              label="Indexers"
              columns={columns}
              rows={list}
              rowKey={(indexer) => indexer.id}
              actions={(indexer) => (
                <>
                  <IconButton icon="check" label={`Test ${indexer.name}`} busy={test.isPending && testing === indexer.id} onClick={() => test.mutate(indexer)} />
                  <IconButton icon="edit" label={`Edit ${indexer.name}`} onClick={() => setEditing(indexer)} />
                  <IconButton icon="trash" label={`Delete ${indexer.name}`} onClick={() => setRemoving(indexer)} />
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
      <ConfirmDialog
        open={removing !== null}
        title={`Delete ${removing?.name ?? "this indexer"}?`}
        confirmLabel="Delete indexer"
        destructive
        busy={remove.isPending}
        onConfirm={() => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        Its history goes with it.
      </ConfirmDialog>
    </>
  );
}
