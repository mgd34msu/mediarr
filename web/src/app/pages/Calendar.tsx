import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import type { CalendarEntry, MediaTypeDescriptor } from "@/lib/api-types";
import { calendarFeedUrl, calendarQuery, pictureSrc } from "@/lib/library";
import { mediaTypesQuery } from "@/lib/queries";
import { formatPattern } from "@/lib/format";
import { useUiSettings } from "@/lib/uiSettings";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button, IconButton } from "@/ui/Button";
import { Badge } from "@/ui/feedback";
import { Switch } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { useToast } from "@/ui/toast";
import { Artwork } from "./MetadataSearch";
import { locale, t } from "@/lib/i18n";

function iso(date: Date): string {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

/** The first day of the month of `month` (yyyy-MM), and the six weeks shown for it, weeks starting on `weekStart` (0 Sunday, 1 Monday). */
function weeksOf(month: string, weekStart = 0): { first: Date; days: Date[] } {
  const [year, number] = month.split("-").map(Number);
  const first = new Date(year ?? 1970, (number ?? 1) - 1, 1);
  const offset = (first.getDay() - weekStart + 7) % 7;
  const start = new Date(first);
  start.setDate(first.getDate() - offset);
  const days = Array.from({ length: 42 }, (_, index) => {
    const day = new Date(start);
    day.setDate(start.getDate() + index);
    return day;
  });
  return { first, days };
}

function shiftMonth(month: string, by: number): string {
  const { first } = weeksOf(month);
  first.setMonth(first.getMonth() + by);
  return iso(first).slice(0, 7);
}

function tone(entry: CalendarEntry) {
  if (entry.hasFile) return "ok" as const;
  if (!entry.monitored) return "neutral" as const;
  return new Date(entry.date) < new Date() ? ("danger" as const) : ("accent" as const);
}

function EntryLink({ entry, types }: { entry: CalendarEntry; types: MediaTypeDescriptor[] }) {
  const type = types.find((candidate) => candidate.id === entry.mediaType);
  const text = `${entry.titleName}${entry.item ? ` · ${entry.item.name}` : ""}`;
  const body = (
    <span className="flex items-center gap-1.5">
      <Badge tone={tone(entry)}>{entry.dateLabel}</Badge>
      <span className="truncate">{text}</span>
    </span>
  );
  return type ? (
    <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(entry.titleId) }} className="block min-w-0 rounded px-1 py-0.5 text-xs hover:bg-line/40" title={text}>
      {body}
    </Link>
  ) : (
    <span className="block min-w-0 px-1 py-0.5 text-xs">{body}</span>
  );
}

/** What comes out when, for every media type with release dates. */
export function CalendarPage() {
  const view = useSearch({ from: "/calendar" });
  const navigate = useNavigate({ from: "/calendar" });
  const toast = useToast();
  const month = view.month || iso(new Date()).slice(0, 7);
  const ui = useUiSettings();
  const { first, days } = weeksOf(month, ui.firstDayOfWeek);
  const [unmonitored, setUnmonitored] = useState(false);
  const [weekOnly, setWeekOnly] = useState(false);
  // The week shown on its own: the one with today in it in this month, else the month's first.
  const todayKey = iso(new Date());
  const weekIndex = Math.max(0, Math.floor(days.findIndex((day) => iso(day) === todayKey) / 7));
  const shown = weekOnly ? days.slice(weekIndex * 7, weekIndex * 7 + 7) : days;
  const weekdays = days.slice(0, 7).map((day) => new Intl.DateTimeFormat(locale(), { weekday: "short" }).format(day));
  const types = useQuery(mediaTypesQuery());
  const entries = useQuery(calendarQuery({ start: iso(days[0] ?? first), end: iso(days[41] ?? first), unmonitored }));
  const heading = new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric" }).format(first);
  usePageTitle(heading, t("Calendar"));
  const today = todayKey;

  return (
    <>
      <PageHeader
        title={t("Calendar")}
        icon="history"
        description={heading}
        actions={
          <Button
            icon="restore"
            onClick={() => {
              void navigator.clipboard.writeText(calendarFeedUrl(unmonitored)).then(
                () => toast.show("ok", t("The address of the iCal feed was copied")),
                () => toast.show("danger", t("The feed is at {calendarFeedUrl}", { calendarFeedUrl: calendarFeedUrl(unmonitored) })),
              );
            }}
          >
            {t("Copy iCal feed")}
          </Button>
        }
      />
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <IconButton icon="chevronLeft" label={t("Month before")} onClick={() => void navigate({ search: { month: shiftMonth(month, -1) } })} />
        <Button variant="quiet" onClick={() => void navigate({ search: { month: "" } })}>
          {t("Today")}
        </Button>
        <IconButton icon="chevronRight" label={t("Month after")} onClick={() => void navigate({ search: { month: shiftMonth(month, 1) } })} />
        <div className="ms-auto flex flex-wrap gap-4">
          <div className="hidden sm:w-40 md:block">
            <Switch label={t("Week view")} checked={weekOnly} onChange={setWeekOnly} />
          </div>
          <div className="sm:w-64">
            <Switch label={t("Show unmonitored")} checked={unmonitored} onChange={setUnmonitored} />
          </div>
        </div>
      </div>
      <QueryView query={entries} loading={t("Loading the calendar")} failure={t("The calendar could not be loaded.")}>
        {(list) => {
          const byDay = new Map<string, CalendarEntry[]>();
          for (const entry of list) {
            const key = entry.date.slice(0, 10);
            byDay.set(key, [...(byDay.get(key) ?? []), entry]);
          }
          const all = types.data ?? [];
          return (
            <>
              {/* A month as a grid where there is room for one. */}
              <div className="hidden overflow-hidden rounded-xl border border-line md:block">
                <div className="grid grid-cols-7 border-b border-line bg-surface text-sm text-ink-muted">
                  {(weekOnly ? shown.map((day) => formatPattern(day, ui.calendarWeekColumnHeader)) : weekdays).map((day) => (
                    <div key={day} className="px-2 py-1.5">
                      {day}
                    </div>
                  ))}
                </div>
                <div className="grid grid-cols-7">
                  {shown.map((day) => {
                    const key = iso(day);
                    const outside = day.getMonth() !== first.getMonth();
                    return (
                      <div key={key} className={`min-h-28 border-e border-b border-line p-1 ${outside ? "bg-canvas text-ink-muted" : "bg-surface"}`}>
                        <div className={`mb-1 px-1 text-xs ${key === today ? "font-semibold text-accent" : ""}`}>{day.getDate()}</div>
                        <div className="flex flex-col gap-0.5">
                          {(byDay.get(key) ?? []).map((entry) => (
                            <EntryLink key={`${entry.titleId}-${entry.item?.id ?? 0}-${entry.dateKey}`} entry={entry} types={all} />
                          ))}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
              {/* The same as a list on a phone. */}
              <ol className="flex flex-col gap-4 md:hidden">
                {[...byDay.entries()]
                  .sort(([a], [b]) => a.localeCompare(b))
                  .map(([key, dayEntries]) => (
                    <li key={key}>
                      <h2 className="mb-2 text-sm font-semibold text-ink-muted">{formatPattern(new Date(`${key}T00:00:00`), ui.longDateFormat)}</h2>
                      <ul className="flex flex-col gap-2">
                        {dayEntries.map((entry) => {
                          const type = all.find((candidate) => candidate.id === entry.mediaType);
                          return (
                            <li key={`${entry.titleId}-${entry.item?.id ?? 0}-${entry.dateKey}`} className="flex items-center gap-3 rounded-xl border border-line bg-surface p-2">
                              <Artwork src={entry.poster ? pictureSrc(entry.poster, 180) : undefined} alt="" icon={type?.icon ?? "library"} className="aspect-[2/3] w-12 shrink-0" />
                              <div className="min-w-0">
                                <EntryLink entry={entry} types={all} />
                              </div>
                            </li>
                          );
                        })}
                      </ul>
                    </li>
                  ))}
                {byDay.size === 0 ? <li className="text-sm text-ink-muted">{t("Nothing comes out this month.")}</li> : null}
              </ol>
            </>
          );
        }}
      </QueryView>
    </>
  );
}
