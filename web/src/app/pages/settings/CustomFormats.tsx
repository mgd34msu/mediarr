import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete } from "@/lib/api";
import type { CustomFormat, CustomFormatConditionSchema, ReleaseMediaType } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { ReleaseMediaTypeSelect, releaseMediaTypesQuery } from "../releaseMediaTypes";
import { conditionSchemaQuery, customFormatsQuery } from "./customformats/conditions";
import { ExportDialog, FormatDialog, ImportDialog, NoFormats, REFRESH } from "./customformats/dialogs";

const card = "rounded-xl border border-line bg-surface";

type Editing = { id: number | null; name: string; includeCustomFormatWhenRenaming: boolean; specifications: CustomFormat["specifications"] };

function FormatCard({
  format,
  schemas,
  selected,
  onSelect,
  onEdit,
  onCopy,
  onExport,
  onRemove,
}: {
  format: CustomFormat;
  schemas: CustomFormatConditionSchema[];
  selected: boolean;
  onSelect: (on: boolean) => void;
  onEdit: () => void;
  onCopy: () => void;
  onExport: () => void;
  onRemove: () => void;
}) {
  return (
    <li className={`${card} flex items-start gap-3 p-4`} data-testid="custom-format">
      <input type="checkbox" className="mt-1 size-5 shrink-0 accent-accent" aria-label={`Select ${format.name}`} checked={selected} onChange={(event) => onSelect(event.target.checked)} />
      <div className="min-w-0 flex-1">
        <p className="font-medium wrap-anywhere">{format.name}</p>
        <ul className="mt-2 flex flex-wrap gap-1.5" aria-label={`Conditions of ${format.name}`}>
          {format.specifications.map((spec, index) => {
            const kind = schemas.find((one) => one.implementation === spec.implementation)?.label ?? spec.implementation;
            const parts = [spec.negate ? "not" : "", spec.required ? "required" : ""].filter(Boolean).join(", ");
            return (
              <li key={`${spec.name}-${index}`} title={`${kind}${parts ? ` (${parts})` : ""}`}>
                <Badge tone={spec.required ? "accent" : spec.negate ? "danger" : "neutral"}>
                  {spec.negate ? "Not " : ""}
                  {spec.name}
                  {spec.required ? " (required)" : ""}
                </Badge>
              </li>
            );
          })}
        </ul>
        {format.includeCustomFormatWhenRenaming ? <p className="mt-2 text-xs text-ink-muted">Named in renamed files</p> : null}
      </div>
      <div className="flex shrink-0 flex-wrap justify-end gap-1">
        <IconButton icon="edit" label={`Edit ${format.name}`} onClick={onEdit} />
        <IconButton icon="plus" label={`Copy ${format.name}`} onClick={onCopy} />
        <IconButton icon="download" label={`Export ${format.name}`} onClick={onExport} />
        <IconButton icon="trash" label={`Remove ${format.name}`} onClick={onRemove} />
      </div>
    </li>
  );
}

function Formats({ type }: { type: ReleaseMediaType }) {
  const formats = useQuery(customFormatsQuery(type.mediaType));
  const schemas = useQuery(conditionSchemaQuery(type.mediaType));
  const [editing, setEditing] = useState<Editing | null>(null);
  const [adding, setAdding] = useState(false);
  const [importing, setImporting] = useState(false);
  const [exporting, setExporting] = useState<CustomFormat | null>(null);
  const [removing, setRemoving] = useState<CustomFormat[] | null>(null);
  const [selected, setSelected] = useState<number[]>([]);

  const remove = useAction(
    (list: CustomFormat[]) => (list.length === 1 && list[0] ? apiDelete(`/customformat/${list[0].id}`) : apiDelete("/customformat/bulk", { ids: list.map((format) => format.id) })),
    {
      refresh: REFRESH,
      done: (_, list) => (list.length === 1 && list[0] ? `${list[0].name} was removed` : `${list.length} custom formats were removed`),
      failed: "Nothing was removed.",
      onDone: (_, list) => {
        setRemoving(null);
        setSelected(selected.filter((id) => !list.some((format) => format.id === id)));
      },
    },
  );

  return (
    <QueryView query={schemas} loading="Loading the conditions" failure="The conditions custom formats can have could not be loaded.">
      {(schemaList) => (
        <QueryView query={formats} loading="Loading custom formats" failure="The custom formats could not be loaded.">
          {(list) => {
            const chosen = list.filter((format) => selected.includes(format.id));
            const allChosen = list.length > 0 && chosen.length === list.length;
            return (
              <section aria-labelledby="formats-heading" className="flex flex-col gap-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <h2 id="formats-heading" className="text-lg font-semibold">
                    Custom formats of {type.label}
                  </h2>
                  <div className="flex flex-wrap gap-2">
                    {chosen.length > 0 ? (
                      <Button icon="trash" onClick={() => setRemoving(chosen)}>
                        Remove {chosen.length}
                      </Button>
                    ) : null}
                    <Button onClick={() => setImporting(true)}>Import</Button>
                    <Button icon="plus" onClick={() => setAdding(true)}>
                      Add format
                    </Button>
                  </div>
                </div>
                {list.length === 0 ? (
                  <NoFormats onAdd={() => setAdding(true)} onImport={() => setImporting(true)} />
                ) : (
                  <>
                    <label className="flex min-h-11 items-center gap-3 text-sm">
                      <input
                        type="checkbox"
                        className="size-5 accent-accent"
                        checked={allChosen}
                        onChange={(event) => setSelected(event.target.checked ? list.map((format) => format.id) : [])}
                      />
                      Select all
                    </label>
                    <ul className="grid gap-3 lg:grid-cols-2">
                      {list.map((format) => (
                        <FormatCard
                          key={format.id}
                          format={format}
                          schemas={schemaList}
                          selected={selected.includes(format.id)}
                          onSelect={(on) => setSelected(on ? [...selected, format.id] : selected.filter((id) => id !== format.id))}
                          onEdit={() => setEditing({ ...format })}
                          onCopy={() => setEditing({ ...format, id: null, name: `${format.name} - Copy` })}
                          onExport={() => setExporting(format)}
                          onRemove={() => setRemoving([format])}
                        />
                      ))}
                    </ul>
                  </>
                )}
                {adding ? <FormatDialog mediaType={type.mediaType} format={null} schemas={schemaList} onClose={() => setAdding(false)} /> : null}
                {editing ? <FormatDialog key={editing.id ?? "copy"} mediaType={type.mediaType} format={editing} schemas={schemaList} onClose={() => setEditing(null)} /> : null}
                {importing ? <ImportDialog mediaType={type.mediaType} label={type.label} onClose={() => setImporting(false)} /> : null}
                {exporting ? <ExportDialog format={exporting} onClose={() => setExporting(null)} /> : null}
                <ConfirmDialog
                  open={removing !== null}
                  title={removing && removing.length === 1 ? "Remove this custom format?" : `Remove ${removing?.length ?? 0} custom formats?`}
                  confirmLabel="Remove"
                  destructive
                  busy={remove.isPending}
                  onConfirm={() => removing && remove.mutate(removing)}
                  onClose={() => setRemoving(null)}
                >
                  {removing && removing.length === 1 ? removing[0]?.name : removing?.map((format) => format.name).join(", ")} will no longer be matched, and quality profiles stop scoring{" "}
                  {removing && removing.length === 1 ? "it" : "them"}.
                </ConfirmDialog>
              </section>
            );
          }}
        </QueryView>
      )}
    </QueryView>
  );
}

export function CustomFormatsPage() {
  const types = useQuery(releaseMediaTypesQuery());
  const [chosen, setChosen] = useState<string | null>(null);
  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">
        Custom formats recognise what a release title says beyond its quality: a codec, an edition, a group, a language. Each quality profile gives every format a score, and releases with a higher score are preferred.
      </p>
      <QueryView query={types} loading="Loading media types" failure="The media types could not be loaded.">
        {(list) => {
          const current = list.find((type) => type.mediaType === chosen) ?? list[0];
          if (!current) return <p className="text-ink-muted">No media type takes releases.</p>;
          return (
            <div className="flex flex-col gap-6">
              {list.length > 1 ? (
                <div className="max-w-xs">
                  <ReleaseMediaTypeSelect types={list} value={current.mediaType} onChange={setChosen} />
                </div>
              ) : null}
              <Formats key={current.mediaType} type={current} />
            </div>
          );
        }}
      </QueryView>
    </>
  );
}
