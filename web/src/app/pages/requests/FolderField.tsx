import { useQuery } from "@tanstack/react-query";
import { rootFolderLabel } from "@/lib/library";
import { rootFoldersQuery } from "@/lib/queries";
import { SelectField } from "@/ui/form";
import { t } from "@/lib/i18n";

/** A root folder of a media type; `null` leaves the choice to the defaults. */
export function FolderField({
  label,
  help,
  mediaType,
  value,
  onChange,
}: {
  label: string;
  help?: string;
  mediaType: string;
  value: number | null;
  onChange: (value: number | null) => void;
}) {
  const folders = useQuery(rootFoldersQuery());
  const usable = (folders.data ?? []).filter((folder) => folder.mediaType === mediaType);
  // A folder that is not in the list is still shown: a request that names one that was removed
  // fails, and nobody would see why.
  const unlisted = value !== null && !usable.some((folder) => folder.id === value);
  return (
    <SelectField
      label={label}
      help={help}
      error={folders.isError ? t("The root folders could not be loaded: {message}", { message: folders.error.message }) : undefined}
      value={value === null ? "" : String(value)}
      onChange={(event) => onChange(event.target.value === "" ? null : Number(event.target.value))}
    >
      <option value="">{t("Default")}</option>
      {unlisted ? <option value={value}>{folders.data ? t("Root folder {id}, which was removed", { id: String(value) }) : t("Root folder {id}", { id: String(value) })}</option> : null}
      {usable.map((folder) => (
        <option key={folder.id} value={folder.id}>
          {rootFolderLabel(folder, usable)}
        </option>
      ))}
    </SelectField>
  );
}
