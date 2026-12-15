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
    "Every movie and series is indexed from TMDB's daily lists, so search and lookups work for all of them. Titles at least as popular as set below are copied whole; others are copied the first time they are looked up. Changes are read from TMDB's lists of changes. Needs your TMDB key.",
  ),
  tvmaze: t(
    "Every show is indexed. Shows at least as followed as set below are copied whole, with every episode. Changes are read from TVmaze's list of updated shows.",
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
  if (status.source === "musicbrainz")
    return status.ready
      ? { tone: "ok", label: t("Your server") }
      : { tone: "warn", label: t("No server") };
  if (status.progress)
    return { tone: "warn", label: status.ready ? t("Updating") : t("Filling") };
  if (status.paused) return { tone: "warn", label: t("Paused") };
  if (status.lastError) return { tone: "danger", label: t("Failing") };
  if (!status.ready) return { tone: "warn", label: t("Not filled yet") };
  return { tone: "ok", label: t("Ready") };
}

function number(
  text: string,
  least: number,
  most: number,
  whole: boolean,
): number | string {
  const value = Number(text.trim());
  if (
    text.trim() === "" ||
    !Number.isFinite(value) ||
    (whole && !Number.isInteger(value))
  )
    return whole ? t("A whole number.") : t("A number.");
  if (value < least || value > most)
    return t("A number from {least} to {most}.", { least, most });
  return value;
}

/** The fields typed as text, by source and name. */
type Typed = Record<string, string>;

function typedOf(settings: MetadataCopySettings): Typed {
  return {
    "tmdb.movieMinPopularity": String(settings.tmdb.movieMinPopularity),
    "tmdb.seriesMinPopularity": String(settings.tmdb.seriesMinPopularity),
    "tmdb.updateHours": String(settings.tmdb.updateHours),
    "tvmaze.minWeight": String(settings.tvmaze.minWeight),
    "tvmaze.updateHours": String(settings.tvmaze.updateHours),
    "thexem.updateHours": String(settings.thexem.updateHours),
    "animelists.updateHours": String(settings.animelists.updateHours),
  };
}

const NUMBERS: Record<string, [number, number, boolean]> = {
  "tmdb.movieMinPopularity": [0, 100000, false],
  "tmdb.seriesMinPopularity": [0, 100000, false],
  "tmdb.updateHours": [1, 720, true],
  "tvmaze.minWeight": [0, 100, true],
  "tvmaze.updateHours": [1, 720, true],
  "thexem.updateHours": [1, 720, true],
  "animelists.updateHours": [1, 720, true],
};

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
  typed,
  errorOf,
  setSettings,
  setTyped,
}: {
  status: MetadataCopyStatus;
  settings: MetadataCopySettings;
  typed: Typed;
  errorOf: (key: string) => string | undefined;
  setSettings: (next: MetadataCopySettings) => void;
  setTyped: (key: string, value: string) => void;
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
  const numberField = (key: string, label: string, help?: string) => (
    <TextField
      label={label}
      help={help}
      inputMode="decimal"
      value={typed[key] ?? ""}
      error={errorOf(key)}
      onChange={(event) => setTyped(key, event.target.value)}
    />
  );
  const pausable = source !== "musicbrainz" ? settings[source] : null;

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
        {mode !== "live" && source === "tmdb" ? (
          <>
            <div className="grid gap-3 sm:grid-cols-2">
              {numberField(
                "tmdb.movieMinPopularity",
                t("Least popularity of movies copied whole"),
                t(
                  "0 copies every movie: over a million, read at up to 20 a second.",
                ),
              )}
              {numberField(
                "tmdb.seriesMinPopularity",
                t("Least popularity of series copied whole"),
                t("0 copies every series."),
              )}
            </div>
            <Switch
              label={t("Copy adult titles")}
              checked={settings.tmdb.includeAdult}
              onChange={(checked) =>
                setSettings({
                  ...settings,
                  tmdb: { ...settings.tmdb, includeAdult: checked },
                })
              }
            />
          </>
        ) : null}
        {mode !== "live" && source === "tvmaze"
          ? numberField(
              "tvmaze.minWeight",
              t("Least weight of shows copied whole"),
              t(
                "0 to 100: how much a show is followed at TVmaze. 0 copies every show.",
              ),
            )
          : null}
        {mode !== "live" && pausable ? (
          <div className="grid gap-3 sm:grid-cols-2">
            {numberField(`${source}.updateHours`, t("Hours between updates"))}
            <Switch
              label={t("Pause updates")}
              help={t("The copy is still read; it is not brought up to date.")}
              checked={pausable.paused}
              onChange={(checked) =>
                setSettings({
                  ...settings,
                  [source]: { ...pausable, paused: checked },
                })
              }
            />
          </div>
        ) : null}
      </div>
      {source !== "musicbrainz" &&
      (status.ready || status.items > 0 || status.progress) ? (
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
      {source !== "musicbrainz" && status.mode !== "live" ? (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button
            icon="refresh"
            busy={update.isPending}
            disabled={Boolean(status.progress) || status.paused}
            onClick={() => update.mutate(undefined)}
          >
            {status.ready ? t("Update now") : t("Start filling")}
          </Button>
          {status.items > 0 || status.documents > 0 ? (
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
  const [typedEdits, setTypedEdits] = useState<Typed | null>(null);
  const settings = edited ?? saved;
  const typed = typedEdits ?? typedOf(saved);
  const checked = Object.fromEntries(
    Object.entries(NUMBERS).map(([key, [least, most, whole]]) => [
      key,
      number(typed[key] ?? "", least, most, whole),
    ]),
  );
  const errorOf = (key: string) =>
    typedEdits && typeof checked[key] === "string"
      ? (checked[key] as string)
      : undefined;
  const valid = Object.values(checked).every(
    (value) => typeof value === "number",
  );
  const changed = edited !== null || typedEdits !== null;
  const whole = (): MetadataCopySettings => {
    const value = (key: string) => checked[key] as number;
    return {
      ...settings,
      folder: settings.folder.trim(),
      tmdb: {
        ...settings.tmdb,
        movieMinPopularity: value("tmdb.movieMinPopularity"),
        seriesMinPopularity: value("tmdb.seriesMinPopularity"),
        updateHours: value("tmdb.updateHours"),
      },
      tvmaze: {
        ...settings.tvmaze,
        minWeight: value("tvmaze.minWeight"),
        updateHours: value("tvmaze.updateHours"),
      },
      thexem: { ...settings.thexem, updateHours: value("thexem.updateHours") },
      animelists: {
        ...settings.animelists,
        updateHours: value("animelists.updateHours"),
      },
      musicbrainz: {
        ...settings.musicbrainz,
        server: settings.musicbrainz.server.trim(),
      },
    };
  };
  const save = useAction(
    async (next: MetadataCopySettings) => {
      const stored = await apiPut<MetadataCopySettings>(
        `/settings/${SECTION}`,
        next,
      );
      // A copy that was just switched on starts filling now rather than at the next hourly check.
      for (const source of [
        "tmdb",
        "tvmaze",
        "thexem",
        "animelists",
      ] as const) {
        if (saved[source].mode === "live" && stored[source].mode !== "live")
          await apiPost<Command>(`/metadata/copies/${source}/update`);
      }
      return stored;
    },
    {
      refresh: KEYS,
      done: () => t("The local copies were saved"),
      failed: t("The local copies were not saved."),
      onDone: () => {
        setEdited(null);
        setTypedEdits(null);
      },
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(whole());
  };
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
            typed={typed}
            errorOf={errorOf}
            setSettings={setEdited}
            setTyped={(key, value) => setTypedEdits({ ...typed, [key]: value })}
          />
        ))}
      </ul>
      <div className="flex justify-end gap-2">
        {changed ? (
          <Button
            onClick={() => {
              setEdited(null);
              setTypedEdits(null);
            }}
          >
            {t("Discard")}
          </Button>
        ) : null}
        <Button
          variant="primary"
          type="submit"
          busy={save.isPending}
          disabled={!changed || !valid}
        >
          {t("Save")}
        </Button>
      </div>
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
