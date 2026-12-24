import type { MediaTypeDescriptor } from "@/lib/api-types";
import { t } from "@/lib/i18n";

/** What the state of a title is called; the server gives it as a word of its own, such as `inCinemas`. */
export function statusName(status: string | undefined): string | undefined {
  switch (status) {
    case "tba":
      return t("To be announced");
    case "announced":
      return t("Announced");
    case "inCinemas":
      return t("In cinemas");
    case "released":
      return t("Released");
    case "continuing":
      return t("Continuing");
    case "ended":
      return t("Ended");
    case "upcoming":
      return t("Upcoming");
    case "deleted":
      return t("Deleted");
    default:
      return status;
  }
}

/** The value of a field as people read it: by the name of its choice, where the field has choices. */
export function fieldValueName(field: MediaTypeDescriptor["titleFields"][number], value: string | undefined): string | undefined {
  return field.choices.find((choice) => choice.value === value)?.label ?? (field.key === "status" ? statusName(value) : value);
}
