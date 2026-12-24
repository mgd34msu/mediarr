import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut, apiUpload } from "@/lib/api";
import type {
  Announcement,
  Command,
  UpdateLog,
  UpdateSettings,
  UpdateStarted,
  UpdateStatus,
  VersionInfo,
} from "@/lib/api-types";
import { formatBytes, formatDateTime } from "@/lib/format";
import { t } from "@/lib/i18n";
import { commandsQuery, settingsQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { Switch, TextField } from "@/ui/form";

const card = "rounded-xl border border-line bg-surface p-4";
const STATUS = ["system", "update"];

/** What changed since the version this installation was updated from, until dismissed. */
function Announcements() {
  const list = useQuery({
    queryKey: ["system", "announcements"],
    queryFn: ({ signal }) =>
      apiGet<Announcement[]>("/system/announcements", signal),
  });
  const dismiss = useAction(
    (hash: string) => apiPost<null>("/system/announcements", { hash }),
    {
      refresh: ["system"],
      failed: t("The announcement was not dismissed."),
    },
  );
  const shown = (list.data ?? []).filter((one) => !one.dismissed);
  if (shown.length === 0) return null;
  return (
    <section
      aria-labelledby="updates-announcements"
      className="flex flex-col gap-3"
    >
      <h2 id="updates-announcements" className="text-lg font-semibold">
        {t("Announcements")}
      </h2>
      {shown.map((one) => (
        <article
          key={one.hash}
          className="rounded-xl border border-accent/40 bg-surface p-4"
        >
          <div className="flex flex-wrap items-start justify-between gap-2">
            <h3 className="text-base font-semibold">
              {one.text}
              {one.date ? (
                <span className="ms-2 text-sm font-normal text-ink-muted">
                  {one.date}
                </span>
              ) : null}
            </h3>
            <Button
              busy={dismiss.isPending && dismiss.variables === one.hash}
              onClick={() => dismiss.mutate(one.hash)}
            >
              {t("Dismiss")}
            </Button>
          </div>
          {one.details.length > 0 ? (
            <ul className="mt-2 list-disc ps-6 text-sm">
              {one.details.map((line) => (
                <li key={line}>{line}</li>
              ))}
            </ul>
          ) : null}
        </article>
      ))}
    </section>
  );
}

/** Where updates come from and which programs build them. */
function SourceForm({ saved }: { saved: UpdateSettings }) {
  const [edited, setEdited] = useState<UpdateSettings | null>(null);
  const settings = edited ?? saved;
  const set = (change: Partial<UpdateSettings>) =>
    setEdited({ ...settings, ...change });
  const save = useAction(
    (next: UpdateSettings) => apiPut<UpdateSettings>("/settings/updates", next),
    {
      refresh: ["settings/updates", "system"],
      done: () => t("The update source was saved"),
      failed: t("The update source was not saved."),
      onDone: () => setEdited(null),
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate({
      repository: settings.repository.trim(),
      branch: settings.branch.trim(),
      sourceFolder: settings.sourceFolder.trim(),
      git: settings.git.trim(),
      cargo: settings.cargo.trim(),
      bun: settings.bun.trim(),
    });
  };
  const field = (key: keyof UpdateSettings) => ({
    autoComplete: "off",
    spellCheck: false,
    value: settings[key],
    onChange: (event: React.ChangeEvent<HTMLInputElement>) =>
      set({ [key]: event.target.value }),
  });
  return (
    <form
      onSubmit={submit}
      noValidate
      className={`${card} flex flex-col gap-3`}
    >
      <h3 className="text-base font-semibold">{t("Source")}</h3>
      <div className="grid gap-3 md:grid-cols-[2fr_1fr]">
        <TextField
          label={t("Git repository")}
          help={t(
            "An https://, ssh:// or git@host:path address. It is cloned into the data directory and fetched at every update.",
          )}
          placeholder="https://github.com/mgd34msu/mediarr.git"
          {...field("repository")}
        />
        <TextField
          label={t("Branch")}
          help={t("The repository's default branch when empty.")}
          {...field("branch")}
        />
      </div>
      <TextField
        label={t("Source folder")}
        help={t(
          "A folder on this machine with the source. A git checkout with an upstream branch is pulled first.",
        )}
        placeholder="/home/me/mediarr"
        {...field("sourceFolder")}
      />
      <div className="grid gap-3 md:grid-cols-3">
        <TextField
          label={t("git program")}
          help={t("Looked for on this machine when empty.")}
          {...field("git")}
        />
        <TextField
          label={t("cargo program")}
          help={t("Looked for on this machine when empty.")}
          {...field("cargo")}
        />
        <TextField
          label={t("bun program")}
          help={t("Looked for on this machine when empty.")}
          {...field("bun")}
        />
      </div>
      <div className="flex flex-wrap justify-end gap-2">
        {edited ? (
          <Button onClick={() => setEdited(null)}>{t("Discard")}</Button>
        ) : null}
        <Button
          variant="primary"
          type="submit"
          busy={save.isPending}
          disabled={!edited}
        >
          {t("Save")}
        </Button>
      </div>
    </form>
  );
}

/** The ways to get an update: the repository, the folder, or an archive. */
function Prepare({
  settings,
  preparing,
  queued,
}: {
  settings: UpdateSettings;
  preparing: boolean;
  queued: boolean;
}) {
  const picker = useRef<HTMLInputElement>(null);
  const [path, setPath] = useState("");
  const [sha256, setSha256] = useState("");
  const options = {
    refresh: [...STATUS, "command"],
    done: () => t("The update is being prepared"),
    failed: t("The update could not be prepared."),
  };
  const prepare = useAction(
    (body: { source: string; path?: string; sha256?: string | undefined }) =>
      apiPost<Command>("/system/update/prepare", body),
    options,
  );
  const upload = useAction((file: File) => {
    const query = new URLSearchParams({ name: file.name });
    if (sha256.trim()) query.set("sha256", sha256.trim());
    return apiUpload<Command>(`/system/update/archive?${query}`, file);
  }, options);
  const busy = preparing || queued || prepare.isPending || upload.isPending;
  return (
    <section className={`${card} flex flex-col gap-3`}>
      <h3 className="text-base font-semibold">{t("Get an update")}</h3>
      {queued && !preparing ? (
        <p className="text-sm" role="status">
          {t("The preparation starts once the tasks before it have finished.")}
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button
          variant="primary"
          disabled={busy || !settings.repository.trim()}
          onClick={() => prepare.mutate({ source: "repository" })}
        >
          {t("Fetch and build from the repository")}
        </Button>
        <Button
          disabled={busy || !settings.sourceFolder.trim()}
          onClick={() => prepare.mutate({ source: "folder" })}
        >
          {t("Build from the source folder")}
        </Button>
      </div>
      <p className="text-sm text-ink-muted">
        {t(
          "An archive (zip, tar, tar.gz, tar.xz or tar.zst) can hold a built mediarr program, which is used as it is, or the source, which is built.",
        )}
      </p>
      <TextField
        label={t("SHA-256 the archive must have")}
        help={t("Optional. The archive is refused when it differs.")}
        autoComplete="off"
        spellCheck={false}
        value={sha256}
        onChange={(event) => setSha256(event.target.value)}
      />
      <div className="flex flex-wrap items-end gap-2">
        <input
          ref={picker}
          type="file"
          accept=".zip,.tar,.gz,.tgz,.xz,.txz,.zst,.tzst"
          className="sr-only"
          tabIndex={-1}
          aria-label={t("Update archive to upload")}
          onChange={(event) => {
            const file = event.target.files?.[0];
            if (file) upload.mutate(file);
            event.target.value = "";
          }}
        />
        <Button
          icon="folder"
          busy={upload.isPending}
          disabled={busy}
          onClick={() => picker.current?.click()}
        >
          {t("Upload an archive")}
        </Button>
        <div className="min-w-0 flex-1 basis-64">
          <TextField
            label={t("Or an archive on the server")}
            placeholder="/srv/mediarr-0.2.0.tar.gz"
            autoComplete="off"
            spellCheck={false}
            value={path}
            onChange={(event) => setPath(event.target.value)}
          />
        </div>
        <Button
          disabled={busy || !path.trim()}
          onClick={() =>
            prepare.mutate({
              source: "archive",
              path: path.trim(),
              sha256: sha256.trim() || undefined,
            })
          }
        >
          {t("Use this archive")}
        </Button>
      </div>
    </section>
  );
}

/**
 * What the preparation prints, as it prints it. It is read again and again while `following`,
 * and once more for every new `run`.
 */
function BuildLog({
  preparing,
  following,
  run,
}: {
  preparing: boolean;
  following: boolean;
  run: string;
}) {
  const [lines, setLines] = useState<string[]>([]);
  const state = useRef({ run: -1, next: 0 });
  const end = useRef<HTMLPreElement>(null);
  const queryClient = useQueryClient();
  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const after = state.current.next;
        const log = await apiGet<UpdateLog>(
          `/system/update/log?after=${after}`,
        );
        if (stopped) return;
        if (log.run !== state.current.run) {
          // Another preparation: its log starts over.
          const fresh = await apiGet<UpdateLog>("/system/update/log?after=0");
          if (stopped) return;
          state.current = { run: fresh.run, next: fresh.next };
          setLines(fresh.lines);
        } else if (log.lines.length > 0) {
          state.current.next = log.next;
          setLines((old) => [...old, ...log.lines].slice(-5000));
        }
        if (!log.preparing && preparing) {
          void queryClient.invalidateQueries({ queryKey: STATUS });
        }
      } catch {
        // The next poll tries again.
      }
      if (!stopped && following) timer = setTimeout(poll, 1500);
    };
    void poll();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
    };
  }, [preparing, following, run, queryClient]);
  useEffect(() => {
    if (preparing) end.current?.scrollTo({ top: end.current.scrollHeight });
  }, [lines, preparing]);
  if (lines.length === 0) return null;
  return (
    <section className={`${card} flex flex-col gap-2`}>
      <h3 className="flex items-center gap-2 text-base font-semibold">
        {t("Log")}
        {preparing ? <Badge tone="accent">{t("Running")}</Badge> : null}
      </h3>
      <pre
        ref={end}
        className="max-h-96 overflow-auto rounded-lg bg-canvas p-3 text-xs leading-relaxed whitespace-pre-wrap"
      >
        {lines.join("\n")}
      </pre>
    </section>
  );
}

/** Waits for the server to answer again after the restart, then loads the page anew. */
function useRestartWait() {
  const [waiting, setWaiting] = useState(false);
  useEffect(() => {
    if (!waiting) return;
    let stopped = false;
    const started = Date.now();
    const poll = async () => {
      // The old process needs a moment to stop answering.
      if (Date.now() - started > 4000) {
        try {
          await apiGet("/ping");
          if (!stopped) window.location.reload();
          return;
        } catch {
          // Still restarting.
        }
      }
      if (!stopped) setTimeout(poll, 2000);
    };
    void poll();
    return () => {
      stopped = true;
    };
  }, [waiting]);
  return [waiting, () => setWaiting(true)] as const;
}

/** The program that is ready to install. */
function Staged({ status }: { status: UpdateStatus }) {
  const staged = status.staged;
  const [confirming, setConfirming] = useState(false);
  const [allowOlder, setAllowOlder] = useState(false);
  const [restarting, restart] = useRestartWait();
  const install = useAction(
    (older: boolean) =>
      apiPost<UpdateStarted>("/system/update/install", { allowOlder: older }),
    {
      refresh: [],
      done: (started) => started.message,
      failed: t("The update was not installed."),
      onDone: () => {
        setConfirming(false);
        restart();
      },
    },
  );
  const discard = useAction(() => apiDelete("/system/update/staged"), {
    refresh: STATUS,
    done: () => t("The prepared update was thrown away"),
    failed: t("The prepared update was not thrown away."),
  });
  if (!staged) return null;
  const older = staged.comparison === "older";
  const tone =
    staged.comparison === "newer"
      ? "ok"
      : staged.comparison === "older"
        ? "warn"
        : "neutral";
  const label =
    staged.comparison === "newer"
      ? t("Newer")
      : staged.comparison === "older"
        ? t("Older")
        : t("Same version");
  return (
    <section className={`${card} flex flex-col gap-3 border-accent/50`}>
      <h3 className="flex flex-wrap items-center gap-2 text-base font-semibold">
        {t("Version {version} is ready to install", {
          version: staged.version,
        })}
        <Badge tone={tone}>{label}</Badge>
      </h3>
      <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 text-sm">
        <dt className="text-ink-muted">{t("From")}</dt>
        <dd className="break-all">{staged.origin}</dd>
        {staged.commit ? (
          <>
            <dt className="text-ink-muted">{t("Commit")}</dt>
            <dd className="font-mono">{staged.commit}</dd>
          </>
        ) : null}
        <dt className="text-ink-muted">{t("SHA-256")}</dt>
        <dd className="font-mono break-all">{staged.sha256}</dd>
        <dt className="text-ink-muted">{t("Size")}</dt>
        <dd>{formatBytes(staged.size)}</dd>
        <dt className="text-ink-muted">{t("Prepared")}</dt>
        <dd>{formatDateTime(staged.preparedAt)}</dd>
      </dl>
      {restarting ? (
        <p className="text-sm font-medium">
          {t(
            "Mediarr is restarting with the new version. This page loads again when it answers.",
          )}
        </p>
      ) : (
        <div className="flex flex-wrap justify-end gap-2">
          <Button
            busy={discard.isPending}
            disabled={status.preparing}
            onClick={() => discard.mutate(undefined)}
          >
            {t("Throw away")}
          </Button>
          <Button
            variant="primary"
            disabled={status.preparing}
            onClick={() => {
              setAllowOlder(false);
              setConfirming(true);
            }}
          >
            {t("Install")}
          </Button>
        </div>
      )}
      <ConfirmDialog
        open={confirming}
        title={t("Install version {version}", { version: staged.version })}
        confirmLabel={t("Install and restart")}
        destructive={older}
        busy={install.isPending}
        onConfirm={() => {
          if (!older || allowOlder) install.mutate(older);
        }}
        onClose={() => setConfirming(false)}
      >
        <div className="flex flex-col gap-3">
          <p>
            {t(
              "A backup is made, then Mediarr restarts with the new program. Running tasks are stopped. If the new version does not start, the previous one is put back with its database.",
            )}
          </p>
          {older ? (
            <Switch
              label={t(
                "Install version {staged}, which is older than {running}",
                { staged: staged.version, running: status.version },
              )}
              help={t(
                "An older version may not open a database a newer one has changed. The backup made now can be restored then.",
              )}
              checked={allowOlder}
              onChange={setAllowOlder}
            />
          ) : null}
        </div>
      </ConfirmDialog>
    </section>
  );
}

function LastOutcome({ status }: { status: UpdateStatus }) {
  const last = status.last;
  if (!last) return null;
  const tone =
    last.outcome === "installed"
      ? "ok"
      : last.outcome === "rolledBack"
        ? "warn"
        : "danger";
  const label =
    last.outcome === "installed"
      ? t("Installed")
      : last.outcome === "rolledBack"
        ? t("Put back")
        : t("Failed");
  return (
    <p className="flex flex-wrap items-center gap-2 text-sm">
      <Badge tone={tone}>{label}</Badge>
      <span>{last.message}</span>
      <span className="text-ink-muted">{formatDateTime(last.at)}</span>
    </p>
  );
}

/** Updating in place: the source, preparing, and installing. */
function Updater() {
  const queryClient = useQueryClient();
  // Nothing announces that a preparation starts, and one can wait for other tasks: the state is
  // read for as long as its command waits or runs. A short one is over before it is ever seen
  // running, so state and log are read once more whenever its command has changed.
  const commands = useQuery(commandsQuery());
  // The one that waits or runs, else the last that ended: the list comes in that order.
  const command = commands.data?.find((one) => one.name === "PrepareUpdate");
  const pending = command?.status === "queued" || command?.status === "started";
  const run = command ? `${command.id} ${command.status}` : "";
  const status = useQuery({
    queryKey: STATUS,
    queryFn: ({ signal }) => apiGet<UpdateStatus>("/system/update", signal),
    refetchInterval: (query) => (pending || query.state.data?.preparing ? 3000 : false),
  });
  useEffect(() => {
    void queryClient.invalidateQueries({ queryKey: STATUS });
  }, [run, queryClient]);
  const settings = useQuery(settingsQuery<UpdateSettings>("updates"));
  return (
    <QueryView
      query={status}
      loading={t("Loading the update state")}
      failure={t("The update state could not be loaded.")}
    >
      {(data) => (
        <div className="flex flex-col gap-4">
          <section className={card}>
            <h2 className="text-lg font-semibold">
              {t("Version {version}", { version: data.version })}
            </h2>
            {data.installed ? (
              <p className="mt-1 text-sm text-ink-muted">
                {data.installed.commit
                  ? t("Installed from {origin}, commit {commit}, on {date}.", {
                      origin: data.installed.origin,
                      commit: data.installed.commit,
                      date: formatDateTime(data.installed.installedAt),
                    })
                  : t("Installed from {origin} on {date}.", {
                      origin: data.installed.origin,
                      date: formatDateTime(data.installed.installedAt),
                    })}
              </p>
            ) : null}
            {data.installPath ? (
              <p className="mt-1 text-sm text-ink-muted">
                {t("Program: {path}", { path: data.installPath })}
              </p>
            ) : null}
            <div className="mt-2">
              <LastOutcome status={data} />
            </div>
            {data.blocked ? (
              <p className="mt-2 text-sm">{data.blocked}</p>
            ) : null}
          </section>
          {data.blocked ? null : (
            <QueryView
              query={settings}
              loading={t("Loading the update source")}
              failure={t("The update source could not be loaded.")}
            >
              {(saved) => (
                <div className="flex flex-col gap-4">
                  <Staged status={data} />
                  <Prepare
                    settings={saved}
                    preparing={data.preparing}
                    queued={command?.status === "queued"}
                  />
                  <BuildLog
                    preparing={data.preparing}
                    following={data.preparing || pending}
                    run={run}
                  />
                  <SourceForm saved={saved} />
                </div>
              )}
            </QueryView>
          )}
        </div>
      )}
    </QueryView>
  );
}

/** The version that runs, updating it in place, and what changed in each version. */
export function UpdatesPage() {
  const info = useQuery({
    queryKey: ["system", "updates"],
    queryFn: ({ signal }) => apiGet<VersionInfo>("/system/updates", signal),
    staleTime: Number.POSITIVE_INFINITY,
  });
  return (
    <QueryView
      query={info}
      loading={t("Loading the changelog")}
      failure={t("The changelog could not be loaded.")}
    >
      {(data) => (
        <div className="flex flex-col gap-6">
          <Updater />
          <Announcements />
          {data.changelog.map((entry) => (
            <section
              key={entry.version}
              aria-labelledby={`version-${entry.version}`}
            >
              <h3
                id={`version-${entry.version}`}
                className="flex items-center gap-2 text-base font-semibold"
              >
                {entry.version}
                {entry.date ? (
                  <span className="text-sm font-normal text-ink-muted">
                    {entry.date}
                  </span>
                ) : null}
                {entry.installed ? (
                  <Badge tone="ok">{t("Installed")}</Badge>
                ) : null}
              </h3>
              <ul className="mt-2 list-disc ps-6 text-sm">
                {entry.changes.map((change) => (
                  <li key={change}>{change}</li>
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </QueryView>
  );
}
