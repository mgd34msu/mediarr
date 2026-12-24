import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type {
  Command,
  CopyMode,
  MetadataCopySettings,
  MetadataCopyStatus,
} from "@/lib/api-types";
import { formatBytes, formatRelative } from "@/lib/format";
import { locale, t } from "@/lib/i18n";
import { settingsQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, type Tone } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { useUnsaved } from "./unsaved";

const card = "rounded-xl border border-line bg-surface p-4";
const SECTION = "metadataCopies";
const KEYS = [`settings/${SECTION}`, "metadataCopies", "health"];

type Source = "tmdb" | "tvmaze" | "thexem" | "animelists" | "musicbrainz";

const copiesQuery = () =>
  queryOptions({
    queryKey: ["metadataCopies"],
    queryFn: ({ signal }) =>
      apiGet<MetadataCopyStatus[]>("/metadata/copies", signal),
  });

const MODES: { value: CopyMode; label: string }[] = [
  { value: "live", label: t("Live: always ask the source") },
  { value: "localFirst", label: t("Local first: the copy, then the source") },
  { value: "localOnly", label: t("Local only: never ask the source") },
];

const ABOUT: Record<Source, string> = {
  tmdb: t(
    "Every movie and series is copied whole, adult titles included: over a million titles, read at TMDB's limit of 20 a second, most popular first, which takes a day or more the first time. Search and lookups work for every title from the start. Changes are read from TMDB's lists of changes. Needs your TMDB key.",
  ),
  tvmaze: t(
    "Every show is copied whole with every episode, most followed first. Changes are read from TVmaze's list of updated shows.",
  ),
  thexem: t(
    "Scene numbering for every series TheXEM maps, read whole at every update.",
  ),
  animelists: t("The anime list, read whole at every update."),
  musicbrainz: t(
    "MusicBrainz is too large to copy here: run your own MusicBrainz server (the official musicbrainz-docker setup loads MusicBrainz's database and keeps it current) and give its address. Mediarr then asks it in place of musicbrainz.org, without the limit of one request a second.",
  ),
};

function stateOf(status: MetadataCopyStatus): { tone: Tone; label: string } {
  if (status.mode === "live") return { tone: "neutral", label: t("Live") };
  if (status.source === "musicbrainz") {
    if (status.lastError) return { tone: "danger", label: t("Failing") };
    return status.ready
      ? { tone: "ok", label: t("Your server") }
      : { tone: "warn", label: t("No server") };
  }
  if (status.progress)
    return { tone: "warn", label: status.ready ? t("Updating") : t("Filling") };
  if (status.paused) return { tone: "warn", label: t("Paused") };
  if (status.lastError) return { tone: "danger", label: t("Failing") };
  if (!status.ready) return { tone: "warn", label: t("Not filled yet") };
  return { tone: "ok", label: t("Ready") };
}

function Progress({ status }: { status: MetadataCopyStatus }) {
  const progress = status.progress;
  if (!progress) return null;
  const share =
    progress.total > 0
      ? Math.min(100, (progress.done / progress.total) * 100)
      : null;
  return (
    <div className="mt-3" role="status">
      <p className="text-sm">
        {progress.phase}
        {progress.total > 0
          ? ` · ${progress.done.toLocaleString(locale())} / ${progress.total.toLocaleString(locale())}`
          : progress.done > 0
            ? ` · ${progress.done.toLocaleString(locale())}`
            : ""}
      </p>
      {share !== null ? (
        <div
          className="mt-1 h-2 overflow-hidden rounded-full bg-line"
          aria-hidden
        >
          <div className="h-full bg-accent" style={{ width: `${share}%` }} />
        </div>
      ) : null}
    </div>
  );
}

function CopyCard({
  status,
  settings,
  setSettings,
}: {
  status: MetadataCopyStatus;
  settings: MetadataCopySettings;
  setSettings: (next: MetadataCopySettings) => void;
}) {
  const source = status.source as Source;
  const [deleting, setDeleting] = useState(false);
  const state = stateOf(status);
  const update = useAction(
    () => apiPost<Command>(`/metadata/copies/${source}/update`),
    {
      refresh: ["command", "metadataCopies"],
      done: () =>
        t("The copy of {name} is being updated", { name: status.name }),
      failed: t("The copy of {name} could not be updated.", {
        name: status.name,
      }),
    },
  );
  const remove = useAction(() => apiDelete(`/metadata/copies/${source}`), {
    refresh: ["metadataCopies"],
    done: () => t("The copy of {name} was deleted", { name: status.name }),
    failed: t("The copy of {name} could not be deleted.", {
      name: status.name,
    }),
    onDone: () => setDeleting(false),
  });
  const mode = settings[source].mode;
  const setMode = (value: CopyMode) =>
    setSettings({
      ...settings,
      [source]: { ...settings[source], mode: value },
    });
  const pausable = source !== "musicbrainz" ? settings[source] : null;
  // What is on disk stays there when the source is set to Live, so it can still be deleted.
  const kept = status.items > 0 || status.documents > 0;

  return (
    <li className={card} data-testid={`copy-${source}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <h3 className="font-semibold">{status.name}</h3>
        <Badge tone={state.tone}>{state.label}</Badge>
      </div>
      <p className="mt-1 text-sm text-ink-muted">{ABOUT[source]}</p>
      <div className="mt-3 flex flex-col gap-3">
        <SelectField
          label={t("How {name} is read", { name: status.name })}
          help={
            source === "tmdb" && mode === "localOnly"
              ? t(
                  "The copy holds titles only. Once it is filled, lists, collections, people and Discover pages of TMDB no longer work; with Local first they do.",
                )
              : undefined
          }
          value={mode}
          onChange={(event) => setMode(event.target.value as CopyMode)}
        >
          {MODES.map((choice) => (
            <option key={choice.value} value={choice.value}>
              {choice.label}
            </option>
          ))}
        </SelectField>
        {source === "musicbrainz" ? (
          <TextField
            label={t("Address of your MusicBrainz server")}
            help={t(
              "Such as http://192.168.0.10:5000. Local first asks musicbrainz.org when your server cannot answer; local only never does.",
            )}
            autoComplete="off"
            spellCheck={false}
            value={settings.musicbrainz.server}
            onChange={(event) =>
              setSettings({
                ...settings,
                musicbrainz: {
                  ...settings.musicbrainz,
                  server: event.target.value,
                },
              })
            }
          />
        ) : null}
        {mode !== "live" && pausable ? (
          <Switch
            label={t("Pause the daily update")}
            help={t("The copy is still read; it is not brought up to date.")}
            checked={pausable.paused}
            onChange={(checked) =>
              setSettings({
                ...settings,
                [source]: { ...pausable, paused: checked },
              })
            }
          />
        ) : null}
      </div>
      {source === "musicbrainz" && status.mode !== "live" && status.lastError ? (
        <p className="mt-3 text-sm wrap-anywhere text-danger">
          {status.lastError}
        </p>
      ) : null}
      {source !== "musicbrainz" &&
      (status.ready || kept || status.progress) ? (
        <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
          {status.items > 0 ? (
            <>
              <dt className="text-ink-muted">{t("Titles")}</dt>
              <dd>
                {t("{all} indexed, {whole} copied whole", {
                  all: status.items.toLocaleString(locale()),
                  whole: status.completeItems.toLocaleString(locale()),
                })}
              </dd>
            </>
          ) : null}
          <dt className="text-ink-muted">{t("Answers kept")}</dt>
          <dd>{status.documents.toLocaleString(locale())}</dd>
          <dt className="text-ink-muted">{t("Size")}</dt>
          <dd>{formatBytes(status.sizeBytes)}</dd>
          <dt className="text-ink-muted">{t("Last update")}</dt>
          <dd>
            {status.lastUpdate
              ? formatRelative(status.lastUpdate)
              : t("Not finished yet")}
          </dd>
          {status.nextUpdate ? (
            <>
              <dt className="text-ink-muted">{t("Next update")}</dt>
              <dd>{formatRelative(status.nextUpdate)}</dd>
            </>
          ) : null}
          {status.lastResult ? (
            <>
              <dt className="text-ink-muted">{t("Last result")}</dt>
              <dd className="wrap-anywhere">{status.lastResult}</dd>
            </>
          ) : null}
          {status.lastError ? (
            <>
              <dt className="text-ink-muted">{t("Last error")}</dt>
              <dd className="wrap-anywhere text-danger">{status.lastError}</dd>
            </>
          ) : null}
          {status.path ? (
            <>
              <dt className="text-ink-muted">{t("File")}</dt>
              <dd className="wrap-anywhere">{status.path}</dd>
            </>
          ) : null}
        </dl>
      ) : null}
      <Progress status={status} />
      {source !== "musicbrainz" && (status.mode !== "live" || kept) ? (
        <div className="mt-3 flex flex-wrap gap-2">
          {status.mode !== "live" ? (
            <Button
              icon="refresh"
              busy={update.isPending}
              disabled={Boolean(status.progress) || status.paused}
              onClick={() => update.mutate(undefined)}
            >
              {status.ready ? t("Update now") : t("Start filling")}
            </Button>
          ) : null}
          {kept ? (
            <Button
              variant="danger"
              disabled={Boolean(status.progress)}
              onClick={() => setDeleting(true)}
            >
              {t("Delete the copy")}
            </Button>
          ) : null}
        </div>
      ) : null}
      <ConfirmDialog
        open={deleting}
        title={t("Delete the copy of {name}", { name: status.name })}
        confirmLabel={t("Delete the copy")}
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        {t(
          "Its file is removed. Unless it is set to live, it is read again from the start at its next update.",
        )}
      </ConfirmDialog>
    </li>
  );
}

function CopiesForm({
  saved,
  statuses,
}: {
  saved: MetadataCopySettings;
  statuses: MetadataCopyStatus[];
}) {
  const [edited, setEdited] = useState<MetadataCopySettings | null>(null);
  const settings = edited ?? saved;
  const changed = edited !== null;
  const whole = (): MetadataCopySettings => ({
    ...settings,
    folder: settings.folder.trim(),
    musicbrainz: {
      ...settings.musicbrainz,
      server: settings.musicbrainz.server.trim(),
    },
  });
  const save = useAction(
    async (next: MetadataCopySettings) => {
      const stored = await apiPut<MetadataCopySettings>(
        `/settings/${SECTION}`,
        next,
      );
      return stored;
    },
    {
      refresh: KEYS,
      done: () => t("The local copies were saved"),
      failed: t("The local copies were not saved."),
      onDone: () => setEdited(null),
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate(whole());
  };
  const leaving = useUnsaved(changed);
  return (
    <form onSubmit={submit} className="flex flex-col gap-4" noValidate>
      <div className={`${card} max-w-xl`}>
        <TextField
          label={t("Folder of the copies")}
          help={t(
            "Leave empty to keep them in the data directory. A full TMDB copy takes several gigabytes.",
          )}
          autoComplete="off"
          spellCheck={false}
          value={settings.folder}
          onChange={(event) =>
            setEdited({ ...settings, folder: event.target.value })
          }
        />
      </div>
      <ul className="grid gap-3 lg:grid-cols-2">
        {statuses.map((status) => (
          <CopyCard
            key={status.source}
            status={status}
            settings={settings}
            setSettings={setEdited}
          />
        ))}
      </ul>
      <div className="flex flex-wrap justify-end gap-2">
        {changed ? (
          <Button
            onClick={() => {
              setEdited(null);
            }}
          >
            {t("Discard")}
          </Button>
        ) : null}
        <Button
          variant="primary"
          type="submit"
          busy={save.isPending}
          disabled={!changed}
        >
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

/** Local copies of the metadata sources: how each is read, and how far each copy is. */
export function MetadataCopies() {
  const settings = useQuery(settingsQuery<MetadataCopySettings>(SECTION));
  const statuses = useQuery({
    ...copiesQuery(),
    // While a copy fills, how far it is is shown as it goes.
    refetchInterval: (query) =>
      (query.state.data ?? []).some((status) => status.progress) ? 3000 : 30000,
  });
  return (
    <section aria-labelledby="metadata-copies">
      <h2 id="metadata-copies" className="text-lg font-semibold">
        {t("Local copies")}
      </h2>
      <p className="mt-1 mb-3 text-sm text-ink-muted">
        {t(
          "Keep a copy of a source on this machine and read it from there. Local first answers from the copy and asks the source only for what it lacks; local only never asks the source, except to bring the copy up to date. Until a copy is filled once, what it lacks is asked of the source in either mode.",
        )}
      </p>
      <QueryView
        query={settings}
        loading={t("Loading the local copies")}
        failure={t("The local copies could not be loaded.")}
      >
        {(saved) => (
          <QueryView
            query={statuses}
            loading={t("Loading the local copies")}
            failure={t("The local copies could not be loaded.")}
          >
            {(list) => <CopiesForm saved={saved} statuses={list} />}
          </QueryView>
        )}
      </QueryView>
    </section>
  );
}
