// Every page of the application, for the tests that go through all of them. Nothing here
// knows about the browser: a unit test (src/app/pages.test.ts) holds this list to the route
// table, so that a page added to the application fails that test until it is listed here,
// and is then swept, used by keyboard and loaded against a failing server like the others.

export interface PageEntry {
  /** The route of the page in the route table; null for an address that no route answers to. */
  route: string | null;
  /**
   * An address the page is opened at. `$movie` stands for the number of a movie that the
   * test puts into the library first.
   */
  address: string;
  /** The heading the page has once it has loaded; `$movie` stands for the name of that movie. */
  heading: string;
}

export const PAGES = [
  { route: "/", address: "/", heading: "Home" },
  { route: "/$area", address: "/movies", heading: "Movies" },
  { route: "/$area", address: "/tv", heading: "TV" },
  { route: "/$area", address: "/music", heading: "Music" },
  { route: "/$area/$titleId", address: "/movies/$movie", heading: "$movie" },
  { route: "/system/status", address: "/system/status", heading: "System" },
  { route: "/system/health", address: "/system/health", heading: "System" },
  { route: "/system/tasks", address: "/system/tasks", heading: "System" },
  { route: "/system/queue", address: "/system/queue", heading: "System" },
  { route: "/system/logs", address: "/system/logs", heading: "System" },
  { route: "/system/backups", address: "/system/backups", heading: "System" },
  { route: "/settings/general", address: "/settings/general", heading: "Settings" },
  { route: "/settings/root-folders", address: "/settings/root-folders", heading: "Settings" },
  { route: "/settings/tags", address: "/settings/tags", heading: "Settings" },
  // An area no media type has: the page of an area, with nothing to show.
  { route: "/$area", address: "/no-such-area", heading: "Not found" },
  { route: null, address: "/nothing/at/this/address", heading: "Not found" },
] as const satisfies readonly PageEntry[];

/** The routes that are pages, each once. */
export type PageRoute = Exclude<(typeof PAGES)[number]["route"], null>;

/** The address of an entry, with the movie the test added in the place kept for it. */
export function addressOf(entry: PageEntry, movie: { id: number }): string {
  return entry.address.replace("$movie", String(movie.id));
}

/** The heading of an entry, with the name of the movie the test added in the place kept for it. */
export function headingOf(entry: PageEntry, movie: { name: string }): string {
  return entry.heading.replace("$movie", movie.name);
}
