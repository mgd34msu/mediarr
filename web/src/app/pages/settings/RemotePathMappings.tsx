import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { downloadClientsQuery, remotePathMappingsQuery } from "@/lib/queries";
import type { RemotePathMapping, RemotePathMappingInput } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { EmptyState } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const REFRESH = ["remotePathMapping", "health"];

function MappingForm({ mapping, hosts, onClose }: { mapping: RemotePathMapping | null; hosts: string[]; onClose: () => void }) {
  const [host, setHost] = useState(mapping?.host ?? hosts[0] ?? "");
  const [remotePath, setRemotePath] = useState(mapping?.remotePath ?? "");
  const [localPath, setLocalPath] = useState(mapping?.localPath ?? "");
  const input: RemotePathMappingInput = { host: host.trim(), remotePath: remotePath.trim(), localPath: localPath.trim() };
  const save = useAction(() => (mapping ? apiPut<RemotePathMapping>(`/remotepathmapping/${mapping.id}`, input) : apiPost<RemotePathMapping>("/remotepathmapping", input)), {
    refresh: REFRESH,
    done: (saved) => t("{remotePath} on {host} now maps to {localPath}", { remotePath: saved.remotePath, host: saved.host, localPath: saved.localPath }),
    failed: t("The mapping was not saved."),
    onDone: onClose,
  });
  const ready = input.host !== "" && input.remotePath !== "" && input.localPath !== "";
  const formId = "remote-path-mapping-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  const listId = "remote-path-mapping-hosts";
  return (
    <Dialog
      open
      title={mapping ? t("Edit remote path mapping") : t("Add a remote path mapping")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField
          label={t("Host")}
          help={t("The host exactly as it is given in the download client's settings.")}
          value={host}
          list={listId}
          onChange={(event) => setHost(event.target.value)}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          required
        />
        <datalist id={listId}>
          {hosts.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>
        <TextField
          label={t("Remote path")}
          help={t("The folder as the download client names it, for example /downloads/complete.")}
          value={remotePath}
          onChange={(event) => setRemotePath(event.target.value)}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          required
        />
        <TextField
          label={t("Local path")}
          help={t("The same folder as the machine Mediarr runs on reaches it. It must exist.")}
          value={localPath}
          onChange={(event) => setLocalPath(event.target.value)}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          required
        />
      </form>
    </Dialog>
  );
}

export function RemotePathMappingsPage() {
  const mappings = useQuery(remotePathMappingsQuery());
  const clients = useQuery(downloadClientsQuery());
  const [editing, setEditing] = useState<RemotePathMapping | "new" | null>(null);
  const [removing, setRemoving] = useState<RemotePathMapping | null>(null);
  const remove = useAction((mapping: RemotePathMapping) => apiDelete(`/remotepathmapping/${mapping.id}`), {
    refresh: REFRESH,
    done: (_, mapping) => t("The mapping of {remotePath} was removed", { remotePath: mapping.remotePath }),
    failed: t("The mapping was not removed."),
    onDone: () => setRemoving(null),
  });
  const hosts = [
    ...new Set(
      (clients.data ?? [])
        .map((client) => (client.settings as Record<string, unknown>).host)
        .filter((host): host is string => typeof host === "string" && host.trim() !== ""),
    ),
  ];

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        {t("When a download client runs on another machine, or in a container, it names its folders differently from how this machine reaches them. A mapping says which folder here is which folder there.")}
      </p>
      <QueryView query={mappings} loading={t("Loading remote path mappings")} failure={t("The remote path mappings could not be loaded.")}>
        {(list) => (
          <section aria-labelledby="mappings-heading" className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <h2 id="mappings-heading" className="text-lg font-semibold">
                {t("Remote path mappings")}
              </h2>
              <Button icon="plus" onClick={() => setEditing("new")}>
                {t("Add mapping")}
              </Button>
            </div>
            {list.length === 0 ? (
              <EmptyState icon="folder" title={t("No mapping")}>
                {t("None is needed when the download clients run on this machine and see the same folders.")}
              </EmptyState>
            ) : (
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {list.map((mapping) => (
                  <li key={mapping.id} className="flex items-start justify-between gap-3 px-4 py-3" data-testid="remote-path-mapping">
                    <dl className="grid min-w-0 flex-1 grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
                      <dt className="text-ink-muted">{t("Host")}</dt>
                      <dd className="wrap-anywhere">{mapping.host}</dd>
                      <dt className="text-ink-muted">{t("Remote")}</dt>
                      <dd className="wrap-anywhere">{mapping.remotePath}</dd>
                      <dt className="text-ink-muted">{t("Local")}</dt>
                      <dd className="wrap-anywhere">{mapping.localPath}</dd>
                    </dl>
                    <div className="flex shrink-0 gap-1">
                      <IconButton icon="edit" label={t("Edit the mapping of {remotePath}", { remotePath: mapping.remotePath })} onClick={() => setEditing(mapping)} />
                      <IconButton icon="trash" label={t("Remove the mapping of {remotePath}", { remotePath: mapping.remotePath })} onClick={() => setRemoving(mapping)} />
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
      </QueryView>
      {editing !== null ? <MappingForm mapping={editing === "new" ? null : editing} hosts={hosts} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this mapping?")}
        confirmLabel={t("Remove mapping")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Downloads in {remotePath} on {host} can then only be imported if that path also exists here.", { remotePath: removing?.remotePath, host: removing?.host })}
      </ConfirmDialog>
    </>
  );
}
