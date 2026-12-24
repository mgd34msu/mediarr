import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagLabels, TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { IndexerTestResult } from "@/lib/api-types";
import { editableFields, type FieldDraftValue, type ProxyDraft, proxiesQuery, proxyDraftOf, proxyInputOf, type ProxyResource, proxySchemaQuery, type TestOutcome } from "@/lib/indexers";
import { tagListQuery, withQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Banner, EmptyState } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { useToast } from "@/ui/toast";
import { FieldInput, InfoBlocks } from "./fields";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["indexerProxy", "tag"];

/** The kinds of proxy that can be added. */
function KindPicker({ onPick, onClose }: { onPick: (kind: ProxyResource) => void; onClose: () => void }) {
  const kinds = useQuery(proxySchemaQuery());
  return (
    <Dialog open title={t("Add a proxy")} onClose={onClose}>
      <QueryView query={kinds} loading={t("Loading the kinds of proxy")} failure={t("The kinds of proxy could not be loaded.")} compact>
        {(list) => (
          <ul className="flex flex-col gap-1" aria-label={t("Kinds of proxy")}>
            {list.map((kind) => (
              <li key={kind.implementation}>
                <button
                  type="button"
                  onClick={() => onPick(kind)}
                  className="flex min-h-11 w-full items-center rounded-lg px-3 py-2 text-start font-medium hover:bg-canvas focus-visible:outline-2 focus-visible:outline-accent"
                >
                  {kind.name}
                </button>
              </li>
            ))}
          </ul>
        )}
      </QueryView>
    </Dialog>
  );
}

/** Adds a proxy of a kind, or changes one that was added. */
function ProxyForm({ source, added, kindName, onClose }: { source: ProxyResource; added: boolean; kindName: string; onClose: () => void }) {
  const [draft, setDraft] = useState<ProxyDraft>(() => proxyDraftOf(source, added));
  const [tested, setTested] = useState<IndexerTestResult | null>(null);
  const fields = editableFields(source.fields);
  const problems = new Map((tested?.problems ?? []).map((problem) => [problem.field, problem.message]));
  const save = useAction(() => (added ? apiPut<ProxyResource>(`/indexerproxy/${source.id}`, proxyInputOf(source, draft)) : apiPost<ProxyResource>("/indexerproxy", proxyInputOf(source, draft))), {
    refresh: REFRESH,
    done: (saved) => (added ? t("{name} was saved", { name: saved.name }) : t("{name} was added", { name: saved.name })),
    failed: added ? t("The proxy was not saved.") : t("The proxy was not added."),
    onDone: onClose,
  });
  // Of a proxy being edited the id goes along: its stored password is what a masked box stands for.
  const test = useAction(() => apiPost<IndexerTestResult>(withQuery("/indexerproxy/test", { id: added ? source.id : undefined }), proxyInputOf(source, draft)), {
    refresh: [],
    failed: t("The proxy could not be tested."),
    onDone: setTested,
  });
  const set = (name: string, value: FieldDraftValue) => setDraft((current) => ({ ...current, values: { ...current.values, [name]: value } }));
  const formId = "proxy-form";
  const ready = draft.name.trim() !== "";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={added ? t("Edit {name}", { name: source.name }) : t("Add a {kindName} proxy", { kindName })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={() => test.mutate(undefined)} busy={test.isPending} disabled={!ready}>
            {t("Test")}
          </Button>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {added ? t("Save") : t("Add proxy")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        {tested ? (
          <Banner tone={tested.ok ? "ok" : "danger"} title={tested.ok ? t("The test worked") : t("The test failed")}>
            {tested.message}
          </Banner>
        ) : null}
        <InfoBlocks fields={source.fields} />
        <TextField label={t("Name")} value={draft.name} required onChange={(event) => setDraft({ ...draft, name: event.target.value })} autoComplete="off" />
        {fields.map((field) => (
          <FieldInput key={field.name} field={field} value={draft.values[field.name] ?? (field.type === "multiselect" ? [] : "")} error={problems.get(field.name)} onChange={(value) => set(field.name, value)} />
        ))}
        <TagPicker
          value={draft.tags}
          onChange={(tags) => setDraft((current) => ({ ...current, tags }))}
          help={t("Only indexers that carry one of these tags go through the proxy. With no tags it is used by none.")}
        />
      </form>
    </Dialog>
  );
}

export function ProxiesPage() {
  const proxies = useQuery(proxiesQuery());
  const kinds = useQuery(proxySchemaQuery());
  const tags = useQuery(tagListQuery());
  const toast = useToast();
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<{ source: ProxyResource; added: boolean } | null>(null);
  const [removing, setRemoving] = useState<ProxyResource | null>(null);
  const [testing, setTesting] = useState<number | null>(null);
  const [failures, setFailures] = useState<TestOutcome[] | null>(null);
  const kindNames = new Map((kinds.data ?? []).map((kind) => [kind.implementation, kind.name]));
  const names = new Map((proxies.data ?? []).map((proxy) => [proxy.id, proxy.name]));
  const kindOf = (proxy: ProxyResource) => kindNames.get(proxy.implementation) ?? proxy.implementation;

  const remove = useAction((proxy: ProxyResource) => apiDelete(`/indexerproxy/${proxy.id}`), {
    refresh: REFRESH,
    done: (_, proxy) => t("{name} was deleted", { name: proxy.name }),
    failed: t("The proxy was not deleted."),
    onDone: () => setRemoving(null),
  });
  const test = useAction(
    (proxy: ProxyResource) => {
      setTesting(proxy.id);
      return apiPost<IndexerTestResult>(`/indexerproxy/${proxy.id}/test`);
    },
    {
      refresh: [],
      failed: t("The proxy could not be tested."),
      onDone: (result, proxy) => {
        setTesting(null);
        toast.show(result.ok ? "ok" : "danger", `${proxy.name}: ${result.message}`);
      },
    },
  );
  const testAll = useAction(() => apiPost<TestOutcome[]>("/indexerproxy/testall"), {
    refresh: [],
    done: (results) => (results.every((result) => result.ok) ? t("All {length} proxies work", { length: results.length.toLocaleString(locale()) }) : undefined),
    failed: t("The proxies could not be tested."),
    onDone: (results) => {
      const failed = results.filter((result) => !result.ok);
      if (failed.length > 0) {
        toast.show("danger", t("{length} of {length2} proxies failed the test", { length: failed.length.toLocaleString(locale()), length2: results.length.toLocaleString(locale()) }));
        setFailures(failed);
      }
    },
  });

  const columns: Column<ProxyResource>[] = [
    { id: "name", header: t("Proxy"), primary: true, cell: (proxy) => proxy.name },
    { id: "kind", header: t("Kind"), cell: kindOf },
    { id: "tags", header: t("Tags"), cell: (proxy) => <TagLabels ids={proxy.tags} tags={tags.data} /> },
  ];

  return (
    <>
      <p className="mb-4 max-w-2xl text-sm text-ink-muted">
        {t("An indexer goes through a proxy when the two share a tag. FlareSolverr gets past the browser checks some sites put in front of them; HTTP and SOCKS proxies carry an indexer's requests.")}
      </p>
      <div className="mb-4 flex flex-wrap justify-end gap-2">
        {proxies.data && proxies.data.length > 0 ? (
          <Button icon="check" busy={testAll.isPending} onClick={() => testAll.mutate(undefined)}>
            {t("Test all")}
          </Button>
        ) : null}
        <Button variant="primary" icon="plus" onClick={() => setPicking(true)}>
          {t("Add proxy")}
        </Button>
      </div>
      <QueryView query={proxies} loading={t("Loading proxies")} failure={t("The proxies could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="shield" title={t("No proxies yet")} action={<Button onClick={() => setPicking(true)}>{t("Add proxy")}</Button>}>
              {t("Indexers reach their sites directly until a proxy is added and tagged.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("Proxies")}
              columns={columns}
              rows={list}
              rowKey={(proxy) => proxy.id}
              actions={(proxy) => (
                <>
                  <IconButton icon="check" label={t("Test {name}", { name: proxy.name })} busy={test.isPending && testing === proxy.id} onClick={() => test.mutate(proxy)} />
                  <IconButton icon="edit" label={t("Edit {name}", { name: proxy.name })} onClick={() => setEditing({ source: proxy, added: true })} />
                  <IconButton icon="trash" label={t("Delete {name}", { name: proxy.name })} onClick={() => setRemoving(proxy)} />
                </>
              )}
            />
          )
        }
      </QueryView>
      {picking ? (
        <KindPicker
          onClose={() => setPicking(false)}
          onPick={(kind) => {
            setPicking(false);
            setEditing({ source: kind, added: false });
          }}
        />
      ) : null}
      {editing ? (
        <ProxyForm
          source={editing.source}
          added={editing.added}
          kindName={editing.added ? kindOf(editing.source) : editing.source.name}
          onClose={() => setEditing(null)}
        />
      ) : null}
      {failures ? (
        <Dialog
          open
          title={t("Proxies that failed the test")}
          onClose={() => setFailures(null)}
          footer={
            <Button variant="primary" onClick={() => setFailures(null)}>
              {t("Close")}
            </Button>
          }
        >
          <ul className="flex flex-col gap-3">
            {failures.map((outcome) => (
              <li key={outcome.id} className="rounded-lg border border-line p-3">
                <p className="font-medium">{names.get(outcome.id) ?? t("Proxy {id}", { id: outcome.id })}</p>
                <p className="text-sm text-ink-muted wrap-anywhere">{outcome.message}</p>
              </li>
            ))}
          </ul>
        </Dialog>
      ) : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete {value}?", { value: removing?.name ?? t("this proxy") })}
        confirmLabel={t("Delete proxy")}
        destructive
        busy={remove.isPending}
        onConfirm={() => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        {t("Indexers that went through it reach their sites directly again, unless another proxy shares their tags.")}
      </ConfirmDialog>
    </>
  );
}
