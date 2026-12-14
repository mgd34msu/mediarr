import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { useMe } from "@/lib/auth";
import { formatRelative } from "@/lib/format";
import { statusQuery } from "@/lib/queries";
import { mediaServersQuery, plexDevicesQuery, SERVER_KIND_LABEL } from "@/lib/requests";
import type { Command, MediaServerInput, MediaServerKind, MediaServerTest, MediaServerView } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";

/** The input with every field given, as the form holds it. */
type ServerForm = { [K in keyof MediaServerInput]-?: Exclude<MediaServerInput[K], undefined> };

const DEFAULT_PORT: Record<MediaServerKind, number> = { plex: 32400, jellyfin: 8096, emby: 8096 };

function inputOf(server: MediaServerView | null, kind: MediaServerKind): ServerForm {
  if (server) {
    return {
      name: server.name,
      kind: server.kind,
      host: server.host,
      port: server.port,
      useSsl: server.useSsl,
      urlBase: server.urlBase,
      token: null,
      externalUrl: server.externalUrl,
      enabled: server.enabled,
      syncWatchStatus: server.syncWatchStatus,
      scanOnImport: server.scanOnImport,
    };
  }
  return {
    name: SERVER_KIND_LABEL[kind],
    kind,
    host: "",
    port: DEFAULT_PORT[kind],
    useSsl: false,
    urlBase: "",
    token: "",
    externalUrl: null,
    enabled: true,
    syncWatchStatus: true,
    scanOnImport: true,
  };
}

/** The Plex servers of the signed-in Plex account, to fill the address in from. */
function PlexDevices({ onPick }: { onPick: (host: string, port: number, ssl: boolean, name: string) => void }) {
  const me = useMe();
  const plexAccount = me.user.userType === "plex" || me.user.plexUsername !== null;
  const devices = useQuery(plexDevicesQuery(plexAccount));
  if (!plexAccount) return null;
  if (devices.isLoading) return <p className="text-sm text-ink-muted">Asking plex.tv for your servers…</p>;
  if (devices.error) return <p className="text-sm text-ink-muted">Your Plex servers could not be listed: {devices.error.message}</p>;
  const connections = (devices.data ?? []).flatMap((device) => device.connections.filter((connection) => !connection.relay).map((connection) => ({ device, connection })));
  if (connections.length === 0) return null;
  return (
    <SelectField
      label="One of your Plex servers"
      help="Fills in the address below; the token of your Plex sign-in is used."
      value=""
      onChange={(event) => {
        const found = connections[Number(event.target.value)];
        if (found) onPick(found.connection.address, found.connection.port, found.connection.protocol === "https", found.device.name);
      }}
    >
      <option value="">Choose…</option>
      {connections.map(({ device, connection }, index) => (
        <option key={`${device.clientIdentifier}:${connection.uri}`} value={index}>
          {device.name} · {connection.local ? "local" : "remote"} · {connection.uri}
        </option>
      ))}
    </SelectField>
  );
}

function ServerDialog({ server, onClose }: { server: MediaServerView | null; onClose: () => void }) {
  const [input, setInput] = useState<ServerForm>(() => inputOf(server, "plex"));
  const [usePlexAccount, setUsePlexAccount] = useState(false);
  const [tested, setTested] = useState<MediaServerTest | null>(null);
  const set = (change: Partial<ServerForm>) => {
    setInput({ ...input, ...change });
    setTested(null);
  };
  const query = usePlexAccount ? "?usePlexAccount=true" : "";
  const test = useAction(() => apiPost<MediaServerTest>(`/mediaserver/test${query}${server ? `${query ? "&" : "?"}id=${server.id}` : ""}`, input), {
    refresh: [],
    failed: "The server could not be tried.",
    onDone: setTested,
  });
  const save = useAction(
    () => (server ? apiPut<MediaServerView>(`/mediaserver/${server.id}${query}`, input) : apiPost<MediaServerView>(`/mediaserver${query}`, input)),
    {
      refresh: ["mediaServer"],
      done: (saved) => `${saved.name} was saved`,
      failed: "The media server was not saved.",
      onDone: onClose,
    },
  );
  const tokenNeeded = !server && !usePlexAccount && (input.token ?? "") === "";
  return (
    <Dialog
      open
      title={server ? `Change ${server.name}` : "Add a media server"}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button icon="check" busy={test.isPending} disabled={input.host.trim() === "" || tokenNeeded} onClick={() => test.mutate(undefined)}>
            Try
          </Button>
          <Button variant="primary" busy={save.isPending} disabled={input.host.trim() === "" || input.name.trim() === "" || tokenNeeded} onClick={() => save.mutate(undefined)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {!server ? (
          <div role="radiogroup" aria-label="Kind" className="grid grid-cols-3 gap-2">
            {(["plex", "jellyfin", "emby"] as const).map((kind) => (
              <button
                key={kind}
                type="button"
                role="radio"
                aria-checked={input.kind === kind}
                onClick={() => {
                  setInput(inputOf(null, kind));
                  setUsePlexAccount(false);
                  setTested(null);
                }}
                className={`min-h-11 rounded-lg border text-sm font-medium ${input.kind === kind ? "border-accent bg-accent/10" : "border-line"}`}
              >
                {SERVER_KIND_LABEL[kind]}
              </button>
            ))}
          </div>
        ) : null}
        {input.kind === "plex" ? (
          <PlexDevices
            onPick={(host, port, useSsl, name) => {
              setUsePlexAccount(true);
              set({ host, port, useSsl, name });
            }}
          />
        ) : null}
        <TextField label="Name" value={input.name} onChange={(event) => set({ name: event.target.value })} />
        <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
          <TextField label="Host" placeholder="192.168.1.10" value={input.host} onChange={(event) => set({ host: event.target.value.trim() })} />
          <TextField label="Port" inputMode="numeric" value={String(input.port)} onChange={(event) => set({ port: Number(event.target.value) || 0 })} />
        </div>
        <Switch label="Use HTTPS" checked={input.useSsl} onChange={(useSsl) => set({ useSsl })} />
        <TextField label="URL base" help="When the server is behind a reverse proxy under a path, as /jellyfin." value={input.urlBase} onChange={(event) => set({ urlBase: event.target.value.trim() })} />
        {input.kind === "plex" ? (
          <Switch label="Use the token of my Plex sign-in" checked={usePlexAccount} onChange={setUsePlexAccount} />
        ) : null}
        {!usePlexAccount ? (
          <TextField
            label={input.kind === "plex" ? "Plex token" : "API key"}
            type="password"
            autoComplete="off"
            help={server?.hasToken ? "Left empty, the saved one is kept." : input.kind === "plex" ? "The X-Plex-Token of an account that owns the server." : "Made in the server's dashboard under API keys."}
            value={input.token ?? ""}
            onChange={(event) => set({ token: event.target.value === "" ? (server ? null : "") : event.target.value })}
          />
        ) : null}
        <TextField
          label="Address for people"
          help="Where links to play a title lead, when it differs from the address above, as https://app.plex.tv."
          value={input.externalUrl ?? ""}
          onChange={(event) => set({ externalUrl: event.target.value.trim() || null })}
        />
        <Switch label="Enabled" checked={input.enabled} onChange={(enabled) => set({ enabled })} />
        <Switch label="Read what was watched" help="Play counts and watched episodes, from the server's own accounts." checked={input.syncWatchStatus} onChange={(syncWatchStatus) => set({ syncWatchStatus })} />
        <Switch label="Scan after imports" help="Tells the server to scan a library when Mediarr imports into one of its folders." checked={input.scanOnImport} onChange={(scanOnImport) => set({ scanOnImport })} />
        {tested ? (
          <Banner tone={tested.ok ? "ok" : "danger"} title={tested.message}>
            {tested.identity ? (
              <p>
                {tested.identity.serverName ?? ""} {tested.identity.version ? `· version ${tested.identity.version}` : ""}
              </p>
            ) : null}
            {tested.libraries.length > 0 ? <p>Libraries: {tested.libraries.map((library) => library.name).join(", ")}</p> : null}
          </Banner>
        ) : null}
      </div>
    </Dialog>
  );
}

function ServerCard({ server, safeMode }: { server: MediaServerView; safeMode: boolean }) {
  const [editing, setEditing] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const refresh = useAction(() => apiPost<MediaServerView>(`/mediaserver/${server.id}/library/refresh`), {
    refresh: ["mediaServer"],
    done: () => `The libraries of ${server.name} were read again`,
    failed: "The libraries were not read.",
  });
  const sync = useAction((recent: boolean) => apiPost<Command>(`/mediaserver/${server.id}/sync${recent ? "?recent=true" : ""}`), {
    refresh: ["command"],
    done: () => `A sync of ${server.name} was started`,
    failed: "The sync was not started.",
  });
  const test = useAction(() => apiPost<MediaServerTest>(`/mediaserver/${server.id}/test`), {
    refresh: ["mediaServer"],
    done: (result) => (result.ok ? `${server.name}: ${result.message}` : undefined),
    failed: `${server.name} could not be reached.`,
  });
  const toggle = useAction((change: { libraryId: number; enabled: boolean }) => apiPut<MediaServerView>(`/mediaserver/${server.id}/library/${change.libraryId}`, { enabled: change.enabled }), {
    refresh: ["mediaServer"],
    failed: "The library was not changed.",
  });
  const scan = useAction((libraryId: number) => apiPost(`/mediaserver/${server.id}/library/${libraryId}/scan`), {
    refresh: [],
    done: () => "The server was asked to scan",
    failed: "The scan was not started.",
  });
  const remove = useAction(() => apiDelete(`/mediaserver/${server.id}`), {
    refresh: ["mediaServer"],
    done: () => `${server.name} was removed`,
    failed: `${server.name} was not removed.`,
    onDone: () => setDeleting(false),
  });
  return (
    <article className="rounded-xl border border-line bg-surface p-4" data-testid="media-server">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="flex items-center gap-2 text-lg font-semibold">
            <Icon name="server" />
            {server.name}
          </h2>
          <p className="text-sm text-ink-muted">
            {SERVER_KIND_LABEL[server.kind]} · {server.useSsl ? "https" : "http"}://{server.host}:{server.port}
            {server.urlBase}
            {server.version ? ` · version ${server.version}` : ""}
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            {server.enabled ? <Badge tone="ok">Enabled</Badge> : <Badge>Disabled</Badge>}
            {server.scanOnImport ? <Badge>Scans after imports</Badge> : null}
            {server.syncWatchStatus ? <Badge>Reads watch status</Badge> : null}
            <span className="text-xs text-ink-muted">{server.lastSyncAt ? `Synced ${formatRelative(server.lastSyncAt)}` : "Not synced yet"}</span>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button icon="check" busy={test.isPending} onClick={() => test.mutate(undefined)}>
            Try
          </Button>
          <Button icon="refresh" busy={sync.isPending} onClick={() => sync.mutate(false)}>
            Sync
          </Button>
          <Button busy={sync.isPending} onClick={() => sync.mutate(true)}>
            Sync recent
          </Button>
          <Button icon="edit" onClick={() => setEditing(true)}>
            Change
          </Button>
          <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
            Remove
          </Button>
        </div>
      </div>
      {server.lastError ? (
        <div className="mt-3">
          <Banner tone="danger" title="The last contact failed.">
            {server.lastError}
          </Banner>
        </div>
      ) : null}
      <div className="mt-4">
        <div className="mb-2 flex items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">Libraries</h3>
          <Button variant="quiet" icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
            Read again
          </Button>
        </div>
        {server.libraries.length === 0 ? (
          <p className="text-sm text-ink-muted">None known yet.</p>
        ) : (
          <ul className="divide-y divide-line rounded-lg border border-line">
            {server.libraries.map((library) => (
              <li key={library.id} className="flex flex-wrap items-center gap-3 px-3 py-2">
                <label className="flex min-h-11 min-w-0 flex-1 items-center gap-3 text-sm">
                  <input
                    type="checkbox"
                    className="size-5 accent-(--color-accent)"
                    checked={library.enabled}
                    disabled={library.kind === "other"}
                    onChange={(event) => toggle.mutate({ libraryId: library.id, enabled: event.target.checked })}
                  />
                  <span className="min-w-0 font-medium">
                    {library.name}
                    <span className="block truncate text-xs font-normal text-ink-muted">
                      {library.kind} · {library.itemCount} items{library.locations.length > 0 ? ` · ${library.locations.join(", ")}` : ""}
                    </span>
                  </span>
                </label>
                <Button variant="quiet" disabled={safeMode} title={safeMode ? "Safe mode is on" : undefined} onClick={() => scan.mutate(library.id)}>
                  Scan
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {editing ? <ServerDialog server={server} onClose={() => setEditing(false)} /> : null}
      <ConfirmDialog
        open={deleting}
        title={`Remove ${server.name}?`}
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        What was synced from it is forgotten. Nothing on the server itself changes.
      </ConfirmDialog>
    </article>
  );
}

/** Settings › Media servers: Plex, Jellyfin and Emby, which libraries are synced, scanning. */
export function MediaServersPage() {
  usePageTitle("Media servers", "Settings");
  const servers = useQuery(mediaServersQuery());
  const status = useQuery(statusQuery());
  const [adding, setAdding] = useState(false);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="max-w-2xl text-sm text-ink-muted">
          What the media servers have is how requests become available. Each server is synced every day, and what was added recently every few minutes.
        </p>
        <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
          Add
        </Button>
      </div>
      <QueryView query={servers} loading="Loading media servers" failure="The media servers could not be loaded.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="server" title="No media servers">
              Add Plex, Jellyfin or Emby.
            </EmptyState>
          ) : (
            <div className="flex flex-col gap-4">
              {list.map((server) => (
                <ServerCard key={server.id} server={server} safeMode={status.data?.safeMode ?? false} />
              ))}
            </div>
          )
        }
      </QueryView>
      {adding ? <ServerDialog server={null} onClose={() => setAdding(false)} /> : null}
    </div>
  );
}
