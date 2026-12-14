// Light or dark: the system's choice until the person makes their own, which is remembered
// in this browser. There is one theme for the whole page, held here: everything that shows
// or changes it reads it from this place, so no two controls can disagree.

import { useSyncExternalStore } from "react";

export type Theme = "light" | "dark";

const KEY = "mediarr-theme";

/**
 * The colour behind everything, per theme. The browser paints its own frame around the page
 * in it (the `theme-color` of the document). The same values as `--canvas` in styles.css.
 */
export const CANVAS: Record<Theme, string> = { dark: "#0b0d12", light: "#f3f5fa" };

function asTheme(value: unknown): Theme | null {
  return value === "light" || value === "dark" ? value : null;
}

function stored(): Theme | null {
  try {
    return asTheme(window.localStorage.getItem(KEY));
  } catch {
    // Storage can be switched off; the system's choice then stands.
    return null;
  }
}

function systemLight(): MediaQueryList {
  return window.matchMedia("(prefers-color-scheme: light)");
}

/** The theme in effect right now: the person's choice when there is one, else the system's. */
export function currentTheme(): Theme {
  return asTheme(document.documentElement.dataset.theme) ?? (systemLight().matches ? "light" : "dark");
}

/** Tells the browser which colour the page has, so that its frame matches the theme. */
function paintFrame(): void {
  const colour = CANVAS[currentTheme()];
  const metas = document.querySelectorAll('meta[name="theme-color"]');
  // The page comes with one per system setting; all say the same once the theme is known.
  for (const meta of metas) meta.setAttribute("content", colour);
  if (metas.length === 0) {
    const meta = document.createElement("meta");
    meta.name = "theme-color";
    meta.content = colour;
    document.head.append(meta);
  }
}

const listeners = new Set<() => void>();

function changed(): void {
  paintFrame();
  for (const listener of listeners) listener();
}

// A choice made in another tab of this browser is this tab's choice too.
function onStorage(event: StorageEvent): void {
  if (event.key !== KEY) return;
  const theme = asTheme(event.newValue);
  if (theme) document.documentElement.dataset.theme = theme;
  else delete document.documentElement.dataset.theme;
  changed();
}

function subscribe(listener: () => void): () => void {
  if (listeners.size === 0) {
    // Without a choice the system decides, also when it changes its mind while the page is open.
    systemLight().addEventListener("change", changed);
    window.addEventListener("storage", onStorage);
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      systemLight().removeEventListener("change", changed);
      window.removeEventListener("storage", onStorage);
    }
  };
}

/** The theme in effect, for a component: it is drawn again whenever the theme changes, wherever it was changed. */
export function useTheme(): Theme {
  return useSyncExternalStore(subscribe, currentTheme);
}

/** Puts a remembered choice into effect. Called once, before the first paint. */
export function applyStoredTheme(): void {
  const theme = stored();
  if (theme) document.documentElement.dataset.theme = theme;
  paintFrame();
}

export function chooseTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
  try {
    window.localStorage.setItem(KEY, theme);
  } catch {
    // Not remembered, but in effect for this visit.
  }
  changed();
}

/**
 * The theme the UI settings choose for browsers where nobody picked one: `auto` follows the
 * device. A choice made in this browser stays in effect.
 */
export function applyDefaultTheme(theme: "auto" | "dark" | "light"): void {
  if (stored()) return;
  if (theme === "auto") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = theme;
  changed();
}
