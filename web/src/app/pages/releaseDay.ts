// On which day something comes out for the reader, and whether it already has.

/** When something comes out: the day in the reader's time zone, and the moment where the time is known. */
export interface Release {
  /** yyyy-MM-dd. */
  day: string;
  at: Date | null;
}

/** The day a moment falls on in the reader's time zone, as yyyy-MM-dd. */
export function localDay(date: Date): string {
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  return `${date.getFullYear()}-${month}-${day}`;
}

/**
 * When something comes out, from its day (an episode's is the day where its network is) and the
 * moment, where one is known. A day without a time is the same day for everyone; the server
 * writes its moment as midnight UTC, which is no time of airing.
 */
export function releaseOf(date: string, moment?: string): Release {
  const day = date.slice(0, 10);
  const at = moment === undefined ? null : new Date(moment);
  if (at === null || Number.isNaN(at.getTime()) || at.getTime() === Date.parse(`${day}T00:00:00Z`)) return { day, at: null };
  return { day: localDay(at), at };
}

/** Whether it is out. Without a time that is once the day is over, since it may be any hour of it. */
export function isOut(release: Release): boolean {
  return release.at ? release.at.getTime() <= Date.now() : release.day < localDay(new Date());
}
