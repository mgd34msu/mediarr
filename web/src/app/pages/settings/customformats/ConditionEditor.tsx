import type { CustomFormatConditionField, CustomFormatConditionSchema } from "@/lib/api-types";
import { IconButton } from "@/ui/Button";
import { Badge } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import type { ConditionDraft, FieldValue } from "./conditions";
import { t } from "@/lib/i18n";

function FieldControl({
  field,
  value,
  error,
  onChange,
}: {
  field: CustomFormatConditionField;
  value: FieldValue;
  error: string | undefined;
  onChange: (value: FieldValue) => void;
}) {
  const help = [field.helpText, field.unit ? t("In {unit}.", { unit: field.unit }) : ""].filter(Boolean).join(" ") || undefined;
  switch (field.type) {
    case "checkbox":
      return <Switch label={field.label} help={help} checked={value === true} onChange={onChange} />;
    case "select":
      return (
        <SelectField label={field.label} help={help} error={error} value={String(value)} onChange={(event) => onChange(event.target.value)}>
          {field.options.map((option, index) => (
            <OptionWithDivider key={option.value} value={option.value} name={option.name} divider={option.dividerAfter && index < field.options.length - 1} />
          ))}
        </SelectField>
      );
    case "number":
      return (
        <TextField
          label={field.label}
          help={help}
          error={error}
          inputMode="decimal"
          value={String(value)}
          onChange={(event) => onChange(event.target.value)}
          autoComplete="off"
        />
      );
    default:
      return (
        <TextField
          label={field.label}
          help={help}
          error={error}
          value={String(value)}
          onChange={(event) => onChange(event.target.value)}
          className={field.type === "regex" ? "font-mono" : undefined}
          autoComplete="off"
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
        />
      );
  }
}

/** A choice of a list, with the line that follows it when the schema asks for one. */
function OptionWithDivider({ value, name, divider }: { value: number; name: string; divider: boolean }) {
  return (
    <>
      <option value={value}>{name}</option>
      {divider ? (
        <option disabled value="" aria-hidden>
          ──────────
        </option>
      ) : null}
    </>
  );
}

/** One condition of a custom format: its name, how it counts, and the fields of its implementation. */
export function ConditionEditor({
  draft,
  schema,
  errors,
  onChange,
  onDuplicate,
  onRemove,
}: {
  draft: ConditionDraft;
  schema: CustomFormatConditionSchema | undefined;
  errors: Record<string, string> | undefined;
  onChange: (draft: ConditionDraft) => void;
  onDuplicate: () => void;
  onRemove: () => void;
}) {
  const label = schema?.label ?? draft.implementation;
  return (
    <fieldset className="flex flex-col gap-3 rounded-lg border border-line p-3" data-testid="custom-format-condition">
      <legend className="sr-only">{t("{label} condition {name}", { label, name: draft.name })}</legend>
      <div className="flex items-center justify-between gap-2">
        <Badge tone="accent">{label}</Badge>
        <div className="flex gap-1">
          <IconButton icon="plus" label={t("Duplicate {value}", { value: draft.name || label })} onClick={onDuplicate} />
          <IconButton icon="trash" label={t("Remove {value}", { value: draft.name || label })} onClick={onRemove} />
        </div>
      </div>
      <TextField label={t("Name")} value={draft.name} error={errors?.[""]} onChange={(event) => onChange({ ...draft, name: event.target.value })} autoComplete="off" required />
      {schema?.fields.map((field) => (
        <FieldControl
          key={field.name}
          field={field}
          value={draft.values[field.name] ?? (field.type === "checkbox" ? false : "")}
          error={errors?.[field.name]}
          onChange={(value) => onChange({ ...draft, values: { ...draft.values, [field.name]: value } })}
        />
      ))}
      <Switch label={t("Negate")} help={t("The condition holds when it does not match.")} checked={draft.negate} onChange={(negate) => onChange({ ...draft, negate })} />
      <Switch
        label={t("Required")}
        help={t("The format matches only when this condition holds. Of the conditions that are not required, at least one of each kind must hold.")}
        checked={draft.required}
        onChange={(required) => onChange({ ...draft, required })}
      />
    </fieldset>
  );
}
