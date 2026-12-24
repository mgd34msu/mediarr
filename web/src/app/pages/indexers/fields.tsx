import { useId } from "react";
import type { FieldDraftValue, SchemaField } from "@/lib/indexers";
import { SelectField, Switch, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";
import { maskedBox } from "../settings/inputs";

/** Text of a definition's information block or help, which may carry markup; it is shown as text. */
export function plain(text: string): string {
  const doc = new DOMParser().parseFromString(text, "text/html");
  return (doc.body.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** The information blocks among a schema's fields: shown, never sent. */
export function InfoBlocks({ fields }: { fields: SchemaField[] }) {
  const infos = fields.filter((field) => field.type === "info" || field.type === "displayinfo");
  return (
    <>
      {infos.map((info) => (
        <div key={info.name} role="note" className="rounded-lg border border-line bg-canvas p-3 text-sm text-ink-muted">
          {info.label && info.label !== info.name ? <p className="mb-1 font-medium text-ink">{info.label}</p> : null}
          <p>{plain(String(info.value ?? info.helpText ?? ""))}</p>
        </div>
      ))}
    </>
  );
}

/** Several options of one setting, each with a box to tick. */
function CheckboxGroup({ field, help, error, value, onChange }: { field: SchemaField; help: string | undefined; error: string | undefined; value: string[]; onChange: (value: string[]) => void }) {
  const id = useId();
  const chosen = new Set(value);
  const options = field.options ?? [];
  const described = [help ? `${id}-help` : "", error ? `${id}-error` : ""].filter(Boolean).join(" ") || undefined;
  return (
    <fieldset className="flex min-w-0 flex-col gap-1.5" aria-describedby={described}>
      <legend className="mb-1.5 text-sm font-medium">{field.label}</legend>
      {options.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("There is nothing to choose from.")}</p>
      ) : (
        <ul className="grid gap-x-4 sm:grid-cols-2">
          {options.map((option) => (
            <li key={option.value}>
              <label className="flex min-h-11 cursor-pointer items-center gap-3">
                <input
                  type="checkbox"
                  className="size-5 shrink-0 accent-(--color-accent)"
                  checked={chosen.has(option.value)}
                  onChange={(event) => onChange(event.target.checked ? [...value, option.value] : value.filter((other) => other !== option.value))}
                />
                <span className="min-w-0 text-sm wrap-anywhere">{option.name}</span>
              </label>
            </li>
          ))}
        </ul>
      )}
      {help ? (
        <p id={`${id}-help`} className="text-sm text-ink-muted">
          {help}
        </p>
      ) : null}
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-sm text-danger">
          {error}
        </p>
      ) : null}
    </fieldset>
  );
}

/** One setting of an indexer or a proxy, in the control its type calls for. */
export function FieldInput({ field, value, error, onChange }: { field: SchemaField; value: FieldDraftValue; error: string | undefined; onChange: (value: FieldDraftValue) => void }) {
  const help = field.helpText ? plain(field.helpText) : undefined;
  switch (field.type) {
    case "checkbox":
      return <Switch label={field.label} help={help} checked={value === true} onChange={onChange} />;
    case "multiselect":
      return <CheckboxGroup field={field} help={help} error={error} value={Array.isArray(value) ? value : []} onChange={onChange} />;
    case "select": {
      const options = field.options ?? [];
      const chosen = String(value);
      // A stored choice that is no longer offered is still what is saved: shown as that, or the
      // first option would stand in its place and could not even be chosen.
      const gone = chosen !== "" && options.length > 0 && !options.some((option) => String(option.value) === chosen);
      return (
        <SelectField label={field.label} help={help} error={error} value={chosen} onChange={(event) => onChange(event.target.value)}>
          {gone ? <option value={chosen}>{field.name === "downloadClientId" ? t("Download client {id}, which was removed", { id: chosen }) : chosen}</option> : null}
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.name}
            </option>
          ))}
        </SelectField>
      );
    }
    default: {
      const secret = field.type === "password" || field.secret;
      return (
        <TextField
          label={field.label}
          help={help}
          error={error}
          type={secret ? "password" : field.type === "number" ? "number" : "text"}
          inputMode={field.type === "number" ? "numeric" : undefined}
          value={Array.isArray(value) ? value.join(",") : String(value)}
          {...(secret ? maskedBox : {})}
          onChange={(event) => onChange(event.target.value)}
          autoComplete={secret ? "new-password" : "off"}
          autoCapitalize="none"
          spellCheck={false}
        />
      );
    }
  }
}
