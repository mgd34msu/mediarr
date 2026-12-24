import { useQuery } from "@tanstack/react-query";
import { SelectField } from "@/ui/form";
import { qualityProfilesQuery } from "../settings/profiles/common";
import { t } from "@/lib/i18n";

/** A quality profile of a media type, chosen by its name; `null` leaves the choice to the defaults. */
export function ProfileField({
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
  const profiles = useQuery(qualityProfilesQuery(mediaType));
  const list = profiles.data ?? [];
  // A profile that is not in the list is still shown, so that saving does not drop it unseen.
  const unlisted = value !== null && !list.some((profile) => profile.id === value);
  return (
    <SelectField
      label={label}
      help={help}
      error={profiles.isError ? t("The quality profiles could not be read: {message}", { message: profiles.error.message }) : undefined}
      value={value === null ? "" : String(value)}
      onChange={(event) => onChange(event.target.value === "" ? null : Number(event.target.value))}
    >
      <option value="">{t("Default")}</option>
      {list.map((profile) => (
        <option key={profile.id} value={profile.id}>
          {profile.name}
        </option>
      ))}
      {unlisted ? <option value={value}>{t("Profile number {id}", { id: value })}</option> : null}
    </SelectField>
  );
}
