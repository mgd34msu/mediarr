import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost } from "@/lib/api";
import type { CalendarEntry, MediaTypeDescriptor } from "@/lib/api-types";
import { calendarFeedUrl, calendarQuery, pictureSrc } from "@/lib/library";
import { mediaTypesQuery } from "@/lib/queries";
import { formatPattern, formatTime } from "@/lib/format";
import { useUiSettings } from "@/lib/uiSettings";
import type { UserApiKeyCreated } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button, IconButton } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { Switch, TextField } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { useToast } from "@/ui/toast";
import { Artwork } from "./MetadataSearch";
import { isOut, localDay, type Release, releaseOf } from "./releaseDay";
import { locale, t } from "@/lib/i18n";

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

function shiftDays(date: Date, by: number): Date {
  const shifted = new Date(date);
  shifted.setDate(date.getDate() + by);
  return shifted;
}

function shiftMonth(month: string, by: number): string {
  const { first } = weeksOf(month);
  first.setMonth(first.getMonth() + by);
  return localDay(first).slice(0, 7);
}

/** An entry with the day and time it comes out for the reader. */
interface Dated {
  entry: CalendarEntry;
  release: Release;
}

/** The moment an episode airs, which its item carries beside the day at the network. */
function airMoment(entry: CalendarEntry): string | undefined {
  const data = entry.item?.data;
  if (entry.dateKey !== "airDate" || data === null || typeof data !== "object") return undefined;
  const moment = (data as Record<string, unknown>).airDateUtc;
  return typeof moment === "string" ? moment : undefined;
}

/** The entries by the reader's own day, those of a day in the order they come out. */
function byLocalDay(list: CalendarEntry[]): Map<string, Dated[]> {
  const dated = list.map((entry): Dated => ({ entry, release: releaseOf(entry.date, airMoment(entry)) }));
  // Several episodes of a series on one day are set apart by their running time, counted from
  // midnight when the air time is not known. Where the first has no time, the others have none.
  const day = (entry: CalendarEntry) => `${entry.titleId}:${entry.date.slice(0, 10)}`;
  const untimed = new Set(dated.filter(({ release }) => release.at === null).map(({ entry }) => day(entry)));
  const days = new Map<string, Dated[]>();
  for (const { entry, release } of dated) {
    const known = untimed.has(day(entry)) ? releaseOf(entry.date) : release;
    days.set(known.day, [...(days.get(known.day) ?? []), { entry, release: known }]);
  }
  for (const entries of days.values()) entries.sort((a, b) => (a.release.at?.getTime() ?? 0) - (b.release.at?.getTime() ?? 0));
  return days;
}

function tone({ entry, release }: Dated) {
  if (entry.hasFile) return "ok" as const;
  if (!entry.monitored) return "neutral" as const;
  return isOut(release) ? ("danger" as const) : ("accent" as const);
}

function EntryLink({ dated, types }: { dated: Dated; types: MediaTypeDescriptor[] }) {
  const { entry, release } = dated;
  const type = types.find((candidate) => candidate.id === entry.mediaType);
  const time = release.at ? formatTime(release.at.toISOString()) : null;
  const text = `${entry.titleName}${entry.item ? ` · ${entry.item.name}` : ""}`;
  const body = (
    <span className="flex items-center gap-1.5">
      <Badge tone={tone(dated)}>{time ?? entry.dateLabel}</Badge>
      <span className="truncate">{text}</span>
    </span>
  );
  return type ? (
    <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(entry.titleId) }} className="block min-w-0 rounded px-1 py-0.5 text-xs hover:bg-line/40" title={[entry.dateLabel, time, text].filter(Boolean).join(" · ")}>
      {body}
    </Link>
  ) : (
    <span className="block min-w-0 px-1 py-0.5 text-xs">{body}</span>
  );
}

const keyOf = (entry: CalendarEntry) => `${entry.titleId}-${entry.item?.id ?? 0}-${entry.dateKey}`;

/**
 * The address of the calendar feed. A calendar application cannot sign in, so it needs an API
 * key in the address, which can be made here.
 */
function FeedDialog({ unmonitored, onClose }: { unmonitored: boolean; onClose: () => void }) {
  const toast = useToast();
  const field = useRef<HTMLDivElement>(null);
  const [key, setKey] = useState("");
  const make = useAction(() => apiPost<UserApiKeyCreated>("/me/apikey", { name: t("Calendar feed") }), {
    refresh: ["userApiKey"],
    failed: t("The key was not made."),
    onDone: (made) => setKey(made.secret),
  });
  const url = new URL(calendarFeedUrl(unmonitored));
  if (key) url.searchParams.set("apikey", key);
  const address = url.toString();
  const select = () => field.current?.querySelector("input")?.select();
  const copy = async () => {
    try {
      // Browsers offer the clipboard only over https and on the computer itself.
      await navigator.clipboard.writeText(address);
      toast.show("ok", t("The address of the iCal feed was copied"));
    } catch {
      select();
      toast.show("info", t("The browser did not let the address be copied. It is selected: copy it from the field."));
    }
  };
  return (
    <Dialog
      open
      title={t("iCal feed")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          <Button variant="primary" onClick={() => void copy()}>
            {t("Copy the address")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div ref={field}>
          <TextField label={t("Address of the feed")} value={address} readOnly onFocus={select} spellCheck={false} />
        </div>
        {key ? (
          <p className="text-sm text-ink-muted" role="status">
            {t("The address holds a new API key, which is shown only here. Whoever has the address can do everything you can; removing the key “{name}” on your account page ends that.", { name: t("Calendar feed") })}
          </p>
        ) : (
          <>
            <p className="text-sm text-ink-muted">
              {t("A calendar application cannot sign in: the address needs an API key, as “apikey=”. Make one here, or add a key you have.")}
            </p>
            <div>
              <Button icon="key" busy={make.isPending} onClick={() => make.mutate(undefined)}>
                {t("Make a key for it")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}

/** What comes out when, for every media type with release dates. */
export function CalendarPage() {
  const view = useSearch({ from: "/calendar" });
  const navigate = useNavigate({ from: "/calendar" });
  const [feed, setFeed] = useState(false);
  const month = view.month || localDay(new Date()).slice(0, 7);
  const ui = useUiSettings();
  const { first, days } = weeksOf(month, ui.firstDayOfWeek);
  const [unmonitored, setUnmonitored] = useState(false);
  const [weekOnly, setWeekOnly] = useState(false);
  // The first day of the week the arrows led to, which counts while its month is the one shown.
  const [picked, setPicked] = useState("");
  // The week shown on its own: the picked one, else the one with today in it in this month, else
  // the month's first.
  const todayKey = localDay(new Date());
  const anchor = picked.startsWith(month) ? picked : todayKey;
  const weekIndex = Math.max(0, Math.floor(days.findIndex((day) => localDay(day) === anchor) / 7));
  const shown = weekOnly ? days.slice(weekIndex * 7, weekIndex * 7 + 7) : days;
  const weekdays = days.slice(0, 7).map((day) => new Intl.DateTimeFormat(locale(), { weekday: "short" }).format(day));
  const types = useQuery(mediaTypesQuery());
  // The server goes by the day at the network, which can be the one before or after the reader's.
  const entries = useQuery(calendarQuery({ start: localDay(shiftDays(days[0] ?? first, -1)), end: localDay(shiftDays(days[41] ?? first, 1)), unmonitored }));
  const heading = new Intl.DateTimeFormat(locale(), { month: "long", year: "numeric" }).format(first);
  usePageTitle(heading, t("Calendar"));
  const today = todayKey;
  /** One page on or back: a week in week view, else a month. */
  const turn = (by: 1 | -1) => {
    if (!weekOnly) return void navigate({ search: { month: shiftMonth(month, by) } });
    const next = localDay(shiftDays(shown[0] ?? first, 7 * by));
    setPicked(next);
    void navigate({ search: { month: next.slice(0, 7) } });
  };

  return (
    <>
      <PageHeader
        title={t("Calendar")}
        icon="history"
        description={heading}
        actions={
          <Button icon="restore" onClick={() => setFeed(true)}>
            {t("iCal feed")}
          </Button>
        }
      />
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <IconButton icon="chevronLeft" label={weekOnly ? t("Week before") : t("Month before")} onClick={() => turn(-1)} />
        <Button
          variant="quiet"
          onClick={() => {
            setPicked("");
            void navigate({ search: { month: "" } });
          }}
        >
          {t("Today")}
        </Button>
        <IconButton icon="chevronRight" label={weekOnly ? t("Week after") : t("Month after")} onClick={() => turn(1)} />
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
          const byDay = byLocalDay(list);
          const listed = days.map(localDay).filter((key) => byDay.has(key));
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
                    const key = localDay(day);
                    const outside = day.getMonth() !== first.getMonth();
                    return (
                      <div key={key} className={`min-h-28 border-e border-b border-line p-1 ${outside ? "bg-canvas text-ink-muted" : "bg-surface"}`}>
                        <div className={`mb-1 px-1 text-xs ${key === today ? "font-semibold text-accent" : ""}`}>{day.getDate()}</div>
                        <div className="flex flex-col gap-0.5">
                          {(byDay.get(key) ?? []).map((dated) => (
                            <EntryLink key={keyOf(dated.entry)} dated={dated} types={all} />
                          ))}
                        </div>
                      </div>
                    );
                  })}
                </div>
              </div>
              {/* The same as a list on a phone. */}
              <ol className="flex flex-col gap-4 md:hidden">
                {listed.map((key) => (
                  <li key={key}>
                    <h2 className="mb-2 text-sm font-semibold text-ink-muted">{formatPattern(new Date(`${key}T00:00:00`), ui.longDateFormat)}</h2>
                    <ul className="flex flex-col gap-2">
                      {(byDay.get(key) ?? []).map((dated) => {
                        const { entry } = dated;
                        const type = all.find((candidate) => candidate.id === entry.mediaType);
                        return (
                          <li key={keyOf(entry)} className="flex items-center gap-3 rounded-xl border border-line bg-surface p-2">
                            <Artwork src={entry.poster ? pictureSrc(entry.poster, 180) : undefined} alt="" icon={type?.icon ?? "library"} className="aspect-[2/3] w-12 shrink-0" />
                            <div className="min-w-0">
                              <EntryLink dated={dated} types={all} />
                            </div>
                          </li>
                        );
                      })}
                    </ul>
                  </li>
                ))}
                {listed.length === 0 ? <li className="text-sm text-ink-muted">{t("Nothing comes out this month.")}</li> : null}
              </ol>
            </>
          );
        }}
      </QueryView>
      {feed ? <FeedDialog unmonitored={unmonitored} onClose={() => setFeed(false)} /> : null}
    </>
  );
}
