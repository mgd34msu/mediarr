// How the interface shows dates, times and lists, as the UI settings on the server say. The
// settings are read once a person is signed in and whenever they change; until then the
// defaults hold. Everything that formats a date reads them from here, so every screen agrees.

import { useSyncExternalStore } from "react";

export interface UiSettings {
  theme: "auto" | "dark" | "light";
  firstDayOfWeek: number;
  calendarWeekColumnHeader: string;
  shortDateFormat: string;
  longDateFormat: string;
  timeFormat: string;
  showRelativeDates: boolean;
  enableColorImpairedMode: boolean;
  movieRuntimeFormat: "hoursMinutes" | "minutes";
  uiLanguage: string;
  pageSize: number;
  showLiveBadge: boolean;
  expandAlbumByDefault: boolean;
  expandSingleByDefault: boolean;
  expandEPByDefault: boolean;
  expandBroadcastByDefault: boolean;
  expandOtherByDefault: boolean;
}

export const DEFAULT_UI_SETTINGS: UiSettings = {
  theme: "auto",
  firstDayOfWeek: 0,
  calendarWeekColumnHeader: "ddd M/D",
  shortDateFormat: "MMM D YYYY",
  longDateFormat: "dddd, MMMM D YYYY",
  timeFormat: "h(:mm)a",
  showRelativeDates: true,
  enableColorImpairedMode: false,
  movieRuntimeFormat: "hoursMinutes",
  uiLanguage: "",
  pageSize: 50,
  showLiveBadge: true,
  expandAlbumByDefault: true,
  expandSingleByDefault: false,
  expandEPByDefault: false,
  expandBroadcastByDefault: false,
  expandOtherByDefault: false,
};

let current: UiSettings = DEFAULT_UI_SETTINGS;
let instanceName = "Mediarr";
const listeners = new Set<() => void>();

function notify(): void {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The settings in effect now. */
export function uiSettings(): UiSettings {
  return current;
}

/** The locale dates and numbers are written in; undefined is the browser's. */
export function uiLocale(): string | undefined {
  return current.uiLanguage.trim() || undefined;
}

/** Puts settings read from the server into effect. */
export function setUiSettings(settings: Partial<UiSettings>): void {
  current = { ...DEFAULT_UI_SETTINGS, ...settings };
  document.documentElement.dataset.colorImpaired = current.enableColorImpairedMode ? "true" : "false";
  if (current.uiLanguage.trim()) document.documentElement.lang = current.uiLanguage.trim();
  notify();
}

/** The settings, for a component: it is drawn again when they change. */
export function useUiSettings(): UiSettings {
  return useSyncExternalStore(subscribe, uiSettings);
}

/** What this installation is called (host settings). */
export function currentInstanceName(): string {
  return instanceName;
}

export function setInstanceName(name: string): void {
  if (name && name !== instanceName) {
    instanceName = name;
    notify();
  }
}

export function useInstanceName(): string {
  return useSyncExternalStore(subscribe, currentInstanceName);
}
