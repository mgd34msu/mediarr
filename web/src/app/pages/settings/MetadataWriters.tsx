import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import type { MetadataConsumer, MetadataConsumerField, MetadataConsumerInput } from "@/lib/api-types";
import { metadataConsumersQuery } from "@/lib/metadata";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { t } from "@/lib/i18n";

const REFRESH = ["metadataConsumer"];

/** What the writer is set to write, in a few words, for its card. */
function summary(consumer: MetadataConsumer): string {
  const settings = consumer.settings as Record<string, unknown>;
  const on = consumer.fields.filter((field) => field.kind.type === "checkbox" && settings[field.key] === true).map((field) => field.label.toLowerCase());
  return on.length > 0 ? t("Writes: {things}", { things: on.join(", ") }) : t("Nothing is set to be written");
}

function Control({ field, value, onChange }: { field: MetadataConsumerField; value: unknown; onChange: (value: boolean | string) => void }) {
  const kind = field.kind;
  if (kind.type === "select") {
    return (
      <SelectField label={field.label} help={field.help} value={typeof value === "string" ? value : String(field.default)} onChange={(event) => onChange(event.target.value)}>
        {kind.options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </SelectField>
    );
  }
  return <Switch label={field.label} help={field.help} checked={value === true} onChange={onChange} />;
}

interface PreviewFile {
  relativePath: string;
  picture: boolean;
}

interface Preview {
  titleId: number | null;
  title: string | null;
  folder: string | null;
  files: PreviewFile[];
}

/** The files the writer would write with the settings in the form, for one title of the library. */
function FilesPreview({ implementation, settings }: { implementation: string; settings: Record<string, unknown> }) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const run = useAction(() => apiPost<Preview>("/metadata/consumer/action/preview", { implementation, settings }), {
    refresh: [],
    failed: t("The files could not be worked out."),
    onDone: setPreview,
  });
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-sm font-medium">{t("Files it would write")}</p>
        <Button icon="search" busy={run.isPending} onClick={() => run.mutate(undefined)}>
          {t("Show for a title")}
        </Button>
      </div>
      {preview === null ? (
        <p className="text-xs text-ink-muted">{t("With the settings above, for a title of the library. Nothing is written.")}</p>
      ) : preview.title === null ? (
        <p className="text-sm text-ink-muted">{t("No title of the library has files this writer serves.")}</p>
      ) : (
        <>
          <p className="text-sm">
            {preview.title} <span className="break-all text-xs text-ink-muted">{preview.folder}</span>
          </p>
          {preview.files.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Nothing would be written.")}</p>
          ) : (
            <ul className="flex flex-col gap-1 text-sm">
              {preview.files.map((file) => (
                <li key={file.relativePath} className="flex items-center gap-2">
                  <Badge>{file.picture ? t("Picture") : t("Metadata")}</Badge>
                  <span className="break-all font-mono text-xs">{file.relativePath}</span>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}

function WriterForm({ consumer, onClose }: { consumer: MetadataConsumer; onClose: () => void }) {
  const [enabled, setEnabled] = useState(consumer.enabled);
  const [settings, setSettings] = useState<Record<string, unknown>>(consumer.settings as Record<string, unknown>);
  const [advanced, setAdvanced] = useState(false);
  const save = useAction(
    () => {
      const input: MetadataConsumerInput = { enabled, settings };
      return apiPut<MetadataConsumer>(`/metadata/consumer/${consumer.id}`, input);
    },
    {
      refresh: REFRESH,
      done: (saved) => t("{name} was saved", { name: saved.name }),
      failed: t("{name} was not saved.", { name: consumer.name }),
      onDone: onClose,
    },
  );
  const formId = `metadata-writer-${consumer.id}`;
  const hasAdvanced = consumer.fields.some((field) => field.advanced);
  const shown = consumer.fields.filter((field) => advanced || !field.advanced);
  const sections: [string, MetadataConsumerField[]][] = [
    [t("Metadata"), shown.filter((field) => field.section === "metadata")],
    [t("Images"), shown.filter((field) => field.section === "image")],
  ];
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate(undefined);
  };

  return (
    <Dialog
      open
      title={t("Edit {name}", { name: consumer.name })}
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
        {consumer.message ? (
          <Banner tone="warn" title={consumer.name}>
            {consumer.message}
          </Banner>
        ) : null}
        <Switch label={t("Enabled")} help={t("Files are written when movies are imported or refreshed, and kept in step with the media files.")} checked={enabled} onChange={setEnabled} />
        {sections.map(([label, fields]) =>
          fields.length > 0 ? (
            <fieldset key={label} className="flex flex-col gap-3 rounded-lg border border-line p-3">
              <legend className="px-1 text-sm font-medium">{label}</legend>
              {fields.map((field) => (
                <Control key={field.key} field={field} value={settings[field.key]} onChange={(value) => setSettings({ ...settings, [field.key]: value })} />
              ))}
            </fieldset>
          ) : null,
        )}
        {hasAdvanced ? <Switch label={t("Show advanced settings")} checked={advanced} onChange={setAdvanced} /> : null}
        <FilesPreview implementation={consumer.implementation} settings={settings} />
      </form>
    </Dialog>
  );
}

function WriterCard({ consumer, onEdit }: { consumer: MetadataConsumer; onEdit: () => void }) {
  return (
    <li className="flex items-start justify-between gap-3 rounded-xl border border-line bg-surface p-4" data-testid={`metadata-writer-${consumer.implementation}`}>
      <div className="min-w-0 flex-1">
        <h3 className="font-semibold">{consumer.name}</h3>
        <p className="mt-1 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
          {consumer.enabled ? <Badge tone="ok">{t("Enabled")}</Badge> : <Badge>{t("Disabled")}</Badge>}
          <span>{summary(consumer)}</span>
        </p>
        {consumer.message ? <p className="mt-1 text-sm text-warn">{consumer.message}</p> : null}
      </div>
      <IconButton icon="edit" label={t("Edit {name}", { name: consumer.name })} onClick={onEdit} />
    </li>
  );
}

/** The writers of the files that media players read beside the media files. */
export function MetadataWriters() {
  const writers = useQuery(metadataConsumersQuery());
  const [editing, setEditing] = useState<number | null>(null);
  return (
    <section aria-labelledby="metadata-writers" className="flex flex-col gap-3">
      <div>
        <h2 id="metadata-writers" className="text-lg font-semibold">
          {t("Metadata files")}
        </h2>
        <p className="mt-1 max-w-3xl text-sm text-ink-muted">
          {t("Create the files media players read beside your media files, when movies are imported or refreshed. Files are renamed with the media files and removed with them.")}
        </p>
      </div>
      <QueryView query={writers} loading={t("Loading the metadata file writers")} failure={t("The metadata file writers could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="library" title={t("No writers")}>
              {t("None of the media types in use has metadata files.")}
            </EmptyState>
          ) : (
            <>
              <ul className="grid gap-3 md:grid-cols-2">
                {list.map((consumer) => (
                  <WriterCard key={consumer.id} consumer={consumer} onEdit={() => setEditing(consumer.id)} />
                ))}
              </ul>
              {list.map((consumer) => (editing === consumer.id ? <WriterForm key={consumer.id} consumer={consumer} onClose={() => setEditing(null)} /> : null))}
            </>
          )
        }
      </QueryView>
    </section>
  );
}
