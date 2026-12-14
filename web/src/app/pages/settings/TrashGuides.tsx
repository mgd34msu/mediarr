import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/format";
import type {
  TrashCatalog,
  TrashCatalogProfile,
  TrashGuideState,
  TrashMediaSelection,
  TrashOverride,
  TrashOverrideInput,
  TrashPlanItem,
  TrashProfileSelection,
  TrashSettings,
  TrashSettingsInput,
  TrashSettingsView,
  TrashSyncPlan,
  TrashSyncRecord,
} from "@/lib/shapes";
import {
  HISTORY_PAGE_SIZE,
  KEPT_REASON_LABEL,
  PLAN_ACTION_LABEL,
  PLAN_KIND_LABEL,
  trashCatalogQuery,
  trashHistoryQuery,
  trashOverridesQuery,
  trashPreviewQuery,
  trashSelectionsQuery,
  trashSettingsQuery,
} from "@/lib/trash";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";

type Tab = "source" | "picks" | "preview" | "history";

const TABS: { id: Tab; label: string }[] = [
  { id: "source", label: "Source and schedule" },
  { id: "picks", label: "Profiles and presets" },
  { id: "preview", label: "Preview and apply" },
  { id: "history", label: "History" },
];

/** Fields of a synced profile a person can pin, besides the score of each format. */
const PINNABLE = new Set(["upgradeAllowed", "cutoff", "minFormatScore", "cutoffFormatScore", "minUpgradeFormatScore", "language", "qualities"]);

function guideLabel(guide: TrashGuideState): string {
  const where = guide.origin === "github" ? "GitHub" : "the copy built into Mediarr";
  return guide.commit ? `${where}, commit ${guide.commit.slice(0, 10)}` : where;
}

function GuideState({ guide }: { guide: TrashGuideState }) {
  return (
    <div className="flex flex-col gap-3">
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
        <dt className="text-ink-muted">Guide in use</dt>
        <dd>{guideLabel(guide)}</dd>
        <dt className="text-ink-muted">Last downloaded</dt>
        <dd>{guide.fetchedAt ? formatDateTime(guide.fetchedAt) : "Never"}</dd>
        <dt className="text-ink-muted">Last checked</dt>
        <dd>{guide.checkedAt ? formatRelative(guide.checkedAt) : "Never"}</dd>
      </dl>
      {guide.fallbackReason ? (
        <Banner tone="warn" title="The bundled guide is used instead">
          {guide.fallbackReason}
        </Banner>
      ) : null}
      {guide.problems.length > 0 ? (
        <Banner tone="warn" title={`${guide.problems.length} file(s) of the guide could not be read`}>
          <ul className="list-disc pl-5">
            {guide.problems.slice(0, 10).map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Banner>
      ) : null}
    </div>
  );
}

// ----- source and schedule -----------------------------------------------------------------

function SourceForm({ view }: { view: TrashSettingsView }) {
  const [settings, setSettings] = useState<TrashSettings>(view.settings);
  const [hours, setHours] = useState(String(view.intervalMinutes / 60));
  const minutes = Math.round(Number(hours) * 60);
  const valid = Number.isFinite(minutes) && minutes >= view.minIntervalMinutes && minutes <= view.maxIntervalMinutes && settings.reference.trim() !== "";
  const input: TrashSettingsInput = { settings: { ...settings, reference: settings.reference.trim() }, intervalMinutes: minutes };
  const save = useAction(() => apiPut<TrashSettingsView>("/trash/settings", input), {
    refresh: ["trashSettings", "task"],
    done: () => "The guide sync settings were saved",
    failed: "The settings were not saved.",
  });
  const check = useAction(() => apiGet<TrashCatalog[]>("/trash/catalog?refresh=true"), {
    refresh: ["trashSettings", "trashCatalog"],
    done: () => "The guide was checked",
    failed: "The guide could not be checked.",
  });
  const set = <K extends keyof TrashSettings>(key: K, value: TrashSettings[K]) => setSettings((current) => ({ ...current, [key]: value }));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  return (
    <div className="grid gap-8 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <form onSubmit={submit} className="flex flex-col gap-4" aria-labelledby="trash-source-heading">
        <h2 id="trash-source-heading" className="text-lg font-semibold">
          Source and schedule
        </h2>
        <SelectField label="Source" value={settings.source} onChange={(event) => set("source", event.target.value === "bundled" ? "bundled" : "github")}>
          <option value="github">GitHub (TRaSH-Guides/Guides), with the bundled copy as fallback</option>
          <option value="bundled">Only the copy built into Mediarr</option>
        </SelectField>
        <TextField
          label="Branch, tag or commit"
          help="What to read of the guide's repository. A full commit id never changes; a branch follows the guide."
          value={settings.reference}
          disabled={settings.source === "bundled"}
          onChange={(event) => set("reference", event.target.value)}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          required
        />
        <TextField
          label="Sync every (hours)"
          help={`Between ${view.minIntervalMinutes / 60} and ${view.maxIntervalMinutes / 60} hours.`}
          type="number"
          inputMode="decimal"
          min={view.minIntervalMinutes / 60}
          max={view.maxIntervalMinutes / 60}
          step="any"
          value={hours}
          onChange={(event) => setHours(event.target.value)}
          error={valid || hours === "" ? undefined : "This is not an interval the sync can run at."}
        />
        <Switch
          label="Apply automatically"
          help="The scheduled sync applies what it finds. Off, it only prepares a preview and says so."
          checked={settings.autoApply}
          onChange={(value) => set("autoApply", value)}
        />
        <Switch
          label="Keep what was changed in Mediarr"
          help="A value changed by hand since the sync wrote it is left as it is."
          checked={settings.keepLocalEdits}
          onChange={(value) => set("keepLocalEdits", value)}
        />
        <Switch
          label="Delete formats no longer used"
          help="Custom formats the sync created that no picked profile uses any more are deleted."
          checked={settings.deleteRemovedFormats}
          onChange={(value) => set("deleteRemovedFormats", value)}
        />
        <Switch label="Notify" help="Connections set to maintenance notices hear about previews and applied syncs." checked={settings.notify} onChange={(value) => set("notify", value)} />
        <div>
          <Button variant="primary" type="submit" busy={save.isPending} disabled={!valid}>
            Save
          </Button>
        </div>
      </form>
      <section aria-labelledby="trash-guide-heading" className="flex flex-col gap-4">
        <div className="flex items-center justify-between gap-3">
          <h2 id="trash-guide-heading" className="text-lg font-semibold">
            Guide
          </h2>
          <Button icon="refresh" busy={check.isPending} onClick={() => check.mutate(undefined)}>
            Check for changes
          </Button>
        </div>
        <GuideState guide={view.guide} />
      </section>
    </div>
  );
}

// ----- picks ---------------------------------------------------------------------------------

/** A pick as the editor holds it: every field given. */
interface PickDraft {
  trashId: string;
  name: string | null;
  groups: string[];
  formats: string[];
  scoreSet: string | null;
}

interface SelectionDraft {
  profiles: PickDraft[];
  qualitySizes: string | null;
  naming: Record<string, string>;
  rename: boolean | null;
}

function draftOf(selection: TrashMediaSelection): SelectionDraft {
  return {
    profiles: (selection.profiles ?? []).map((pick: TrashProfileSelection) => ({
      trashId: pick.trashId,
      name: pick.name ?? null,
      groups: pick.groups ?? [],
      formats: pick.formats ?? [],
      scoreSet: pick.scoreSet ?? null,
    })),
    qualitySizes: selection.qualitySizes ?? null,
    naming: selection.naming ?? {},
    rename: selection.rename ?? null,
  };
}

function groupsOffered(catalog: TrashCatalog, profile: TrashCatalogProfile) {
  return catalog.groups.filter((group) => profile.groups.includes(group.trashId));
}

/** A new pick of a guide profile: with the groups and formats the guide picks by default. */
function freshPick(catalog: TrashCatalog, profile: TrashCatalogProfile): PickDraft {
  const groups = groupsOffered(catalog, profile).filter((group) => group.default);
  return {
    trashId: profile.trashId,
    name: null,
    scoreSet: null,
    groups: groups.map((group) => group.trashId),
    formats: groups.flatMap((group) => group.formats.filter((format) => !format.required && format.default).map((format) => format.trashId)),
  };
}

function toggle(list: string[], value: string, on: boolean): string[] {
  return on ? (list.includes(value) ? list : [...list, value]) : list.filter((item) => item !== value);
}

function ProfilePick({
  catalog,
  profile,
  pick,
  onChange,
}: {
  catalog: TrashCatalog;
  profile: TrashCatalogProfile;
  pick: PickDraft;
  onChange: (pick: PickDraft) => void;
}) {
  const offered = groupsOffered(catalog, profile);
  const formatName = useMemo(() => new Map(catalog.formats.map((format) => [format.trashId, format.name])), [catalog.formats]);
  return (
    <div className="flex flex-col gap-4 border-t border-line px-4 py-4">
      {profile.description ? <p className="text-sm text-ink-muted">{profile.description}</p> : null}
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField
          label="Name in Mediarr"
          help="Left empty, the guide's name is used."
          value={pick.name ?? ""}
          placeholder={profile.name}
          onChange={(event) => onChange({ ...pick, name: event.target.value === "" ? null : event.target.value })}
        />
        <SelectField
          label="Score set"
          help="The scores the profile's formats get."
          value={pick.scoreSet ?? ""}
          onChange={(event) => onChange({ ...pick, scoreSet: event.target.value === "" ? null : event.target.value })}
        >
          <option value="">The profile's own ({profile.scoreSet ?? "default"})</option>
          {catalog.scoreSets.map((set) => (
            <option key={set} value={set}>
              {set}
            </option>
          ))}
        </SelectField>
      </div>
      <p className="text-sm text-ink-muted">
        {profile.formats.length} format(s) come with the profile. Cutoff {profile.cutoff}, upgrades {profile.upgradeAllowed ? "allowed" : "off"}, minimum score {profile.minFormatScore}, cutoff score{" "}
        {profile.cutoffFormatScore}.
      </p>
      {offered.length > 0 ? (
        <fieldset className="flex flex-col gap-3">
          <legend className="mb-2 text-sm font-medium">Custom format groups</legend>
          {offered.map((group) => {
            const on = pick.groups.includes(group.trashId);
            const optional = group.formats.filter((format) => !format.required);
            const required = group.formats.filter((format) => format.required);
            return (
              <div key={group.trashId} className="rounded-lg border border-line p-3">
                <label className="flex items-start gap-3">
                  <input
                    type="checkbox"
                    className="mt-1 size-5 shrink-0 accent-(--color-accent)"
                    checked={on}
                    onChange={(event) => {
                      const groups = toggle(pick.groups, group.trashId, event.target.checked);
                      const formats = event.target.checked
                        ? [...new Set([...pick.formats, ...optional.filter((format) => format.default).map((format) => format.trashId)])]
                        : pick.formats.filter((id) => !optional.some((format) => format.trashId === id));
                      onChange({ ...pick, groups, formats });
                    }}
                  />
                  <span className="flex flex-col">
                    <span className="text-sm font-medium">{group.name}</span>
                    {group.description ? <span className="text-sm text-ink-muted">{group.description}</span> : null}
                    {required.length > 0 ? <span className="text-xs text-ink-muted">Always: {required.map((format) => format.name).join(", ")}</span> : null}
                  </span>
                </label>
                {on && optional.length > 0 ? (
                  <div className="mt-3 grid gap-2 pl-8 sm:grid-cols-2">
                    {optional.map((format) => (
                      <label key={format.trashId} className="flex items-center gap-2 text-sm">
                        <input
                          type="checkbox"
                          className="size-4 shrink-0 accent-(--color-accent)"
                          checked={pick.formats.includes(format.trashId)}
                          onChange={(event) => onChange({ ...pick, formats: toggle(pick.formats, format.trashId, event.target.checked) })}
                        />
                        {formatName.get(format.trashId) ?? format.name}
                      </label>
                    ))}
                  </div>
                ) : null}
              </div>
            );
          })}
        </fieldset>
      ) : null}
    </div>
  );
}

function SelectionEditor({ catalog, saved: stored }: { catalog: TrashCatalog; saved: TrashMediaSelection }) {
  const saved = draftOf(stored);
  const [draft, setDraft] = useState<SelectionDraft>(saved);
  const save = useAction(() => apiPut(`/trash/selection/${encodeURIComponent(catalog.mediaType)}`, draft), {
    refresh: ["trashSelection", "trashSync"],
    done: () => `The picks for ${catalog.label} were saved; preview the sync to see what it changes`,
    failed: "The picks were not saved.",
  });
  const profiles = new Map(catalog.profiles.map((profile) => [profile.trashId, profile]));
  const grouped = catalog.profileGroups.length > 0 ? catalog.profileGroups : [{ name: "Profiles", profiles: catalog.profiles.map((profile) => profile.trashId) }];
  const picked = new Map(draft.profiles.map((pick) => [pick.trashId, pick]));
  const setPick = (trashId: string, pick: PickDraft | null) =>
    setDraft((current) => {
      const rest = current.profiles.filter((item) => item.trashId !== trashId);
      return { ...current, profiles: pick ? [...rest, pick] : rest };
    });
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved);

  return (
    <div className="flex flex-col gap-6">
      {grouped.map((group) => (
        <section key={group.name} aria-label={group.name} className="flex flex-col gap-2">
          <h3 className="font-semibold">{group.name}</h3>
          <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
            {group.profiles.map((id) => {
              const profile = profiles.get(id);
              if (!profile) return null;
              const pick = picked.get(id);
              return (
                <li key={id}>
                  <label className="flex min-h-11 items-center gap-3 px-4 py-2">
                    <input
                      type="checkbox"
                      className="size-5 shrink-0 accent-(--color-accent)"
                      checked={pick !== undefined}
                      onChange={(event) => setPick(id, event.target.checked ? freshPick(catalog, profile) : null)}
                    />
                    <span className="flex-1 font-medium">{profile.name}</span>
                    {profile.url ? (
                      <a className="text-sm text-accent underline" href={profile.url} target="_blank" rel="noreferrer">
                        Guide
                      </a>
                    ) : null}
                  </label>
                  {pick ? <ProfilePick catalog={catalog} profile={profile} pick={pick} onChange={(next) => setPick(id, next)} /> : null}
                </li>
              );
            })}
          </ul>
        </section>
      ))}
      <section aria-labelledby={`sizes-${catalog.mediaType}`} className="grid gap-4 sm:grid-cols-2">
        <h3 id={`sizes-${catalog.mediaType}`} className="font-semibold sm:col-span-2">
          Quality sizes and naming
        </h3>
        <SelectField
          label="Quality size preset"
          value={draft.qualitySizes ?? ""}
          onChange={(event) => setDraft({ ...draft, qualitySizes: event.target.value === "" ? null : event.target.value })}
        >
          <option value="">Leave the sizes as they are</option>
          {catalog.qualitySizes.map((sizes) => (
            <option key={sizes.trashId} value={sizes.trashId}>
              {sizes.name}
            </option>
          ))}
        </SelectField>
        <SelectField
          label="Renaming"
          value={draft.rename === null ? "" : draft.rename ? "on" : "off"}
          onChange={(event) => setDraft({ ...draft, rename: event.target.value === "" ? null : event.target.value === "on" })}
        >
          <option value="">Leave as it is</option>
          <option value="on">Rename files</option>
          <option value="off">Do not rename files</option>
        </SelectField>
        {catalog.naming.map((slot) => (
          <SelectField
            key={slot.slot}
            label={slot.label}
            value={draft.naming[slot.slot] ?? ""}
            onChange={(event) => {
              const rest = Object.fromEntries(Object.entries(draft.naming).filter(([name]) => name !== slot.slot));
              setDraft({ ...draft, naming: event.target.value === "" ? rest : { ...rest, [slot.slot]: event.target.value } });
            }}
            help={draft.naming[slot.slot] ? <code className="wrap-anywhere">{slot.options[draft.naming[slot.slot] ?? ""]}</code> : undefined}
          >
            <option value="">Leave as it is</option>
            {Object.keys(slot.options).map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </SelectField>
        ))}
      </section>
      <div className="flex gap-2">
        <Button variant="primary" busy={save.isPending} disabled={!dirty} onClick={() => save.mutate(undefined)}>
          Save picks
        </Button>
        <Button disabled={!dirty} onClick={() => setDraft(saved)}>
          Undo changes
        </Button>
      </div>
    </div>
  );
}

function Picks() {
  const catalogs = useQuery(trashCatalogQuery());
  const selections = useQuery(trashSelectionsQuery());
  const [mediaType, setMediaType] = useState<string | null>(null);
  return (
    <QueryView query={catalogs} loading="Loading the guide" failure="The guide could not be read.">
      {(list) => {
        if (list.length === 0) {
          return (
            <EmptyState icon="library" title="No media type to sync">
              The guide has profiles for films and series; neither is set up in this Mediarr.
            </EmptyState>
          );
        }
        const current = list.find((catalog) => catalog.mediaType === mediaType) ?? list[0];
        if (!current) return null;
        const saved = selections.data?.find((view) => view.mediaType === current.mediaType)?.selection;
        return (
          <div className="flex flex-col gap-6">
            <div className="flex flex-wrap gap-2" role="group" aria-label="Media type">
              {list.map((catalog) => (
                <Button key={catalog.mediaType} variant={catalog.mediaType === current.mediaType ? "primary" : "secondary"} aria-pressed={catalog.mediaType === current.mediaType} onClick={() => setMediaType(catalog.mediaType)}>
                  {catalog.label}
                </Button>
              ))}
            </div>
            {saved ? (
              <SelectionEditor key={`${current.mediaType}-${JSON.stringify(saved)}`} catalog={current} saved={saved} />
            ) : (
              <QueryView query={selections} loading="Loading the picks" failure="The picks could not be loaded." compact>
                {() => <SelectionEditor key={current.mediaType} catalog={current} saved={{ profiles: [], naming: {} }} />}
              </QueryView>
            )}
          </div>
        );
      }}
    </QueryView>
  );
}

// ----- preview -------------------------------------------------------------------------------

function actionTone(item: TrashPlanItem) {
  switch (item.action) {
    case "create":
      return "ok" as const;
    case "update":
      return "accent" as const;
    case "delete":
      return "danger" as const;
    default:
      return "neutral" as const;
  }
}

function PlanItemRow({
  item,
  selected,
  onSelect,
  onPin,
  pinning,
}: {
  item: TrashPlanItem;
  selected: boolean;
  onSelect: (on: boolean) => void;
  onPin: (field: string) => void;
  pinning: boolean;
}) {
  const actionable = item.action !== "unchanged";
  const pinnable = item.kind === "qualityProfile" && item.trashId !== null;
  return (
    <li className="flex flex-col gap-2 px-4 py-3" data-testid="trash-plan-item">
      <div className="flex flex-wrap items-center gap-3">
        {actionable ? (
          <input type="checkbox" className="size-5 shrink-0 accent-(--color-accent)" aria-label={`Apply ${item.name}`} checked={selected} onChange={(event) => onSelect(event.target.checked)} />
        ) : null}
        <Badge tone={actionTone(item)}>{PLAN_ACTION_LABEL[item.action]}</Badge>
        <span className="text-sm text-ink-muted">{PLAN_KIND_LABEL[item.kind]}</span>
        <span className="min-w-0 flex-1 font-medium wrap-anywhere">{item.name}</span>
      </div>
      {item.changes.length > 0 ? (
        <table className="w-full text-left text-sm">
          <thead className="text-ink-muted">
            <tr>
              <th className="py-1 pr-3 font-normal">Value</th>
              <th className="py-1 pr-3 font-normal">Now</th>
              <th className="py-1 pr-3 font-normal">Guide</th>
              {pinnable ? <th className="py-1 font-normal">Keep</th> : null}
            </tr>
          </thead>
          <tbody>
            {item.changes.map((change) => (
              <tr key={change.field} className="align-top">
                <td className="py-1 pr-3">{change.label}</td>
                <td className="py-1 pr-3 text-ink-muted wrap-anywhere">{change.before ?? "—"}</td>
                <td className="py-1 pr-3 wrap-anywhere">{change.after ?? "—"}</td>
                {pinnable ? (
                  <td className="py-1">
                    {(PINNABLE.has(change.field) || change.field.startsWith("score:")) && change.before !== null ? (
                      <Button busy={pinning} onClick={() => onPin(change.field)}>
                        Keep mine
                      </Button>
                    ) : null}
                  </td>
                ) : null}
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
      {item.kept.length > 0 ? (
        <ul className="flex flex-col gap-1 text-sm text-ink-muted">
          {item.kept.map((kept) => (
            <li key={`${kept.field}-${kept.reason}`} className="flex flex-wrap items-center gap-2">
              <Badge tone="warn">{KEPT_REASON_LABEL[kept.reason]}</Badge>
              <span>
                {kept.label}: kept {kept.local ?? "as it is"}
                {kept.guide !== null ? `, the guide says ${kept.guide}` : ""}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </li>
  );
}

function PreviewList({ plan }: { plan: TrashSyncPlan }) {
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [showUnchanged, setShowUnchanged] = useState(false);
  const [confirmAll, setConfirmAll] = useState(false);
  const refresh = useAction((reread: boolean) => apiPost<TrashSyncPlan>(`/trash/preview${reread ? "?refresh=true" : ""}`), {
    refresh: ["trashSync", "trashSettings"],
    done: (fresh) => (fresh.pending === 0 ? "Nothing would change" : `${fresh.pending} change(s) are waiting`),
    failed: "The preview could not be made.",
    onDone: () => setSelected(new Set()),
  });
  const apply = useAction((keys: string[]) => apiPost<TrashSyncRecord>("/trash/apply", { keys }), {
    refresh: ["trashSync", "trashHistory", "customFormat", "qualityProfile", "qualityDefinition", "naming"],
    done: (record) => record.summary,
    failed: "The sync was not applied.",
    onDone: () => {
      setSelected(new Set());
      setConfirmAll(false);
    },
  });
  const pin = useAction((input: TrashOverrideInput) => apiPost<TrashOverride>("/trash/override", input), {
    refresh: ["trashOverride", "trashSync"],
    done: () => "The value is kept; later syncs leave it alone",
    failed: "The value could not be pinned.",
    onDone: () => refresh.mutate(false),
  });
  const pending = plan.items.filter((item) => item.action !== "unchanged");
  const shown = showUnchanged ? plan.items : pending;
  const byType = new Map<string, TrashPlanItem[]>();
  for (const item of shown) byType.set(item.mediaType, [...(byType.get(item.mediaType) ?? []), item]);
  const counts = { create: 0, update: 0, delete: 0 };
  for (const item of pending) if (item.action !== "unchanged") counts[item.action] += 1;

  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        <Button icon="refresh" busy={refresh.isPending} onClick={() => refresh.mutate(false)}>
          Preview again
        </Button>
        <Button icon="search" busy={refresh.isPending} onClick={() => refresh.mutate(true)}>
          Check the guide and preview
        </Button>
        <span className="flex-1" />
        <Button disabled={selected.size === 0} busy={apply.isPending} onClick={() => apply.mutate([...selected])}>
          Apply selected ({selected.size})
        </Button>
        <Button variant="primary" disabled={pending.length === 0} busy={apply.isPending} onClick={() => setConfirmAll(true)}>
          Apply all
        </Button>
      </div>
      <p className="text-sm text-ink-muted">
        Made {formatRelative(plan.generatedAt)} from {guideLabel(plan.guide)}. {counts.create} to create, {counts.update} to change, {counts.delete} to delete.
      </p>
      {plan.problems.length > 0 ? (
        <Banner tone="warn" title="Some picks could not be planned">
          <ul className="list-disc pl-5">
            {plan.problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Banner>
      ) : null}
      <Switch label="Show what does not change" checked={showUnchanged} onChange={setShowUnchanged} />
      {shown.length === 0 ? (
        <EmptyState icon="check" title="Nothing to change">
          Mediarr has what the guide says for everything picked, or keeps its own values where they are pinned or were changed here.
        </EmptyState>
      ) : (
        [...byType.entries()].map(([mediaType, items]) => (
          <section key={mediaType} aria-label={mediaType} className="flex flex-col gap-2">
            <h3 className="font-semibold">{mediaType}</h3>
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {items.map((item) => (
                <PlanItemRow
                  key={item.key}
                  item={item}
                  selected={selected.has(item.key)}
                  onSelect={(on) =>
                    setSelected((current) => {
                      const next = new Set(current);
                      if (on) next.add(item.key);
                      else next.delete(item.key);
                      return next;
                    })
                  }
                  pinning={pin.isPending}
                  onPin={(field) => item.trashId && pin.mutate({ mediaType: item.mediaType, profile: item.trashId, field })}
                />
              ))}
            </ul>
          </section>
        ))
      )}
      <ConfirmDialog
        open={confirmAll}
        title="Apply the whole sync?"
        confirmLabel="Apply all"
        destructive={counts.delete > 0}
        busy={apply.isPending}
        onConfirm={() => apply.mutate([])}
        onClose={() => setConfirmAll(false)}
      >
        {counts.create} item(s) are created, {counts.update} changed and {counts.delete} deleted. Values that are pinned or were changed in Mediarr stay as they are.
      </ConfirmDialog>
    </div>
  );
}

function Pinned() {
  const overrides = useQuery(trashOverridesQuery());
  const catalogs = useQuery(trashCatalogQuery());
  const remove = useAction((pinned: TrashOverride) => apiDelete(`/trash/override/${pinned.id}`), {
    refresh: ["trashOverride", "trashSync"],
    done: () => "The value is no longer pinned; the next sync writes the guide's",
    failed: "The value could not be unpinned.",
  });
  const profileName = (pinned: TrashOverride) =>
    catalogs.data?.find((catalog) => catalog.mediaType === pinned.mediaType)?.profiles.find((profile) => profile.trashId === pinned.profile)?.name ?? pinned.profile;
  const formatName = (pinned: TrashOverride, field: string) => {
    if (!field.startsWith("score:")) return field;
    const id = field.slice("score:".length);
    const name = catalogs.data?.find((catalog) => catalog.mediaType === pinned.mediaType)?.formats.find((format) => format.trashId === id)?.name;
    return `Score of ${name ?? id}`;
  };
  return (
    <section aria-labelledby="trash-pinned-heading" className="flex flex-col gap-3">
      <h2 id="trash-pinned-heading" className="text-lg font-semibold">
        Pinned values
      </h2>
      <QueryView query={overrides} loading="Loading pinned values" failure="The pinned values could not be loaded." compact>
        {(list) =>
          list.length === 0 ? (
            <p className="text-sm text-ink-muted">Nothing is pinned. Use “Keep mine” in the preview to keep a value of a synced profile.</p>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {list.map((pinned) => (
                <li key={pinned.id} className="flex items-center justify-between gap-3 px-4 py-2 text-sm">
                  <span className="min-w-0 wrap-anywhere">
                    <span className="font-medium">{profileName(pinned)}</span> — {formatName(pinned, pinned.field)}: <code>{JSON.stringify(pinned.value)}</code>
                  </span>
                  <IconButton icon="trash" label={`Unpin ${pinned.field} of ${profileName(pinned)}`} busy={remove.isPending} onClick={() => remove.mutate(pinned)} />
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </section>
  );
}

function Preview() {
  const plan = useQuery(trashPreviewQuery());
  return (
    <div className="flex flex-col gap-8">
      <QueryView query={plan} loading="Comparing the guide with Mediarr" failure="The preview could not be made.">
        {(data) => <PreviewList key={data.generatedAt} plan={data} />}
      </QueryView>
      <Pinned />
    </div>
  );
}

// ----- history -------------------------------------------------------------------------------

function History() {
  const [page, setPage] = useState(1);
  const [open, setOpen] = useState<number | null>(null);
  const history = useQuery(trashHistoryQuery(page));
  return (
    <QueryView query={history} loading="Loading the sync history" failure="The sync history could not be loaded.">
      {(data) =>
        data.records.length === 0 ? (
          <EmptyState icon="history" title="No sync was applied yet">
            Applied syncs are listed here with every change they made.
          </EmptyState>
        ) : (
          <>
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {data.records.map((record) => (
                <li key={record.id} className="flex flex-col gap-2 px-4 py-3">
                  <button type="button" className="flex flex-wrap items-center gap-3 text-left" aria-expanded={open === record.id} onClick={() => setOpen(open === record.id ? null : record.id)}>
                    <span className="font-medium">{formatDateTime(record.startedAt)}</span>
                    <Badge>{record.trigger}</Badge>
                    {record.failed > 0 ? <Badge tone="danger">{record.failed} failed</Badge> : <Badge tone="ok">{record.applied} applied</Badge>}
                    <span className="min-w-0 flex-1 text-sm text-ink-muted">{record.summary}</span>
                  </button>
                  {open === record.id ? (
                    <div className="flex flex-col gap-2 text-sm">
                      <p className="text-ink-muted">From {guideLabel({ origin: record.origin, commit: record.commit, fetchedAt: null, checkedAt: null, fallbackReason: null, problems: [] })}.</p>
                      <ul className="flex flex-col gap-2">
                        {record.items.map((item) => (
                          <li key={item.key} className="rounded-lg border border-line p-2">
                            <div className="flex flex-wrap items-center gap-2">
                              <Badge tone={item.error ? "danger" : "ok"}>{PLAN_ACTION_LABEL[item.action]}</Badge>
                              <span className="text-ink-muted">{PLAN_KIND_LABEL[item.kind]}</span>
                              <span className="font-medium wrap-anywhere">{item.name}</span>
                            </div>
                            {item.error ? <p className="mt-1 text-danger">{item.error}</p> : null}
                            {item.changes.length > 0 ? (
                              <ul className="mt-1 list-disc pl-5 text-ink-muted">
                                {item.changes.map((change) => (
                                  <li key={change.field} className="wrap-anywhere">
                                    {change.label}: {change.before ?? "—"} → {change.after ?? "—"}
                                  </li>
                                ))}
                              </ul>
                            ) : null}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ) : null}
                </li>
              ))}
            </ul>
            <Pagination page={page} pageSize={HISTORY_PAGE_SIZE} total={data.total} onPage={setPage} />
          </>
        )
      }
    </QueryView>
  );
}

export function TrashGuidesPage() {
  const [tab, setTab] = useState<Tab>("source");
  const settings = useQuery(trashSettingsQuery());
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        The TRaSH guides keep custom formats, quality profiles, quality sizes and naming that work well together. Pick what to use, preview what a sync would change, and apply all of it or
        only some. Custom formats and profiles stay linked to the guide by its ids, so renaming them here does not unlink them.
      </p>
      <div className="mb-6 flex flex-wrap gap-2" role="group" aria-label="Part of the guide sync">
        {TABS.map((item) => (
          <Button key={item.id} variant={tab === item.id ? "primary" : "secondary"} aria-pressed={tab === item.id} onClick={() => setTab(item.id)}>
            {item.label}
          </Button>
        ))}
      </div>
      {tab === "source" ? (
        <QueryView query={settings} loading="Loading the guide sync settings" failure="The guide sync settings could not be loaded.">
          {(view) => <SourceForm key={JSON.stringify(view.settings) + view.intervalMinutes} view={view} />}
        </QueryView>
      ) : null}
      {tab === "picks" ? <Picks /> : null}
      {tab === "preview" ? <Preview /> : null}
      {tab === "history" ? <History /> : null}
    </>
  );
}
