import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, ApiError, apiGet, apiPost, apiPut } from "@/lib/api";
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
import { t, tn } from "@/lib/i18n";
import { useUnsaved, useUnsavedChoice } from "./unsaved";

type Tab = "source" | "picks" | "preview" | "history";

const TABS: { id: Tab; label: string }[] = [
  { id: "source", label: t("Source and schedule") },
  { id: "picks", label: t("Profiles and presets") },
  { id: "preview", label: t("Preview and apply") },
  { id: "history", label: t("History") },
];

/** Fields of a synced profile a person can pin, besides the score of each format. */
const PINNABLE = new Set(["upgradeAllowed", "cutoff", "minFormatScore", "cutoffFormatScore", "minUpgradeFormatScore", "language", "qualities"]);

function guideLabel(guide: TrashGuideState): string {
  const where = guide.origin === "github" ? "GitHub" : t("the copy built into Mediarr");
  return guide.commit ? t("{where}, commit {commit}", { where, commit: guide.commit.slice(0, 10) }) : where;
}

function GuideState({ guide }: { guide: TrashGuideState }) {
  return (
    <div className="flex flex-col gap-3">
      <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
        <dt className="text-ink-muted">{t("Guide in use")}</dt>
        <dd>{guideLabel(guide)}</dd>
        <dt className="text-ink-muted">{t("Last downloaded")}</dt>
        <dd>{guide.fetchedAt ? formatDateTime(guide.fetchedAt) : t("Never")}</dd>
        <dt className="text-ink-muted">{t("Last checked")}</dt>
        <dd>{guide.checkedAt ? formatRelative(guide.checkedAt) : t("Never")}</dd>
      </dl>
      {guide.fallbackReason ? (
        <Banner tone="warn" title={t("The bundled guide is used instead")}>
          {guide.fallbackReason}
        </Banner>
      ) : null}
      {guide.problems.length > 0 ? (
        <Banner tone="warn" title={t("{length} file(s) of the guide could not be read", { length: guide.problems.length })}>
          <ul className="list-disc ps-5">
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
  const intervalValid = Number.isFinite(minutes) && minutes >= view.minIntervalMinutes && minutes <= view.maxIntervalMinutes;
  // The copy built into Mediarr reads no branch and its box is greyed out, so what is stored
  // stands in for an emptied one.
  const reference = settings.reference.trim() || (settings.source === "bundled" ? view.settings.reference : "");
  const valid = intervalValid && reference !== "";
  const input: TrashSettingsInput = { settings: { ...settings, reference }, intervalMinutes: minutes };
  const save = useAction(() => apiPut<TrashSettingsView>("/trash/settings", input), {
    refresh: ["trashSettings", "task"],
    done: () => t("The guide sync settings were saved"),
    failed: t("The settings were not saved."),
  });
  const check = useAction(() => apiGet<TrashCatalog[]>("/trash/catalog?refresh=true"), {
    refresh: ["trashSettings", "trashCatalog"],
    done: () => t("The guide was checked"),
    failed: t("The guide could not be checked."),
  });
  const set = <K extends keyof TrashSettings>(key: K, value: TrashSettings[K]) => setSettings((current) => ({ ...current, [key]: value }));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const leaving = useUnsaved(JSON.stringify(input) !== JSON.stringify({ settings: view.settings, intervalMinutes: view.intervalMinutes }));
  return (
    <div className="grid gap-8 lg:grid-cols-[minmax(0,1fr)_minmax(0,1fr)]">
      <form onSubmit={submit} className="flex flex-col gap-4" aria-labelledby="trash-source-heading">
        <h2 id="trash-source-heading" className="text-lg font-semibold">
          {t("Source and schedule")}
        </h2>
        <SelectField label={t("Source")} value={settings.source} onChange={(event) => set("source", event.target.value === "bundled" ? "bundled" : "github")}>
          <option value="github">{t("GitHub (TRaSH-Guides/Guides), with the bundled copy as fallback")}</option>
          <option value="bundled">{t("Only the copy built into Mediarr")}</option>
        </SelectField>
        <TextField
          label={t("Branch, tag or commit")}
          help={t("What to read of the guide's repository. A full commit id never changes; a branch follows the guide.")}
          value={settings.reference}
          disabled={settings.source === "bundled"}
          onChange={(event) => set("reference", event.target.value)}
          error={reference === "" ? t("Give a branch, tag or commit.") : undefined}
          autoComplete="off"
          autoCapitalize="none"
          spellCheck={false}
          required
        />
        <TextField
          label={t("Sync every (hours)")}
          help={t("Between {value} and {value2} hours.", { value: view.minIntervalMinutes / 60, value2: view.maxIntervalMinutes / 60 })}
          type="number"
          inputMode="decimal"
          min={view.minIntervalMinutes / 60}
          max={view.maxIntervalMinutes / 60}
          step="any"
          value={hours}
          onChange={(event) => setHours(event.target.value)}
          error={intervalValid || hours === "" ? undefined : t("This is not an interval the sync can run at.")}
        />
        <Switch
          label={t("Apply automatically")}
          help={t("The scheduled sync applies what it finds. Off, it only prepares a preview and says so.")}
          checked={settings.autoApply}
          onChange={(value) => set("autoApply", value)}
        />
        <Switch
          label={t("Keep what was changed in Mediarr")}
          help={t("A value changed by hand since the sync wrote it is left as it is.")}
          checked={settings.keepLocalEdits}
          onChange={(value) => set("keepLocalEdits", value)}
        />
        <Switch
          label={t("Delete formats no longer used")}
          help={t("Custom formats the sync created and no picked profile uses any more are deleted, unless a quality profile scores them or they were changed here.")}
          checked={settings.deleteRemovedFormats}
          onChange={(value) => set("deleteRemovedFormats", value)}
        />
        <Switch label={t("Notify")} help={t("Connections set to maintenance notices hear about previews and applied syncs.")} checked={settings.notify} onChange={(value) => set("notify", value)} />
        <div>
          <Button variant="primary" type="submit" busy={save.isPending} disabled={!valid}>
            {t("Save")}
          </Button>
        </div>
        {leaving}
      </form>
      <section aria-labelledby="trash-guide-heading" className="flex flex-col gap-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 id="trash-guide-heading" className="text-lg font-semibold">
            {t("Guide")}
          </h2>
          <Button icon="refresh" busy={check.isPending} onClick={() => check.mutate(undefined)}>
            {t("Check for changes")}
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

/**
 * What is picked, in the one form the server keeps it in, for comparing. Unticking something
 * and ticking it again puts it at the end of its list, and a blank after a name is not kept:
 * neither is a change, and saving it would leave the picks counted as unsaved.
 */
function pickedOf(draft: SelectionDraft): string {
  const picks = draft.profiles.map((pick) => [pick.trashId, pick.name?.trim() || null, pick.scoreSet, [...pick.groups].sort(), [...pick.formats].sort()]);
  // The id comes first in each and is there once, so that it alone decides the order.
  return JSON.stringify([picks.sort(), Object.entries(draft.naming).sort(), draft.qualitySizes, draft.rename]);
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

/** Something picked that the guide in use does not have, and the picks without it. */
interface Gone {
  key: string;
  label: string;
  without: (draft: SelectionDraft) => SelectionDraft;
}

/** What the server would refuse the picks for. None of it has a place in the editor below. */
function goneFrom(catalog: TrashCatalog, draft: SelectionDraft): Gone[] {
  const profiles = new Map(catalog.profiles.map((profile) => [profile.trashId, profile.name]));
  const groups = new Set(catalog.groups.map((group) => group.trashId));
  const formats = new Set(catalog.formats.map((format) => format.trashId));
  const changed = (trashId: string, change: (pick: PickDraft) => PickDraft) => (current: SelectionDraft) => ({
    ...current,
    profiles: current.profiles.map((pick) => (pick.trashId === trashId ? change(pick) : pick)),
  });
  const gone: Gone[] = [];
  for (const pick of draft.profiles) {
    const guideName = profiles.get(pick.trashId);
    if (guideName === undefined) {
      gone.push({
        key: pick.trashId,
        label: t("The quality profile {name}", { name: pick.name ?? pick.trashId }),
        without: (current) => ({ ...current, profiles: current.profiles.filter((other) => other.trashId !== pick.trashId) }),
      });
      continue;
    }
    const name = pick.name ?? guideName;
    for (const id of pick.groups.filter((group) => !groups.has(group))) {
      gone.push({
        key: `${pick.trashId}-group-${id}`,
        label: t("A format group picked for {name} ({id})", { name, id }),
        without: changed(pick.trashId, (held) => ({ ...held, groups: held.groups.filter((group) => group !== id) })),
      });
    }
    for (const id of pick.formats.filter((format) => !formats.has(format))) {
      gone.push({
        key: `${pick.trashId}-format-${id}`,
        label: t("A custom format picked for {name} ({id})", { name, id }),
        without: changed(pick.trashId, (held) => ({ ...held, formats: held.formats.filter((format) => format !== id) })),
      });
    }
  }
  if (draft.qualitySizes !== null && !catalog.qualitySizes.some((sizes) => sizes.trashId === draft.qualitySizes)) {
    gone.push({ key: "sizes", label: t("The quality size preset {id}", { id: draft.qualitySizes }), without: (current) => ({ ...current, qualitySizes: null }) });
  }
  for (const [slot, preset] of Object.entries(draft.naming)) {
    const offered = catalog.naming.find((entry) => entry.slot === slot);
    if (offered?.options[preset] !== undefined) continue;
    gone.push({
      key: `naming-${slot}`,
      label: t("The naming preset {preset} for {slot}", { preset, slot: offered?.label ?? slot }),
      without: (current) => ({ ...current, naming: Object.fromEntries(Object.entries(current.naming).filter(([other]) => other !== slot)) }),
    });
  }
  return gone;
}

/** A description of the guide as text: it is written in HTML, of which only the line breaks are kept. */
function descriptionText(html: string): string {
  // A document made this way runs nothing, loads nothing and is never drawn.
  const read = new DOMParser().parseFromString(html.replace(/<br\s*\/?>/gi, "\n"), "text/html");
  return (read.body.textContent ?? "").trim();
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
      {profile.description ? <p className="text-sm whitespace-pre-line text-ink-muted">{descriptionText(profile.description)}</p> : null}
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField
          label={t("Name in Mediarr")}
          help={t("Left empty, the guide's name is used.")}
          value={pick.name ?? ""}
          placeholder={profile.name}
          onChange={(event) => onChange({ ...pick, name: event.target.value === "" ? null : event.target.value })}
        />
        <SelectField
          label={t("Score set")}
          help={t("The scores the profile's formats get.")}
          value={pick.scoreSet ?? ""}
          onChange={(event) => onChange({ ...pick, scoreSet: event.target.value === "" ? null : event.target.value })}
        >
          <option value="">{t("The profile's own (")}{profile.scoreSet ?? t("default")})</option>
          {catalog.scoreSets.map((set) => (
            <option key={set} value={set}>
              {set}
            </option>
          ))}
        </SelectField>
      </div>
      <p className="text-sm text-ink-muted">
        {tn("One format comes with the profile.", "{count} formats come with the profile.", profile.formats.length)}{" "}
        {(profile.upgradeAllowed ? t("Cutoff {cutoff}, upgrades allowed, minimum score {min}, cutoff score {cutoffScore}.", { cutoff: profile.cutoff, min: profile.minFormatScore, cutoffScore: profile.cutoffFormatScore }) : t("Cutoff {cutoff}, upgrades off, minimum score {min}, cutoff score {cutoffScore}.", { cutoff: profile.cutoff, min: profile.minFormatScore, cutoffScore: profile.cutoffFormatScore }))}
      </p>
      {offered.length > 0 ? (
        <fieldset className="flex flex-col gap-3">
          <legend className="mb-2 text-sm font-medium">{t("Custom format groups")}</legend>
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
                    {group.description ? <span className="text-sm whitespace-pre-line text-ink-muted">{descriptionText(group.description)}</span> : null}
                    {required.length > 0 ? <span className="text-xs text-ink-muted">{t("Always: {map}", { map: required.map((format) => format.name).join(", ") })}</span> : null}
                  </span>
                </label>
                {on && optional.length > 0 ? (
                  <div className="mt-3 grid gap-2 ps-8 sm:grid-cols-2">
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
    done: () => t("The picks for {label} were saved; preview the sync to see what it changes", { label: catalog.label }),
    failed: t("The picks were not saved."),
  });
  const profiles = new Map(catalog.profiles.map((profile) => [profile.trashId, profile]));
  const grouped = catalog.profileGroups.length > 0 ? catalog.profileGroups : [{ name: t("Profiles"), profiles: catalog.profiles.map((profile) => profile.trashId) }];
  const picked = new Map(draft.profiles.map((pick) => [pick.trashId, pick]));
  const setPick = (trashId: string, pick: PickDraft | null) =>
    setDraft((current) => {
      const rest = current.profiles.filter((item) => item.trashId !== trashId);
      return { ...current, profiles: pick ? [...rest, pick] : rest };
    });
  const dirty = pickedOf(draft) !== pickedOf(saved);
  const leaving = useUnsaved(dirty);
  const gone = goneFrom(catalog, draft);

  return (
    <div className="flex flex-col gap-6">
      {gone.length > 0 ? (
        <Banner tone="warn" title={t("The guide no longer has some of what is picked")}>
          <p>{t("The picks cannot be saved while they hold any of these. Remove them, then save.")}</p>
          <ul className="mt-2 flex flex-col gap-2">
            {gone.map((entry) => (
              <li key={entry.key} className="flex flex-wrap items-center gap-2">
                <span className="min-w-0 flex-1 wrap-anywhere">{entry.label}</span>
                <Button aria-label={t("Remove {name}", { name: entry.label })} onClick={() => setDraft(entry.without)}>
                  {t("Remove")}
                </Button>
              </li>
            ))}
          </ul>
        </Banner>
      ) : null}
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
                        {t("Guide")}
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
          {t("Quality sizes and naming")}
        </h3>
        <SelectField
          label={t("Quality size preset")}
          value={draft.qualitySizes ?? ""}
          onChange={(event) => setDraft({ ...draft, qualitySizes: event.target.value === "" ? null : event.target.value })}
        >
          <option value="">{t("Leave the sizes as they are")}</option>
          {catalog.qualitySizes.map((sizes) => (
            <option key={sizes.trashId} value={sizes.trashId}>
              {sizes.name}
            </option>
          ))}
        </SelectField>
        <SelectField
          label={t("Renaming")}
          value={draft.rename === null ? "" : draft.rename ? "on" : "off"}
          onChange={(event) => setDraft({ ...draft, rename: event.target.value === "" ? null : event.target.value === "on" })}
        >
          <option value="">{t("Leave as it is")}</option>
          <option value="on">{t("Rename files")}</option>
          <option value="off">{t("Do not rename files")}</option>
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
            <option value="">{t("Leave as it is")}</option>
            {Object.keys(slot.options).map((name) => (
              <option key={name} value={name}>
                {name}
              </option>
            ))}
          </SelectField>
        ))}
      </section>
      <div className="flex flex-wrap gap-2">
        <Button variant="primary" busy={save.isPending} disabled={!dirty} onClick={() => save.mutate(undefined)}>
          {t("Save picks")}
        </Button>
        <Button disabled={!dirty} onClick={() => setDraft(saved)}>
          {t("Undo changes")}
        </Button>
      </div>
      {leaving}
    </div>
  );
}

function Picks({ choose }: { choose: (change: () => void) => void }) {
  const catalogs = useQuery(trashCatalogQuery());
  const selections = useQuery(trashSelectionsQuery());
  const [mediaType, setMediaType] = useState<string | null>(null);
  return (
    <QueryView query={catalogs} loading={t("Loading the guide")} failure={t("The guide could not be read.")}>
      {(list) => {
        if (list.length === 0) {
          return (
            <EmptyState icon="library" title={t("No media type to sync")}>
              {t("The guide has profiles for films and series; neither is set up in this Mediarr.")}
            </EmptyState>
          );
        }
        const current = list.find((catalog) => catalog.mediaType === mediaType) ?? list[0];
        if (!current) return null;
        const saved = selections.data?.find((view) => view.mediaType === current.mediaType)?.selection;
        return (
          <div className="flex flex-col gap-6">
            <div className="flex flex-wrap gap-2" role="group" aria-label={t("Media type")}>
              {list.map((catalog) => (
                <Button key={catalog.mediaType} variant={catalog.mediaType === current.mediaType ? "primary" : "secondary"} aria-pressed={catalog.mediaType === current.mediaType} onClick={() => catalog.mediaType !== current.mediaType && choose(() => setMediaType(catalog.mediaType))}>
                  {catalog.label}
                </Button>
              ))}
            </div>
            {saved ? (
              <SelectionEditor key={`${current.mediaType}-${JSON.stringify(saved)}`} catalog={current} saved={saved} />
            ) : (
              <QueryView query={selections} loading={t("Loading the picks")} failure={t("The picks could not be loaded.")} compact>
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
          <input type="checkbox" className="size-5 shrink-0 accent-(--color-accent)" aria-label={t("Apply {name}", { name: item.name })} checked={selected} onChange={(event) => onSelect(event.target.checked)} />
        ) : null}
        <Badge tone={actionTone(item)}>{PLAN_ACTION_LABEL[item.action]}</Badge>
        <span className="text-sm text-ink-muted">{PLAN_KIND_LABEL[item.kind]}</span>
        <span className="min-w-0 flex-1 font-medium wrap-anywhere">{item.name}</span>
      </div>
      {item.changes.length > 0 ? (
        <table className="w-full text-start text-sm">
          <thead className="text-ink-muted">
            <tr>
              <th className="py-1 pe-3 font-normal text-start">{t("Value")}</th>
              <th className="py-1 pe-3 font-normal text-start">{t("Now")}</th>
              <th className="py-1 pe-3 font-normal text-start">{t("Guide")}</th>
              {pinnable ? <th className="py-1 font-normal text-start">{t("Keep")}</th> : null}
            </tr>
          </thead>
          <tbody>
            {item.changes.map((change) => (
              <tr key={change.field} className="align-top">
                <td className="py-1 pe-3">{change.label}</td>
                <td className="py-1 pe-3 text-ink-muted wrap-anywhere">{change.before ?? "—"}</td>
                <td className="py-1 pe-3 wrap-anywhere">{change.after ?? "—"}</td>
                {pinnable ? (
                  <td className="py-1">
                    {(PINNABLE.has(change.field) || change.field.startsWith("score:")) && change.before !== null ? (
                      <Button busy={pinning} onClick={() => onPin(change.field)}>
                        {t("Keep mine")}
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
                {t("{label}: kept {how}", { label: kept.label, how: kept.local ?? t("as it is") })}
                {kept.guide !== null ? t(", the guide says {guide}", { guide: kept.guide }) : ""}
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
    done: (fresh) => (fresh.pending === 0 ? t("Nothing would change") : t("{pending} change(s) are waiting", { pending: fresh.pending })),
    failed: t("The preview could not be made."),
    onDone: () => setSelected(new Set()),
  });
  const queryClient = useQueryClient();
  const send = async (keys: string[]) => {
    try {
      // The server refuses when a sync would no longer do what is shown here.
      return await apiPost<TrashSyncRecord>("/trash/apply", { keys, previewedAt: plan.generatedAt });
    } catch (error) {
      // It keeps the plan as it is now, which takes the place of the one on the screen.
      if (error instanceof ApiError && error.status === 409) void queryClient.invalidateQueries({ queryKey: ["trashSync"] });
      throw error;
    }
  };
  const apply = useAction(send, {
    refresh: ["trashSync", "trashHistory", "customFormat", "qualityProfile", "qualityDefinition", "naming"],
    done: (record) => record.summary,
    failed: t("The sync was not applied."),
    onDone: () => {
      setSelected(new Set());
      setConfirmAll(false);
    },
  });
  const pin = useAction((input: TrashOverrideInput) => apiPost<TrashOverride>("/trash/override", input), {
    refresh: ["trashOverride", "trashSync"],
    done: () => t("The value is kept; later syncs leave it alone"),
    failed: t("The value could not be pinned."),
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
          {t("Preview again")}
        </Button>
        <Button icon="search" busy={refresh.isPending} onClick={() => refresh.mutate(true)}>
          {t("Check the guide and preview")}
        </Button>
        <span className="flex-1" />
        <Button disabled={selected.size === 0} busy={apply.isPending} onClick={() => apply.mutate([...selected])}>
          {t("Apply selected ({size})", { size: selected.size })}
        </Button>
        <Button variant="primary" disabled={pending.length === 0} busy={apply.isPending} onClick={() => setConfirmAll(true)}>
          {t("Apply all")}
        </Button>
      </div>
      <p className="text-sm text-ink-muted">
        {t("Made {relative} from {guideLabel}. {create} to create, {update} to change, {delete} to delete.", { relative: formatRelative(plan.generatedAt), guideLabel: guideLabel(plan.guide), create: counts.create, update: counts.update, delete: counts.delete })}
      </p>
      {plan.problems.length > 0 ? (
        <Banner tone="warn" title={t("Some picks could not be planned")}>
          <ul className="list-disc ps-5">
            {plan.problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Banner>
      ) : null}
      <Switch label={t("Show what does not change")} checked={showUnchanged} onChange={setShowUnchanged} />
      {shown.length === 0 ? (
        <EmptyState icon="check" title={t("Nothing to change")}>
          {t("Mediarr has what the guide says for everything picked, or keeps its own values where they are pinned or were changed here.")}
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
        title={t("Apply the whole sync?")}
        confirmLabel={t("Apply all")}
        destructive={counts.delete > 0}
        busy={apply.isPending}
        onConfirm={() => apply.mutate([])}
        onClose={() => setConfirmAll(false)}
      >
        {t("{create} item(s) are created, {update} changed and {delete} deleted. Values that are pinned or were changed in Mediarr stay as they are.", { create: counts.create, update: counts.update, delete: counts.delete })}
      </ConfirmDialog>
    </div>
  );
}

function Pinned() {
  const overrides = useQuery(trashOverridesQuery());
  const catalogs = useQuery(trashCatalogQuery());
  const remove = useAction((pinned: TrashOverride) => apiDelete(`/trash/override/${pinned.id}`), {
    refresh: ["trashOverride", "trashSync"],
    done: () => t("The value is no longer pinned; the next sync writes the guide's"),
    failed: t("The value could not be unpinned."),
  });
  const profileName = (pinned: TrashOverride) =>
    catalogs.data?.find((catalog) => catalog.mediaType === pinned.mediaType)?.profiles.find((profile) => profile.trashId === pinned.profile)?.name ?? pinned.profile;
  const formatName = (pinned: TrashOverride, field: string) => {
    if (!field.startsWith("score:")) return field;
    const id = field.slice("score:".length);
    const name = catalogs.data?.find((catalog) => catalog.mediaType === pinned.mediaType)?.formats.find((format) => format.trashId === id)?.name;
    return t("Score of {value}", { value: name ?? id });
  };
  return (
    <section aria-labelledby="trash-pinned-heading" className="flex flex-col gap-3">
      <h2 id="trash-pinned-heading" className="text-lg font-semibold">
        {t("Pinned values")}
      </h2>
      <QueryView query={overrides} loading={t("Loading pinned values")} failure={t("The pinned values could not be loaded.")} compact>
        {(list) =>
          list.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Nothing is pinned. Use “Keep mine” in the preview to keep a value of a synced profile.")}</p>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {list.map((pinned) => (
                <li key={pinned.id} className="flex items-center justify-between gap-3 px-4 py-2 text-sm">
                  <span className="min-w-0 wrap-anywhere">
                    <span className="font-medium">{profileName(pinned)}</span> — {formatName(pinned, pinned.field)}: <code>{JSON.stringify(pinned.value)}</code>
                  </span>
                  <IconButton icon="trash" label={t("Unpin {field} of {profileName}", { field: pinned.field, profileName: profileName(pinned) })} busy={remove.isPending} onClick={() => remove.mutate(pinned)} />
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
      <QueryView query={plan} loading={t("Comparing the guide with Mediarr")} failure={t("The preview could not be made.")}>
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
    <QueryView query={history} loading={t("Loading the sync history")} failure={t("The sync history could not be loaded.")}>
      {(data) =>
        data.records.length === 0 ? (
          <EmptyState icon="history" title={t("No sync was applied yet")}>
            {t("Applied syncs are listed here with every change they made.")}
          </EmptyState>
        ) : (
          <>
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {data.records.map((record) => (
                <li key={record.id} className="flex flex-col gap-2 px-4 py-3">
                  <button type="button" className="flex flex-wrap items-center gap-3 text-start" aria-expanded={open === record.id} onClick={() => setOpen(open === record.id ? null : record.id)}>
                    <span className="font-medium">{formatDateTime(record.startedAt)}</span>
                    <Badge>{record.trigger}</Badge>
                    {record.failed > 0 ? <Badge tone="danger">{t("{failed} failed", { failed: record.failed })}</Badge> : <Badge tone="ok">{t("{applied} applied", { applied: record.applied })}</Badge>}
                    <span className="min-w-0 flex-1 text-sm text-ink-muted">{record.summary}</span>
                  </button>
                  {open === record.id ? (
                    <div className="flex flex-col gap-2 text-sm">
                      <p className="text-ink-muted">{t("From {guideLabel}.", { guideLabel: guideLabel({ origin: record.origin, commit: record.commit, fetchedAt: null, checkedAt: null, fallbackReason: null, problems: [] }) })}</p>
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
                              <ul className="mt-1 list-disc ps-5 text-ink-muted">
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
            <Pagination page={page} pageSize={data.pageSize} total={data.total} onPage={setPage} />
          </>
        )
      }
    </QueryView>
  );
}

export function TrashGuidesPage() {
  const [tab, setTab] = useState<Tab>("source");
  const settings = useQuery(trashSettingsQuery());
  // Another part of the page, or another media type, takes the form that is shown away.
  const { choose, under, question } = useUnsavedChoice();
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        {t("The TRaSH guides keep custom formats, quality profiles, quality sizes and naming that work well together. Pick what to use, preview what a sync would change, and apply all of it or only some. Custom formats and profiles stay linked to the guide by its ids, so renaming them here does not unlink them.")}
      </p>
      <div className="mb-6 flex flex-wrap gap-2" role="group" aria-label={t("Part of the guide sync")}>
        {TABS.map((item) => (
          <Button key={item.id} variant={tab === item.id ? "primary" : "secondary"} aria-pressed={tab === item.id} onClick={() => item.id !== tab && choose(() => setTab(item.id))}>
            {item.label}
          </Button>
        ))}
      </div>
      {tab === "source"
        ? under(
            <QueryView query={settings} loading={t("Loading the guide sync settings")} failure={t("The guide sync settings could not be loaded.")}>
              {(view) => <SourceForm key={JSON.stringify(view.settings) + view.intervalMinutes} view={view} />}
            </QueryView>,
          )
        : null}
      {tab === "picks" ? under(<Picks choose={choose} />) : null}
      {tab === "preview" ? <Preview /> : null}
      {tab === "history" ? <History /> : null}
      {question}
    </>
  );
}
