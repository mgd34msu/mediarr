import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import type { CustomFormat, CustomFormatConditionSchema } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Banner, EmptyState } from "@/ui/feedback";
import { Switch, TextField } from "@/ui/form";
import { useToast } from "@/ui/toast";
import { ConditionEditor } from "./ConditionEditor";
import { blankCondition, type ConditionDraft, copyOf, customFormatExportQuery, draftOf, inputOf, specificationsOf } from "./conditions";
import { t } from "@/lib/i18n";

export const REFRESH = ["customFormat", "qualityProfile"];

const textArea = "min-h-48 w-full rounded-lg border border-line bg-canvas p-3 font-mono text-sm text-ink placeholder:text-ink-muted aria-invalid:border-danger";

/** The implementations a new condition can be of. */
function ConditionPicker({ schemas, onPick, onClose }: { schemas: CustomFormatConditionSchema[]; onPick: (schema: CustomFormatConditionSchema) => void; onClose: () => void }) {
  return (
    <Dialog open title={t("Add a condition")} onClose={onClose}>
      <ul className="grid gap-2 sm:grid-cols-2">
        {schemas.map((schema) => (
          <li key={schema.implementation}>
            <button type="button" onClick={() => onPick(schema)} className="flex min-h-11 w-full flex-col items-start rounded-lg border border-line px-3 py-2 text-start hover:border-accent">
              <span className="font-medium">{schema.label}</span>
              <span className="text-xs text-ink-muted">{schema.fields.map((field) => field.label).join(", ")}</span>
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

/**
 * Adds or changes a custom format. `format` without an id (a copy) is added as a new one.
 */
export function FormatDialog({
  mediaType,
  format,
  schemas,
  onClose,
}: {
  mediaType: string;
  format: { id: number | null; name: string; includeCustomFormatWhenRenaming: boolean; specifications: CustomFormat["specifications"] } | null;
  schemas: CustomFormatConditionSchema[];
  onClose: () => void;
}) {
  const [name, setName] = useState(format?.name ?? "");
  const [includeWhenRenaming, setIncludeWhenRenaming] = useState(format?.includeCustomFormatWhenRenaming ?? false);
  const [conditions, setConditions] = useState<ConditionDraft[]>(() => (format?.specifications ?? []).map((spec) => draftOf(spec, schemas)));
  const [picking, setPicking] = useState(false);
  const [tried, setTried] = useState(false);

  const { specifications, errors } = specificationsOf(conditions, schemas);
  const nameError = name.trim() === "" ? t("Required.") : undefined;
  const noConditions = conditions.length === 0;
  const valid = !nameError && Object.keys(errors).length === 0 && !noConditions;
  const input = inputOf(name, includeWhenRenaming, specifications);
  const id = format?.id ?? null;

  const save = useAction(
    () => (id !== null ? apiPut<CustomFormat>(`/customformat/${id}`, input) : apiPost<CustomFormat>(`/customformat?mediaType=${encodeURIComponent(mediaType)}`, input)),
    {
      refresh: REFRESH,
      done: (saved) => t("{name} was saved", { name: saved.name }),
      failed: t("The custom format was not saved."),
      onDone: onClose,
    },
  );

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (valid) save.mutate(undefined);
  };
  const formId = useId();
  const replace = (key: number, next: ConditionDraft) => setConditions(conditions.map((one) => (one.key === key ? next : one)));

  return (
    <Dialog
      open
      title={id !== null ? t("Edit {value}", { value: format?.name ?? t("custom format") }) : t("Add a custom format")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4" noValidate>
        <TextField label={t("Name")} value={name} error={tried ? nameError : undefined} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        <Switch
          label={t("Include in {Custom Formats} renaming format")}
          help={t("Files named with the {Custom Formats} token list this format when it matches.")}
          checked={includeWhenRenaming}
          onChange={setIncludeWhenRenaming}
        />
        <section aria-label={t("Conditions")} className="flex flex-col gap-3">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <h3 className="font-semibold">{t("Conditions")}</h3>
            <Button icon="plus" onClick={() => setPicking(true)}>
              {t("Add condition")}
            </Button>
          </div>
          <p className="text-sm text-ink-muted">
            {t("A release matches the format when every required condition holds and, of the other conditions, at least one of each kind holds.")}
          </p>
          {noConditions ? (
            <p className={`text-sm ${tried ? "text-danger" : "text-ink-muted"}`} role={tried ? "alert" : undefined}>
              {t("A custom format needs at least one condition.")}
            </p>
          ) : null}
          {conditions.map((draft, index) => (
            <ConditionEditor
              key={draft.key}
              draft={draft}
              schema={schemas.find((one) => one.implementation === draft.implementation)}
              errors={tried ? errors[draft.key] : undefined}
              onChange={(next) => replace(draft.key, next)}
              onDuplicate={() => {
                const copy = copyOf(draft);
                setConditions([...conditions.slice(0, index + 1), copy, ...conditions.slice(index + 1)]);
              }}
              onRemove={() => setConditions(conditions.filter((one) => one.key !== draft.key))}
            />
          ))}
        </section>
        {save.error ? (
          <Banner tone="danger" title={t("The server did not take it")}>
            {save.error.message}
          </Banner>
        ) : null}
      </form>
      {picking ? (
        <ConditionPicker
          schemas={schemas}
          onClose={() => setPicking(false)}
          onPick={(schema) => {
            setPicking(false);
            setConditions([...conditions, blankCondition(schema)]);
          }}
        />
      ) : null}
    </Dialog>
  );
}

/** Reads custom formats written as upstream and the guides export them. */
export function ImportDialog({ mediaType, label, onClose }: { mediaType: string; label: string; onClose: () => void }) {
  const [text, setText] = useState("");
  const [tried, setTried] = useState(false);
  const [imported, setImported] = useState<CustomFormat[] | null>(null);
  const areaId = useId();

  let pasted: unknown = null;
  let parseError: string | undefined;
  if (text.trim() === "") parseError = t("Paste one custom format, or a list of them, as JSON.");
  else {
    try {
      pasted = JSON.parse(text) as unknown;
      if (pasted === null || typeof pasted !== "object") parseError = t("A custom format is a JSON object, and several are a list of them.");
    } catch (error) {
      parseError = t("This is not JSON: {value}", { value: error instanceof Error ? error.message : String(error) });
    }
  }

  const run = useAction(() => apiPost<CustomFormat[]>(`/customformat/import?mediaType=${encodeURIComponent(mediaType)}`, pasted), {
    refresh: REFRESH,
    done: (formats) => (formats.length === 1 ? t("1 custom format was imported") : t("{length} custom formats were imported", { length: formats.length })),
    failed: t("Nothing was imported."),
    onDone: setImported,
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (!parseError) run.mutate(undefined);
  };
  const formId = useId();
  const shownError = tried ? parseError : undefined;

  if (imported) {
    return (
      <Dialog open title={t("Imported")} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
        <p className="mb-3 text-sm text-ink-muted">{t("These custom formats were added to {label}:", { label })}</p>
        <ul className="list-inside list-disc text-sm">
          {imported.map((format) => (
            <li key={format.id}>{format.name}</li>
          ))}
        </ul>
      </Dialog>
    );
  }

  return (
    <Dialog
      open
      title={t("Import custom formats into {label}", { label })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={run.isPending}>
            {t("Import")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-3" noValidate>
        <label htmlFor={areaId} className="text-sm font-medium">
          {t("Custom format JSON")}
        </label>
        <textarea
          id={areaId}
          className={textArea}
          value={text}
          onChange={(event) => setText(event.target.value)}
          aria-invalid={shownError ? true : undefined}
          aria-describedby={`${areaId}-help`}
          spellCheck={false}
          autoCapitalize="none"
          autoCorrect="off"
          placeholder={t("{ \"name\": \"x265\", \"specifications\": [ … ] }")}
        />
        <p id={`${areaId}-help`} className="text-sm text-ink-muted">
          {t("One format or a list of them, as Radarr, Sonarr, Lidarr or the TRaSH guides export them. Either all of them are added or none is.")}
        </p>
        {shownError ? (
          <p role="alert" className="text-sm text-danger">
            {shownError}
          </p>
        ) : null}
        {run.error ? (
          <Banner tone="danger" title={t("Nothing was imported")}>
            {run.error.message}
          </Banner>
        ) : null}
      </form>
    </Dialog>
  );
}

/** A custom format as upstream and the guides write it, to copy elsewhere. */
export function ExportDialog({ format, onClose }: { format: CustomFormat; onClose: () => void }) {
  const exported = useQuery(customFormatExportQuery(format.id));
  const toast = useToast();
  const areaId = useId();
  const text = exported.data === undefined ? "" : JSON.stringify(exported.data, null, 2);
  const copy = () => {
    const refused = () => {
      const box = document.getElementById(areaId);
      if (box instanceof HTMLTextAreaElement) box.select();
      toast.show("danger", t("The browser did not allow copying. Select the text and copy it instead."));
    };
    // A page read over plain HTTP from another machine is given no clipboard at all.
    if (!navigator.clipboard) refused();
    else navigator.clipboard.writeText(text).then(() => toast.show("ok", t("{name} was copied", { name: format.name })), refused);
  };
  return (
    <Dialog
      open
      title={t("Export {name}", { name: format.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          <Button variant="primary" icon="check" disabled={text === ""} onClick={copy}>
            {t("Copy")}
          </Button>
        </>
      }
    >
      <QueryView query={exported} loading={t("Loading the export")} failure={t("The export could not be made.")} compact>
        {() => (
          <div className="flex flex-col gap-2">
            <label htmlFor={areaId} className="text-sm font-medium">
              {t("Custom format JSON")}
            </label>
            <textarea id={areaId} className={textArea} value={text} readOnly spellCheck={false} onFocus={(event) => event.target.select()} />
          </div>
        )}
      </QueryView>
    </Dialog>
  );
}

/** Says there is nothing yet, with what to do. */
export function NoFormats({ onAdd, onImport }: { onAdd: () => void; onImport: () => void }) {
  return (
    <EmptyState
      icon="edit"
      title={t("No custom format yet")}
      action={
        <div className="flex flex-wrap justify-center gap-2">
          <Button icon="plus" onClick={onAdd}>
            {t("Add format")}
          </Button>
          <Button onClick={onImport}>{t("Import")}</Button>
        </div>
      }
    >
      {t("Custom formats score releases by what their titles and qualities say. Quality profiles give each a score.")}
    </EmptyState>
  );
}
