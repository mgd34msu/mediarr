import { useQuery } from "@tanstack/react-query";
import { ApiError, apiGet } from "@/lib/api";
import { useCan } from "@/lib/auth";
import type { UserPage } from "@/lib/shapes";
import { t } from "@/lib/i18n";

/** Someone a request can be made for. */
export interface UserChoice {
  id: number;
  displayName: string;
}

/**
 * Everyone, by name. Those who manage requests have a short list of their own; a server without
 * it gives the list of users, all its pages, to those who may manage users and nothing to others.
 */
async function everyone(manageUsers: boolean, signal: AbortSignal): Promise<UserChoice[] | null> {
  try {
    return await apiGet<UserChoice[]>("/request/user", signal);
  } catch (cause) {
    if (!(cause instanceof ApiError && (cause.status === 400 || cause.status === 404))) throw cause;
  }
  if (!manageUsers) return null;
  const users: UserChoice[] = [];
  for (let page = 1; ; page += 1) {
    const found = await apiGet<UserPage>(`/user?page=${page}&pageSize=100&sort=name`, signal);
    users.push(...found.records);
    if (found.records.length === 0 || users.length >= found.total) return users;
  }
}

/** The users to choose from, and what to say when they cannot all be offered. */
export function useUserChoices(enabled: boolean): { users: UserChoice[]; note: string | undefined } {
  const can = useCan();
  const manageUsers = can("MANAGE_USERS");
  const found = useQuery({ queryKey: ["user", "choices", manageUsers], queryFn: ({ signal }) => everyone(manageUsers, signal), enabled });
  const note = found.error
    ? t("The list of users could not be loaded: {message}", { message: found.error.message })
    : found.data === null
      ? t("Only someone who may manage users can see who else there is.")
      : undefined;
  return { users: found.data ?? [], note };
}
