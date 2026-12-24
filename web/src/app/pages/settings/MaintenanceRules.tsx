import { useQueries, useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import { rootFolderLabel } from "@/lib/library";
import {
  ACTION_LABEL,
  ACTIONS_OF,
  DELETING,
  draftOf,
  KIND_LABEL,
  maintenanceRulesQuery,
  maintenanceRunItems,
  maintenanceRunsQuery,
  maintenanceStatusQuery,
  newRule,
  OUTCOME_LABEL,
  type RuleDraft,
  type RunView,
} from "@/lib/maintenance";
import { usePagedRows } from "@/lib/paged";
import { downloadClientsQuery, libraryQuery, rootFoldersQuery, tagListQuery, titleQuery, withQuery } from "@/lib/queries";
import type {
  MaintenanceAction,
  MaintenanceOutcome,
  MaintenanceRule,
  MaintenanceRuleKind,
  MaintenanceRunDetail,
  MaintenanceRunItem,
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
import { VirtualList } from "@/ui/VirtualList";
import { t } from "@/lib/i18n";
import { ChoiceList, type Option } from "./ChoiceList";
import { NumberField } from "./NumberField";
import { keepEnter } from "./inputs";

/** The sources whose ratings the metadata stores with titles. */
const RATING_SOURCES = [
  { value: "tmdb", label: t("TMDb (films and series)") },
  { value: "tvmaze", label: t("TVmaze (series)") },
];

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
      placeholder={t("Off")}
      onChange={(event) => {
        const text = event.target.value;
        const number = Number(text);
        onChange(text === "" || !Number.isFinite(number) ? null : number);
      }}
    />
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
  const name = title.data ? `${title.data.name}${title.data.year ? ` (${title.data.year})` : ""}` : t("Title {id}", { id });
  return (
    <li className="flex items-center justify-between gap-2 text-sm">
      <span className="wrap-anywhere">{name}</span>
      <IconButton icon="close" label={t("No longer exclude {name}", { name })} onClick={onRemove} />
    </li>
  );
}

function TitleExclusions({ mediaTypes, ids, onChange }: { mediaTypes: Option[]; ids: number[]; onChange: (ids: number[]) => void }) {
  const [mediaType, setMediaType] = useState(String(mediaTypes[0]?.value ?? ""));
  const [search, setSearch] = useState("");
  const found = useQuery({ ...libraryQuery(mediaType, { page: 1, search }), enabled: mediaType !== "" && search.trim().length >= 2 });
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">{t("Titles never touched")}</legend>
      {ids.length > 0 ? (
        <ul className="flex flex-col gap-1">
          {ids.map((id) => (
            <ExcludedTitle key={id} id={id} onRemove={() => onChange(ids.filter((item) => item !== id))} />
          ))}
        </ul>
      ) : null}
      <div className="grid gap-2 sm:grid-cols-[auto_1fr]">
        <SelectField label={t("Media type")} value={mediaType} onChange={(event) => setMediaType(event.target.value)}>
          {mediaTypes.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        <TextField label={t("Find a title to exclude")} value={search} onChange={(event) => setSearch(event.target.value)} onKeyDown={keepEnter} autoComplete="off" />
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
    done: (saved) => (saved.rule.dryRun ? t("{name} was saved; it only reports what it would do", { name: saved.rule.name }) : t("{name} was saved", { name: saved.rule.name })),
    failed: t("The rule was not saved."),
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
  const rootList = roots.data ?? [];
  const rootOptions: Option[] = rootList.map((root) => ({ value: root.id, label: rootFolderLabel(root, rootList) }));
  const profileOptions: Option[] = profileQueries.flatMap((query) => (query.data ?? []).map((profile) => ({ value: profile.id, label: `${profile.name} (${profile.mediaType})` })));
  const clientOptions: Option[] = (clients.data ?? []).map((client) => ({ value: client.id, label: client.name }));
  const userOptions: Option[] = (users.data?.records ?? []).map((user) => ({ value: user.id, label: user.displayName || user.username }));
  // Nothing takes a removed tag, folder or the like out of the rules that name it, and a rule
  // that filters by one matches nothing: each is listed as removed once all there are is known.
  const goneTag = tags.data ? (id: number | string) => t("Tag {id}, which was removed", { id: String(id) }) : undefined;
  const goneRoot = roots.data ? (id: number | string) => t("Root folder {id}, which was removed", { id: String(id) }) : undefined;
  const goneProfile = profileQueries.length > 0 && profileQueries.every((query) => query.data) ? (id: number | string) => t("Profile {id}, which does not exist", { id: String(id) }) : undefined;
  const goneClient = clients.data ? (id: number | string) => t("Download client {id}, which was removed", { id: String(id) }) : undefined;
  const goneUser = users.data && users.data.records.length >= users.data.total ? (id: number | string) => t("User {id}, who was removed", { id: String(id) }) : undefined;
  const deletes = draft.actions.some((action) => DELETING.has(action));
  const stored = cleanup.rating?.source;
  const unrated = stored && !RATING_SOURCES.some((source) => source.value === stored) ? stored : null;
  const ready = draft.name.trim() !== "" && draft.actions.length > 0;
  const formId = "maintenance-rule-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };

  return (
    <Dialog
      open
      title={rule ? t("Edit {name}", { name: rule.rule.name }) : t("New {kIND_LABEL} rule", { kIND_LABEL: KIND_LABEL[kind].toLowerCase() })}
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
      <form id={formId} onSubmit={submit} className="flex flex-col gap-6">
        <section className="flex flex-col gap-4" aria-label={t("Rule")}>
          <TextField label={t("Name")} value={draft.name} onChange={(event) => set("name", event.target.value)} required maxLength={200} />
          <Switch label={t("Enabled")} help={t("Runs on its schedule.")} checked={draft.enabled} onChange={(value) => set("enabled", value)} />
          <Switch
            label={t("Dry run")}
            help={t("Only reports what it would do. Turn this off once the reports show what you expect.")}
            checked={draft.dryRun}
            onChange={(value) => set("dryRun", value)}
          />
          {!draft.dryRun && deletes && status.safeMode ? (
            <Banner tone="warn" title={t("Safe mode is on")}>
              {t("This rule deletes, so while safe mode is on its runs are refused and only say what they would have done.")}
            </Banner>
          ) : null}
          <div className="grid gap-4 sm:grid-cols-2">
            <NumberField
              label={t("Run every (minutes)")}
              min={5}
              max={43200}
              required
              empty={0}
              value={draft.intervalMinutes}
              onChange={(value) => set("intervalMinutes", value)}
            />
            <NumberField
              label={t("Grace period (hours)")}
              help={t("How long something must keep matching before anything is done to it.")}
              min={0}
              required
              empty={0}
              value={draft.graceHours}
              onChange={(value) => set("graceHours", value)}
            />
          </div>
        </section>

        <section className="flex flex-col gap-4" aria-label={t("Conditions")}>
          <h3 className="font-semibold">{t("Conditions")}</h3>
          <SelectField label={t("Matches when")} value={draft.combine} onChange={(event) => set("combine", event.target.value === "any" ? "any" : "all")}>
            <option value="all">{t("every condition that is set holds")}</option>
            <option value="any">{t("any condition that is set holds")}</option>
          </SelectField>
          {draft.kind === "stalled" ? (
            <div className="grid gap-4 sm:grid-cols-2">
              <OptionalNumber label={t("No progress for (minutes)")} value={stalled.noProgressMinutes} onChange={(value) => setStalled({ noProgressMinutes: value })} min={1} />
              <OptionalNumber label={t("No seeds or peers for (minutes)")} value={stalled.noPeersMinutes} onChange={(value) => setStalled({ noPeersMinutes: value })} min={1} />
              <OptionalNumber label={t("Stuck fetching metadata for (minutes)")} value={stalled.metadataMinutes} onChange={(value) => setStalled({ metadataMinutes: value })} min={1} />
              <OptionalNumber label={t("Slower than (KiB/s)")} value={stalled.slowBelowKib} onChange={(value) => setStalled({ slowBelowKib: value })} min={1} />
              <NumberField
                label={t("Speed averaged over (minutes)")}
                min={1}
                required
                empty={0}
                value={stalled.slowMinutes}
                disabled={stalled.slowBelowKib === null}
                onChange={(value) => setStalled({ slowMinutes: value })}
              />
              <Switch label={t("Import failed")} help={t("Finished, but the import is blocked or failed.")} checked={stalled.failedImport} onChange={(value) => setStalled({ failedImport: value })} />
            </div>
          ) : (
            <div className="grid gap-4 sm:grid-cols-2">
              <OptionalNumber label={t("Added more than (days) ago")} value={cleanup.addedDays} onChange={(value) => setCleanup({ addedDays: value })} />
              <SelectField
                label={t("Watched")}
                help={status.watchStatus ? t("By the users of the media servers that sync watch status.") : t("No media server syncs watch status, so this never matches.")}
                value={cleanup.watchedBy ?? ""}
                onChange={(event) => setCleanup({ watchedBy: event.target.value === "all" ? "all" : event.target.value === "any" ? "any" : null })}
              >
                <option value="">{t("Does not matter")}</option>
                <option value="all">{t("Watched by every user")}</option>
                <option value="any">{t("Watched by any user")}</option>
              </SelectField>
              <OptionalNumber
                label={t("Not watched for (days)")}
                help={
                  status.watchStatus
                    ? t("Counted from the last play, or from the newest file when that is later. A title without files never matches, and none does while the watch history of a media server cannot be read.")
                    : t("No media server syncs watch status, so this never matches.")
                }
                value={cleanup.unwatchedDays}
                onChange={(value) => setCleanup({ unwatchedDays: value })}
              />
              <OptionalNumber label={t("Larger than (GiB)")} value={cleanup.sizeAboveGib} onChange={(value) => setCleanup({ sizeAboveGib: value })} step="any" />
              <OptionalNumber label={t("Smaller than (GiB)")} value={cleanup.sizeBelowGib} onChange={(value) => setCleanup({ sizeBelowGib: value })} step="any" />
              <TextField
                label={t("Has a file in one of these qualities")}
                help={t("Quality names, separated by commas: HDTV-720p, DVD")}
                value={cleanup.qualities.join(", ")}
                onChange={(event) => setCleanup({ qualities: event.target.value.split(",").map((part) => part.trimStart()) })}
                onBlur={() => setCleanup({ qualities: cleanup.qualities.map((part) => part.trim()).filter((part) => part !== "") })}
              />
              <SelectField
                label={t("Rating source")}
                help={t("Rated from 0 to 10. A title without a rating from this source never matches.")}
                error={unrated ? t("No title has a rating from this source, so this condition never holds. Choose another one.") : undefined}
                value={cleanup.rating?.source ?? ""}
                onChange={(event) => setCleanup({ rating: event.target.value === "" ? null : { source: event.target.value, below: cleanup.rating?.below ?? null, above: cleanup.rating?.above ?? null } })}
              >
                <option value="">{t("Rating does not matter")}</option>
                {RATING_SOURCES.map((source) => (
                  <option key={source.value} value={source.value}>
                    {source.label}
                  </option>
                ))}
                {unrated ? <option value={unrated}>{unrated}</option> : null}
              </SelectField>
              {cleanup.rating ? (
                <div className="grid grid-cols-2 gap-2">
                  <OptionalNumber label={t("Rated below")} value={cleanup.rating.below} step="any" onChange={(value) => cleanup.rating && setCleanup({ rating: { ...cleanup.rating, below: value } })} />
                  <OptionalNumber label={t("Rated above")} value={cleanup.rating.above} step="any" onChange={(value) => cleanup.rating && setCleanup({ rating: { ...cleanup.rating, above: value } })} />
                </div>
              ) : null}
              <div className="sm:col-span-2">
                <ChoiceList legend={t("Requested by")} options={userOptions} removed={goneUser} selected={cleanup.requestedBy} onChange={(selected) => setCleanup({ requestedBy: numbers(selected) })} />
              </div>
              <div className="sm:col-span-2">
                <ChoiceList legend={t("Carries one of these tags")} options={tagOptions} removed={goneTag} selected={cleanup.tags} onChange={(selected) => setCleanup({ tags: numbers(selected) })} />
              </div>
            </div>
          )}
        </section>

        <section className="flex flex-col gap-4" aria-label={t("Filters")}>
          <h3 className="font-semibold">{t("Filters")}</h3>
          <ChoiceList legend={t("Media types")} help={t("None picked: every one.")} options={mediaTypeOptions} selected={draft.filters.mediaTypes} onChange={(selected) => setFilters({ mediaTypes: strings(selected) })} />
          <ChoiceList legend={t("Only with one of these tags")} help={t("None picked: any.")} options={tagOptions} removed={goneTag} selected={draft.filters.includeTags} onChange={(selected) => setFilters({ includeTags: numbers(selected) })} />
          <ChoiceList legend={t("Never with these tags")} options={tagOptions} removed={goneTag} selected={draft.filters.excludeTags} onChange={(selected) => setFilters({ excludeTags: numbers(selected) })} />
          <ChoiceList legend={t("Only in these root folders")} options={rootOptions} removed={goneRoot} selected={draft.filters.rootFolders} onChange={(selected) => setFilters({ rootFolders: numbers(selected) })} />
          <ChoiceList legend={t("Only with these quality profiles")} options={profileOptions} removed={goneProfile} selected={draft.filters.profiles} onChange={(selected) => setFilters({ profiles: numbers(selected) })} />
          <SelectField
            label={t("Monitored")}
            value={draft.filters.monitored === null || draft.filters.monitored === undefined ? "" : String(draft.filters.monitored)}
            onChange={(event) => setFilters({ monitored: event.target.value === "" ? null : event.target.value === "true" })}
          >
            <option value="">{t("Monitored or not")}</option>
            <option value="true">{t("Only monitored titles")}</option>
            <option value="false">{t("Only unmonitored titles")}</option>
          </SelectField>
          {draft.kind === "stalled" ? (
            <ChoiceList legend={t("Only these download clients")} options={clientOptions} removed={goneClient} selected={draft.filters.downloadClients} onChange={(selected) => setFilters({ downloadClients: numbers(selected) })} />
          ) : null}
        </section>

        <section className="flex flex-col gap-4" aria-label={t("Exclusions")}>
          <h3 className="font-semibold">{t("Exclusions")}</h3>
          {/* A download of a requested title is there because of the request: rules for downloads deal with it like any other. */}
          {draft.kind === "cleanup" ? (
            <Switch
              label={t("Keep titles with an open request")}
              help={t("Pending, approved or partly available requests.")}
              checked={draft.exclusions.activeRequests}
              onChange={(value) => setExclusions({ activeRequests: value })}
            />
          ) : null}
          <OptionalNumber label={t("Keep titles requested in the last (days)")} value={draft.exclusions.requestedWithinDays} onChange={(value) => setExclusions({ requestedWithinDays: value })} />
          <ChoiceList legend={t("Keep titles with these tags")} options={tagOptions} removed={goneTag} selected={draft.exclusions.tagIds} onChange={(selected) => setExclusions({ tagIds: numbers(selected) })} />
          {mediaTypeOptions.length > 0 ? <TitleExclusions mediaTypes={mediaTypeOptions} ids={draft.exclusions.titleIds} onChange={(ids) => setExclusions({ titleIds: ids })} /> : null}
        </section>

        <section className="flex flex-col gap-4" aria-label={t("Actions")}>
          <h3 className="font-semibold">{t("Actions")}</h3>
          <ChoiceList
            legend={t("What the rule does")}
            options={ACTIONS_OF[draft.kind].map((action) => ({ value: action, label: ACTION_LABEL[action] }))}
            selected={draft.actions}
            onChange={(selected) => set("actions", strings(selected) as MaintenanceAction[])}
          />
          {draft.actions.includes("deleteFiles") && !status.recycleBin ? (
            <Banner tone="warn" title={t("No recycle bin is set")}>
              {t("Deleting files needs a recycle bin, so that they can be got back. Set one in Media management; until then this action fails.")}
            </Banner>
          ) : null}
          {draft.actions.includes("deleteTitle") ? (
            <Switch
              label={t("Add an import list exclusion")}
              help={t("Keeps import lists from adding a deleted title again.")}
              checked={draft.addImportExclusion}
              onChange={(value) => set("addImportExclusion", value)}
            />
          ) : null}
        </section>
      </form>
    </Dialog>
  );
}

function RunItem({ item }: { item: MaintenanceRunItem }) {
  return (
    <div className="rounded-lg border border-line p-2">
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
    </div>
  );
}

function RunDetail({ id }: { id: number }) {
  // A run can have found every title of the library.
  const found = usePagedRows(maintenanceRunItems(id));
  return (
    <QueryView query={found.first} loading={t("Loading the run")} failure={t("The run could not be loaded.")} compact>
      {() =>
        found.total === 0 ? (
          <p className="text-sm text-ink-muted">{t("Nothing matched.")}</p>
        ) : (
          <VirtualList
            label={t("What the run found")}
            count={found.total ?? 0}
            rowAt={found.rowAt}
            onRange={found.setRange}
            rowKey={(item) => item.id}
            render={(item) => <RunItem item={item} />}
            estimate={70}
            resetKey={`run ${id}`}
            className="text-sm"
            itemClassName="pb-2"
          />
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
      <button type="button" className="flex flex-wrap items-center gap-3 text-start" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span className="font-medium">{run.ruleName}</span>
        <Badge tone={tone}>{run.status === "refused" ? t("Refused") : run.status === "failed" ? t("Failed") : run.dryRun ? t("Dry run") : t("Run")}</Badge>
        <span className="text-sm text-ink-muted">{formatDateTime(run.startedAt)}</span>
        <Badge>{run.trigger}</Badge>
        <span className="min-w-0 flex-1 text-sm text-ink-muted">{run.message}</span>
      </button>
      {open ? <RunDetail id={run.id} /> : null}
    </li>
  );
}

/** Whose runs are shown, and which page of them: a page number means nothing for another rule. */
interface Reports {
  ruleId: number | undefined;
  page: number;
}

function Runs({ rules, shown, onShow }: { rules: MaintenanceRule[]; shown: Reports; onShow: (shown: Reports) => void }) {
  const { ruleId, page: pageNumber } = shown;
  const [dryRun, setDryRun] = useState<RunView["dryRun"]>("");
  const current: RunView = { page: pageNumber, dryRun, ...(ruleId === undefined ? {} : { ruleId }) };
  const runs = useQuery(maintenanceRunsQuery(current));
  const [clearing, setClearing] = useState(false);
  const clear = useAction(() => apiDelete(withQuery("/maintenance/run", { ruleId })), {
    refresh: ["maintenanceRun"],
    done: () => t("The runs were deleted"),
    failed: t("The runs were not deleted."),
    onDone: () => {
      setClearing(false);
      onShow({ ruleId, page: 1 });
    },
  });
  return (
    <section aria-labelledby="maintenance-runs-heading" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <h2 id="maintenance-runs-heading" className="text-lg font-semibold">
          {t("Reports and history")}
        </h2>
        <div className="flex flex-wrap items-end gap-2">
          <SelectField label={t("Rule")} value={ruleId === undefined ? "" : String(ruleId)} onChange={(event) => onShow({ ruleId: event.target.value === "" ? undefined : Number(event.target.value), page: 1 })}>
            <option value="">{t("Every rule")}</option>
            {rules.map((rule) => (
              <option key={rule.id} value={rule.id}>
                {rule.rule.name}
              </option>
            ))}
          </SelectField>
          <SelectField
            label={t("Runs")}
            value={dryRun}
            onChange={(event) => {
              setDryRun(event.target.value === "true" ? "true" : event.target.value === "false" ? "false" : "");
              onShow({ ruleId, page: 1 });
            }}
          >
            <option value="">{t("Dry runs and real runs")}</option>
            <option value="true">{t("Dry-run reports")}</option>
            <option value="false">{t("Real runs")}</option>
          </SelectField>
          <Button icon="trash" onClick={() => setClearing(true)}>
            {t("Delete these runs")}
          </Button>
        </div>
      </div>
      <QueryView query={runs} loading={t("Loading runs")} failure={t("The runs could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="history" title={t("No run yet")}>
              {t("Each run is kept here: what a dry run would do, and what a real run did.")}
            </EmptyState>
          ) : (
            <>
              <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
                {page.records.map((run) => (
                  <RunRow key={run.id} run={run} />
                ))}
              </ul>
              <Pagination page={pageNumber} pageSize={page.pageSize} total={page.total} onPage={(next) => onShow({ ruleId, page: next })} />
            </>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={clearing}
        title={t("Delete these runs?")}
        confirmLabel={t("Delete runs")}
        destructive
        busy={clear.isPending}
        onConfirm={() => clear.mutate(undefined)}
        onClose={() => setClearing(false)}
      >
        {ruleId === undefined ? t("Every stored run of every rule is deleted.") : t("Every stored run of this rule is deleted.")}{" "}{t("The rules stay.")}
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
    failed: t("{name} did not run.", { name: rule.rule.name }),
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
        {rule.rule.enabled ? null : <Badge tone="warn">{t("Disabled")}</Badge>}
        {rule.rule.dryRun ? <Badge tone="accent">{t("Dry run")}</Badge> : <Badge tone={deletes ? "danger" : "ok"}>{t("Acts")}</Badge>}
        <span className="flex-1" />
        <Button busy={run.isPending} onClick={() => run.mutate(true)}>
          {t("Dry run now")}
        </Button>
        <Button disabled={refused} busy={run.isPending} onClick={() => setConfirmReal(true)} title={refused ? t("Safe mode is on: this rule deletes, so only dry runs are done") : undefined}>
          {t("Run now")}
        </Button>
        <IconButton icon="edit" label={t("Edit {name}", { name: rule.rule.name })} onClick={onEdit} />
        <IconButton icon="trash" label={t("Delete {name}", { name: rule.rule.name })} onClick={onRemove} />
      </div>
      <p className="text-sm text-ink-muted">
        {t("{map}. Every {intervalMinutes} minutes", { map: rule.rule.actions.map((action) => ACTION_LABEL[action]).join(", "), intervalMinutes: rule.rule.intervalMinutes })}
        {rule.rule.graceHours > 0 ? t(", after a grace period of {graceHours} hours", { graceHours: rule.rule.graceHours }) : ""}.
        {rule.nextRunAt && rule.rule.enabled ? " " + t("Next run {relative}.", { relative: formatRelative(rule.nextRunAt) }) : ""}
      </p>
      {rule.lastRun ? (
        <button type="button" className="text-start text-sm" onClick={onReports}>
          <span className="text-ink-muted">{t("Last run {relative}:", { relative: formatRelative(rule.lastRun.startedAt) })}{" "}</span>
          {rule.lastRun.message}
        </button>
      ) : null}
      <ConfirmDialog
        open={confirmReal}
        title={t("Run {name} for real?", { name: rule.rule.name })}
        confirmLabel={t("Run now")}
        destructive={deletes}
        busy={run.isPending}
        onConfirm={() => run.mutate(false)}
        onClose={() => setConfirmReal(false)}
      >
        {t("The rule acts on everything it matches that is past its grace period and not excluded: {map}. A dry run shows what that is first.", { map: rule.rule.actions.map((action) => ACTION_LABEL[action].toLowerCase()).join(", ") })}
      </ConfirmDialog>
    </li>
  );
}

export function MaintenanceRulesPage() {
  const status = useQuery(maintenanceStatusQuery());
  const rules = useQuery(maintenanceRulesQuery());
  const [editing, setEditing] = useState<{ rule: MaintenanceRule | null; kind: MaintenanceRuleKind } | null>(null);
  const [removing, setRemoving] = useState<MaintenanceRule | null>(null);
  const [reports, setReports] = useState<Reports>({ ruleId: undefined, page: 1 });
  const remove = useAction((rule: MaintenanceRule) => apiDelete(`/maintenance/rule/${rule.id}`), {
    refresh: ["maintenanceRule"],
    done: (_, rule) => t("{name} was deleted", { name: rule.rule.name }),
    failed: t("The rule was not deleted."),
    onDone: () => setRemoving(null),
  });
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        {t("Rules that deal with downloads that do not get anywhere, and clean up the library by age, watching, size, quality, rating, requests and tags. A new rule only reports what it would do until its dry run is turned off. Files go to the recycle bin.")}
      </p>
      <QueryView query={status} loading={t("Loading maintenance rules")} failure={t("The maintenance rules could not be loaded.")}>
        {(state) => (
          <div className="flex flex-col gap-8">
            {state.safeMode ? (
              <Banner tone="warn" title={t("Safe mode is on")}>
                {t("Rules that remove downloads, delete files or titles, or change media server collections only do dry runs.")}
              </Banner>
            ) : null}
            {!state.recycleBin ? (
              <Banner tone="warn" title={t("No recycle bin is set")}>
                {t("Cleanup rules that delete files fail until a recycle bin is set in Media management.")}
              </Banner>
            ) : null}
            <QueryView query={rules} loading={t("Loading rules")} failure={t("The rules could not be loaded.")}>
              {(list) => (
                <>
                  <section aria-labelledby="maintenance-rules-heading" className="flex flex-col gap-3">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <h2 id="maintenance-rules-heading" className="text-lg font-semibold">
                        {t("Rules")}
                      </h2>
                      <div className="flex flex-wrap gap-2">
                        <Button icon="plus" onClick={() => setEditing({ rule: null, kind: "stalled" })}>
                          {t("Stalled-download rule")}
                        </Button>
                        <Button icon="plus" onClick={() => setEditing({ rule: null, kind: "cleanup" })}>
                          {t("Cleanup rule")}
                        </Button>
                      </div>
                    </div>
                    {list.length === 0 ? (
                      <EmptyState icon="tasks" title={t("No rule yet")}>
                        {t("Add a rule for stalled downloads or for cleaning up the library. It starts as a dry run.")}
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
                            onReports={() => setReports({ ruleId: rule.id, page: 1 })}
                          />
                        ))}
                      </ul>
                    )}
                  </section>
                  <Runs rules={list} shown={reports} onShow={setReports} />
                </>
              )}
            </QueryView>
            {editing ? <RuleForm rule={editing.rule} kind={editing.kind} status={state} onClose={() => setEditing(null)} /> : null}
          </div>
        )}
      </QueryView>
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete this rule?")}
        confirmLabel={t("Delete rule")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("{name} no longer runs. Its reports and history stay.", { name: removing?.rule.name })}
      </ConfirmDialog>
    </>
  );
}
