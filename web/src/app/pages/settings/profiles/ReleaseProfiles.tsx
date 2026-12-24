import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagLabels, TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { PreferredTerm, ReleaseMediaType, ReleaseProfile, ReleaseProfileInput } from "@/lib/api-types";
import { indexersQuery } from "@/lib/indexers";
import { tagListQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { SectionHeading, TermsField, releaseProfilesQuery, withMediaType } from "./common";
import { t } from "@/lib/i18n";

const REFRESH = ["releaseProfile"];

const TERM_HELP = t("One per line. A plain term is matched anywhere in the release title, without regard to case; a term written /like this/i is a regular expression.");

/** A preferred term being edited; the key keeps the row while its text changes. */
interface PreferredRow extends PreferredTerm {
  key: number;
}

function PreferredTerms({ rows, onChange }: { rows: PreferredRow[]; onChange: (rows: PreferredRow[]) => void }) {
  const next = Math.max(0, ...rows.map((row) => row.key)) + 1;
  const change = (key: number, patch: Partial<PreferredTerm>) => onChange(rows.map((row) => (row.key === key ? { ...row, ...patch } : row)));
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">{t("Preferred terms")}</legend>
      <p className="text-sm text-ink-muted">{t("Each term a release contains adds its score (or takes it away, when negative); releases with a higher total are preferred.")}</p>
      {rows.length > 0 ? (
        <ul className="flex flex-col gap-2">
          {rows.map((row) => (
            <li key={row.key} className="flex items-center gap-2">
              <input
                value={row.term}
                aria-label={t("Preferred term")}
                placeholder={t("Term or /regular expression/i")}
                spellCheck={false}
                autoCapitalize="none"
                onChange={(event) => change(row.key, { term: event.target.value })}
                className="min-h-11 min-w-0 flex-1 rounded-lg border border-edge bg-canvas px-3 font-mono text-base sm:text-sm"
              />
              <input
                type="number"
                step={1}
                inputMode="numeric"
                aria-label={t("Score of {value}", { value: row.term || t("the term") })}
                defaultValue={row.score}
                onChange={(event) => {
                  const score = Number.parseInt(event.target.value, 10);
                  change(row.key, { score: Number.isFinite(score) ? score : 0 });
                }}
                className="min-h-11 w-28 rounded-lg border border-edge bg-canvas px-3 text-base sm:text-sm"
              />
              <IconButton icon="trash" label={t("Remove {value}", { value: row.term || t("the term") })} onClick={() => onChange(rows.filter((other) => other.key !== row.key))} />
            </li>
          ))}
        </ul>
      ) : null}
      <div>
        <Button icon="plus" onClick={() => onChange([...rows, { key: next, term: "", score: 0 }])}>
          {t("Add preferred term")}
        </Button>
      </div>
    </fieldset>
  );
}

function ReleaseProfileForm({ media, profile, onClose }: { media: ReleaseMediaType; profile: ReleaseProfile | null; onClose: () => void }) {
  const indexers = useQuery(indexersQuery());
  const [name, setName] = useState(profile?.name ?? "");
  const [enabled, setEnabled] = useState(profile?.enabled ?? true);
  const [required, setRequired] = useState<string[]>(profile?.required ?? []);
  const [ignored, setIgnored] = useState<string[]>(profile?.ignored ?? []);
  const [preferred, setPreferred] = useState<PreferredRow[]>(() => (profile?.preferred ?? []).map((term, index) => ({ ...term, key: index + 1 })));
  const [includePreferred, setIncludePreferred] = useState(profile?.includePreferredWhenRenaming ?? false);
  const [indexerId, setIndexerId] = useState<number | null>(profile?.indexerId ?? null);
  const [tags, setTags] = useState<number[]>(profile?.tags ?? []);
  const terms = preferred.filter((row) => row.term.trim() !== "").map(({ term, score }) => ({ term: term.trim(), score }));
  const input: ReleaseProfileInput = {
    name: name.trim(),
    enabled,
    required,
    ignored,
    preferred: terms,
    includePreferredWhenRenaming: includePreferred,
    indexerId,
    tags,
  };
  const save = useAction(
    () => (profile ? apiPut<ReleaseProfile>(`/releaseprofile/${profile.id}`, input) : apiPost<ReleaseProfile>(withMediaType("/releaseprofile", media.mediaType), input)),
    {
      refresh: REFRESH,
      done: (saved) => t("The release profile {value} was saved", { value: saved.name || t("without a name") }),
      failed: t("The release profile was not saved."),
      onDone: onClose,
    },
  );
  const ready = required.length > 0 || ignored.length > 0 || terms.length > 0;
  const formId = "release-profile-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={profile ? t("Edit release profile") : t("Add a release profile")}
      onClose={onClose}
      footer={
        <>
          {ready ? null : <span className="me-auto text-sm text-ink-muted">{t("Give at least one required, ignored or preferred term.")}</span>}
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-5">
        <TextField label={t("Name")} help={t("Optional; it only tells profiles apart.")} value={name} onChange={(event) => setName(event.target.value)} autoComplete="off" />
        <Switch label={t("Enabled")} checked={enabled} onChange={setEnabled} />
        <TermsField label={t("Must contain")} help={t("The release must contain at least one of these. {tERM_HELP}", { tERM_HELP: TERM_HELP })} value={required} onChange={setRequired} />
        <TermsField label={t("Must not contain")} help={t("The release must contain none of these. {tERM_HELP}", { tERM_HELP: TERM_HELP })} value={ignored} onChange={setIgnored} />
        <PreferredTerms rows={preferred} onChange={setPreferred} />
        <Switch
          label={t("Include preferred terms when renaming")}
          help={t("The {Preferred Words} naming token then names the preferred terms the release contained.")}
          checked={includePreferred}
          onChange={setIncludePreferred}
        />
        <SelectField
          label={t("Indexer")}
          help={t("Apply the profile only to releases from this indexer.")}
          value={indexerId === null ? "" : String(indexerId)}
          onChange={(event) => setIndexerId(event.target.value === "" ? null : Number(event.target.value))}
        >
          <option value="">{t("Every indexer")}</option>
          {(indexers.data ?? []).map((indexer) => (
            <option key={indexer.id} value={indexer.id}>
              {indexer.name}
            </option>
          ))}
          {indexerId !== null && indexers.data && !indexers.data.some((indexer) => indexer.id === indexerId) ? <option value={indexerId}>{t("Indexer {indexerId}", { indexerId })}</option> : null}
        </SelectField>
        <TagPicker help={t("The profile applies to titles with one of these tags; to every title when it has none.")} value={tags} onChange={setTags} />
      </form>
    </Dialog>
  );
}

function TermList({ label, terms }: { label: string; terms: string[] }) {
  if (terms.length === 0) return null;
  return (
    <>
      <dt className="text-ink-muted">{label}</dt>
      <dd className="flex min-w-0 flex-wrap gap-1">
        {terms.map((term) => (
          // Not a Badge, which cuts its text short: where two long terms differ may be at the end.
          <span key={term} className="min-w-0 rounded-xl border border-line px-2 py-0.5 font-mono text-xs wrap-anywhere text-ink-muted">
            {term}
          </span>
        ))}
      </dd>
    </>
  );
}

export function ReleaseProfiles({ media }: { media: ReleaseMediaType }) {
  const profiles = useQuery(releaseProfilesQuery(media.mediaType));
  const tags = useQuery(tagListQuery());
  const indexers = useQuery(indexersQuery());
  const [editing, setEditing] = useState<ReleaseProfile | "new" | null>(null);
  const [removing, setRemoving] = useState<ReleaseProfile | null>(null);
  const remove = useAction((profile: ReleaseProfile) => apiDelete(`/releaseprofile/${profile.id}`), {
    refresh: REFRESH,
    done: () => t("The release profile was removed"),
    failed: t("The release profile was not removed."),
    onDone: () => setRemoving(null),
  });
  const indexerName = (id: number) => indexers.data?.find((indexer) => indexer.id === id)?.name ?? t("Indexer {id}", { id });
  return (
    <section aria-labelledby="release-profiles-heading" className="flex flex-col gap-3">
      <SectionHeading
        id="release-profiles-heading"
        title={t("Release profiles")}
        action={
          <Button icon="plus" onClick={() => setEditing("new")}>
            {t("Add profile")}
          </Button>
        }
      >
        {t("Words a release must contain, must not contain, or is preferred for.")}
      </SectionHeading>
      <QueryView query={profiles} loading={t("Loading release profiles")} failure={t("The release profiles could not be loaded.")} compact>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="tasks" title={t("No release profile")}>
              {t("Every release is judged on its quality and custom formats alone.")}
            </EmptyState>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {list.map((profile) => (
                // The buttons go below the text where the two do not fit side by side.
                <li key={profile.id} className="flex flex-wrap items-start justify-end gap-3 px-4 py-3">
                  <div className="flex min-w-0 grow basis-48 flex-col gap-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium wrap-anywhere">{profile.name || t("Without a name")}</span>
                      {profile.enabled ? null : <Badge tone="warn">{t("Disabled")}</Badge>}
                      {profile.indexerId ? <Badge>{indexerName(profile.indexerId)}</Badge> : null}
                    </div>
                    <dl className="grid grid-cols-[fit-content(50%)_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
                      <TermList label={t("Must contain")} terms={profile.required} />
                      <TermList label={t("Must not contain")} terms={profile.ignored} />
                      <TermList label={t("Preferred")} terms={profile.preferred.map((term) => `${term.term} (${term.score > 0 ? "+" : ""}${term.score})`)} />
                      <dt className="text-ink-muted">{t("Tags")}</dt>
                      <dd>
                        <TagLabels ids={profile.tags} tags={tags.data} />
                      </dd>
                    </dl>
                  </div>
                  <div className="flex flex-wrap justify-end gap-1">
                    <IconButton icon="edit" label={t("Edit {value}", { value: profile.name || t("the release profile") })} onClick={() => setEditing(profile)} />
                    <IconButton icon="trash" label={t("Remove {value}", { value: profile.name || t("the release profile") })} onClick={() => setRemoving(profile)} />
                  </div>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
      {editing !== null ? <ReleaseProfileForm media={media} profile={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this release profile?")}
        confirmLabel={t("Remove profile")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Its terms no longer count for any release.")}
      </ConfirmDialog>
    </section>
  );
}
