import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import type { QualityDefinition, QualityDefinitionInput, ReleaseCatalog, ReleaseMediaType } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { MediaTypeScope, catalogQuery, qualityDefinitionsQuery, withMediaType } from "./profiles/common";
import { t } from "@/lib/i18n";
import { useUnsaved } from "./unsaved";

const REFRESH = ["qualityDefinition"];

interface Row {
  quality: number;
  name: string;
  title: string;
  min: string;
  preferred: string;
  max: string;
}

const text = (value: number | null | undefined) => (value === null || value === undefined ? "" : String(value));

function rowsOf(definitions: QualityDefinition[]): Row[] {
  return [...definitions]
    .sort((a, b) => a.weight - b.weight)
    .map((definition) => ({
      quality: definition.quality,
      name: definition.qualityName ?? definition.title,
      title: definition.title,
      min: text(definition.minSize),
      preferred: text(definition.preferredSize),
      max: text(definition.maxSize),
    }));
}

/** A size as typed: none when empty, NaN when it is not a number. */
function size(value: string): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  return Number(trimmed);
}

/** What is wrong with a row, if anything. */
function problemOf(row: Row, limit: number): string | null {
  if (row.title.trim() === "") return t("needs a title");
  const min = size(row.min);
  const preferred = size(row.preferred);
  const max = size(row.max);
  const outside = (value: number | null) => value !== null && (!Number.isFinite(value) || value < 0 || value > limit);
  if (outside(min)) return t("the minimum size must be between 0 and {limit}", { limit });
  if (outside(preferred)) return t("the preferred size must be between 0 and {limit}", { limit });
  if (outside(max)) return t("the maximum size must be between 0 and {limit}", { limit });
  if (min !== null && max !== null && min > max) return t("the minimum is above the maximum");
  if (preferred !== null && max !== null && preferred > max) return t("the preferred size is above the maximum");
  if (preferred !== null && min !== null && preferred < min) return t("the preferred size is below the minimum");
  return null;
}

/** What a size per minute comes to for an hour, to make the numbers easier to judge. */
function perHour(value: string, unit: string): string | null {
  const parsed = size(value);
  if (parsed === null || !Number.isFinite(parsed) || unit !== "MB/min") return null;
  const megabytes = parsed * 60;
  return megabytes >= 1024 ? `${(megabytes / 1024).toFixed(1)} GB/h` : `${Math.round(megabytes)} MB/h`;
}

function SizeInput({ label, value, unit, limit, placeholder, onChange }: { label: string; value: string; unit: string; limit: number; placeholder: string; onChange: (value: string) => void }) {
  const hour = perHour(value, unit);
  return (
    <div className="flex flex-col gap-0.5">
      <input
        type="number"
        inputMode="decimal"
        min={0}
        max={limit}
        step="any"
        aria-label={label}
        placeholder={placeholder}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        className="min-h-11 w-full rounded-lg border border-edge bg-canvas px-3 text-base text-ink placeholder:text-ink-muted sm:text-sm"
      />
      <span className="h-4 text-xs text-ink-muted">{hour ?? ""}</span>
    </div>
  );
}

/** Where the sizes fall within the limit: a bar from the minimum to the maximum, with a mark at the preferred size. */
function Range({ row, limit }: { row: Row; limit: number }) {
  const min = size(row.min) ?? 0;
  const max = size(row.max) ?? limit;
  const preferred = size(row.preferred);
  if (![min, max].every(Number.isFinite) || limit <= 0) return null;
  const at = (value: number) => `${Math.min(100, Math.max(0, (value / limit) * 100))}%`;
  return (
    <div className="relative h-2 w-full rounded-full bg-line" aria-hidden="true">
      <div className="absolute inset-y-0 rounded-full bg-accent/60" style={{ left: at(min), right: `calc(100% - ${at(max)})` }} />
      {preferred !== null && Number.isFinite(preferred) ? <div className="absolute -inset-y-1 w-1 rounded bg-accent" style={{ left: at(preferred) }} /> : null}
    </div>
  );
}

function Definitions({ media, catalog, definitions }: { media: ReleaseMediaType; catalog: ReleaseCatalog; definitions: QualityDefinition[] }) {
  const [rows, setRows] = useState<Row[]>(() => rowsOf(definitions));
  const [confirmReset, setConfirmReset] = useState(false);
  const limit = catalog.sizeLimit;
  const unit = catalog.sizeUnit;
  const change = (quality: number, patch: Partial<Row>) => setRows((current) => current.map((row) => (row.quality === quality ? { ...row, ...patch } : row)));
  const inputs: QualityDefinitionInput[] = rows.map((row) => ({
    quality: row.quality,
    title: row.title.trim(),
    minSize: size(row.min),
    preferredSize: size(row.preferred),
    maxSize: size(row.max),
  }));
  const save = useAction(() => apiPut<QualityDefinition[]>(withMediaType("/qualitydefinition", media.mediaType), inputs), {
    refresh: REFRESH,
    done: () => t("The quality definitions were saved"),
    failed: t("The quality definitions were not saved."),
    onDone: (saved) => setRows(rowsOf(saved)),
  });
  const reset = useAction(() => apiPost<QualityDefinition[]>(withMediaType("/qualitydefinition/reset", media.mediaType)), {
    refresh: REFRESH,
    done: () => t("The quality definitions are back to their defaults"),
    failed: t("The quality definitions were not reset."),
    onDone: (saved) => {
      setRows(rowsOf(saved));
      setConfirmReset(false);
    },
  });
  const problems = rows.map((row) => ({ row, problem: problemOf(row, limit) })).filter((entry) => entry.problem !== null);
  const changed = JSON.stringify(rows) !== JSON.stringify(rowsOf(definitions));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problems.length === 0) save.mutate(undefined);
  };
  const leaving = useUnsaved(changed);
  return (
    <form onSubmit={submit} className="flex flex-col gap-4">
      <p className="max-w-3xl text-sm text-ink-muted">
        {unit === "kbps"
          ? t("Sizes are bitrates in kilobits per second, up to {limit}. A release outside a quality's range is not taken; one nearest the preferred size is preferred.", { limit })
          : t("Sizes are megabytes per minute of runtime, up to {limit}. A release outside a quality's range is not taken; one nearest the preferred size is preferred. An empty maximum or preferred size means no limit.", { limit })}
      </p>
      <div className="overflow-x-auto rounded-xl border border-line bg-surface">
        <table className="w-full min-w-[46rem] text-sm">
          <thead>
            <tr className="border-b border-line text-start text-ink-muted">
              <th scope="col" className="px-3 py-2 font-medium text-start">
                {t("Quality")}
              </th>
              <th scope="col" className="px-3 py-2 font-medium text-start">
                {t("Title")}
              </th>
              <th scope="col" className="w-32 px-3 py-2 font-medium text-start">
                {t("Minimum ({unit})", { unit })}
              </th>
              <th scope="col" className="w-32 px-3 py-2 font-medium text-start">
                {t("Preferred ({unit})", { unit })}
              </th>
              <th scope="col" className="w-32 px-3 py-2 font-medium text-start">
                {t("Maximum ({unit})", { unit })}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-line">
            {rows.map((row) => {
              const problem = problemOf(row, limit);
              return (
                <tr key={row.quality} className="align-top">
                  <th scope="row" className="px-3 py-2 text-start font-medium">
                    <div className="flex flex-col gap-2 pt-2">
                      <span>{row.name}</span>
                      <Range row={row} limit={limit} />
                      {problem ? (
                        <span role="alert" className="text-xs font-normal text-danger">
                          {problem}
                        </span>
                      ) : null}
                    </div>
                  </th>
                  <td className="px-3 py-2">
                    <input
                      aria-label={t("Title of {name}", { name: row.name })}
                      value={row.title}
                      onChange={(event) => change(row.quality, { title: event.target.value })}
                      className="min-h-11 w-full rounded-lg border border-edge bg-canvas px-3 text-base sm:text-sm"
                    />
                  </td>
                  <td className="px-3 py-2">
                    <SizeInput label={t("Minimum size of {name}", { name: row.name })} value={row.min} unit={unit} limit={limit} placeholder="0" onChange={(min) => change(row.quality, { min })} />
                  </td>
                  <td className="px-3 py-2">
                    <SizeInput
                      label={t("Preferred size of {name}", { name: row.name })}
                      value={row.preferred}
                      unit={unit}
                      limit={limit}
                      placeholder={t("No preference")}
                      onChange={(preferred) => change(row.quality, { preferred })}
                    />
                  </td>
                  <td className="px-3 py-2">
                    <SizeInput label={t("Maximum size of {name}", { name: row.name })} value={row.max} unit={unit} limit={limit} placeholder={t("Unlimited")} onChange={(max) => change(row.quality, { max })} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" type="submit" busy={save.isPending} disabled={problems.length > 0 || !changed}>
          {t("Save")}
        </Button>
        <Button onClick={() => setRows(rowsOf(definitions))} disabled={!changed}>
          {t("Undo changes")}
        </Button>
        <Button variant="quiet" icon="restore" onClick={() => setConfirmReset(true)}>
          {t("Reset to defaults")}
        </Button>
        {problems.length > 0 ? <span className="text-sm text-danger">{t("Fix the sizes marked above to save.")}</span> : null}
      </div>
      <ConfirmDialog
        open={confirmReset}
        title={t("Reset the quality definitions?")}
        confirmLabel={t("Reset")}
        destructive
        busy={reset.isPending}
        onConfirm={() => reset.mutate(undefined)}
        onClose={() => setConfirmReset(false)}
      >
        {t("Every title and size of {label} goes back to its default.", { label: media.label.toLowerCase() })}
      </ConfirmDialog>
      {leaving}
    </form>
  );
}

function MediaDefinitions({ media }: { media: ReleaseMediaType }) {
  const catalog = useQuery(catalogQuery(media.mediaType));
  const definitions = useQuery(qualityDefinitionsQuery(media.mediaType));
  return (
    <QueryView query={catalog} loading={t("Loading the qualities")} failure={t("The qualities could not be loaded.")}>
      {(cat) => (
        <QueryView query={definitions} loading={t("Loading quality definitions")} failure={t("The quality definitions could not be loaded.")}>
          {(list) => <Definitions key={JSON.stringify(list)} media={media} catalog={cat} definitions={list} />}
        </QueryView>
      )}
    </QueryView>
  );
}

export function QualityPage() {
  return <MediaTypeScope>{(media) => <MediaDefinitions media={media} />}</MediaTypeScope>;
}
