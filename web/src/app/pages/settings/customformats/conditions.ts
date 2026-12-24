// The conditions of a custom format as the editor holds them: every field as the text typed or
// the box ticked, whatever the implementation, so that one editor serves all of them. The
// schema the server sends for the media type says how each field is edited and read back.

import { queryOptions } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import type {
  CustomFormat,
  CustomFormatConditionField,
  CustomFormatConditionSchema,
  CustomFormatInput,
  CustomFormatSpecification,
} from "@/lib/api-types";
import { t } from "@/lib/i18n";

export const customFormatsQuery = (mediaType: string) =>
  queryOptions({
    queryKey: ["customFormat", mediaType],
    queryFn: ({ signal }) => apiGet<CustomFormat[]>(`/customformat?mediaType=${encodeURIComponent(mediaType)}`, signal),
  });

export const conditionSchemaQuery = (mediaType: string) =>
  queryOptions({
    queryKey: ["customFormatSchema", mediaType],
    queryFn: ({ signal }) => apiGet<CustomFormatConditionSchema[]>(`/customformat/schema?mediaType=${encodeURIComponent(mediaType)}`, signal),
    staleTime: Infinity,
  });

export const customFormatExportQuery = (id: number) =>
  queryOptions({
    queryKey: ["customFormat", "export", id],
    queryFn: ({ signal }) => apiGet<unknown>(`/customformat/${id}/export`, signal),
  });

/** What a field holds while it is edited. */
export type FieldValue = string | boolean;

export interface ConditionDraft {
  /** Tells the conditions of the list apart while they are edited. */
  key: number;
  name: string;
  implementation: string;
  negate: boolean;
  required: boolean;
  values: Record<string, FieldValue>;
}

let nextKey = 1;
export const newKey = () => nextKey++;

function toForm(field: CustomFormatConditionField, value: unknown): FieldValue {
  switch (field.type) {
    case "checkbox":
      return value === true;
    case "number":
    case "select":
      return typeof value === "number" ? String(value) : "";
    default:
      return typeof value === "string" ? value : "";
  }
}

/** A new condition of an implementation, with the first choice of each list chosen. */
export function blankCondition(schema: CustomFormatConditionSchema): ConditionDraft {
  const values: Record<string, FieldValue> = {};
  for (const field of schema.fields) {
    if (field.type === "checkbox") values[field.name] = false;
    else if (field.type === "select") values[field.name] = field.options[0] ? String(field.options[0].value) : "";
    else values[field.name] = "";
  }
  return { key: newKey(), name: schema.label, implementation: schema.implementation, negate: false, required: false, values };
}

/** A stored condition as the editor holds it. */
export function draftOf(spec: CustomFormatSpecification, schemas: CustomFormatConditionSchema[]): ConditionDraft {
  const schema = schemas.find((one) => one.implementation === spec.implementation);
  const stored: Record<string, unknown> = { ...spec.fields };
  const values: Record<string, FieldValue> = {};
  for (const field of schema?.fields ?? []) values[field.name] = toForm(field, stored[field.name]);
  return { key: newKey(), name: spec.name, implementation: spec.implementation, negate: spec.negate ?? false, required: spec.required ?? false, values };
}

export function copyOf(draft: ConditionDraft): ConditionDraft {
  return { ...draft, key: newKey(), values: { ...draft.values } };
}

/** Why the conditions cannot be sent, by condition key and then by field name (`""` for the condition's name). */
export type ConditionErrors = Record<number, Record<string, string>>;

function readField(field: CustomFormatConditionField, value: FieldValue | undefined): { value: unknown } | { error: string } {
  switch (field.type) {
    case "checkbox":
      return { value: value === true };
    case "number":
    case "select": {
      const text = String(value ?? "").trim();
      const number = Number(text);
      if (text === "" || !Number.isFinite(number)) return { error: field.type === "select" ? t("Choose one.") : t("A number.") };
      return { value: number };
    }
    case "regex": {
      const text = String(value ?? "");
      if (text.trim() === "") return { error: t("Required.") };
      return { value: text };
    }
    default:
      return { value: String(value ?? "") };
  }
}

/** The conditions to send, or why they cannot be sent. */
export function specificationsOf(drafts: ConditionDraft[], schemas: CustomFormatConditionSchema[]): { specifications: CustomFormatSpecification[]; errors: ConditionErrors } {
  const specifications: CustomFormatSpecification[] = [];
  const errors: ConditionErrors = {};
  for (const draft of drafts) {
    const schema = schemas.find((one) => one.implementation === draft.implementation);
    const own: Record<string, string> = {};
    if (draft.name.trim() === "") own[""] = t("Required.");
    const fields: Record<string, unknown> = {};
    for (const field of schema?.fields ?? []) {
      const read = readField(field, draft.values[field.name]);
      if ("error" in read) own[field.name] = read.error;
      else fields[field.name] = read.value;
    }
    if (!schema) own[""] = t("This media type has no such condition.");
    if (Object.keys(own).length > 0) {
      errors[draft.key] = own;
      continue;
    }
    // The fields are built from the schema the server gave for this implementation, which is
    // the shape the server reads; it checks them again when they arrive.
    specifications.push({ name: draft.name.trim(), negate: draft.negate, required: draft.required, implementation: draft.implementation, fields } as CustomFormatSpecification);
  }
  return { specifications, errors };
}

export function inputOf(name: string, includeWhenRenaming: boolean, specifications: CustomFormatSpecification[]): CustomFormatInput {
  return { name: name.trim(), includeCustomFormatWhenRenaming: includeWhenRenaming, specifications };
}
