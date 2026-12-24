import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type { CustomFilter, FilterCondition } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { SelectField, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

/** What a filterable field holds, which decides the comparisons and the input for its value. */
export type FilterFieldType = "text" | "number" | "boolean" | "date" | "select";

/** A field of a list that a saved filter can look at. */
export interface FilterField {
  /** What a condition's `key` holds; also what `read` is asked for (a dotted path such as `data.studio` is allowed). */
  key: string;
  label: string;
  type: FilterFieldType;
  /** For `select`: the values to choose from, as `[value, label]`. */
  options?: [string, string][];
}

type Unit = "days" | "weeks" | "months";
const UNITS: [Unit, string][] = [
  ["days", t("days")],
  ["weeks", t("weeks")],
  ["months", t("months")],
];

const COMPARISONS: Record<FilterFieldType, [string, string][]> = {
  text: [
    ["contains", t("contains")],
    ["notContains", t("does not contain")],
    ["equal", t("is")],
    ["notEqual", t("is not")],
  ],
  number: [
    ["equal", t("is")],
    ["notEqual", t("is not")],
    ["greaterThan", t("is more than")],
    ["greaterThanOrEqual", t("is at least")],
    ["lessThan", t("is less than")],
    ["lessThanOrEqual", t("is at most")],
  ],
  boolean: [
    ["equal", t("is")],
    ["notEqual", t("is not")],
  ],
  date: [
    ["inLast", t("is in the last")],
    ["notInLast", t("is not in the last")],
    ["inNext", t("is in the next")],
    ["notInNext", t("is not in the next")],
    ["greaterThan", t("is after")],
    ["lessThan", t("is before")],
  ],
  select: [
    ["equal", t("is")],
    ["notEqual", t("is not")],
  ],
};

const RELATIVE = new Set(["inLast", "notInLast", "inNext", "notInNext"]);

/** Reads a field of a row by key; a dotted key walks into objects (`data.studio`). */
export function readPath(row: unknown, key: string): unknown {
  let value: unknown = row;
  for (const part of key.split(".")) {
    if (value === null || typeof value !== "object") return undefined;
    value = (value as Record<string, unknown>)[part];
  }
  return value;
}

function asList(value: unknown): unknown[] {
  return Array.isArray(value) ? value : value === undefined || value === null ? [] : [value];
}

function sameValue(have: unknown, want: unknown): boolean {
  if (typeof have === "number" || typeof want === "number") return Number(have) === Number(want);
  if (typeof have === "boolean" || typeof want === "boolean") return String(have) === String(want);
  return String(have).toLowerCase() === String(want).toLowerCase();
}

function windowStart(amount: number, unit: Unit, sign: 1 | -1, now: Date): Date {
  const moved = new Date(now);
  if (unit === "months") moved.setMonth(moved.getMonth() + sign * amount);
  else moved.setDate(moved.getDate() + sign * amount * (unit === "weeks" ? 7 : 1));
  return moved;
}

function relative(value: unknown): { amount: number; unit: Unit } {
  const object = value !== null && typeof value === "object" ? (value as Record<string, unknown>) : {};
  const unit = UNITS.some(([name]) => name === object.unit) ? (object.unit as Unit) : "days";
  return { amount: Number(object.amount) || 0, unit };
}

/** Whether a row meets one condition. `have` is what the row holds for the condition's key. */
export function meets(have: unknown, condition: FilterCondition): boolean {
  const { type: kind, value: want } = condition;
  const values = asList(have);
  switch (kind) {
    case "equal":
      return asList(want).some((w) => values.some((h) => sameValue(h, w)));
    case "notEqual":
      return !asList(want).some((w) => values.some((h) => sameValue(h, w)));
    case "contains":
      return asList(want).some((w) => values.some((h) => String(h).toLowerCase().includes(String(w).toLowerCase())));
    case "notContains":
      return !asList(want).some((w) => values.some((h) => String(h).toLowerCase().includes(String(w).toLowerCase())));
    case "greaterThan":
    case "greaterThanOrEqual":
    case "lessThan":
    case "lessThanOrEqual": {
      return values.some((h) => {
        const dates = typeof h === "string" && Number.isNaN(Number(h)) && !Number.isNaN(Date.parse(h));
        const [a, b] = dates ? [Date.parse(String(h)), Date.parse(String(want))] : [Number(h), Number(want)];
        if (Number.isNaN(a) || Number.isNaN(b)) return false;
        return kind === "greaterThan" ? a > b : kind === "greaterThanOrEqual" ? a >= b : kind === "lessThan" ? a < b : a <= b;
      });
    }
    case "inLast":
    case "notInLast":
    case "inNext":
    case "notInNext": {
      const { amount, unit } = relative(want);
      const now = new Date();
      const last = kind === "inLast" || kind === "notInLast";
      const [from, to] = last ? [windowStart(amount, unit, -1, now), now] : [now, windowStart(amount, unit, 1, now)];
      const inside = values.some((h) => {
        const time = Date.parse(String(h));
        return !Number.isNaN(time) && time >= from.getTime() && time <= to.getTime();
      });
      return kind === "inLast" || kind === "inNext" ? inside : !inside;
    }
    default:
      return false;
  }
}

/** Whether a row meets every condition of a filter. `read` gets a field of the row; the default walks the key as a path. */
export function matchesFilter<Row>(row: Row, conditions: FilterCondition[], read: (row: Row, key: string) => unknown = readPath): boolean {
  return conditions.every((condition) => meets(read(row, condition.key), condition));
}

/** The rows that meet the filter's conditions; every row when there is no filter. */
export function applyCustomFilter<Row>(rows: Row[], filter: CustomFilter | null | undefined, read: (row: Row, key: string) => unknown = readPath): Row[] {
  return filter ? rows.filter((row) => matchesFilter(row, filter.filters, read)) : rows;
}

export const customFiltersQuery = (screen: string) =>
  queryOptions({ queryKey: ["customFilter", screen], queryFn: ({ signal }) => apiGet<CustomFilter[]>(`/customfilter?screen=${encodeURIComponent(screen)}`, signal) });

function defaultCondition(field: FilterField): FilterCondition {
  return { key: field.key, type: COMPARISONS[field.type][0]?.[0] ?? "equal", value: valueFor(field, COMPARISONS[field.type][0]?.[0] ?? "equal") };
}

function valueFor(field: FilterField, kind: string): unknown {
  if (field.type === "boolean") return true;
  if (field.type === "number") return 0;
  if (field.type === "select") return field.options?.[0]?.[0] ?? "";
  if (field.type === "date") return RELATIVE.has(kind) ? { amount: 7, unit: "days" } : new Date().toISOString().slice(0, 10);
  return "";
}

function ValueInput({ field, condition, onChange }: { field: FilterField; condition: FilterCondition; onChange: (value: unknown) => void }) {
  const value = condition.value;
  if (field.type === "boolean") {
    return (
      <SelectField label={t("Value")} value={String(value)} onChange={(event) => onChange(event.target.value === "true")}>
        <option value="true">{t("Yes")}</option>
        <option value="false">{t("No")}</option>
      </SelectField>
    );
  }
  if (field.type === "select") {
    return (
      <SelectField label={t("Value")} value={String(asList(value)[0] ?? "")} onChange={(event) => onChange(event.target.value)}>
        {(field.options ?? []).map(([option, label]) => (
          <option key={option} value={option}>
            {label}
          </option>
        ))}
      </SelectField>
    );
  }
  if (field.type === "number") {
    return <TextField label={t("Value")} inputMode="decimal" value={String(value ?? "")} onChange={(event) => onChange(event.target.value === "" || Number.isNaN(Number(event.target.value)) ? event.target.value : Number(event.target.value))} />;
  }
  if (field.type === "date") {
    if (RELATIVE.has(condition.type)) {
      const { amount, unit } = relative(value);
      return (
        <div className="grid grid-cols-2 gap-2">
          <TextField label={t("Amount")} inputMode="numeric" value={String(amount)} onChange={(event) => onChange({ amount: Number(event.target.value) || 0, unit })} />
          <SelectField label={t("Unit")} value={unit} onChange={(event) => onChange({ amount, unit: event.target.value })}>
            {UNITS.map(([name, label]) => (
              <option key={name} value={name}>
                {label}
              </option>
            ))}
          </SelectField>
        </div>
      );
    }
    return <TextField label={t("Date")} type="date" value={typeof value === "string" ? value : ""} onChange={(event) => onChange(event.target.value)} />;
  }
  return <TextField label={t("Value")} value={String(value ?? "")} onChange={(event) => onChange(event.target.value)} autoComplete="off" />;
}

function validCondition(field: FilterField | undefined, condition: FilterCondition): boolean {
  if (!field) return false;
  const value = condition.value;
  if (field.type === "number") return typeof value === "number" && Number.isFinite(value);
  if (field.type === "text" || field.type === "date") {
    if (RELATIVE.has(condition.type)) return relative(value).amount > 0;
    return typeof value === "string" && value.trim() !== "";
  }
  if (field.type === "select") return String(asList(value)[0] ?? "") !== "";
  return true;
}

function FilterForm({ screen, fields, filter, onClose, onSaved }: { screen: string; fields: FilterField[]; filter: CustomFilter | undefined; onClose: () => void; onSaved: (saved: CustomFilter) => void }) {
  const [label, setLabel] = useState(filter?.label ?? "");
  const first = fields[0];
  const [conditions, setConditions] = useState<FilterCondition[]>(filter?.filters ?? (first ? [defaultCondition(first)] : []));
  const fieldOf = (key: string) => fields.find((field) => field.key === key);
  const ready = label.trim() !== "" && conditions.length > 0 && conditions.every((condition) => validCondition(fieldOf(condition.key), condition));
  const save = useAction(
    () => {
      const body = { screen, label: label.trim(), filters: conditions };
      return filter ? apiPut<CustomFilter>(`/customfilter/${filter.id}`, body) : apiPost<CustomFilter>("/customfilter", body);
    },
    { refresh: ["customFilter"], failed: t("The filter was not saved."), onDone: (saved) => onSaved(saved) },
  );
  const change = (index: number, next: FilterCondition) => setConditions(conditions.map((condition, at) => (at === index ? next : condition)));
  const formId = "custom-filter-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={filter ? t("Edit {label}", { label: filter.label }) : t("Add a filter")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {t("Save filter")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <TextField label={t("Name")} value={label} onChange={(event) => setLabel(event.target.value)} autoComplete="off" required />
        <p className="text-sm text-ink-muted">{t("A row is shown when it meets every condition.")}</p>
        {conditions.map((condition, index) => {
          const field = fieldOf(condition.key) ?? first;
          if (!field) return null;
          const kinds = COMPARISONS[field.type];
          return (
            // The position is the identity: conditions have none of their own and are only added or removed at the end.
            <fieldset key={index} className="flex flex-col gap-3 rounded-lg border border-line p-3">
              <legend className="px-1 text-sm text-ink-muted">{t("Condition {number}", { number: index + 1 })}</legend>
              <SelectField
                label={t("Field")}
                value={field.key}
                onChange={(event) => {
                  const next = fieldOf(event.target.value);
                  if (next) change(index, defaultCondition(next));
                }}
              >
                {fields.map((candidate) => (
                  <option key={candidate.key} value={candidate.key}>
                    {candidate.label}
                  </option>
                ))}
              </SelectField>
              <SelectField label={t("Comparison")} value={condition.type} onChange={(event) => change(index, { ...condition, type: event.target.value, value: valueFor(field, event.target.value) })}>
                {kinds.map(([kind, name]) => (
                  <option key={kind} value={kind}>
                    {name}
                  </option>
                ))}
              </SelectField>
              <ValueInput field={field} condition={condition} onChange={(value) => change(index, { ...condition, value })} />
              {conditions.length > 1 ? (
                <div className="flex justify-end">
                  <Button icon="trash" onClick={() => setConditions(conditions.filter((_, at) => at !== index))}>
                    {t("Remove condition")}
                  </Button>
                </div>
              ) : null}
            </fieldset>
          );
        })}
        <div>
          <Button icon="plus" disabled={!first} onClick={() => first && setConditions([...conditions, defaultCondition(first)])}>
            {t("Add condition")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

export interface CustomFilterMenuProps {
  /** Which list the filters belong to: `history`, `library:movie`. Filters are saved and listed under this key. */
  screen: string;
  /** What a filter of this list can look at. */
  fields: FilterField[];
  /** The id of the chosen saved filter, or null for none. The page keeps it (state or address). */
  value: number | null;
  /** Called with the chosen filter, or null when none is chosen. Apply it to the rows with `applyCustomFilter`. */
  onChange: (filter: CustomFilter | null) => void;
}

/**
 * Saved filters for a list: a menu to choose one, and buttons to add, edit and delete them.
 *
 * Props: `screen` (the key filters are saved under), `fields` (the filterable fields with
 * their types: text, number, boolean, date, select with options), `value` (id of the chosen
 * filter or null) and `onChange` (receives the chosen filter or null). Filters are applied by
 * the page itself with `applyCustomFilter(rows, filter, read?)`, where `read(row, key)` gives
 * the value of a field for a row (the default walks dotted keys such as `data.studio`).
 * A condition on a list-valued field (languages, genres) is met when any element meets it.
 */
export function CustomFilterMenu({ screen, fields, value, onChange }: CustomFilterMenuProps) {
  const filters = useQuery(customFiltersQuery(screen));
  const list = filters.data ?? [];
  const chosen = list.find((filter) => filter.id === value);
  const [editing, setEditing] = useState<CustomFilter | "new" | null>(null);
  const [removing, setRemoving] = useState(false);
  const remove = useAction((filter: CustomFilter) => apiDelete(`/customfilter/${filter.id}`), {
    refresh: ["customFilter"],
    done: (_, filter) => t("{label} was deleted", { label: filter.label }),
    failed: t("The filter was not deleted."),
    onDone: () => {
      setRemoving(false);
      onChange(null);
    },
  });
  return (
    <div className="flex flex-wrap items-end gap-2">
      {/* In vw, not %: a row as wide as its contents does not count a percentage, and wraps. */}
      <div className="max-w-full min-w-[min(12rem,50vw)]">
        <SelectField label={t("Filter")} value={chosen ? String(chosen.id) : ""} onChange={(event) => onChange(list.find((filter) => String(filter.id) === event.target.value) ?? null)}>
          <option value="">{t("No filter")}</option>
          {list.map((filter) => (
            <option key={filter.id} value={filter.id}>
              {filter.label}
            </option>
          ))}
        </SelectField>
      </div>
      {chosen ? (
        <>
          <IconButton icon="edit" label={t("Edit {label}", { label: chosen.label })} onClick={() => setEditing(chosen)} />
          <IconButton icon="trash" label={t("Delete {label}", { label: chosen.label })} onClick={() => setRemoving(true)} />
        </>
      ) : null}
      <Button icon="plus" onClick={() => setEditing("new")}>
        {t("Add filter")}
      </Button>
      {editing ? (
        <FilterForm
          screen={screen}
          fields={fields}
          filter={editing === "new" ? undefined : editing}
          onClose={() => setEditing(null)}
          onSaved={(saved) => {
            setEditing(null);
            onChange(saved);
          }}
        />
      ) : null}
      <ConfirmDialog
        open={removing && chosen !== undefined}
        title={t("Delete {value}?", { value: chosen?.label ?? t("this filter") })}
        confirmLabel={t("Delete filter")}
        destructive
        busy={remove.isPending}
        onConfirm={() => chosen && remove.mutate(chosen)}
        onClose={() => setRemoving(false)}
      >
        {t("The saved filter is removed for everyone who uses this installation.")}
      </ConfirmDialog>
    </div>
  );
}
