// The realtime channel: the server tells every open page what changed, as it changes.

export type ChangeAction = "created" | "updated" | "deleted" | "sync";

/** One change, as the server announces it. */
export interface Change {
  seq: number;
  at: string;
  /** What kind of thing changed, for example `tag` or `command`. */
  resource: string;
  action: ChangeAction;
  id: number | null;
  /** The resource after the change, as the API returns it; null when deleted. */
  body: unknown;
}

export type ConnectionState = "connecting" | "online" | "offline";

export interface RealtimeHandlers {
  /** One thing changed. */
  onChange: (change: Change) => void;
  /**
   * Anything may have changed: the connection was away, events were skipped, or the server is
   * a different one than before. Whatever is shown should be fetched again. `connected` says
   * that this is a new connection: what was asked for before it may never be answered.
   */
  onStale: (connected: boolean) => void;
  onState: (state: ConnectionState) => void;
  /** The server's version and mode, told at every connect. */
  onHello?: (hello: { version: string; safeMode: boolean }) => void;
}

interface SocketLike {
  onopen: ((event: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: ((event: unknown) => void) | null;
  onerror: ((event: unknown) => void) | null;
  close: () => void;
}

export interface RealtimeOptions {
  /** Makes the connection; replaced in tests. */
  connect?: (url: string) => SocketLike;
  /** Waits between attempts, in milliseconds, by attempt number starting at 1. */
  retryDelay?: (attempt: number) => number;
  /** How long a new connection has to say hello, in milliseconds, before it counts as lost. */
  helloWithin?: number;
  /** How long the server may say nothing at all, in milliseconds, before the connection is made anew. */
  silence?: number;
}

/**
 * A connection can die without either end being told: a sleeping laptop, a proxy that drops
 * what is idle. Nothing arrives then, and nothing says so. A server that is there says
 * something at least every 25 seconds; three of those missed and the page stops believing
 * the connection and makes a new one.
 */
export const SILENCE_MS = 75_000;

/** A server that accepted the connection greets at once; this allows for a slow network. */
export const HELLO_WITHIN_MS = 15_000;

/** Where the channel lives for a page at `location`, under the given URL base. */
export function realtimeUrl(location: { protocol: string; host: string }, base: string): string {
  const scheme = location.protocol === "https:" ? "wss:" : "ws:";
  return `${scheme}//${location.host}${base}/api/v1/events`;
}

// Quick at first, for a server that is restarting; then patient, with some spread so that a
// room full of pages does not knock all at once.
function defaultRetryDelay(attempt: number): number {
  const base = Math.min(30_000, 500 * 2 ** Math.min(attempt - 1, 6));
  return base / 2 + Math.random() * (base / 2);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function asChange(frame: Record<string, unknown>): Change | null {
  const { seq, at, resource, action, id } = frame;
  if (typeof seq !== "number" || typeof at !== "string" || typeof resource !== "string") return null;
  if (action !== "created" && action !== "updated" && action !== "deleted" && action !== "sync") return null;
  if (id !== null && typeof id !== "number") return null;
  return { seq, at, resource, action, id, body: frame.body ?? null };
}

/**
 * Keeps a connection to the realtime channel for as long as it is not stopped: reconnecting
 * when it drops, and also when it has gone silent for longer than a live server would be.
 * Returns the function that stops it.
 */
export function startRealtime(url: string, handlers: RealtimeHandlers, options: RealtimeOptions = {}): () => void {
  const connect = options.connect ?? ((target: string) => new WebSocket(target) as SocketLike);
  const retryDelay = options.retryDelay ?? defaultRetryDelay;
  const helloWithin = options.helloWithin ?? HELLO_WITHIN_MS;
  const silence = options.silence ?? SILENCE_MS;
  let stopped = false;
  let socket: SocketLike | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let watchdog: ReturnType<typeof setTimeout> | undefined;
  let attempt = 0;
  let everConnected = false;

  const watch = (wait: number, expired: () => void) => {
    if (watchdog !== undefined) clearTimeout(watchdog);
    watchdog = setTimeout(expired, wait);
  };

  // The connection is gone, or as good as gone: say so, and try again after a wait.
  const lost = (current: SocketLike) => {
    if (current !== socket || stopped) return;
    socket = null;
    if (watchdog !== undefined) clearTimeout(watchdog);
    current.close();
    handlers.onState("offline");
    attempt += 1;
    timer = setTimeout(open, retryDelay(attempt));
  };

  // Nothing was heard for too long. The server may be there and have nothing to say, so
  // this is not called a lost connection until a new one fails to be greeted.
  const silent = (current: SocketLike) => {
    if (current !== socket || stopped) return;
    socket = null;
    current.close();
    open(true);
  };

  function open(quietly = false) {
    if (stopped) return;
    if (!quietly) handlers.onState(everConnected ? "offline" : "connecting");
    const current = connect(url);
    socket = current;
    let greeted = false;
    watch(helloWithin, () => lost(current));

    current.onmessage = (event) => {
      if (current !== socket) return;
      // Whatever it says, a server that says something is there.
      if (greeted) watch(silence, () => silent(current));
      if (typeof event.data !== "string") return;
      let frame: unknown;
      try {
        frame = JSON.parse(event.data);
      } catch {
        // Not something this page understands; what it shows may be behind.
        handlers.onStale(false);
        return;
      }
      if (!isRecord(frame)) return;
      if (frame.type === "hello") {
        attempt = 0;
        greeted = true;
        everConnected = true;
        watch(silence, () => silent(current));
        handlers.onState("online");
        // Only what happens from now on is announced. Whatever the page read before this
        // moment may have changed since without a word: the first time as well, because the
        // page starts reading before it starts listening.
        handlers.onStale(true);
        if (typeof frame.version === "string" && typeof frame.safeMode === "boolean") {
          handlers.onHello?.({ version: frame.version, safeMode: frame.safeMode });
        }
      } else if (frame.type === "event") {
        const change = asChange(frame);
        if (!change) {
          handlers.onStale(false);
          return;
        }
        // The numbers have gaps: a user is told only of what they may see. What the server
        // had to skip for this connection it says itself.
        handlers.onChange(change);
      } else if (frame.type === "resync") {
        handlers.onStale(false);
      }
      // Any other kind of message, such as one sent only to show that the server is there,
      // has done its work by arriving.
    };

    current.onclose = () => lost(current);
    // A failed connection also closes; reconnecting is handled there.
    current.onerror = () => undefined;
    current.onopen = () => undefined;
  }

  open();

  return () => {
    stopped = true;
    if (timer !== undefined) clearTimeout(timer);
    if (watchdog !== undefined) clearTimeout(watchdog);
    const current = socket;
    socket = null;
    current?.close();
  };
}
