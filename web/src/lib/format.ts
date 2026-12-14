// How numbers and times are shown. One place, so that every screen agrees.

import { uiLocale, uiSettings } from "./uiSettings";

const UNITS = ["B", "KB", "MB", "GB", "TB", "PB"] as const;

/** A size in bytes, in the largest unit that keeps the number readable. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "unknown";
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toLocaleString(undefined, { maximumFractionDigits: digits, minimumFractionDigits: digits })} ${UNITS[unit] ?? "B"}`;
}

/** How long something took. */
export function formatDuration(ms: number): string {
  if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} min ${seconds % 60} s`;
  return `${Math.floor(minutes / 60)} h ${minutes % 60} min`;
}

/** How often something happens, from a number of seconds. */
export function formatInterval(seconds: number): string {
  const units: [number, string, string][] = [
    [86_400, "day", "days"],
    [3600, "hour", "hours"],
    [60, "minute", "minutes"],
  ];
  for (const [size, one, many] of units) {
    if (seconds >= size && seconds % size === 0) {
      const count = seconds / size;
      return count === 1 ? `Every ${one}` : `Every ${count} ${many}`;
    }
  }
  return `Every ${seconds} seconds`;
}

const RELATIVE: [number, Intl.RelativeTimeFormatUnit][] = [
  [60, "second"],
  [60, "minute"],
  [24, "hour"],
  [30, "day"],
  [12, "month"],
  [Number.POSITIVE_INFINITY, "year"],
];

/**
 * Writes a date by a pattern in the style the UI settings use: YYYY, MMMM, MMM, MM, M, DD, D,
 * dddd, ddd, HH, H, hh, h, mm, a, and (:mm) for minutes that are only written when not zero.
 */
export function formatPattern(date: Date, pattern: string): string {
  const locale = uiLocale();
  const name = (options: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(locale, options).format(date);
  const two = (value: number) => String(value).padStart(2, "0");
  const hours12 = date.getHours() % 12 === 0 ? 12 : date.getHours() % 12;
  const tokens: [RegExp, () => string][] = [
    [/^\(:mm\)/, () => (date.getMinutes() === 0 ? "" : `:${two(date.getMinutes())}`)],
    [/^YYYY/, () => String(date.getFullYear())],
    [/^MMMM/, () => name({ month: "long" })],
    [/^MMM/, () => name({ month: "short" })],
    [/^MM/, () => two(date.getMonth() + 1)],
    [/^M/, () => String(date.getMonth() + 1)],
    [/^DD/, () => two(date.getDate())],
    [/^D/, () => String(date.getDate())],
    [/^dddd/, () => name({ weekday: "long" })],
    [/^ddd/, () => name({ weekday: "short" })],
    [/^HH/, () => two(date.getHours())],
    [/^H/, () => String(date.getHours())],
    [/^hh/, () => two(hours12)],
    [/^h/, () => String(hours12)],
    [/^mm/, () => two(date.getMinutes())],
    [/^a/, () => (date.getHours() < 12 ? "am" : "pm")],
  ];
  let out = "";
  let rest = pattern;
  while (rest.length > 0) {
    const token = tokens.find(([match]) => match.test(rest));
    if (token) {
      const [match, write] = token;
      const length = rest.match(match)?.[0].length ?? 1;
      out += write();
      rest = rest.slice(length);
    } else {
      out += rest[0];
      rest = rest.slice(1);
    }
  }
  return out;
}

/** A day, in the short date format of the UI settings. */
export function formatDate(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "unknown" : formatPattern(date, uiSettings().shortDateFormat);
}

/** A time of day, in the time format of the UI settings. */
export function formatTime(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? "unknown" : formatPattern(date, uiSettings().timeFormat);
}

/** A running time in minutes, as the UI settings write it: "1h 47m" or "107 mins". */
export function formatRuntime(minutes: number): string {
  if (!Number.isFinite(minutes) || minutes <= 0) return "";
  if (uiSettings().movieRuntimeFormat === "minutes") return `${Math.round(minutes)} mins`;
  const hours = Math.floor(minutes / 60);
  const rest = Math.round(minutes % 60);
  return hours > 0 ? `${hours}h ${rest}m` : `${rest}m`;
}

/**
 * A moment relative to now: "5 minutes ago", "in 3 hours". With relative dates turned off in
 * the UI settings, the date and time instead.
 */
export function formatRelative(iso: string, now: Date = new Date()): string {
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return "unknown";
  if (!uiSettings().showRelativeDates) return `${formatDate(iso)} ${formatTime(iso)}`;
  let amount = (then - now.getTime()) / 1000;
  const formatter = new Intl.RelativeTimeFormat(uiLocale(), { numeric: "auto" });
  for (const [size, unit] of RELATIVE) {
    if (Math.abs(amount) < size) return formatter.format(Math.round(amount), unit);
    amount /= size;
  }
  return formatter.format(Math.round(amount), "year");
}

/** A moment in full, in the reader's own time zone, in the long date and time formats of the UI settings. */
export function formatDateTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "unknown";
  const settings = uiSettings();
  return `${formatPattern(date, settings.longDateFormat)} ${formatPattern(date, settings.timeFormat)}`;
}
