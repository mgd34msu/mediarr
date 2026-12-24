import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { useMe } from "@/lib/auth";
import { formatDateTime, formatRelative } from "@/lib/format";
import { settingsQuery, statusQuery } from "@/lib/queries";
import { mediaServersQuery, plexDevicesQuery, SERVER_KIND_LABEL } from "@/lib/requests";
import type { Command, MediaServerInput, MediaServerKind, MediaServerTest, MediaServerView, PlexConnection, TokenEncryptionResult, TokenEncryptionSettings } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { t } from "@/lib/i18n";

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

/**
 * Where one of Plex's connections is reached. The host comes from its URI: over HTTPS the
 * certificate is for the name in it, not for the IP address Plex gives beside it.
 */
function addressOf(connection: PlexConnection): { host: string; port: number; useSsl: boolean } {
  const useSsl = connection.protocol === "https";
  try {
    const url = new URL(connection.uri);
    return { host: url.hostname, port: Number(url.port) || (url.protocol === "https:" ? 443 : 80), useSsl };
  } catch {
    return { host: connection.address, port: connection.port, useSsl };
  }
}

/** The Plex servers of the signed-in Plex account, to fill the address in from. */
function PlexDevices({ onPick }: { onPick: (host: string, port: number, ssl: boolean, name: string) => void }) {
  const me = useMe();
  const plexAccount = me.user.userType === "plex" || me.user.plexUsername !== null;
  const devices = useQuery(plexDevicesQuery(plexAccount));
  if (!plexAccount) return null;
  if (devices.isLoading) return <p className="text-sm text-ink-muted">{t("Asking plex.tv for your servers…")}</p>;
  if (devices.error) return <p className="text-sm text-ink-muted">{t("Your Plex servers could not be listed: {message}", { message: devices.error.message })}</p>;
  // A server only shared with the account does not take its token, and could not be managed.
  const connections = (devices.data ?? []).filter((device) => device.owned).flatMap((device) => device.connections.filter((connection) => !connection.relay).map((connection) => ({ device, connection })));
  if (connections.length === 0) return null;
  return (
    <SelectField
      label={t("One of your Plex servers")}
      help={t("Fills in the address below; the token of your Plex sign-in is used.")}
      value=""
      onChange={(event) => {
        const found = connections[Number(event.target.value)];
        if (!found) return;
        const { host, port, useSsl } = addressOf(found.connection);
        onPick(host, port, useSsl, found.device.name);
      }}
    >
      <option value="">{t("Choose…")}</option>
      {connections.map(({ device, connection }, index) => (
        <option key={`${device.clientIdentifier}:${connection.uri}`} value={index}>
          {device.name} · {connection.local ? t("local") : t("remote")} · {connection.uri}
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
    failed: t("The server could not be tried."),
    onDone: setTested,
  });
  const save = useAction(
    () => (server ? apiPut<MediaServerView>(`/mediaserver/${server.id}${query}`, input) : apiPost<MediaServerView>(`/mediaserver${query}`, input)),
    {
      refresh: ["mediaServer"],
      done: (saved) => t("{name} was saved", { name: saved.name }),
      failed: t("The media server was not saved."),
      onDone: onClose,
    },
  );
  const tokenNeeded = !server && !usePlexAccount && (input.token ?? "") === "";
  return (
    <Dialog
      open
      title={server ? t("Change {name}", { name: server.name }) : t("Add a media server")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button icon="check" busy={test.isPending} disabled={input.host.trim() === "" || tokenNeeded} onClick={() => test.mutate(undefined)}>
            {t("Try")}
          </Button>
          <Button variant="primary" busy={save.isPending} disabled={input.host.trim() === "" || input.name.trim() === "" || tokenNeeded} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        {!server ? (
          <div role="radiogroup" aria-label={t("Kind")} className="grid grid-cols-3 gap-2">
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
        <TextField label={t("Name")} value={input.name} onChange={(event) => set({ name: event.target.value })} />
        <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
          <TextField label={t("Host")} placeholder="192.168.1.10" value={input.host} onChange={(event) => set({ host: event.target.value.trim() })} />
          <TextField label={t("Port")} inputMode="numeric" value={String(input.port)} onChange={(event) => set({ port: Number(event.target.value) || 0 })} />
        </div>
        <Switch label={t("Use HTTPS")} checked={input.useSsl} onChange={(useSsl) => set({ useSsl })} />
        <TextField label={t("URL base")} help={t("When the server is behind a reverse proxy under a path, as /jellyfin.")} value={input.urlBase} onChange={(event) => set({ urlBase: event.target.value.trim() })} />
        {input.kind === "plex" ? (
          <Switch label={t("Use the token of my Plex sign-in")} checked={usePlexAccount} onChange={setUsePlexAccount} />
        ) : null}
        {!usePlexAccount ? (
          <TextField
            label={input.kind === "plex" ? t("Plex token") : t("API key")}
            type="password"
            autoComplete="off"
            help={server?.hasToken ? t("Left empty, the saved one is kept.") : input.kind === "plex" ? t("The X-Plex-Token of an account that owns the server.") : t("Made in the server's dashboard under API keys.")}
            value={input.token ?? ""}
            onChange={(event) => set({ token: event.target.value === "" ? (server ? null : "") : event.target.value })}
          />
        ) : null}
        <TextField
          label={t("Address for people")}
          help={t("Where links to play a title lead, when it differs from the address above, as https://app.plex.tv.")}
          value={input.externalUrl ?? ""}
          onChange={(event) => set({ externalUrl: event.target.value.trim() || null })}
        />
        <Switch label={t("Enabled")} checked={input.enabled} onChange={(enabled) => set({ enabled })} />
        <Switch label={t("Read what was watched")} help={t("Play counts and watched episodes, from the server's own accounts.")} checked={input.syncWatchStatus} onChange={(syncWatchStatus) => set({ syncWatchStatus })} />
        <Switch label={t("Scan after imports")} help={t("Tells the server to scan a folder when Mediarr imports into it, and its libraries of that kind as a whole when it sees the folder under another path.")} checked={input.scanOnImport} onChange={(scanOnImport) => set({ scanOnImport })} />
        {tested ? (
          <Banner tone={tested.ok ? "ok" : "danger"} title={tested.message}>
            {tested.identity ? (
              <p>
                {tested.identity.serverName ?? ""} {tested.identity.version ? t("· version {version}", { version: tested.identity.version }) : ""}
              </p>
            ) : null}
            {tested.libraries.length > 0 ? <p>{t("Libraries: {map}", { map: tested.libraries.map((library) => library.name).join(", ") })}</p> : null}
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
    done: () => t("The libraries of {name} were read again", { name: server.name }),
    failed: t("The libraries were not read."),
  });
  const sync = useAction((recent: boolean) => apiPost<Command>(`/mediaserver/${server.id}/sync${recent ? "?recent=true" : ""}`), {
    refresh: ["command"],
    done: () => t("A sync of {name} was started", { name: server.name }),
    failed: t("The sync was not started."),
  });
  const test = useAction(() => apiPost<MediaServerTest>(`/mediaserver/${server.id}/test`), {
    refresh: ["mediaServer"],
    done: (result) => (result.ok ? `${server.name}: ${result.message}` : undefined),
    failed: t("{name} could not be reached.", { name: server.name }),
  });
  const toggle = useAction((change: { libraryId: number; enabled: boolean }) => apiPut<MediaServerView>(`/mediaserver/${server.id}/library/${change.libraryId}`, { enabled: change.enabled }), {
    refresh: ["mediaServer"],
    failed: t("The library was not changed."),
  });
  const scan = useAction((libraryId: number) => apiPost(`/mediaserver/${server.id}/library/${libraryId}/scan`), {
    refresh: [],
    done: () => t("The server was asked to scan"),
    failed: t("The scan was not started."),
  });
  const remove = useAction(() => apiDelete(`/mediaserver/${server.id}`), {
    refresh: ["mediaServer"],
    done: () => t("{name} was removed", { name: server.name }),
    failed: t("{name} was not removed.", { name: server.name }),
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
            {SERVER_KIND_LABEL[server.kind]} · {server.useSsl ? t("https") : t("http")}://{server.host}:{server.port}
            {server.urlBase}
            {server.version ? " " + t("· version {version}", { version: server.version }) : ""}
          </p>
          <div className="mt-2 flex flex-wrap gap-2">
            {server.enabled ? <Badge tone="ok">{t("Enabled")}</Badge> : <Badge>{t("Disabled")}</Badge>}
            {server.scanOnImport ? <Badge>{t("Scans after imports")}</Badge> : null}
            {server.syncWatchStatus ? <Badge>{t("Reads watch status")}</Badge> : null}
            <span className="text-xs text-ink-muted">{server.lastSyncAt ? t("Synced {relative}", { relative: formatRelative(server.lastSyncAt) }) : t("Not synced yet")}</span>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button icon="check" busy={test.isPending} onClick={() => test.mutate(undefined)}>
            {t("Try")}
          </Button>
          <Button icon="refresh" busy={sync.isPending} onClick={() => sync.mutate(false)}>
            {t("Sync")}
          </Button>
          <Button busy={sync.isPending} onClick={() => sync.mutate(true)}>
            {t("Sync recent")}
          </Button>
          <Button
            icon="edit"
            onClick={() => {
              // What an earlier try said may not hold for what is saved now.
              test.reset();
              setEditing(true);
            }}
          >
            {t("Change")}
          </Button>
          <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
            {t("Remove")}
          </Button>
        </div>
      </div>
      {server.lastError ? (
        <div className="mt-3">
          <Banner tone="danger" title={t("The last contact failed.")}>
            {server.lastError}
          </Banner>
        </div>
      ) : null}
      {test.data && !test.data.ok && !test.isPending ? (
        <div className="mt-3">
          <Banner tone="danger" title={t("The try failed.")}>
            {test.data.message}
          </Banner>
        </div>
      ) : null}
      <div className="mt-4">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <h3 className="text-sm font-semibold">{t("Libraries")}</h3>
          <Button variant="quiet" icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(undefined)}>
            {t("Read again")}
          </Button>
        </div>
        {server.libraries.length === 0 ? (
          <p className="text-sm text-ink-muted">{t("None known yet.")}</p>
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
                      {t("{kind} · {itemCount} items", { kind: library.kind, itemCount: library.itemCount })}{library.locations.length > 0 ? ` · ${library.locations.join(", ")}` : ""}
                    </span>
                  </span>
                </label>
                <Button variant="quiet" disabled={safeMode} title={safeMode ? t("Safe mode is on") : undefined} onClick={() => scan.mutate(library.id)}>
                  {t("Scan")}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {editing ? <ServerDialog server={server} onClose={() => setEditing(false)} /> : null}
      <ConfirmDialog
        open={deleting}
        title={t("Remove {name}?", { name: server.name })}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        {t("What was synced from it is forgotten. Nothing on the server itself changes.")}
      </ConfirmDialog>
    </article>
  );
}

const TOKEN_SECTION = "tokenEncryption";

/** The encryption of stored tokens: the record of runs, its switch at start-up, and a run on demand. */
function TokenEncryption() {
  const record = useQuery(settingsQuery<TokenEncryptionSettings>(TOKEN_SECTION));
  const toggle = useAction((disable: boolean) => apiPut<TokenEncryptionSettings>(`/settings/${TOKEN_SECTION}`, { ...record.data, disableAutoMigration: disable }), {
    refresh: [`settings/${TOKEN_SECTION}`],
    done: () => t("Token encryption settings were saved"),
    failed: t("Token encryption settings were not saved."),
  });
  const encrypt = useAction(() => apiPost<TokenEncryptionResult>("/mediaserver/encrypt-tokens"), {
    refresh: [`settings/${TOKEN_SECTION}`],
    done: (result) => {
      const count = result.mediaServers + result.users;
      return count === 0 ? t("Every stored token was encrypted already") : t("{count} stored tokens were encrypted", { count });
    },
    failed: t("The stored tokens were not encrypted."),
  });
  return (
    <section className="flex flex-col gap-3 rounded-xl border border-line bg-surface p-4" aria-labelledby="token-encryption">
      <h2 id="token-encryption" className="text-base font-semibold">
        {t("Token encryption")}
      </h2>
      <p className="max-w-2xl text-sm text-ink-muted">
        {t("The tokens of media servers and the Plex tokens of users are stored encrypted, with a key kept in the data directory. Backups never hold the key: restored elsewhere, tokens are entered again.")}
      </p>
      <QueryView query={record} loading={t("Loading token encryption")} failure={t("Token encryption could not be loaded.")}>
        {(stored) => (
          <div className="flex flex-col gap-3">
            <Switch
              label={t("Encrypt older tokens at start-up")}
              help={t("Tokens stored before encryption are encrypted once, when Mediarr starts. Turned off, they are encrypted only with the button below, or when saved again.")}
              checked={!stored.disableAutoMigration}
              disabled={toggle.isPending}
              onChange={(value) => toggle.mutate(!value)}
            />
            <p className="text-sm">
              {!stored.migrationAttempted
                ? t("Older tokens have not been encrypted yet.")
                : stored.migrationSuccessful
                  ? t("Older tokens were encrypted {when}.", { when: stored.migrationTimestamp ? formatDateTime(stored.migrationTimestamp) : t("at an unknown time") })
                  : t("Encrypting older tokens failed {when}; see the logs.", { when: stored.migrationTimestamp ? formatDateTime(stored.migrationTimestamp) : t("at an unknown time") })}
            </p>
            <div>
              <Button icon="key" busy={encrypt.isPending} onClick={() => encrypt.mutate(undefined)}>
                {t("Encrypt stored tokens")}
              </Button>
            </div>
          </div>
        )}
      </QueryView>
    </section>
  );
}

/** Settings › Media servers: Plex, Jellyfin and Emby, which libraries are synced, scanning. */
export function MediaServersPage() {
  usePageTitle(t("Media servers"), t("Settings"));
  const servers = useQuery(mediaServersQuery());
  const status = useQuery(statusQuery());
  const [adding, setAdding] = useState(false);
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="max-w-2xl text-sm text-ink-muted">
          {t("What the media servers have is how requests become available. Each server is synced every day, and what was added recently every few minutes.")}
        </p>
        <Button variant="primary" icon="plus" onClick={() => setAdding(true)}>
          {t("Add")}
        </Button>
      </div>
      <QueryView query={servers} loading={t("Loading media servers")} failure={t("The media servers could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="server" title={t("No media servers")}>
              {t("Add Plex, Jellyfin or Emby.")}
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
      <TokenEncryption />
      {adding ? <ServerDialog server={null} onClose={() => setAdding(false)} /> : null}
    </div>
  );
}
