// Light or dark: the system's choice until the person makes their own, which is remembered
// in this browser.

export type Theme = "light" | "dark";

const KEY = "mediarr-theme";

function stored(): Theme | null {
  try {
    const value = window.localStorage.getItem(KEY);
    return value === "light" || value === "dark" ? value : null;
  } catch {
    // Storage can be switched off; the system's choice then stands.
    return null;
  }
}

/** The theme in effect right now. */
export function currentTheme(): Theme {
  return stored() ?? (window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");
}

/** Puts a remembered choice into effect. Called once, before the first paint. */
export function applyStoredTheme(): void {
  const theme = stored();
  if (theme) document.documentElement.dataset.theme = theme;
}

export function chooseTheme(theme: Theme): void {
  document.documentElement.dataset.theme = theme;
  try {
    window.localStorage.setItem(KEY, theme);
  } catch {
    // Not remembered, but in effect for this visit.
  }
}
