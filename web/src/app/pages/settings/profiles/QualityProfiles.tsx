import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { ProfileItem, QualityProfile, QualityProfileInput, ReleaseCatalog, ReleaseLanguage, ReleaseMediaType } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { IntegerField, SectionHeading, catalogQuery, qualityProfileSchemaQuery, qualityProfilesQuery, withMediaType } from "./common";
import { t } from "@/lib/i18n";

const REFRESH = ["qualityProfile"];
/** Group ids start here; quality ids stay below it. */
const FIRST_GROUP_ID = 1000;

const isGroup = (item: ProfileItem) => item.quality === undefined || item.quality === null;
const keyOf = (item: ProfileItem) => (isGroup(item) ? `group-${item.id ?? 0}` : `quality-${item.quality ?? 0}`);
/** What the cutoff names an item by: a group's id or a quality's. */
const cutoffIdOf = (item: ProfileItem) => (isGroup(item) ? (item.id ?? 0) : (item.quality ?? 0));

function qualityName(catalog: ReleaseCatalog, id: number | null | undefined): string {
  return catalog.qualities.find((quality) => quality.id === id)?.name ?? t("Quality {id}", { id: id ?? "?" });
}

function itemName(catalog: ReleaseCatalog, item: ProfileItem): string {
  return isGroup(item) ? (item.name ?? t("Group")) : qualityName(catalog, item.quality);
}

/** The name of the item a profile stops upgrading at. */
export function cutoffName(catalog: ReleaseCatalog, profile: QualityProfile): string {
  const item = profile.items.find((entry) => cutoffIdOf(entry) === profile.cutoff);
  return item ? itemName(catalog, item) : t("Quality {id}", { id: profile.cutoff });
}

interface Draft {
  name: string;
  upgradeAllowed: boolean;
  cutoff: number;
  /** Highest first, as the list shows them; the server keeps them lowest first. */
  items: ProfileItem[];
  minFormatScore: number;
  cutoffFormatScore: number;
  minUpgradeFormatScore: number;
  scores: Record<number, number>;
  language: ReleaseLanguage | null;
}

function draftOf(profile: QualityProfile): Draft {
  return {
    name: profile.name,
    upgradeAllowed: profile.upgradeAllowed,
    cutoff: profile.cutoff,
    items: [...profile.items].reverse().map((item) => ({ ...item, items: [...(item.items ?? [])] })),
    minFormatScore: profile.minFormatScore,
    cutoffFormatScore: profile.cutoffFormatScore,
    minUpgradeFormatScore: profile.minUpgradeFormatScore,
    scores: Object.fromEntries(profile.formatItems.map((format) => [format.format, format.score])),
    language: profile.language ?? null,
  };
}

/**
 * What the profile stops upgrading at. With upgrades off there is nothing to choose, but the
 * server still wants an allowed quality or group: the lowest one then stands in for a cutoff
 * that is not allowed.
 */
function cutoffOf(draft: Draft): number {
  const allowed = draft.items.filter((item) => item.allowed);
  const lowest = allowed[allowed.length - 1];
  if (draft.upgradeAllowed || !lowest || allowed.some((item) => cutoffIdOf(item) === draft.cutoff)) return draft.cutoff;
  return cutoffIdOf(lowest);
}

function inputOf(draft: Draft, catalog: ReleaseCatalog): QualityProfileInput {
  return {
    name: draft.name.trim(),
    upgradeAllowed: draft.upgradeAllowed,
    cutoff: cutoffOf(draft),
    // Qualities in a group share the group's allowance.
    items: [...draft.items].reverse().map((item) =>
      isGroup(item)
        ? { id: item.id ?? null, name: (item.name ?? "").trim(), items: (item.items ?? []).map((inner) => ({ quality: inner.quality ?? null, allowed: item.allowed })), allowed: item.allowed }
        : { quality: item.quality ?? null, allowed: item.allowed },
    ),
    minFormatScore: draft.minFormatScore,
    cutoffFormatScore: draft.cutoffFormatScore,
    minUpgradeFormatScore: draft.minUpgradeFormatScore,
    formatItems: Object.entries(draft.scores)
      .filter(([, score]) => score !== 0)
      .map(([format, score]) => ({ format: Number(format), score })),
    language: catalog.kind === "movie" ? draft.language : null,
  };
}

/** The ordered qualities of a profile: allowed or not, grouped, highest first. */
function QualityItems({ catalog, draft, setDraft }: { catalog: ReleaseCatalog; draft: Draft; setDraft: (change: (draft: Draft) => Draft) => void }) {
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const items = draft.items;

  const update = (change: (items: ProfileItem[]) => ProfileItem[]) => setDraft((current) => ({ ...current, items: change(current.items) }));
  const move = (index: number, by: number) =>
    update((list) => {
      const to = index + by;
      if (to < 0 || to >= list.length) return list;
      const next = [...list];
      const [item] = next.splice(index, 1);
      if (item) next.splice(to, 0, item);
      return next;
    });
  const toggleAllowed = (index: number) => update((list) => list.map((item, i) => (i === index ? { ...item, allowed: !item.allowed } : item)));
  const rename = (index: number, name: string) => update((list) => list.map((item, i) => (i === index ? { ...item, name } : item)));

  const group = () => {
    const chosen = items.filter((item) => !isGroup(item) && selected.has(item.quality ?? -1));
    if (chosen.length === 0) return;
    const nextId = Math.max(FIRST_GROUP_ID - 1, ...items.filter(isGroup).map((item) => item.id ?? 0)) + 1;
    const at = items.findIndex((item) => chosen.includes(item));
    const made: ProfileItem = {
      id: nextId,
      name: chosen.map((item) => qualityName(catalog, item.quality)).join(" / "),
      items: chosen.map((item) => ({ quality: item.quality ?? null, allowed: item.allowed })),
      allowed: chosen.some((item) => item.allowed),
    };
    setDraft((current) => {
      const rest = current.items.filter((item) => !chosen.includes(item));
      const next = [...rest];
      next.splice(Math.min(at, rest.length), 0, made);
      // A quality that was the cutoff is now reached through its group.
      const cutoff = chosen.some((item) => item.quality === current.cutoff) ? nextId : current.cutoff;
      return { ...current, items: next, cutoff };
    });
    setSelected(new Set());
  };

  const ungroup = (index: number) =>
    setDraft((current) => {
      const target = current.items[index];
      if (!target || !isGroup(target)) return current;
      const inner = (target.items ?? []).map((entry) => ({ quality: entry.quality ?? null, allowed: target.allowed, items: [] }));
      const next = [...current.items];
      next.splice(index, 1, ...inner);
      const cutoff = current.cutoff === target.id ? (inner[0]?.quality ?? current.cutoff) : current.cutoff;
      return { ...current, items: next, cutoff };
    });

  /** Takes one quality out of a group; it goes just below the group. */
  const takeOut = (index: number, quality: number) =>
    setDraft((current) => {
      const target = current.items[index];
      if (!target || !isGroup(target)) return current;
      const remaining = (target.items ?? []).filter((entry) => entry.quality !== quality);
      const next = [...current.items];
      const single: ProfileItem = { quality, allowed: target.allowed, items: [] };
      if (remaining.length === 0) {
        next.splice(index, 1, single);
        return { ...current, items: next, cutoff: current.cutoff === target.id ? quality : current.cutoff };
      }
      next.splice(index, 1, { ...target, items: remaining }, single);
      return { ...current, items: next };
    });

  const toggleSelected = (quality: number) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(quality)) next.delete(quality);
      else next.add(quality);
      return next;
    });

  return (
    // A fieldset is as wide as its widest content unless told otherwise, which on a phone put
    // the buttons of every row off the screen.
    <fieldset className="flex min-w-0 flex-col gap-2">
      <legend className="text-sm font-medium">{t("Qualities")}</legend>
      <p className="text-sm text-ink-muted">
        {t("Highest first. Releases of a higher quality are preferred; qualities in a group count as equal. Tick qualities on the left to put them in a group.")}
      </p>
      <div className="flex flex-wrap gap-2">
        <Button icon="plus" onClick={group} disabled={selected.size === 0}>
          {t("Group the ticked qualities")}
        </Button>
      </div>
      <ol className="divide-y divide-line rounded-xl border border-line bg-surface">
        {items.map((item, index) => {
          const name = itemName(catalog, item);
          return (
            <li key={keyOf(item)} className="flex flex-col gap-2 px-3 py-2">
              <div className="flex items-center gap-3">
                {isGroup(item) ? (
                  <span className="w-5 shrink-0" aria-hidden="true" />
                ) : (
                  <input
                    type="checkbox"
                    className="size-5 shrink-0"
                    aria-label={t("Choose {name} for a group", { name })}
                    checked={selected.has(item.quality ?? -1)}
                    onChange={() => toggleSelected(item.quality ?? -1)}
                  />
                )}
                <label className="flex min-w-0 flex-1 items-center gap-2">
                  <input type="checkbox" className="size-5 shrink-0" checked={item.allowed} onChange={() => toggleAllowed(index)} aria-label={t("Allow {name}", { name })} />
                  {isGroup(item) ? (
                    <input
                      value={item.name ?? ""}
                      aria-label={t("Group name")}
                      onChange={(event) => rename(index, event.target.value)}
                      className="min-h-9 min-w-0 flex-1 rounded-lg border border-line bg-canvas px-2 text-sm"
                    />
                  ) : (
                    <span className={cn("truncate text-sm", !item.allowed && "text-ink-muted")}>{name}</span>
                  )}
                </label>
                {cutoffIdOf(item) === cutoffOf(draft) ? <Badge tone="accent">{t("Cutoff")}</Badge> : null}
                <div className="flex shrink-0 gap-1">
                  {isGroup(item) ? <IconButton icon="close" label={t("Break up the group {name}", { name })} onClick={() => ungroup(index)} /> : null}
                  <IconButton icon="chevronDown" className="rotate-180" label={t("Move {name} up", { name })} disabled={index === 0} onClick={() => move(index, -1)} />
                  <IconButton icon="chevronDown" label={t("Move {name} down", { name })} disabled={index === items.length - 1} onClick={() => move(index, 1)} />
                </div>
              </div>
              {isGroup(item) ? (
                <ul className="ms-16 flex flex-wrap gap-2">
                  {(item.items ?? []).map((inner) => (
                    <li key={inner.quality ?? 0} className="inline-flex items-center gap-1 rounded-lg border border-line px-2 py-0.5 text-sm">
                      {qualityName(catalog, inner.quality)}
                      <IconButton
                        icon="close"
                        className="min-h-8 min-w-8"
                        label={t("Take {qualityName} out of the group", { qualityName: qualityName(catalog, inner.quality) })}
                        onClick={() => takeOut(index, inner.quality ?? 0)}
                      />
                    </li>
                  ))}
                </ul>
              ) : null}
            </li>
          );
        })}
      </ol>
    </fieldset>
  );
}

function ProfileForm({ media, catalog, profile, onClose }: { media: ReleaseMediaType; catalog: ReleaseCatalog; profile: QualityProfile; onClose: () => void }) {
  const editing = profile.id > 0;
  const [draft, setDraftState] = useState<Draft>(() => draftOf(profile));
  const setDraft = (change: (draft: Draft) => Draft) => setDraftState(change);
  const input = inputOf(draft, catalog);
  const save = useAction(
    () => (editing ? apiPut<QualityProfile>(`/qualityprofile/${profile.id}`, input) : apiPost<QualityProfile>(withMediaType("/qualityprofile", media.mediaType), input)),
    {
      refresh: REFRESH,
      done: (saved) => t("The quality profile {name} was saved", { name: saved.name }),
      failed: t("The quality profile was not saved."),
      onDone: onClose,
    },
  );
  const allowed = draft.items.filter((item) => item.allowed);
  const cutoffValid = allowed.some((item) => cutoffIdOf(item) === input.cutoff);
  const problem =
    input.name === ""
      ? t("The profile needs a name.")
      : allowed.length === 0
        ? t("Allow at least one quality.")
        : !cutoffValid
          ? t("Choose an allowed quality or group to upgrade until.")
          : draft.items.some((item) => isGroup(item) && (item.name ?? "").trim() === "")
            ? t("Every group needs a name.")
            : draft.minUpgradeFormatScore < 1
              ? t("The minimum score increment is at least 1.")
              : draft.upgradeAllowed && draft.cutoffFormatScore < draft.minFormatScore
                ? t("The upgrade-until score cannot be below the minimum score.")
                : catalog.kind === "movie" && draft.language === null
                  ? t("Choose a language.")
                  : null;
  const formId = "quality-profile-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem === null) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={editing ? t("Edit {name}", { name: profile.name }) : t("Add a quality profile")}
      onClose={onClose}
      footer={
        <>
          {problem ? <span className="me-auto text-sm text-ink-muted">{problem}</span> : null}
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={problem !== null}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-5">
        <TextField label={t("Name")} value={draft.name} onChange={(event) => setDraft((d) => ({ ...d, name: event.target.value }))} required autoComplete="off" />
        <Switch
          label={t("Upgrades allowed")}
          help={t("When off, nothing is downloaded once a file of an allowed quality is there.")}
          checked={draft.upgradeAllowed}
          onChange={(upgradeAllowed) => setDraft((d) => ({ ...d, upgradeAllowed }))}
        />
        <SelectField
          label={t("Upgrade until")}
          help={t("Once a file of this quality (or better) is there, better qualities are no longer looked for.")}
          value={cutoffValid ? String(input.cutoff) : ""}
          disabled={!draft.upgradeAllowed}
          onChange={(event) => setDraft((d) => ({ ...d, cutoff: Number(event.target.value) }))}
        >
          {cutoffValid ? null : <option value="">{t("Choose a quality")}</option>}
          {allowed.map((item) => (
            <option key={keyOf(item)} value={cutoffIdOf(item)}>
              {itemName(catalog, item)}
            </option>
          ))}
        </SelectField>
        {catalog.kind === "movie" ? (
          <SelectField
            label={t("Language")}
            help={t("The language releases must be in. Original is the film's own language; Any takes every language.")}
            value={draft.language ? String(draft.language.id) : ""}
            onChange={(event) => {
              const language = catalog.languages.find((entry) => entry.id === Number(event.target.value)) ?? null;
              setDraft((d) => ({ ...d, language }));
            }}
          >
            {draft.language ? null : <option value="">{t("Choose a language")}</option>}
            {catalog.languages.map((language) => (
              <option key={language.id} value={language.id}>
                {language.name}
              </option>
            ))}
          </SelectField>
        ) : null}
        <QualityItems catalog={catalog} draft={draft} setDraft={setDraft} />
        <fieldset className="flex min-w-0 flex-col gap-3">
          <legend className="text-sm font-medium">{t("Custom formats")}</legend>
          <div className="grid gap-4 sm:grid-cols-3">
            <IntegerField
              label={t("Minimum score")}
              help={t("Releases scoring less are not taken.")}
              value={draft.minFormatScore}
              onChange={(minFormatScore) => setDraft((d) => ({ ...d, minFormatScore }))}
            />
            <IntegerField
              label={t("Upgrade until score")}
              help={t("Once a file scores this, higher scores are no longer looked for.")}
              value={draft.cutoffFormatScore}
              onChange={(cutoffFormatScore) => setDraft((d) => ({ ...d, cutoffFormatScore }))}
            />
            <IntegerField
              label={t("Minimum score increment")}
              help={t("How much a release must score above the file to replace it.")}
              min={1}
              value={draft.minUpgradeFormatScore}
              onChange={(minUpgradeFormatScore) => setDraft((d) => ({ ...d, minUpgradeFormatScore }))}
            />
          </div>
          {profile.formatItems.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("There are no custom formats for {label} yet. Their scores are set here once there are.", { label: media.label.toLowerCase() })}</p>
          ) : (
            <table className="w-full text-sm">
              <thead>
                <tr className="text-start text-ink-muted">
                  <th scope="col" className="py-1 font-medium text-start">
                    {t("Custom format")}
                  </th>
                  <th scope="col" className="w-32 py-1 font-medium text-start">
                    {t("Score")}
                  </th>
                </tr>
              </thead>
              <tbody className="divide-y divide-line">
                {profile.formatItems.map((format) => (
                  <tr key={format.format}>
                    <td className="py-1 pe-3">{format.name ?? t("Format {format}", { format: format.format })}</td>
                    <td className="py-1">
                      <input
                        type="number"
                        step={1}
                        inputMode="numeric"
                        aria-label={t("Score of {value}", { value: format.name ?? t("Format {format}", { format: format.format }) })}
                        defaultValue={draft.scores[format.format] ?? 0}
                        onChange={(event) => {
                          const score = Number.parseInt(event.target.value, 10);
                          setDraft((d) => ({ ...d, scores: { ...d.scores, [format.format]: Number.isFinite(score) ? score : 0 } }));
                        }}
                        className="min-h-9 w-full rounded-lg border border-line bg-canvas px-2 text-sm"
                      />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </fieldset>
      </form>
    </Dialog>
  );
}

export function QualityProfiles({ media }: { media: ReleaseMediaType }) {
  const profiles = useQuery(qualityProfilesQuery(media.mediaType));
  const catalog = useQuery(catalogQuery(media.mediaType));
  const schema = useQuery({ ...qualityProfileSchemaQuery(media.mediaType), enabled: false });
  const [editing, setEditing] = useState<QualityProfile | null>(null);
  const [removing, setRemoving] = useState<QualityProfile | null>(null);
  const remove = useAction((profile: QualityProfile) => apiDelete(`/qualityprofile/${profile.id}`), {
    refresh: REFRESH,
    done: (_, profile) => t("The quality profile {name} was removed", { name: profile.name }),
    failed: t("The quality profile was not removed."),
    onDone: () => setRemoving(null),
  });
  const add = async () => {
    const result = await schema.refetch();
    if (result.data) setEditing({ ...result.data, id: 0, name: "" });
  };
  return (
    <section aria-labelledby="quality-profiles-heading" className="flex flex-col gap-3">
      <SectionHeading
        id="quality-profiles-heading"
        title={t("Quality profiles")}
        action={
          <Button icon="plus" busy={schema.isFetching} onClick={() => void add()}>
            {t("Add profile")}
          </Button>
        }
      >
        {t("Which qualities are wanted, which is best, and when to stop upgrading. Every version of a title has one.")}
      </SectionHeading>
      {schema.error ? <p className="text-sm text-danger">{t("A new profile could not be started: {message}", { message: schema.error.message })}</p> : null}
      <QueryView query={catalog} loading={t("Loading the qualities")} failure={t("The qualities could not be loaded.")} compact>
        {(cat) => (
          <QueryView query={profiles} loading={t("Loading quality profiles")} failure={t("The quality profiles could not be loaded.")} compact>
            {(list) =>
              list.length === 0 ? (
                <EmptyState icon="tasks" title={t("No quality profile")}>
                  {t("Add one: titles cannot be added without a profile.")}
                </EmptyState>
              ) : (
                <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                  {list.map((profile) => {
                    const allowed = [...profile.items].reverse().filter((item) => item.allowed);
                    return (
                      <li key={profile.id} className="flex flex-col gap-2 rounded-xl border border-line bg-surface p-4">
                        <div className="flex items-start justify-between gap-2">
                          <h3 className="min-w-0 font-medium wrap-anywhere">{profile.name}</h3>
                          <div className="flex shrink-0 gap-1">
                            <IconButton icon="edit" label={t("Edit {name}", { name: profile.name })} onClick={() => setEditing(profile)} />
                            <IconButton icon="trash" label={t("Remove {name}", { name: profile.name })} onClick={() => setRemoving(profile)} />
                          </div>
                        </div>
                        <p className="text-sm text-ink-muted">
                          {profile.upgradeAllowed ? t("Upgrades until {cutoffName}", { cutoffName: cutoffName(cat, profile) }) : t("No upgrades")}
                          {profile.language ? ` · ${profile.language.name}` : ""}
                        </p>
                        <div className="flex flex-wrap gap-1">
                          {allowed.map((item) => (
                            <Badge key={keyOf(item)} tone={cutoffIdOf(item) === profile.cutoff ? "accent" : "neutral"}>
                              {itemName(cat, item)}
                            </Badge>
                          ))}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )
            }
          </QueryView>
        )}
      </QueryView>
      {editing && catalog.data ? <ProfileForm media={media} catalog={catalog.data} profile={editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove {value}?", { value: removing?.name ?? t("this profile") })}
        confirmLabel={t("Remove profile")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("A profile that a version of a title uses cannot be removed: give those versions another profile first.")}
      </ConfirmDialog>
    </section>
  );
}
