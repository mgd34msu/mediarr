// How numbers, sizes and times are shown, in the reader's language. One place, so that every
// screen agrees.

import { locale, t } from "@/lib/i18n";

// The units of sizes, as Intl names them: each reader sees the abbreviations of their language.
const UNITS = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte", "petabyte"] as const;

/** A size in bytes, in the largest unit that keeps the number readable. */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return t("unknown");
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return new Intl.NumberFormat(locale(), { style: "unit", unit: UNITS[unit] ?? "byte", unitDisplay: "short", maximumFractionDigits: digits, minimumFractionDigits: digits }).format(value);
}

function unitText(value: number, unit: "millisecond" | "second" | "minute" | "hour" | "day"): string {
  return new Intl.NumberFormat(locale(), { style: "unit", unit, unitDisplay: "short" }).format(value);
}

/** How long something took. */
/** An amount of time in one unit, written out ("3 days"), for the language of the interface. */
export function formatAmount(value: number, unit: "minute" | "hour" | "day"): string {
  return new Intl.NumberFormat(locale(), { style: "unit", unit, unitDisplay: "long" }).format(value);
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return unitText(Math.max(0, Math.round(ms)), "millisecond");
  const seconds = Math.round(ms / 1000);
  if (seconds < 60) return unitText(seconds, "second");
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${unitText(minutes, "minute")} ${unitText(seconds % 60, "second")}`;
  return `${unitText(Math.floor(minutes / 60), "hour")} ${unitText(minutes % 60, "minute")}`;
}

/** How often something happens, from a number of seconds. */
export function formatInterval(seconds: number): string {
  const units: [number, "day" | "hour" | "minute"][] = [
    [86_400, "day"],
    [3600, "hour"],
    [60, "minute"],
  ];
  for (const [size, unit] of units) {
    if (seconds >= size && seconds % size === 0) {
      const every = new Intl.NumberFormat(locale(), { style: "unit", unit, unitDisplay: "long" }).format(seconds / size);
      return t("Every {interval}", { interval: every });
    }
  }
  return t("Every {interval}", { interval: new Intl.NumberFormat(locale(), { style: "unit", unit: "second", unitDisplay: "long" }).format(seconds) });
}

const RELATIVE: [number, Intl.RelativeTimeFormatUnit][] = [
  [60, "second"],
  [60, "minute"],
  [24, "hour"],
  [30, "day"],
  [12, "month"],
  [Number.POSITIVE_INFINITY, "year"],
];

/** A moment relative to now: "5 minutes ago", "in 3 hours". */
export function formatRelative(iso: string, now: Date = new Date()): string {
  const then = new Date(iso).getTime();
  if (Number.isNaN(then)) return t("unknown");
  let amount = (then - now.getTime()) / 1000;
  const formatter = new Intl.RelativeTimeFormat(locale(), { numeric: "auto" });
  for (const [size, unit] of RELATIVE) {
    if (Math.abs(amount) < size) return formatter.format(Math.round(amount), unit);
    amount /= size;
  }
  return formatter.format(Math.round(amount), "year");
}

/** A moment in full, in the reader's own time zone. */
export function formatDateTime(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? t("unknown") : date.toLocaleString(locale(), { dateStyle: "medium", timeStyle: "medium" });
}

/** A day, without the time. */
export function formatDate(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? t("unknown") : date.toLocaleDateString(locale(), { dateStyle: "medium" });
}
