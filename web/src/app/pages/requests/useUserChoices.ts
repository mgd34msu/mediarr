import { useQuery } from "@tanstack/react-query";
import { apiGet } from "@/lib/api";
import type { RequestUser } from "@/lib/api-types";
import { t } from "@/lib/i18n";

/** Everyone a request can be made for, by name, and what to say when they cannot be offered. */
export function useUserChoices(enabled: boolean): { users: RequestUser[]; note: string | undefined } {
  const found = useQuery({ queryKey: ["user", "choices"], queryFn: ({ signal }) => apiGet<RequestUser[]>("/request/user", signal), enabled });
  return { users: found.data ?? [], note: found.error ? t("The list of users could not be loaded: {message}", { message: found.error.message }) : undefined };
}
