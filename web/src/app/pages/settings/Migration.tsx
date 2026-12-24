import { useQuery } from "@tanstack/react-query";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, urlBase } from "@/lib/api";
import { formatDateTime } from "@/lib/format";
import {
  ACCESS_LABEL,
  APP_HELP,
  APP_LABEL,
  DEFAULT_PORT,
  draftProblem,
  type LeftAlone,
  migrationLiveSourcesQuery,
  migrationRunQuery,
  migrationRunsQuery,
  migrationStatusQuery,
  RUN_STATUS_LABEL,
  runLine,
  type SourceDraft,
} from "@/lib/migration";
import type {
  MigrationConnectionTest,
  MigrationKindCount,
  MigrationLiveSource,
  MigrationPlan,
  MigrationProgress,
  MigrationRunDetail,
  MigrationRunSummary,
  MigrationSourceApp,
  MigrationSourceInput,
  MigrationStarted,
  MigrationStatus,
} from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState, type Tone } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const STATUS_TONE: Record<string, Tone> = {
  running: "accent",
  completed: "ok",
  failed: "danger",
  refused: "warn",
};

let nextKey = 1;

function newDraft(app: MigrationSourceApp): SourceDraft {
  return {
    key: nextKey++,
    app,
    instance: "",
    mode: "api",
    url: "",
    apiKey: "",
    liveEnv: "",
    sqlitePath: "",
  };
}

interface MappingDraft {
  key: number;
  from: string;
  to: string;
}

/** A row nothing has been typed into. */
function untouched(draft: SourceDraft): boolean {
  return (
    draft.mode === "api" &&
    [
      draft.instance,
      draft.url,
      draft.apiKey,
      draft.liveEnv,
      draft.sqlitePath,
    ].every((value) => value === "")
  );
}

/** The installs and folders typed in, kept in this browser across restarts; never the API keys. */
const SAVED = "mediarr.migration";

interface Saved {
  drafts: Omit<SourceDraft, "key" | "apiKey">[];
  mappings: Omit<MappingDraft, "key">[];
}

function loadSaved(): {
  drafts: SourceDraft[];
  mappings: MappingDraft[];
} | null {
  try {
    const raw = window.localStorage.getItem(SAVED);
    if (!raw) return null;
    const saved = JSON.parse(raw) as Saved;
    if (!Array.isArray(saved.drafts) || !Array.isArray(saved.mappings))
      return null;
    return {
      drafts: saved.drafts
        .filter((d) => d.app in APP_LABEL)
        .map((d) => ({ ...newDraft(d.app), ...d, apiKey: "", key: nextKey++ })),
      mappings: saved.mappings.map((m) => ({
        key: nextKey++,
        from: String(m.from ?? ""),
        to: String(m.to ?? ""),
      })),
    };
  } catch {
    return null;
  }
}

function save(drafts: SourceDraft[], mappings: MappingDraft[]) {
  const saved: Saved = {
    drafts: drafts.map((d) => ({
      app: d.app,
      instance: d.instance,
      mode: d.mode,
      url: d.url,
      liveEnv: d.liveEnv,
      sqlitePath: d.sqlitePath,
    })),
    mappings: mappings.map((m) => ({ from: m.from, to: m.to })),
  };
  try {
    window.localStorage.setItem(SAVED, JSON.stringify(saved));
  } catch {
    // A browser that keeps nothing only means typing it again.
  }
}

function FolderMappings({
  mappings,
  onChange,
}: {
  mappings: MappingDraft[];
  onChange: (next: MappingDraft[]) => void;
}) {
  return (
    <div className="flex flex-col gap-3">
      <h3 className="font-semibold">{t("Folders on this machine")}</h3>
      <p className="text-sm text-ink-muted">
        {t(
          "Your installs name their library folders as they see them, such as /smbshares/movies or /data/tv. When the same folders are somewhere else on this machine, say where. Titles in folders this machine does not have come over anyway, without a root folder, and are attached when you add a root folder that holds them.",
        )}
      </p>
      {mappings.length > 0 ? (
        <ul className="divide-y divide-line rounded-lg border border-line">
          {mappings.map((mapping, index) => (
            <li
              key={mapping.key}
              className="grid gap-3 px-4 py-3 sm:grid-cols-[1fr_1fr_auto] sm:items-end"
            >
              <TextField
                label={t("Folder of the installs")}
                placeholder="/smbshares/movies"
                value={mapping.from}
                onChange={(event) =>
                  onChange(
                    mappings.map((item, at) =>
                      at === index
                        ? { ...item, from: event.target.value }
                        : item,
                    ),
                  )
                }
              />
              <TextField
                label={t("Same folder on this machine")}
                placeholder="/mnt/movies"
                value={mapping.to}
                onChange={(event) =>
                  onChange(
                    mappings.map((item, at) =>
                      at === index ? { ...item, to: event.target.value } : item,
                    ),
                  )
                }
              />
              <IconButton
                icon="trash"
                label={t("Remove the folder {from}", { from: mapping.from })}
                onClick={() =>
                  onChange(mappings.filter((_, at) => at !== index))
                }
              />
            </li>
          ))}
        </ul>
      ) : null}
      <div>
        <Button
          icon="plus"
          onClick={() =>
            onChange([...mappings, { key: nextKey++, from: "", to: "" }])
          }
        >
          {t("Add a folder")}
        </Button>
      </div>
    </div>
  );
}

/** Prowlarr installs the tested installs get their indexers from, when the plan has none. */
function ProwlarrFound({
  tests,
  drafts,
  onAdd,
}: {
  tests: MigrationConnectionTest[];
  drafts: SourceDraft[];
  onAdd: (url: string) => void;
}) {
  if (drafts.some((draft) => draft.app === "prowlarr")) return null;
  const found = [...new Set(tests.flatMap((result) => result.prowlarr))];
  if (found.length === 0) return null;
  return (
    <Banner
      tone="ok"
      title={
        found.length === 1
          ? t("Your installs get their indexers from a Prowlarr")
          : t(
              "Your installs get their indexers from {count} Prowlarr installs",
              { count: found.length },
            )
      }
    >
      <p>
        {t(
          "Add it to bring over its indexers, proxies and app profiles. The address is the one your installs use; change it if this machine reaches Prowlarr another way, and give its API key.",
        )}
      </p>
      <div className="mt-2 flex flex-wrap gap-2">
        {found.map((url) => (
          <Button key={url} icon="plus" onClick={() => onAdd(url)}>
            {t("Add Prowlarr at {url}", { url })}
          </Button>
        ))}
      </div>
    </Banner>
  );
}

function inputOf(draft: SourceDraft): MigrationSourceInput {
  const instance = draft.instance.trim() === "" ? null : draft.instance.trim();
  switch (draft.mode) {
    case "api":
      return {
        app: draft.app,
        instance,
        url: draft.url.trim(),
        apiKey: draft.apiKey.trim(),
        sqlitePath: null,
        liveEnv: null,
      };
    case "live":
      return {
        app: draft.app,
        instance,
        url: null,
        apiKey: null,
        sqlitePath: null,
        liveEnv: draft.liveEnv,
      };
    case "sqlite":
      return {
        app: draft.app,
        instance,
        url: null,
        apiKey: null,
        sqlitePath: draft.sqlitePath.trim(),
        liveEnv: null,
      };
  }
}

/** One numbered step of the wizard. */
function Step({
  number,
  title,
  done,
  children,
}: {
  number: number;
  title: string;
  done: boolean;
  children: ReactNode;
}) {
  const id = `migration-step-${number}`;
  return (
    <section
      aria-labelledby={id}
      className="flex flex-col gap-3 rounded-xl border border-line bg-surface p-4"
    >
      <h2 id={id} className="flex items-center gap-3 text-lg font-semibold">
        <span
          className={`flex size-7 shrink-0 items-center justify-center rounded-full text-sm ${done ? "bg-ok text-canvas" : "border border-line"}`}
          aria-hidden
        >
          {number}
        </span>
        {title}
        {done ? <span className="sr-only">{t("(done)")}</span> : null}
      </h2>
      {children}
    </section>
  );
}

function SourceRow({
  draft,
  live,
  onChange,
  onRemove,
}: {
  draft: SourceDraft;
  live: MigrationLiveSource[];
  onChange: (draft: SourceDraft) => void;
  onRemove: () => void;
}) {
  const problem = draftProblem(draft);
  const ofApp = live.filter((entry) => entry.app === draft.app);
  return (
    <li
      className="flex flex-col gap-3 px-4 py-3"
      data-testid="migration-source"
    >
      <div className="grid gap-3 sm:grid-cols-[1fr_1fr_1fr_auto] sm:items-end">
        <SelectField
          label={t("Application")}
          value={draft.app}
          onChange={(event) =>
            onChange({
              ...draft,
              app: event.target.value as MigrationSourceApp,
              liveEnv: "",
            })
          }
        >
          {(Object.keys(APP_LABEL) as MigrationSourceApp[]).map((app) => (
            <option key={app} value={app}>
              {APP_LABEL[app]}
            </option>
          ))}
        </SelectField>
        <TextField
          label={t("Instance")}
          placeholder="default"
          value={draft.instance}
          onChange={(event) =>
            onChange({ ...draft, instance: event.target.value })
          }
        />
        <SelectField
          label={t("Read from")}
          value={draft.mode}
          onChange={(event) =>
            onChange({
              ...draft,
              mode:
                event.target.value === "live"
                  ? "live"
                  : event.target.value === "sqlite"
                    ? "sqlite"
                    : "api",
            })
          }
        >
          <option value="api">{t("Its API (GET requests only)")}</option>
          <option value="live" disabled={ofApp.length === 0}>
            {t("An entry of .env.live")}
          </option>
          <option value="sqlite">{t("A copy of its database")}</option>
        </SelectField>
        <IconButton
          icon="trash"
          label={t("Remove {aPP_LABEL}{value}", {
            aPP_LABEL: APP_LABEL[draft.app],
            value: draft.instance ? ` ${draft.instance}` : "",
          })}
          onClick={onRemove}
        />
      </div>
      <p className="text-sm text-ink-muted">{APP_HELP[draft.app]}.</p>
      {draft.mode === "api" ? (
        <div className="grid gap-3 sm:grid-cols-2">
          <TextField
            label={t("Address")}
            placeholder={`192.168.0.10:${DEFAULT_PORT[draft.app]}`}
            inputMode="url"
            autoComplete="off"
            value={draft.url}
            onChange={(event) =>
              onChange({ ...draft, url: event.target.value })
            }
            help={t(
              "No need for http:// or https://: Mediarr finds which one the install answers on. Add the URL base if it has one.",
            )}
          />
          <TextField
            label={t("API key")}
            type="password"
            autoComplete="off"
            value={draft.apiKey}
            onChange={(event) =>
              onChange({ ...draft, apiKey: event.target.value })
            }
            help={t(
              "Settings, General in the install. It is held in memory for this plan only and never stored.",
            )}
          />
        </div>
      ) : null}
      {draft.mode === "live" ? (
        <SelectField
          label={t("Entry")}
          value={draft.liveEnv}
          onChange={(event) =>
            onChange({ ...draft, liveEnv: event.target.value })
          }
          help={t(
            "Its address and key are read from the file on the server and never shown.",
          )}
        >
          <option value="">{t("Choose an entry")}</option>
          {ofApp.map((entry) => (
            <option
              key={entry.name}
              value={entry.name}
              disabled={!entry.hasApiKey}
            >
              {entry.name}
              {entry.hasApiKey ? "" : " " + t("(no API key)")}
            </option>
          ))}
        </SelectField>
      ) : null}
      {draft.mode === "sqlite" ? (
        <TextField
          label={t("Database copy")}
          placeholder={t("/backups/radarr.db")}
          value={draft.sqlitePath}
          onChange={(event) =>
            onChange({ ...draft, sqlitePath: event.target.value })
          }
          help={t(
            "A path on the server. The file is opened read-only and never changed; copy it from the install while that is stopped.",
          )}
        />
      ) : null}
      {problem ? <p className="text-sm text-warn">{problem}</p> : null}
    </li>
  );
}

function TestResults({
  plan,
  results,
}: {
  plan: MigrationPlan;
  results: MigrationConnectionTest[];
}) {
  return (
    <ul className="divide-y divide-line rounded-lg border border-line">
      {plan.sources.map((source) => {
        const result = results.find((item) => item.source === source.key);
        return (
          <li
            key={source.key}
            className="flex flex-wrap items-center gap-2 px-3 py-2 text-sm"
          >
            <span className="font-medium">{source.key}</span>
            <Badge>{ACCESS_LABEL[source.access]}</Badge>
            {source.liveEnv ? (
              <Badge>
                {t(".env.live {liveEnv}", { liveEnv: source.liveEnv })}
              </Badge>
            ) : null}
            {source.address ? (
              <span className="text-ink-muted">{source.address}</span>
            ) : null}
            {source.sqlitePath ? (
              <span className="break-all text-ink-muted">
                {source.sqlitePath}
              </span>
            ) : null}
            <span className="flex-1" />
            {result ? (
              <>
                <Badge tone={result.ok ? "ok" : "danger"}>
                  {result.ok ? t("Answered") : t("Failed")}
                </Badge>
                {result.version ? (
                  <span className="text-ink-muted">
                    {result.appName ?? ""} {result.version}
                  </span>
                ) : null}
                <span className="basis-full text-ink-muted">
                  {result.message}
                </span>
              </>
            ) : (
              <Badge>{t("Not tested")}</Badge>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function ProgressPanel({ progress }: { progress: MigrationProgress }) {
  const share =
    progress.total > 0
      ? Math.min(100, Math.round((progress.done / progress.total) * 100))
      : null;
  return (
    <div
      className="flex flex-col gap-2 rounded-lg border border-line p-3"
      aria-live="polite"
      data-testid="migration-progress"
    >
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <Badge tone="accent">
          {progress.dryRun ? t("Dry run") : t("Import")}
        </Badge>
        <span>{progress.message}</span>
      </div>
      {share === null ? null : (
        <div
          className="h-2 overflow-hidden rounded-full bg-canvas"
          role="progressbar"
          aria-valuenow={share}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-label={t("Progress of this part")}
        >
          <div className="h-full bg-accent" style={{ width: `${share}%` }} />
        </div>
      )}
    </div>
  );
}

type Count = MigrationKindCount &
  LeftAlone & { updatedItems?: string[]; leftRemovedItems?: string[] };

function CountRow({ count }: { count: Count }) {
  const named = [
    { label: t("Brought up to date"), items: count.updatedItems ?? [] },
    { label: t("Left removed"), items: count.leftRemovedItems ?? [] },
  ].filter(({ items }) => items.length > 0);
  const reasons = [
    ...count.skippedReasons.map((reason) => ({ ...reason, failed: false })),
    ...count.failedReasons.map((reason) => ({ ...reason, failed: true })),
  ];
  return (
    <tr className="align-top">
      <td className="px-2 py-1.5">{count.source}</td>
      <td className="px-2 py-1.5">
        {reasons.length + named.length === 0 ? (
          count.label
        ) : (
          <details>
            <summary className="cursor-pointer">{count.label}</summary>
            <ul className="mt-1 flex flex-col gap-1 text-ink-muted">
              {named.map(({ label, items }) => (
                <li key={label}>
                  {label}: {items.join(", ")}
                </li>
              ))}
              {reasons.map((reason, index) => (
                <li key={index}>
                  <span className={reason.failed ? "text-danger" : ""}>
                    {reason.failed ? t("Failed") : t("Skipped")}
                  </span>{" "}
                  {reason.item}: {reason.reason}
                </li>
              ))}
            </ul>
          </details>
        )}
      </td>
      <td className="px-2 py-1.5 text-end tabular-nums">{count.found}</td>
      <td className="px-2 py-1.5 text-end tabular-nums">{count.imported}</td>
      <td className="px-2 py-1.5 text-end tabular-nums">{count.merged}</td>
      <td className="px-2 py-1.5 text-end tabular-nums">
        {count.unchanged ?? 0}
      </td>
      <td className="px-2 py-1.5 text-end tabular-nums">
        {count.leftRemoved ?? 0}
      </td>
      <td className="px-2 py-1.5 text-end tabular-nums">{count.skipped}</td>
      <td
        className={`px-2 py-1.5 text-end tabular-nums ${count.failed > 0 ? "text-danger" : ""}`}
      >
        {count.failed}
      </td>
    </tr>
  );
}

function ReportView({ detail }: { detail: MigrationRunDetail }) {
  const report = detail.report;
  const id = detail.id;
  return (
    <div className="flex flex-col gap-4" data-testid="migration-report">
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-0 flex-1 text-sm">{report.message}</p>
        <a
          className="text-sm font-medium text-accent underline"
          href={`${urlBase()}/api/v1/migration/run/${id}/report.json`}
          download={`migration-report-${id}.json`}
        >
          {t("Export JSON")}
        </a>
        <a
          className="text-sm font-medium text-accent underline"
          href={`${urlBase()}/api/v1/migration/run/${id}/report.md`}
          download={`migration-report-${id}.md`}
        >
          {t("Export Markdown")}
        </a>
      </div>
      {report.sources.length > 0 ? (
        <div className="flex flex-col gap-1">
          <h3 className="text-sm font-semibold">{t("Installs")}</h3>
          <ul className="flex flex-col gap-1 text-sm">
            {report.sources.map((source) => (
              <li
                key={source.key}
                className="flex flex-wrap items-center gap-2"
              >
                <span className="font-medium">{source.key}</span>
                <Badge>{ACCESS_LABEL[source.access]}</Badge>
                <Badge tone={source.read ? "ok" : "danger"}>
                  {source.read ? t("Read") : t("Not read")}
                </Badge>
                {source.version ? (
                  <span className="text-ink-muted">
                    {t("version {version}", { version: source.version })}
                  </span>
                ) : null}
                <span className="text-ink-muted">{source.message}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {report.counts.length > 0 ? (
        <div className="overflow-x-auto">
          <table className="w-full min-w-xl text-sm">
            <caption className="sr-only">
              {t("What was found in each install and what became of it")}
            </caption>
            <thead className="text-start text-ink-muted">
              <tr>
                <th scope="col" className="px-2 py-1.5 font-medium text-start">
                  {t("Install")}
                </th>
                <th scope="col" className="px-2 py-1.5 font-medium text-start">
                  {t("Kind")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {t("Found")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {report.dryRun ? t("Would import") : t("Imported")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {report.dryRun ? t("Would merge") : t("Merged")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {t("Unchanged")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {t("Left removed")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {t("Skipped")}
                </th>
                <th scope="col" className="px-2 py-1.5 text-end font-medium">
                  {t("Failed")}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {report.counts.map((count) => (
                <CountRow key={`${count.source}:${count.kind}`} count={count} />
              ))}
            </tbody>
          </table>
        </div>
      ) : null}
      {report.unmapped.length > 0 ? (
        <details>
          <summary className="cursor-pointer text-sm font-semibold">
            {t("Settings with no place in Mediarr ({length})", {
              length: report.unmapped.length,
            })}
          </summary>
          <ul className="mt-2 flex flex-col gap-1 text-sm">
            {report.unmapped.map((item, index) => (
              <li key={index}>
                <span className="font-medium">
                  {item.source}, {item.area}: {item.setting}
                </span>
                {item.value ? (
                  <span className="text-ink-muted"> = {item.value}</span>
                ) : null}
                <span className="text-ink-muted"> ({item.reason})</span>
              </li>
            ))}
          </ul>
        </details>
      ) : null}
      {report.masked.length > 0 ? (
        <details>
          <summary className="cursor-pointer text-sm font-semibold">
            {t("Credentials the installs did not give out ({length})", {
              length: report.masked.length,
            })}
          </summary>
          <p className="mt-1 text-sm text-ink-muted">
            {t(
              "These were imported without their secret; fill them in where they are used before relying on them.",
            )}
          </p>
          <ul className="mt-2 flex flex-col gap-1 text-sm">
            {report.masked.map((item, index) => (
              <li key={index}>
                {item.source}, {item.area}: {item.field}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </div>
  );
}

function RunReport({ id }: { id: number }) {
  const detail = useQuery(migrationRunQuery(id));
  return (
    <QueryView
      query={detail}
      loading={t("Loading the report")}
      failure={t("The report could not be loaded.")}
    >
      {(run) => <ReportView detail={run} />}
    </QueryView>
  );
}

function RunRow({
  run,
  open,
  onToggle,
}: {
  run: MigrationRunSummary;
  open: boolean;
  onToggle: () => void;
}) {
  return (
    <li className="flex flex-col gap-3 px-4 py-3" data-testid="migration-run">
      <button
        type="button"
        className="flex flex-wrap items-center gap-3 text-start"
        aria-expanded={open}
        onClick={onToggle}
      >
        <Badge tone={STATUS_TONE[run.status] ?? "neutral"}>
          {RUN_STATUS_LABEL[run.status] ?? run.status}
        </Badge>
        <Badge tone={run.dryRun ? "accent" : "neutral"}>
          {run.dryRun ? t("Dry run") : t("Import")}
        </Badge>
        <span className="text-sm text-ink-muted">
          {formatDateTime(run.startedAt)}
        </span>
        <span className="text-sm">{run.sources.join(", ")}</span>
        <span className="min-w-0 flex-1 text-sm text-ink-muted">
          {run.status === "running" ? run.message : runLine(run)}
        </span>
      </button>
      {open ? <RunReport id={run.id} /> : null}
    </li>
  );
}

function History({
  selected,
  onSelect,
}: {
  selected: number | null;
  onSelect: (id: number | null) => void;
}) {
  const runs = useQuery(migrationRunsQuery());
  return (
    <QueryView
      query={runs}
      loading={t("Loading runs")}
      failure={t("The runs could not be loaded.")}
    >
      {(list) =>
        list.length === 0 ? (
          <EmptyState icon="history" title={t("No run yet")}>
            {t("Every dry run and import is kept here with its report.")}
          </EmptyState>
        ) : (
          <ul className="divide-y divide-line rounded-lg border border-line">
            {list.map((run) => (
              <RunRow
                key={run.id}
                run={run}
                open={selected === run.id}
                onToggle={() => onSelect(selected === run.id ? null : run.id)}
              />
            ))}
          </ul>
        )
      }
    </QueryView>
  );
}

function Wizard({
  status,
  live,
}: {
  status: MigrationStatus;
  live: MigrationLiveSource[];
}) {
  const [initial] = useState(loadSaved);
  const [drafts, setDrafts] = useState<SourceDraft[]>(() =>
    initial && initial.drafts.length > 0
      ? initial.drafts
      : [newDraft("radarr")],
  );
  const [mappings, setMappings] = useState<MappingDraft[]>(
    () => initial?.mappings ?? [],
  );
  useEffect(() => save(drafts, mappings), [drafts, mappings]);
  const [plan, setPlan] = useState<MigrationPlan | null>(null);
  const [tests, setTests] = useState<MigrationConnectionTest[] | null>(null);
  // The runs this wizard started: those with a greater id than any known when it started.
  const [started, setStarted] = useState<{
    planId: string;
    dryRun: boolean;
    afterId: number;
  } | null>(null);
  const [dryRunFrom, setDryRunFrom] = useState<{
    planId: string;
    afterId: number;
  } | null>(null);
  const [overwrite, setOverwrite] = useState(false);
  // `undefined` follows the run started last; a number or null is what was opened by hand.
  const [picked, setPicked] = useState<number | null | undefined>(undefined);
  const [confirming, setConfirming] = useState(false);
  const runs = useQuery(migrationRunsQuery());
  const known = runs.data ?? [];
  const lastId = known.reduce((max, run) => Math.max(max, run.id), 0);

  const ownRun = started
    ? known.find(
        (run) => run.id > started.afterId && run.dryRun === started.dryRun,
      )
    : undefined;
  const selected = picked === undefined ? (ownRun?.id ?? null) : picked;
  // A dry run of this plan that completed lets the import go ahead.
  const dryRunDone =
    plan !== null &&
    dryRunFrom !== null &&
    dryRunFrom.planId === plan.id &&
    known.some(
      (run) =>
        run.id > dryRunFrom.afterId && run.dryRun && run.status === "completed",
    );

  const problems = drafts.map(draftProblem);
  const ready =
    drafts.length > 0 && problems.every((problem) => problem === "");
  // Counts what was changed, so that a test that was under way meanwhile is known to be of
  // something else than what is typed now.
  const revision = useRef(0);
  const forget = () => {
    revision.current += 1;
    setPlan(null);
    setTests(null);
    setDryRunFrom(null);
  };
  const change = (next: SourceDraft[]) => {
    setDrafts(next);
    forget();
  };
  const changeMappings = (next: MappingDraft[]) => {
    setMappings(next);
    forget();
  };

  const test = useAction(
    async () => {
      const asked = revision.current;
      const folderMappings = mappings
        .filter((m) => m.from.trim() !== "" || m.to.trim() !== "")
        .map((m) => ({ from: m.from.trim(), to: m.to.trim() }));
      const made = await apiPost<MigrationPlan>("/migration/plan", {
        sources: drafts.map(inputOf),
        folderMappings,
      });
      if (revision.current !== asked) return null;
      setPlan(made);
      setTests(null);
      setDryRunFrom(null);
      const results = await apiPost<MigrationConnectionTest[]>(
        `/migration/plan/${made.id}/test`,
      );
      return revision.current === asked ? results : null;
    },
    {
      refresh: [],
      done: (results) =>
        results === null
          ? t("What is typed changed during the test. Test again.")
          : results.every((result) => result.ok)
            ? t("Every install answered")
            : t("Not every install answered"),
      failed: t("The installs were not tested."),
      onDone: (results) => setTests(results),
    },
  );

  const start = useAction(
    async (dryRun: boolean) => {
      if (!plan) throw new Error(t("Test the installs first."));
      const command = await apiPost<MigrationStarted>("/migration/run", {
        planId: plan.id,
        dryRun,
        overwrite,
      });
      return { command, planId: plan.id, afterId: lastId, dryRun };
    },
    {
      refresh: ["migration", "command"],
      done: ({ dryRun }) =>
        dryRun ? t("The dry run started") : t("The import started"),
      failed: t("The run did not start."),
      onDone: ({ planId, afterId, dryRun }) => {
        setConfirming(false);
        setStarted({ planId, dryRun, afterId });
        if (dryRun) setDryRunFrom({ planId, afterId });
        setPicked(undefined);
      },
    },
  );

  const allAnswered =
    tests !== null && tests.length > 0 && tests.every((result) => result.ok);
  const running = status.runningCommand !== null;

  return (
    <div className="flex flex-col gap-6">
      <Step
        number={1}
        title={t("Add the installs")}
        done={ready && drafts.length > 0}
      >
        <p className="text-sm text-ink-muted">
          {t(
            "Each install is read and never changed: its API only with GET requests and its key, or a copy of its database opened read-only. Two installs of one application, such as Radarr and a 4K Radarr, become two versions of each title they share; give the second one an instance name like 4k.",
          )}
        </p>
        {drafts.length > 0 ? (
          <ul className="divide-y divide-line rounded-lg border border-line">
            {drafts.map((draft, index) => (
              <SourceRow
                key={draft.key}
                draft={draft}
                live={live}
                onChange={(next) =>
                  change(drafts.map((item, at) => (at === index ? next : item)))
                }
                onRemove={() => change(drafts.filter((_, at) => at !== index))}
              />
            ))}
          </ul>
        ) : null}
        <div className="flex flex-wrap gap-2">
          <Button
            icon="plus"
            onClick={() => change([...drafts, newDraft("sonarr")])}
          >
            {t("Add an install")}
          </Button>
          {live.length > 0 ? (
            <Button
              icon="key"
              onClick={() =>
                change([
                  // What was typed stays, finished or not.
                  ...drafts.filter((draft) => !untouched(draft)),
                  ...live
                    .filter(
                      (entry) =>
                        entry.hasApiKey &&
                        !drafts.some(
                          (draft) =>
                            draft.mode === "live" &&
                            draft.liveEnv === entry.name,
                        ),
                    )
                    .map((entry) => ({
                      ...newDraft(entry.app),
                      mode: "live" as const,
                      liveEnv: entry.name,
                      instance:
                        entry.instance === "default" ? "" : entry.instance,
                    })),
                ])
              }
            >
              {t("Add every entry of .env.live")}
            </Button>
          ) : null}
        </div>
        <FolderMappings mappings={mappings} onChange={changeMappings} />
      </Step>

      <Step number={2} title={t("Test each connection")} done={allAnswered}>
        <p className="text-sm text-ink-muted">
          {t(
            "One GET request to each install asks what it is and which version it runs; a database copy is opened read-only and looked at.",
          )}
        </p>
        <div>
          <Button
            variant="primary"
            icon="refresh"
            disabled={!ready}
            busy={test.isPending}
            onClick={() => test.mutate(undefined)}
          >
            {t("Test the connections")}
          </Button>
        </div>
        {plan && tests ? <TestResults plan={plan} results={tests} /> : null}
        {tests ? (
          <ProwlarrFound
            tests={tests}
            drafts={drafts}
            onAdd={(url) =>
              change([...drafts, { ...newDraft("prowlarr"), url }])
            }
          />
        ) : null}
      </Step>

      <Step number={3} title={t("Dry run")} done={dryRunDone}>
        <p className="text-sm text-ink-muted">
          {t(
            "Reads everything and reports what would be imported, merged and skipped, and which settings have no place here, without changing anything.",
          )}
        </p>
        {running && status.progress?.dryRun ? (
          <ProgressPanel progress={status.progress} />
        ) : null}
        <Switch
          label={t("Import everything again")}
          help={t(
            "For a later import. Off, it takes over what is new or was changed at the installs, and what you changed or removed in Mediarr stays as it is. On, it writes everything over that again and brings removed titles and settings back.",
          )}
          checked={overwrite}
          onChange={(next) => {
            setOverwrite(next);
            setDryRunFrom(null);
          }}
        />
        <div>
          <Button
            variant="primary"
            icon="search"
            disabled={!allAnswered || running}
            busy={start.isPending && start.variables}
            onClick={() => start.mutate(true)}
          >
            {t("Start the dry run")}
          </Button>
        </div>
      </Step>

      <Step number={4} title={t("Import")} done={false}>
        <p className="text-sm text-ink-muted">
          {t(
            "Imports what the dry run reported. Files stay where they are and are adopted as they are: nothing is moved, renamed or downloaded again. Importing again later adds what is new and takes over what was changed at the installs; what you changed or removed in Mediarr stays as it is. Before it starts, this instance is put into safe mode, and stays so until you lift it.",
          )}
        </p>
        {running && status.progress && !status.progress.dryRun ? (
          <ProgressPanel progress={status.progress} />
        ) : null}
        <div>
          <Button
            variant="primary"
            icon="download"
            disabled={!dryRunDone || running}
            busy={start.isPending && !start.variables}
            onClick={() => setConfirming(true)}
          >
            {t("Import")}
          </Button>
        </div>
      </Step>

      <Step number={5} title={t("Reports and history")} done={false}>
        <History selected={selected} onSelect={setPicked} />
      </Step>

      <ConfirmDialog
        open={confirming}
        title={t("Import from these installs?")}
        confirmLabel={t("Import")}
        busy={start.isPending}
        onConfirm={() => start.mutate(false)}
        onClose={() => setConfirming(false)}
      >
        {t(
          "{sources} are read once more and what they hold is added to Mediarr. This instance is put into safe mode first and stays in safe mode until you lift it from the command line with mediarr lift-safe-mode.",
          {
            sources: plan
              ? plan.sources.map((source) => source.key).join(", ")
              : "",
          },
        )}
      </ConfirmDialog>
    </div>
  );
}

export function MigrationPage() {
  const status = useQuery(migrationStatusQuery());
  const live = useQuery(migrationLiveSourcesQuery());
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        {t(
          "Brings over the library, settings and history of existing Radarr, Sonarr, Lidarr, Prowlarr, Bazarr and Jellyseerr or Overseerr installs. The same can be done with the mediarr migrate command while Mediarr is stopped.",
        )}
      </p>
      <QueryView
        query={status}
        loading={t("Loading the importer")}
        failure={t("The importer could not be loaded.")}
      >
        {(state) => (
          <div className="flex flex-col gap-6">
            {state.safeMode ? (
              <Banner tone="ok" title={t("Safe mode is on")}>
                {t(
                  "Imports can run. Nothing outside the data directory is changed, and download clients and media servers are not told to do anything.",
                )}
              </Banner>
            ) : (
              <Banner
                tone="warn"
                title={t("An import puts this instance into safe mode")}
              >
                {t(
                  "It stays in safe mode after the import, so that what was imported cannot change real files or programs until you have looked at it and lifted safe mode yourself.",
                )}
              </Banner>
            )}
            {state.runningCommand !== null && state.progress === null ? (
              <Banner tone="warn" title={t("A run is going on")}>
                {t(
                  "It was started elsewhere; its report appears in the history when it ends.",
                )}
              </Banner>
            ) : null}
            <Wizard status={state} live={live.data ?? []} />
          </div>
        )}
      </QueryView>
    </>
  );
}
