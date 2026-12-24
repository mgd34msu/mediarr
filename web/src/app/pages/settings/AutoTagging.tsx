import { queryOptions, useQueries, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagPicker } from "@/app/TagPicker";
import { releaseMediaTypesQuery } from "@/app/pages/releaseMediaTypes";
import { qualityProfilesQuery } from "@/app/pages/settings/profiles/common";
import { metadataProfilesQuery } from "@/app/pages/settings/profiles/MetadataProfiles";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { rootFoldersQuery, tagListQuery } from "@/lib/queries";
import type { AutoTag, AutoTagConditionSchema, AutoTagInput, AutoTagSpecification, AutoTagsApplied } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["autoTag"];

const autoTagsQuery = () => queryOptions({ queryKey: ["autoTag", "list"], queryFn: ({ signal }) => apiGet<AutoTag[]>("/autotagging", signal) });
const autoTagSchemaQuery = () =>
  queryOptions({ queryKey: ["autoTag", "schema"], queryFn: ({ signal }) => apiGet<AutoTagConditionSchema[]>("/autotagging/schema", signal), staleTime: Number.POSITIVE_INFINITY });

const checkbox = "size-5 shrink-0 cursor-pointer accent-(--color-accent)";

function asTexts(value: unknown): string[] {
  return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : typeof value === "string" ? [value] : [];
}

function asNumbers(value: unknown): number[] {
  return Array.isArray(value) ? value.filter((v): v is number => typeof v === "number") : [];
}

function rangeOf(value: unknown): { min?: number; max?: number } {
  const object = value !== null && typeof value === "object" ? (value as Record<string, unknown>) : {};
  return {
    ...(typeof object.min === "number" ? { min: object.min } : {}),
    ...(typeof object.max === "number" ? { max: object.max } : {}),
  };
}

/** The value a new condition of this kind starts with. */
function emptyValue(kind: string): unknown {
  return kind === "range" ? {} : kind === "none" ? null : [];
}

function Choices({ legend, options, chosen, onChange }: { legend: string; options: { value: string; label: string }[]; chosen: string[]; onChange: (chosen: string[]) => void }) {
  if (options.length === 0) return <p className="text-sm text-ink-muted">{t("There is nothing to choose from under {legend} yet.", { legend: legend.toLowerCase() })}</p>;
  return (
    <fieldset className="flex flex-col gap-1">
      <legend className="text-sm font-medium">{legend}</legend>
      {options.map((option) => (
        <label key={option.value} className="flex min-h-9 cursor-pointer items-center gap-3 text-sm">
          <input
            type="checkbox"
            className={checkbox}
            checked={chosen.includes(option.value)}
            onChange={(event) => onChange(event.target.checked ? [...chosen, option.value] : chosen.filter((value) => value !== option.value))}
          />
          {option.label}
        </label>
      ))}
    </fieldset>
  );
}

function ProfileChoices({ value, onChange }: { value: number[]; onChange: (value: number[]) => void }) {
  const types = useQuery(releaseMediaTypesQuery());
  const lists = useQueries({ queries: (types.data ?? []).map((type) => qualityProfilesQuery(type.mediaType)) });
  const options = lists.flatMap((list, index) => (list.data ?? []).map((profile) => ({ value: String(profile.id), label: types.data && types.data.length > 1 ? `${profile.name} (${types.data[index]?.label ?? ""})` : profile.name })));
  return <Choices legend={t("Quality profiles")} options={options} chosen={value.map(String)} onChange={(chosen) => onChange(chosen.map(Number))} />;
}

function MetadataProfileChoices({ value, onChange }: { value: number[]; onChange: (value: number[]) => void }) {
  const profiles = useQuery(metadataProfilesQuery());
  const options = (profiles.data ?? []).map((profile) => ({ value: String(profile.id), label: profile.name }));
  return <Choices legend={t("Metadata profiles")} options={options} chosen={value.map(String)} onChange={(chosen) => onChange(chosen.map(Number))} />;
}

/** What is typed with commas between, as the list it stands for. */
function splitTexts(text: string): string[] {
  return text
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part !== "");
}

/**
 * A list typed as text. The list has no place for a comma or a space just typed after the
 * last word, so the box keeps the text itself, for as long as the text stands for the list.
 */
function TextsInput({ value, onChange }: { value: string[]; onChange: (value: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const read = splitTexts(typed);
  const current = read.length === value.length && read.every((part, at) => part === value[at]);
  return (
    <TextField
      label={t("Values")}
      help={t("Separated by commas. A title meets the condition when it has any of them.")}
      value={current ? typed : value.join(", ")}
      onChange={(event) => {
        setTyped(event.target.value);
        onChange(splitTexts(event.target.value));
      }}
      autoComplete="off"
    />
  );
}

function ValueInput({ kind, value, onChange }: { kind: string; value: unknown; onChange: (value: unknown) => void }) {
  const roots = useQuery(rootFoldersQuery());
  switch (kind) {
    case "texts":
      return <TextsInput value={asTexts(value)} onChange={onChange} />;
    case "ids":
      return null;
    case "paths":
      return (
        <Choices
          legend={t("Root folders")}
          options={(roots.data ?? []).map((root) => ({ value: root.path, label: root.path }))}
          chosen={asTexts(value)}
          onChange={onChange}
        />
      );
    case "range": {
      const range = rangeOf(value);
      const set = (name: "min" | "max", text: string) => {
        const other = name === "min" ? range.max : range.min;
        const here = text.trim() === "" || Number.isNaN(Number(text)) ? undefined : Number(text);
        const min = name === "min" ? here : other;
        const max = name === "max" ? here : other;
        onChange({ ...(min === undefined ? {} : { min }), ...(max === undefined ? {} : { max }) });
      };
      return (
        <div className="grid grid-cols-2 gap-2">
          <TextField label={t("Least")} inputMode="numeric" value={range.min === undefined ? "" : String(range.min)} onChange={(event) => set("min", event.target.value)} />
          <TextField label={t("Most")} inputMode="numeric" value={range.max === undefined ? "" : String(range.max)} onChange={(event) => set("max", event.target.value)} />
        </div>
      );
    }
    default:
      return null;
  }
}

function SpecificationForm({ spec, kinds, onChange, onRemove }: { spec: AutoTagSpecification; kinds: AutoTagConditionSchema[]; onChange: (spec: AutoTagSpecification) => void; onRemove: () => void }) {
  const kind = kinds.find((candidate) => candidate.implementation === spec.implementation);
  const valueKind = kind?.valueKind ?? "none";
  const tags = useQuery(tagListQuery());
  return (
    <fieldset className="flex flex-col gap-3 rounded-lg border border-line p-3">
      <legend className="px-1 text-sm text-ink-muted">{kind?.label ?? spec.implementation}</legend>
      <SelectField
        label={t("Condition")}
        value={spec.implementation}
        onChange={(event) => {
          const next = kinds.find((candidate) => candidate.implementation === event.target.value);
          if (next) onChange({ ...spec, implementation: next.implementation, name: next.label, value: emptyValue(next.valueKind) });
        }}
      >
        {kinds.map((candidate) => (
          <option key={candidate.implementation} value={candidate.implementation}>
            {candidate.label}
          </option>
        ))}
      </SelectField>
      <TextField label={t("Name")} value={spec.name} onChange={(event) => onChange({ ...spec, name: event.target.value })} autoComplete="off" />
      {valueKind === "ids" && spec.implementation === "TagSpecification" ? (
        <TagPicker label={t("Tags")} help={tags.data?.length === 0 ? undefined : t("A title meets the condition when it has any of them.")} value={asNumbers(spec.value)} onChange={(value) => onChange({ ...spec, value })} />
      ) : null}
      {valueKind === "ids" && spec.implementation === "MetadataProfileSpecification" ? <MetadataProfileChoices value={asNumbers(spec.value)} onChange={(value) => onChange({ ...spec, value })} /> : null}
      {valueKind === "ids" && spec.implementation === "QualityProfileSpecification" ? <ProfileChoices value={asNumbers(spec.value)} onChange={(value) => onChange({ ...spec, value })} /> : null}
      <ValueInput kind={valueKind} value={spec.value} onChange={(value) => onChange({ ...spec, value })} />
      <Switch label={t("Negate")} help={t("The condition is met when the title does not match it.")} checked={spec.negate ?? false} onChange={(negate) => onChange({ ...spec, negate })} />
      <Switch label={t("Required")} help={t("At least one condition of each kind in the rule must be met. A required one must always be met.")} checked={spec.required ?? false} onChange={(required) => onChange({ ...spec, required })} />
      <div className="flex justify-end">
        <Button icon="trash" onClick={onRemove}>
          {t("Remove condition")}
        </Button>
      </div>
    </fieldset>
  );
}

function specReady(spec: AutoTagSpecification, kinds: AutoTagConditionSchema[]): boolean {
  if (spec.name.trim() === "") return false;
  const kind = kinds.find((candidate) => candidate.implementation === spec.implementation)?.valueKind;
  if (kind === "texts" || kind === "paths") return asTexts(spec.value).length > 0;
  if (kind === "ids") return asNumbers(spec.value).length > 0;
  if (kind === "range") {
    const range = rangeOf(spec.value);
    return (range.min !== undefined || range.max !== undefined) && (range.min === undefined || range.max === undefined || range.min <= range.max);
  }
  return true;
}

function RuleForm({ rule, kinds, onClose }: { rule: AutoTag | undefined; kinds: AutoTagConditionSchema[]; onClose: () => void }) {
  const [name, setName] = useState(rule?.name ?? "");
  const [tags, setTags] = useState<number[]>(rule?.tags ?? []);
  const [remove, setRemove] = useState(rule?.removeTagsAutomatically ?? false);
  const [specs, setSpecs] = useState<AutoTagSpecification[]>(rule?.specifications ?? []);
  const ready = name.trim() !== "" && tags.length > 0 && specs.length > 0 && specs.every((spec) => specReady(spec, kinds));
  const save = useAction(
    () => {
      const body: AutoTagInput = { name: name.trim(), removeTagsAutomatically: remove, tags, specifications: specs.map((spec) => ({ ...spec, name: spec.name.trim() })) };
      return rule ? apiPut<AutoTag>(`/autotagging/${rule.id}`, body) : apiPost<AutoTag>("/autotagging", body);
    },
    { refresh: REFRESH, failed: t("The rule was not saved."), onDone: onClose },
  );
  const formId = "auto-tag-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  const first = kinds[0];
  return (
    <Dialog
      open
      title={rule ? t("Edit {name}", { name: rule.name }) : t("Add a rule")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {t("Save rule")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField label={t("Name")} value={name} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        <TagPicker label={t("Tags to give")} help={t("The titles that meet the rule get these tags.")} value={tags} onChange={setTags} />
        <Switch label={t("Remove tags automatically")} help={t("A title that stops meeting the rule loses these tags again.")} checked={remove} onChange={setRemove} />
        <h3 className="text-sm font-medium">{t("Conditions")}</h3>
        {specs.map((spec, index) => (
          <SpecificationForm
            // The position is the identity: conditions have none of their own and are only added or removed.
            key={index}
            spec={spec}
            kinds={kinds}
            onChange={(next) => setSpecs(specs.map((old, at) => (at === index ? next : old)))}
            onRemove={() => setSpecs(specs.filter((_, at) => at !== index))}
          />
        ))}
        <div>
          <Button
            icon="plus"
            disabled={!first}
            onClick={() => first && setSpecs([...specs, { name: first.label, implementation: first.implementation, negate: false, required: false, value: emptyValue(first.valueKind) }])}
          >
            {t("Add condition")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function describe(spec: AutoTagSpecification): string {
  const value = spec.value;
  let text = "";
  if (Array.isArray(value)) text = value.join(", ");
  else if (value !== null && typeof value === "object") {
    const { min, max } = rangeOf(value);
    text = t("{min} to {max}", { min: String(min ?? t("any")), max: String(max ?? t("any")) });
  }
  const condition = `${spec.name}${text ? `: ${text}` : ""}`;
  return spec.negate ? t("Not {condition}", { condition }) : condition;
}

/** Rules that tag titles by themselves: cards, an editor and a way to apply them now. */
export function AutoTagging() {
  const rules = useQuery(autoTagsQuery());
  const kinds = useQuery(autoTagSchemaQuery());
  const tags = useQuery(tagListQuery());
  const [editing, setEditing] = useState<AutoTag | "new" | null>(null);
  const [removing, setRemoving] = useState<AutoTag | null>(null);
  const remove = useAction((rule: AutoTag) => apiDelete(`/autotagging/${rule.id}`), {
    refresh: REFRESH,
    done: (_, rule) => t("{name} was deleted", { name: rule.name }),
    failed: t("The rule was not deleted."),
    onDone: () => setRemoving(null),
  });
  const apply = useAction(() => apiPost<AutoTagsApplied>("/autotagging/apply", {}), {
    refresh: ["title", "tag"],
    done: (result) => (result.changed === 1 ? t("1 title was tagged differently") : t("{changed} of {checked} titles were tagged differently", { changed: result.changed.toLocaleString(locale()), checked: result.checked.toLocaleString(locale()) })),
    failed: t("The rules were not applied."),
  });
  const label = (id: number) => tags.data?.find((tag) => tag.id === id)?.label ?? t("Tag {id}", { id });

  return (
    <section aria-labelledby="auto-tagging" className="mt-10">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-3">
        <h2 id="auto-tagging" className="text-lg font-semibold">
          {t("Auto tagging")}
        </h2>
        <div className="flex flex-wrap gap-2">
          <Button icon="refresh" busy={apply.isPending} disabled={(rules.data?.length ?? 0) === 0} onClick={() => apply.mutate(undefined)}>
            {t("Apply now")}
          </Button>
          <Button variant="primary" icon="plus" disabled={!kinds.data} onClick={() => setEditing("new")}>
            {t("Add rule")}
          </Button>
        </div>
      </div>
      <p className="mb-4 max-w-3xl text-sm text-ink-muted">{t("Rules give titles tags by themselves, whenever a title is added or refreshed, or when applied here.")}</p>
      <QueryView query={rules} loading={t("Loading the rules")} failure={t("The rules could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="tag" title={t("No rules yet")}>
              {t("A rule tags the titles that meet its conditions: a genre, a year, a studio, a root folder.")}
            </EmptyState>
          ) : (
            <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
              {list.map((rule) => (
                <li key={rule.id} className="flex flex-col gap-2 rounded-xl border border-line bg-surface p-4" data-testid="auto-tag-rule">
                  <div className="flex items-start justify-between gap-2">
                    <h3 className="font-medium wrap-anywhere">{rule.name}</h3>
                    <div className="flex shrink-0 gap-1">
                      <IconButton icon="edit" label={t("Edit {name}", { name: rule.name })} disabled={!kinds.data} onClick={() => setEditing(rule)} />
                      <IconButton icon="trash" label={t("Delete {name}", { name: rule.name })} onClick={() => setRemoving(rule)} />
                    </div>
                  </div>
                  <p className="flex flex-wrap gap-1">
                    {rule.tags.map((id) => (
                      <Badge key={id} tone="accent">
                        {label(id)}
                      </Badge>
                    ))}
                    {rule.removeTagsAutomatically ? <Badge>{t("Removed again automatically")}</Badge> : null}
                  </p>
                  <ul className="text-sm text-ink-muted">
                    {rule.specifications.map((spec, index) => (
                                <li key={index} className="wrap-anywhere">
                        {(spec.required ?? false) ? t("Required:") + " " : ""}
                        {describe(spec)}
                      </li>
                    ))}
                  </ul>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
      {editing && kinds.data ? <RuleForm rule={editing === "new" ? undefined : editing} kinds={kinds.data} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete {value}?", { value: removing?.name ?? t("this rule") })}
        confirmLabel={t("Delete rule")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Tags the rule already gave stay where they are.")}
      </ConfirmDialog>
    </section>
  );
}
