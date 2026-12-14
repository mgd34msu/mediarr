import { useQueries, useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import {
  ACTION_LABEL,
  ACTIONS_OF,
  DELETING,
  draftOf,
  KIND_LABEL,
  maintenanceRulesQuery,
  maintenanceRunQuery,
  maintenanceRunsQuery,
  maintenanceStatusQuery,
  newRule,
  OUTCOME_LABEL,
  RUN_PAGE_SIZE,
  type RuleDraft,
  type RunView,
} from "@/lib/maintenance";
import { downloadClientsQuery, libraryQuery, rootFoldersQuery, tagListQuery, titleQuery, withQuery } from "@/lib/queries";
import type {
  MaintenanceAction,
  MaintenanceOutcome,
  MaintenanceRule,
  MaintenanceRuleKind,
  MaintenanceRunDetail,
  MaintenanceRunSummary,
  MaintenanceStatus,
  Page,
  QualityProfile,
  UserView,
} from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState, type Tone } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";

interface Option {
  value: number | string;
  label: string;
}

const OUTCOME_TONE: Record<MaintenanceOutcome, Tone> = {
  wouldAct: "accent",
  acted: "ok",
  failed: "danger",
  waiting: "neutral",
  excluded: "neutral",
  refused: "warn",
};

/** A number field that may be left empty, for conditions that are off when empty. */
function OptionalNumber({ label, help, value, onChange, min = 0, step = "1" }: { label: string; help?: ReactNode; value: number | null; onChange: (value: number | null) => void; min?: number; step?: string }) {
  return (
    <TextField
      label={label}
      help={help}
      type="number"
      inputMode="decimal"
      min={min}
      step={step}
      value={value ?? ""}
      placeholder="Off"
      onChange={(event) => {
        const text = event.target.value;
        const number = Number(text);
        onChange(text === "" || !Number.isFinite(number) ? null : number);
      }}
    />
  );
}

/** Picks any number of options; none picked usually means "any". */
function ChoiceList({ legend, help, options, selected, onChange }: { legend: string; help?: string; options: Option[]; selected: (number | string)[]; onChange: (selected: (number | string)[]) => void }) {
  if (options.length === 0) return null;
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">{legend}</legend>
      {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
      <div className="flex flex-wrap gap-x-4 gap-y-2">
        {options.map((option) => (
          <label key={option.value} className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="size-4 shrink-0 accent-(--color-accent)"
              checked={selected.includes(option.value)}
              onChange={(event) => onChange(event.target.checked ? [...selected, option.value] : selected.filter((item) => item !== option.value))}
            />
            {option.label}
          </label>
        ))}
      </div>
    </fieldset>
  );
}

function numbers(list: (number | string)[]): number[] {
  return list.filter((item): item is number => typeof item === "number");
}

function strings(list: (number | string)[]): string[] {
  return list.filter((item): item is string => typeof item === "string");
}

/** A title kept out of the rule, by name. */
function ExcludedTitle({ id, onRemove }: { id: number; onRemove: () => void }) {
  const title = useQuery(titleQuery(id));
  const name = title.data ? `${title.data.name}${title.data.year ? ` (${title.data.year})` : ""}` : `Title ${id}`;
  return (
    <li className="flex items-center justify-between gap-2 text-sm">
      <span className="wrap-anywhere">{name}</span>
      <IconButton icon="close" label={`No longer exclude ${name}`} onClick={onRemove} />
    </li>
  );
}

function TitleExclusions({ mediaTypes, ids, onChange }: { mediaTypes: Option[]; ids: number[]; onChange: (ids: number[]) => void }) {
  const [mediaType, setMediaType] = useState(String(mediaTypes[0]?.value ?? ""));
  const [search, setSearch] = useState("");
  const found = useQuery({ ...libraryQuery(mediaType, { page: 1, search }), enabled: mediaType !== "" && search.trim().length >= 2 });
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">Titles never touched</legend>
      {ids.length > 0 ? (
        <ul className="flex flex-col gap-1">
          {ids.map((id) => (
            <ExcludedTitle key={id} id={id} onRemove={() => onChange(ids.filter((item) => item !== id))} />
          ))}
        </ul>
      ) : null}
      <div className="grid gap-2 sm:grid-cols-[auto_1fr]">
        <SelectField label="Media type" value={mediaType} onChange={(event) => setMediaType(event.target.value)}>
          {mediaTypes.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        <TextField label="Find a title to exclude" value={search} onChange={(event) => setSearch(event.target.value)} autoComplete="off" />
      </div>
      {found.data && search.trim().length >= 2 ? (
        <ul className="flex flex-col gap-1">
          {found.data.records
            .filter((title) => !ids.includes(title.id))
            .slice(0, 8)
            .map((title) => (
              <li key={title.id}>
                <Button
                  icon="plus"
                  onClick={() => {
                    onChange([...ids, title.id]);
                    setSearch("");
                  }}
                >
                  {title.name}
                  {title.year ? ` (${title.year})` : ""}
                </Button>
              </li>
            ))}
        </ul>
      ) : null}
    </fieldset>
  );
}

function RuleForm({ rule, kind, status, onClose }: { rule: MaintenanceRule | null; kind: MaintenanceRuleKind; status: MaintenanceStatus; onClose: () => void }) {
  const [draft, setDraft] = useState<RuleDraft>(rule ? draftOf(rule.rule) : newRule(kind));
  const tags = useQuery(tagListQuery());
  const roots = useQuery(rootFoldersQuery());
  const clients = useQuery(downloadClientsQuery());
  const users = useQuery({
    queryKey: ["user", "list", "maintenance"],
    queryFn: ({ signal }) => apiGet<Page<UserView>>(withQuery("/user", { page: 1, pageSize: 1000 }), signal),
    enabled: draft.kind === "cleanup",
  });
  const profileQueries = useQueries({
    queries: status.mediaTypes.map((type) => ({
      queryKey: ["qualityProfile", "list", type.mediaType],
      queryFn: ({ signal }: { signal: AbortSignal }) => apiGet<QualityProfile[]>(`/qualityprofile?mediaType=${encodeURIComponent(type.mediaType)}`, signal),
    })),
  });
  const save = useAction(() => (rule ? apiPut<MaintenanceRule>(`/maintenance/rule/${rule.id}`, draft) : apiPost<MaintenanceRule>("/maintenance/rule", draft)), {
    refresh: ["maintenanceRule"],
    done: (saved) => `${saved.rule.name} was saved${saved.rule.dryRun ? "; it only reports what it would do" : ""}`,
    failed: "The rule was not saved.",
    onDone: onClose,
  });
  const set = <K extends keyof RuleDraft>(key: K, value: RuleDraft[K]) => setDraft((current) => ({ ...current, [key]: value }));
  const stalled = draft.stalled;
  const cleanup = draft.cleanup;
  const setStalled = (change: Partial<RuleDraft["stalled"]>) => set("stalled", { ...stalled, ...change });
  const setCleanup = (change: Partial<RuleDraft["cleanup"]>) => set("cleanup", { ...cleanup, ...change });
  const setFilters = (change: Partial<RuleDraft["filters"]>) => set("filters", { ...draft.filters, ...change });
  const setExclusions = (change: Partial<RuleDraft["exclusions"]>) => set("exclusions", { ...draft.exclusions, ...change });

  const tagOptions: Option[] = (tags.data ?? []).map((tag) => ({ value: tag.id, label: tag.label }));
  const mediaTypeOptions: Option[] = status.mediaTypes.map((type) => ({ value: type.mediaType, label: type.label }));
  const rootOptions: Option[] = (roots.data ?? []).map((root) => ({ value: root.id, label: root.name || root.path }));
  const profileOptions: Option[] = profileQueries.flatMap((query) => (query.data ?? []).map((profile) => ({ value: profile.id, label: `${profile.name} (${profile.mediaType})` })));
  const clientOptions: Option[] = (clients.data ?? []).map((client) => ({ value: client.id, label: client.name }));
  const userOptions: Option[] = (users.data?.records ?? []).map((user) => ({ value: user.id, label: user.displayName || user.username }));
  const deletes = draft.actions.some((action) => DELETING.has(action));
  const ready = draft.name.trim() !== "" && draft.actions.length > 0;
  const formId = "maintenance-rule-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };

  return (
    <Dialog
      open
      title={rule ? `Edit ${rule.rule.name}` : `New ${KIND_LABEL[kind].toLowerCase()} rule`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            Save
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-6">
        <section className="flex flex-col gap-4" aria-label="Rule">
          <TextField label="Name" value={draft.name} onChange={(event) => set("name", event.target.value)} required maxLength={200} />
          <Switch label="Enabled" help="Runs on its schedule." checked={draft.enabled} onChange={(value) => set("enabled", value)} />
          <Switch
            label="Dry run"
            help="Only reports what it would do. Turn this off once the reports show what you expect."
            checked={draft.dryRun}
            onChange={(value) => set("dryRun", value)}
          />
          {!draft.dryRun && deletes && status.safeMode ? (
            <Banner tone="warn" title="Safe mode is on">
              This rule deletes, so while safe mode is on its runs are refused and only say what they would have done.
            </Banner>
          ) : null}
          <div className="grid gap-4 sm:grid-cols-2">
            <TextField
              label="Run every (minutes)"
              type="number"
              min={5}
              max={43200}
              value={draft.intervalMinutes}
              onChange={(event) => set("intervalMinutes", Number(event.target.value) || 0)}
            />
            <TextField
              label="Grace period (hours)"
              help="How long something must keep matching before anything is done to it."
              type="number"
              min={0}
              value={draft.graceHours}
              onChange={(event) => set("graceHours", Number(event.target.value) || 0)}
            />
          </div>
        </section>

        <section className="flex flex-col gap-4" aria-label="Conditions">
          <h3 className="font-semibold">Conditions</h3>
          <SelectField label="Matches when" value={draft.combine} onChange={(event) => set("combine", event.target.value === "any" ? "any" : "all")}>
            <option value="all">every condition that is set holds</option>
            <option value="any">any condition that is set holds</option>
          </SelectField>
          {draft.kind === "stalled" ? (
            <div className="grid gap-4 sm:grid-cols-2">
              <OptionalNumber label="No progress for (minutes)" value={stalled.noProgressMinutes} onChange={(value) => setStalled({ noProgressMinutes: value })} min={1} />
              <OptionalNumber label="No seeds or peers for (minutes)" value={stalled.noPeersMinutes} onChange={(value) => setStalled({ noPeersMinutes: value })} min={1} />
              <OptionalNumber label="Stuck fetching metadata for (minutes)" value={stalled.metadataMinutes} onChange={(value) => setStalled({ metadataMinutes: value })} min={1} />
              <OptionalNumber label="Slower than (KiB/s)" value={stalled.slowBelowKib} onChange={(value) => setStalled({ slowBelowKib: value })} min={1} />
              <TextField
                label="Speed averaged over (minutes)"
                type="number"
                min={1}
                value={stalled.slowMinutes}
                disabled={stalled.slowBelowKib === null}
                onChange={(event) => setStalled({ slowMinutes: Number(event.target.value) || 0 })}
              />
              <Switch label="Import failed" help="Finished, but the import is blocked or failed." checked={stalled.failedImport} onChange={(value) => setStalled({ failedImport: value })} />
            </div>
          ) : (
            <div className="grid gap-4 sm:grid-cols-2">
              <OptionalNumber label="Added more than (days) ago" value={cleanup.addedDays} onChange={(value) => setCleanup({ addedDays: value })} />
              <SelectField
                label="Watched"
                help={status.watchStatus ? "By the users of the media servers that sync watch status." : "No media server syncs watch status, so this never matches."}
                value={cleanup.watchedBy ?? ""}
                onChange={(event) => setCleanup({ watchedBy: event.target.value === "all" ? "all" : event.target.value === "any" ? "any" : null })}
              >
                <option value="">Does not matter</option>
                <option value="all">Watched by every user</option>
                <option value="any">Watched by any user</option>
              </SelectField>
              <OptionalNumber label="Not watched for (days)" value={cleanup.unwatchedDays} onChange={(value) => setCleanup({ unwatchedDays: value })} />
              <OptionalNumber label="Larger than (GiB)" value={cleanup.sizeAboveGib} onChange={(value) => setCleanup({ sizeAboveGib: value })} step="any" />
              <OptionalNumber label="Smaller than (GiB)" value={cleanup.sizeBelowGib} onChange={(value) => setCleanup({ sizeBelowGib: value })} step="any" />
              <TextField
                label="Has a file in one of these qualities"
                help="Quality names, separated by commas: HDTV-720p, DVD"
                value={cleanup.qualities.join(", ")}
                onChange={(event) => setCleanup({ qualities: event.target.value.split(",").map((part) => part.trimStart()) })}
                onBlur={() => setCleanup({ qualities: cleanup.qualities.map((part) => part.trim()).filter((part) => part !== "") })}
              />
              <SelectField
                label="Rating source"
                value={cleanup.rating?.source ?? ""}
                onChange={(event) => setCleanup({ rating: event.target.value === "" ? null : { source: event.target.value, below: cleanup.rating?.below ?? null, above: cleanup.rating?.above ?? null } })}
              >
                <option value="">Rating does not matter</option>
                <option value="imdb">IMDb</option>
                <option value="tmdb">TMDb</option>
                <option value="trakt">Trakt</option>
                <option value="metacritic">Metacritic</option>
                <option value="rottenTomatoes">Rotten Tomatoes</option>
              </SelectField>
              {cleanup.rating ? (
                <div className="grid grid-cols-2 gap-2">
                  <OptionalNumber label="Rated below" value={cleanup.rating.below} step="any" onChange={(value) => cleanup.rating && setCleanup({ rating: { ...cleanup.rating, below: value } })} />
                  <OptionalNumber label="Rated above" value={cleanup.rating.above} step="any" onChange={(value) => cleanup.rating && setCleanup({ rating: { ...cleanup.rating, above: value } })} />
                </div>
              ) : null}
              <div className="sm:col-span-2">
                <ChoiceList legend="Requested by" options={userOptions} selected={cleanup.requestedBy} onChange={(selected) => setCleanup({ requestedBy: numbers(selected) })} />
              </div>
              <div className="sm:col-span-2">
                <ChoiceList legend="Carries one of these tags" options={tagOptions} selected={cleanup.tags} onChange={(selected) => setCleanup({ tags: numbers(selected) })} />
              </div>
            </div>
          )}
        </section>

        <section className="flex flex-col gap-4" aria-label="Filters">
          <h3 className="font-semibold">Filters</h3>
          <ChoiceList legend="Media types" help="None picked: every one." options={mediaTypeOptions} selected={draft.filters.mediaTypes} onChange={(selected) => setFilters({ mediaTypes: strings(selected) })} />
          <ChoiceList legend="Only with one of these tags" help="None picked: any." options={tagOptions} selected={draft.filters.includeTags} onChange={(selected) => setFilters({ includeTags: numbers(selected) })} />
          <ChoiceList legend="Never with these tags" options={tagOptions} selected={draft.filters.excludeTags} onChange={(selected) => setFilters({ excludeTags: numbers(selected) })} />
          <ChoiceList legend="Only in these root folders" options={rootOptions} selected={draft.filters.rootFolders} onChange={(selected) => setFilters({ rootFolders: numbers(selected) })} />
          <ChoiceList legend="Only with these quality profiles" options={profileOptions} selected={draft.filters.profiles} onChange={(selected) => setFilters({ profiles: numbers(selected) })} />
          <SelectField
            label="Monitored"
            value={draft.filters.monitored === null || draft.filters.monitored === undefined ? "" : String(draft.filters.monitored)}
            onChange={(event) => setFilters({ monitored: event.target.value === "" ? null : event.target.value === "true" })}
          >
            <option value="">Monitored or not</option>
            <option value="true">Only monitored titles</option>
            <option value="false">Only unmonitored titles</option>
          </SelectField>
          {draft.kind === "stalled" ? (
            <ChoiceList legend="Only these download clients" options={clientOptions} selected={draft.filters.downloadClients} onChange={(selected) => setFilters({ downloadClients: numbers(selected) })} />
          ) : null}
        </section>

        <section className="flex flex-col gap-4" aria-label="Exclusions">
          <h3 className="font-semibold">Exclusions</h3>
          <Switch
            label="Keep titles with an open request"
            help="Pending, approved or partly available requests."
            checked={draft.exclusions.activeRequests}
            onChange={(value) => setExclusions({ activeRequests: value })}
          />
          <OptionalNumber label="Keep titles requested in the last (days)" value={draft.exclusions.requestedWithinDays} onChange={(value) => setExclusions({ requestedWithinDays: value })} />
          <ChoiceList legend="Keep titles with these tags" options={tagOptions} selected={draft.exclusions.tagIds} onChange={(selected) => setExclusions({ tagIds: numbers(selected) })} />
          {mediaTypeOptions.length > 0 ? <TitleExclusions mediaTypes={mediaTypeOptions} ids={draft.exclusions.titleIds} onChange={(ids) => setExclusions({ titleIds: ids })} /> : null}
        </section>

        <section className="flex flex-col gap-4" aria-label="Actions">
          <h3 className="font-semibold">Actions</h3>
          <ChoiceList
            legend="What the rule does"
            options={ACTIONS_OF[draft.kind].map((action) => ({ value: action, label: ACTION_LABEL[action] }))}
            selected={draft.actions}
            onChange={(selected) => set("actions", strings(selected) as MaintenanceAction[])}
          />
          {draft.actions.includes("deleteFiles") && !status.recycleBin ? (
            <Banner tone="warn" title="No recycle bin is set">
              Deleting files needs a recycle bin, so that they can be got back. Set one in Media management; until then this action fails.
            </Banner>
          ) : null}
          {draft.actions.includes("deleteTitle") ? (
            <Switch
              label="Add an import list exclusion"
              help="Keeps import lists from adding a deleted title again."
              checked={draft.addImportExclusion}
              onChange={(value) => set("addImportExclusion", value)}
            />
          ) : null}
        </section>
      </form>
    </Dialog>
  );
}

function RunDetail({ id }: { id: number }) {
  const detail = useQuery(maintenanceRunQuery(id));
  return (
    <QueryView query={detail} loading="Loading the run" failure="The run could not be loaded." compact>
      {(data: MaintenanceRunDetail) =>
        data.items.length === 0 ? (
          <p className="text-sm text-ink-muted">Nothing matched.</p>
        ) : (
          <ul className="flex flex-col gap-2 text-sm">
            {data.items.map((item) => (
              <li key={item.id} className="rounded-lg border border-line p-2">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge tone={OUTCOME_TONE[item.outcome]}>{OUTCOME_LABEL[item.outcome]}</Badge>
                  <span className="font-medium wrap-anywhere">{item.name}</span>
                </div>
                {item.reasons.length > 0 ? <p className="mt-1 text-ink-muted">{item.reasons.join("; ")}</p> : null}
                {item.note ? <p className="mt-1 text-ink-muted">{item.note}</p> : null}
                {item.actions.length > 0 ? (
                  <ul className="mt-1 flex flex-wrap gap-2">
                    {item.actions.map((action) => (
                      <li key={action.action}>
                        <Badge tone={action.ok ? "neutral" : "danger"}>
                          {ACTION_LABEL[action.action]}
                          {action.message ? `: ${action.message}` : ""}
                        </Badge>
                      </li>
                    ))}
                  </ul>
                ) : null}
              </li>
            ))}
          </ul>
        )
      }
    </QueryView>
  );
}

function RunRow({ run }: { run: MaintenanceRunSummary }) {
  const [open, setOpen] = useState(false);
  const tone: Tone = run.status === "failed" ? "danger" : run.status === "refused" ? "warn" : run.dryRun ? "accent" : "ok";
  return (
    <li className="flex flex-col gap-2 px-4 py-3">
      <button type="button" className="flex flex-wrap items-center gap-3 text-left" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="font-medium">{run.ruleName}</span>
        <Badge tone={tone}>{run.status === "refused" ? "Refused" : run.status === "failed" ? "Failed" : run.dryRun ? "Dry run" : "Run"}</Badge>
        <span className="text-sm text-ink-muted">{formatDateTime(run.startedAt)}</span>
        <Badge>{run.trigger}</Badge>
        <span className="min-w-0 flex-1 text-sm text-ink-muted">{run.message}</span>
      </button>
      {open ? <RunDetail id={run.id} /> : null}
    </li>
  );
}

function Runs({ rules, ruleId, onRule }: { rules: MaintenanceRule[]; ruleId: number | undefined; onRule: (id: number | undefined) => void }) {
  const [view, setView] = useState<RunView>({ page: 1, dryRun: "" });
  const current: RunView = { ...view, ...(ruleId === undefined ? {} : { ruleId }) };
  const runs = useQuery(maintenanceRunsQuery(current));
  const [clearing, setClearing] = useState(false);
  const clear = useAction(() => apiDelete(withQuery("/maintenance/run", { ruleId })), {
    refresh: ["maintenanceRun"],
    done: () => "The runs were deleted",
    failed: "The runs were not deleted.",
    onDone: () => setClearing(false),
  });
  return (
    <section aria-labelledby="maintenance-runs-heading" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <h2 id="maintenance-runs-heading" className="text-lg font-semibold">
          Reports and history
        </h2>
        <div className="flex flex-wrap items-end gap-2">
          <SelectField label="Rule" value={ruleId === undefined ? "" : String(ruleId)} onChange={(event) => onRule(event.target.value === "" ? undefined : Number(event.target.value))}>
            <option value="">Every rule</option>
            {rules.map((rule) => (
              <option key={rule.id} value={rule.id}>
                {rule.rule.name}
              </option>
            ))}
          </SelectField>
          <SelectField
            label="Runs"
            value={view.dryRun}
            onChange={(event) => setView({ page: 1, dryRun: event.target.value === "true" ? "true" : event.target.value === "false" ? "false" : "" })}
          >
            <option value="">Dry runs and real runs</option>
            <option value="true">Dry-run reports</option>
            <option value="false">Real runs</option>
          </SelectField>
          <Button icon="trash" onClick={() => setClearing(true)}>
            Delete these runs
          </Button>
        </div>
      </div>
      <QueryView query={runs} loading="Loading runs" failure="The runs could not be loaded.">
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="history" title="No run yet">
              Each run is kept here: what a dry run would do, and what a real run did.
            </EmptyState>
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {page.records.map((run) => (
                  <RunRow key={run.id} run={run} />
                ))}
              </ul>
              <Pagination page={view.page} pageSize={RUN_PAGE_SIZE} total={page.total} onPage={(next) => setView({ ...view, page: next })} />
            </>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={clearing}
        title="Delete these runs?"
        confirmLabel="Delete runs"
        destructive
        busy={clear.isPending}
        onConfirm={() => clear.mutate(undefined)}
        onClose={() => setClearing(false)}
      >
        {ruleId === undefined ? "Every stored run of every rule is deleted." : "Every stored run of this rule is deleted."} The rules stay.
      </ConfirmDialog>
    </section>
  );
}

function RuleRow({ view, status, onEdit, onRemove, onReports }: { view: MaintenanceRule; status: MaintenanceStatus; onEdit: () => void; onRemove: () => void; onReports: () => void }) {
  const [confirmReal, setConfirmReal] = useState(false);
  const rule = { ...view, rule: draftOf(view.rule) };
  const run = useAction((dryRun: boolean) => apiPost<MaintenanceRunDetail>(`/maintenance/rule/${rule.id}/run`, { dryRun }), {
    refresh: ["maintenanceRule", "maintenanceRun", "queue", "title"],
    done: (detail) => `${rule.rule.name}: ${detail.run.message}`,
    failed: `${rule.rule.name} did not run.`,
    onDone: () => {
      setConfirmReal(false);
      onReports();
    },
  });
  const deletes = rule.rule.actions.some((action) => DELETING.has(action));
  const refused = deletes && status.safeMode;
  return (
    <li className="flex flex-col gap-2 px-4 py-3" data-testid="maintenance-rule">
      <div className="flex flex-wrap items-center gap-2">
        <span className="font-medium">{rule.rule.name}</span>
        <Badge>{KIND_LABEL[rule.rule.kind]}</Badge>
        {rule.rule.enabled ? null : <Badge tone="warn">Disabled</Badge>}
        {rule.rule.dryRun ? <Badge tone="accent">Dry run</Badge> : <Badge tone={deletes ? "danger" : "ok"}>Acts</Badge>}
        <span className="flex-1" />
        <Button busy={run.isPending} onClick={() => run.mutate(true)}>
          Dry run now
        </Button>
        <Button disabled={refused} busy={run.isPending} onClick={() => setConfirmReal(true)} title={refused ? "Safe mode is on: this rule deletes, so only dry runs are done" : undefined}>
          Run now
        </Button>
        <IconButton icon="edit" label={`Edit ${rule.rule.name}`} onClick={onEdit} />
        <IconButton icon="trash" label={`Delete ${rule.rule.name}`} onClick={onRemove} />
      </div>
      <p className="text-sm text-ink-muted">
        {rule.rule.actions.map((action) => ACTION_LABEL[action]).join(", ")}. Every {rule.rule.intervalMinutes} minutes
        {rule.rule.graceHours > 0 ? `, after a grace period of ${rule.rule.graceHours} hours` : ""}.
        {rule.nextRunAt && rule.rule.enabled ? ` Next run ${formatRelative(rule.nextRunAt)}.` : ""}
      </p>
      {rule.lastRun ? (
        <button type="button" className="text-left text-sm" onClick={onReports}>
          <span className="text-ink-muted">Last run {formatRelative(rule.lastRun.startedAt)}: </span>
          {rule.lastRun.message}
        </button>
      ) : null}
      <ConfirmDialog
        open={confirmReal}
        title={`Run ${rule.rule.name} for real?`}
        confirmLabel="Run now"
        destructive={deletes}
        busy={run.isPending}
        onConfirm={() => run.mutate(false)}
        onClose={() => setConfirmReal(false)}
      >
        The rule acts on everything it matches that is past its grace period and not excluded: {rule.rule.actions.map((action) => ACTION_LABEL[action].toLowerCase()).join(", ")}. A dry run shows
        what that is first.
      </ConfirmDialog>
    </li>
  );
}

export function MaintenanceRulesPage() {
  const status = useQuery(maintenanceStatusQuery());
  const rules = useQuery(maintenanceRulesQuery());
  const [editing, setEditing] = useState<{ rule: MaintenanceRule | null; kind: MaintenanceRuleKind } | null>(null);
  const [removing, setRemoving] = useState<MaintenanceRule | null>(null);
  const [reportsOf, setReportsOf] = useState<number | undefined>(undefined);
  const remove = useAction((rule: MaintenanceRule) => apiDelete(`/maintenance/rule/${rule.id}`), {
    refresh: ["maintenanceRule"],
    done: (_, rule) => `${rule.rule.name} was deleted`,
    failed: "The rule was not deleted.",
    onDone: () => setRemoving(null),
  });
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        Rules that deal with downloads that do not get anywhere, and clean up the library by age, watching, size, quality, rating, requests and tags. A new rule only reports what it would do
        until its dry run is turned off. Files go to the recycle bin.
      </p>
      <QueryView query={status} loading="Loading maintenance rules" failure="The maintenance rules could not be loaded.">
        {(state) => (
          <div className="flex flex-col gap-8">
            {state.safeMode ? (
              <Banner tone="warn" title="Safe mode is on">
                Rules that remove downloads, delete files or titles, or change media server collections only do dry runs.
              </Banner>
            ) : null}
            {!state.recycleBin ? (
              <Banner tone="warn" title="No recycle bin is set">
                Cleanup rules that delete files fail until a recycle bin is set in Media management.
              </Banner>
            ) : null}
            <QueryView query={rules} loading="Loading rules" failure="The rules could not be loaded.">
              {(list) => (
                <>
                  <section aria-labelledby="maintenance-rules-heading" className="flex flex-col gap-3">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <h2 id="maintenance-rules-heading" className="text-lg font-semibold">
                        Rules
                      </h2>
                      <div className="flex gap-2">
                        <Button icon="plus" onClick={() => setEditing({ rule: null, kind: "stalled" })}>
                          Stalled-download rule
                        </Button>
                        <Button icon="plus" onClick={() => setEditing({ rule: null, kind: "cleanup" })}>
                          Cleanup rule
                        </Button>
                      </div>
                    </div>
                    {list.length === 0 ? (
                      <EmptyState icon="tasks" title="No rule yet">
                        Add a rule for stalled downloads or for cleaning up the library. It starts as a dry run.
                      </EmptyState>
                    ) : (
                      <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                        {list.map((rule) => (
                          <RuleRow
                            key={rule.id}
                            view={rule}
                            status={state}
                            onEdit={() => setEditing({ rule, kind: rule.rule.kind })}
                            onRemove={() => setRemoving(rule)}
                            onReports={() => setReportsOf(rule.id)}
                          />
                        ))}
                      </ul>
                    )}
                  </section>
                  <Runs rules={list} ruleId={reportsOf} onRule={setReportsOf} />
                </>
              )}
            </QueryView>
            {editing ? <RuleForm rule={editing.rule} kind={editing.kind} status={state} onClose={() => setEditing(null)} /> : null}
          </div>
        )}
      </QueryView>
      <ConfirmDialog
        open={removing !== null}
        title="Delete this rule?"
        confirmLabel="Delete rule"
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {removing?.rule.name} no longer runs. Its reports and history stay.
      </ConfirmDialog>
    </>
  );
}
