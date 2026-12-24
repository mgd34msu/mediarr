// Who is signed in and what they may do. The permissions are the server's bits (the same
// values as Overseerr's); `ADMIN` holds every one of them.

import { queryOptions } from "@tanstack/react-query";
import { createContext, useContext } from "react";
import { apiGet, urlBase } from "./api";
import type { AuthMe, AuthStatus } from "./shapes";

export const PERMISSION = {
  ADMIN: 2,
  MANAGE_SETTINGS: 4,
  MANAGE_USERS: 8,
  MANAGE_REQUESTS: 16,
  REQUEST: 32,
  VOTE: 64,
  AUTO_APPROVE: 128,
  AUTO_APPROVE_MOVIE: 256,
  AUTO_APPROVE_TV: 512,
  REQUEST_4K: 1024,
  REQUEST_4K_MOVIE: 2048,
  REQUEST_4K_TV: 4096,
  REQUEST_ADVANCED: 8192,
  REQUEST_VIEW: 16384,
  AUTO_APPROVE_4K: 32768,
  AUTO_APPROVE_4K_MOVIE: 65536,
  AUTO_APPROVE_4K_TV: 131072,
  REQUEST_MOVIE: 262144,
  REQUEST_TV: 524288,
  MANAGE_ISSUES: 1048576,
  VIEW_ISSUES: 2097152,
  CREATE_ISSUES: 4194304,
  AUTO_REQUEST: 8388608,
  AUTO_REQUEST_MOVIE: 16777216,
  AUTO_REQUEST_TV: 33554432,
  RECENT_VIEW: 67108864,
  WATCHLIST_VIEW: 134217728,
  MANAGE_BLOCKLIST: 268435456,
  VIEW_BLOCKLIST: 1073741824,
  REQUEST_MUSIC: 2147483648,
  AUTO_APPROVE_MUSIC: 4294967296,
} as const;

export type PermissionName = keyof typeof PERMISSION;

/** Whether the bit set `value` holds `bit`. Above 2^31 JavaScript's bit operators do not reach, so this divides. */
export function holds(value: number, bit: number): boolean {
  return Math.floor(value / bit) % 2 === 1;
}

/** Whether `permissions` holds any of `wanted`; an administrator holds everything. */
export function hasAny(permissions: number, ...wanted: PermissionName[]): boolean {
  if (holds(permissions, PERMISSION.ADMIN)) return true;
  return wanted.some((name) => holds(permissions, PERMISSION[name]));
}

/** `value` with `bit` on or off. */
export function withBit(value: number, bit: number, on: boolean): number {
  const there = holds(value, bit);
  if (there === on) return value;
  return on ? value + bit : value - bit;
}

export const authStatusQuery = () => queryOptions({ queryKey: ["authStatus"], queryFn: ({ signal }) => apiGet<AuthStatus>("/auth/status", signal) });

export const authMeQuery = () =>
  queryOptions({ queryKey: ["authMe"], queryFn: ({ signal }) => apiGet<AuthMe>("/auth/me", signal), staleTime: 60_000, retry: false });

export const MeContext = createContext<AuthMe | null>(null);

/** The signed-in user. Every page below the sign-in has one. */
export function useMe(): AuthMe {
  const me = useContext(MeContext);
  if (!me) throw new Error("useMe is used outside the signed-in part of the interface");
  return me;
}

/** Whether the signed-in user holds any of the permissions named. */
export function useCan(): (...wanted: PermissionName[]) => boolean {
  const me = useMe();
  return (...wanted) => hasAny(me.user.permissions, ...wanted);
}

/** The secret of a reset link when the page is one, from `/reset-password/<secret>`. */
export function resetToken(): string | null {
  const base = urlBase();
  const path = window.location.pathname.startsWith(base) ? window.location.pathname.slice(base.length) : window.location.pathname;
  const found = /^\/reset-password\/([A-Za-z0-9_-]+)\/?$/.exec(path);
  return found?.[1] ?? null;
}
