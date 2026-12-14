import { queryOptions } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import type { ReleaseMediaType } from "@/lib/api-types";
import { SelectField } from "@/ui/form";
import { t } from "@/lib/i18n";

/** The media types that have releases: each with the kind of release it takes. */
export const releaseMediaTypesQuery = () =>
  queryOptions({
    queryKey: ["releaseMediaType"],
    queryFn: ({ signal }) => apiGet<ReleaseMediaType[]>("/release/mediatype", signal),
    // The media types are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  });

/** Picks one of the media types that have releases. */
export function ReleaseMediaTypeSelect({ types, value, onChange, label = t("Media type") }: { types: ReleaseMediaType[]; value: string; onChange: (mediaType: string) => void; label?: string }) {
  return (
    <SelectField label={label} value={value} onChange={(event) => onChange(event.target.value)}>
      {types.map((type) => (
        <option key={type.mediaType} value={type.mediaType}>
          {type.label}
        </option>
      ))}
    </SelectField>
  );
}
