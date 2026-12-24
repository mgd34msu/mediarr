// What the release settings pages share: the media types that have releases, their catalogs,
// the reads of profiles and definitions, and the small controls their forms are made of.

import { queryOptions, useQuery } from "@tanstack/react-query";
import { type ReactNode, useId, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiGet } from "@/lib/api";
import type { DelayProfile, QualityDefinition, QualityProfile, ReleaseCatalog, ReleaseMediaType, ReleaseProfile } from "@/lib/api-types";
import { EmptyState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { t } from "@/lib/i18n";
import { useUnsavedChoice } from "../unsaved";

const at = (path: string, mediaType: string) => `${path}?mediaType=${encodeURIComponent(mediaType)}`;

export const releaseMediaTypesQuery = () =>
  queryOptions({
    queryKey: ["releaseMediaType"],
    queryFn: ({ signal }) => apiGet<ReleaseMediaType[]>("/release/mediatype", signal),
    // The media types are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

export const catalogQuery = (mediaType: string) =>
  queryOptions({
    queryKey: ["releaseCatalog", mediaType],
    queryFn: ({ signal }) => apiGet<ReleaseCatalog>(at("/release/catalog", mediaType), signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

export const qualityProfilesQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["qualityProfile", "list", mediaType], queryFn: ({ signal }) => apiGet<QualityProfile[]>(at("/qualityprofile", mediaType), signal) });

export const qualityProfileSchemaQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["qualityProfile", "schema", mediaType], queryFn: ({ signal }) => apiGet<QualityProfile>(at("/qualityprofile/schema", mediaType), signal) });

export const releaseProfilesQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["releaseProfile", "list", mediaType], queryFn: ({ signal }) => apiGet<ReleaseProfile[]>(at("/releaseprofile", mediaType), signal) });

export const delayProfilesQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["delayProfile", "list", mediaType], queryFn: ({ signal }) => apiGet<DelayProfile[]>(at("/delayprofile", mediaType), signal) });

export const qualityDefinitionsQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["qualityDefinition", "list", mediaType], queryFn: ({ signal }) => apiGet<QualityDefinition[]>(at("/qualitydefinition", mediaType), signal) });

export const withMediaType = at;

/** Where the last chosen media type is remembered, so that every release page opens on it. */
const REMEMBERED = "mediarr.releaseMediaType";

function remembered(): string | null {
  try {
    return window.sessionStorage.getItem(REMEMBERED);
  } catch {
    return null;
  }
}

function remember(mediaType: string) {
  try {
    window.sessionStorage.setItem(REMEMBERED, mediaType);
  } catch {
    // Storage may be refused (private browsing); the choice then lasts for this page only.
  }
}

/**
 * Loads the media types that have releases and lets the person choose one; the page under it
 * is drawn for the chosen one. With a single media type there is nothing to choose.
 */
export function MediaTypeScope({ children }: { children: (mediaType: ReleaseMediaType) => ReactNode }) {
  const mediaTypes = useQuery(releaseMediaTypesQuery());
  const [chosen, setChosen] = useState<string | null>(remembered);
  // Another media type draws the page anew, and with it what was not saved.
  const page = useUnsavedChoice();
  return (
    <QueryView query={mediaTypes} loading={t("Loading the media types")} failure={t("The media types could not be loaded.")}>
      {(list) => {
        const current = list.find((media) => media.mediaType === chosen) ?? list[0];
        if (current === undefined) {
          return (
            <EmptyState icon="library" title={t("No media type has releases")}>
              {t("None of the media types this server runs searches for releases.")}
            </EmptyState>
          );
        }
        return (
          <div className="flex flex-col gap-8">
            {list.length > 1 ? (
              <div className="max-w-xs">
                <SelectField
                  label={t("Media type")}
                  value={current.mediaType}
                  onChange={(event) => {
                    const next = event.target.value;
                    page.choose(() => {
                      setChosen(next);
                      remember(next);
                    });
                  }}
                >
                  {list.map((media) => (
                    <option key={media.mediaType} value={media.mediaType}>
                      {media.label}
                    </option>
                  ))}
                </SelectField>
              </div>
            ) : null}
            {page.under(<div key={current.mediaType}>{children(current)}</div>)}
            {page.question}
          </div>
        );
      }}
    </QueryView>
  );
}

const numberControl =
  "min-h-11 w-full rounded-lg border border-line bg-canvas px-3 text-base text-ink placeholder:text-ink-muted disabled:opacity-50 aria-invalid:border-danger sm:text-sm";

/** A labelled whole number. Empty or unreadable input counts as 0. */
export function IntegerField({
  label,
  help,
  value,
  onChange,
  min,
  max,
  suffix,
}: {
  label: string;
  help?: ReactNode;
  value: number;
  onChange: (value: number) => void;
  min?: number;
  max?: number;
  suffix?: string;
}) {
  const id = useId();
  // What is typed is kept as typed ("" or "-" on the way to a number); the value is what it reads as.
  const [text, setText] = useState(String(value));
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      <div className="flex items-center gap-2">
        <input
          id={id}
          type="number"
          inputMode="numeric"
          step={1}
          {...(min === undefined ? {} : { min })}
          {...(max === undefined ? {} : { max })}
          value={text}
          aria-describedby={help ? `${id}-help` : undefined}
          onChange={(event) => {
            setText(event.target.value);
            const parsed = Number.parseInt(event.target.value, 10);
            onChange(Number.isFinite(parsed) ? parsed : 0);
          }}
          className={numberControl}
        />
        {suffix ? <span className="shrink-0 text-sm text-ink-muted">{suffix}</span> : null}
      </div>
      {help ? (
        <p id={`${id}-help`} className="text-sm text-ink-muted">
          {help}
        </p>
      ) : null}
    </div>
  );
}

/** Terms, one per line: words, or regular expressions written `/.../`. */
export function TermsField({ label, help, value, onChange }: { label: string; help?: ReactNode; value: string[]; onChange: (terms: string[]) => void }) {
  const id = useId();
  const [text, setText] = useState(value.join("\n"));
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      <textarea
        id={id}
        rows={3}
        value={text}
        spellCheck={false}
        autoCapitalize="none"
        aria-describedby={help ? `${id}-help` : undefined}
        onChange={(event) => {
          setText(event.target.value);
          onChange(splitTerms(event.target.value));
        }}
        className="min-h-20 w-full rounded-lg border border-line bg-canvas px-3 py-2 font-mono text-base text-ink placeholder:text-ink-muted sm:text-sm"
      />
      {help ? (
        <p id={`${id}-help`} className="text-sm text-ink-muted">
          {help}
        </p>
      ) : null}
    </div>
  );
}

/** One term per line; blank lines and the space around terms do not count. */
export function splitTerms(text: string): string[] {
  return text
    .split("\n")
    .map((term) => term.trim())
    .filter((term) => term !== "");
}

/** A section of a page with a heading and an action beside it. */
export function SectionHeading({ id, title, action, children }: { id: string; title: string; action?: ReactNode; children?: ReactNode }) {
  return (
    <div className="flex flex-col gap-1">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id={id} className="text-lg font-semibold">
          {title}
        </h2>
        {action}
      </div>
      {children ? <p className="max-w-3xl text-sm text-ink-muted">{children}</p> : null}
    </div>
  );
}
