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
   * a different one than before. Whatever is shown should be fetched again.
   */
  onStale: () => void;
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
}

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
 * Keeps a connection to the realtime channel for as long as it is not stopped, reconnecting
 * when it drops. Returns the function that stops it.
 */
export function startRealtime(url: string, handlers: RealtimeHandlers, options: RealtimeOptions = {}): () => void {
  const connect = options.connect ?? ((target: string) => new WebSocket(target) as SocketLike);
  const retryDelay = options.retryDelay ?? defaultRetryDelay;
  let stopped = false;
  let socket: SocketLike | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let attempt = 0;
  let everConnected = false;
  let lastSeq: number | null = null;

  const open = () => {
    if (stopped) return;
    handlers.onState(everConnected ? "offline" : "connecting");
    const current = connect(url);
    socket = current;

    current.onmessage = (event) => {
      if (current !== socket || typeof event.data !== "string") return;
      let frame: unknown;
      try {
        frame = JSON.parse(event.data);
      } catch {
        // Not something this page understands; what it shows may be behind.
        handlers.onStale();
        return;
      }
      if (!isRecord(frame)) return;
      if (frame.type === "hello") {
        attempt = 0;
        handlers.onState("online");
        // Changes made while the page was not listening were never announced to it.
        if (everConnected) handlers.onStale();
        everConnected = true;
        lastSeq = null;
        if (typeof frame.version === "string" && typeof frame.safeMode === "boolean") {
          handlers.onHello?.({ version: frame.version, safeMode: frame.safeMode });
        }
      } else if (frame.type === "event") {
        const change = asChange(frame);
        if (!change) {
          handlers.onStale();
          return;
        }
        // Numbers only ever go up; a gap means something was missed on the way.
        if (lastSeq !== null && change.seq > lastSeq + 1) handlers.onStale();
        lastSeq = change.seq;
        handlers.onChange(change);
      } else if (frame.type === "resync") {
        lastSeq = null;
        handlers.onStale();
      }
    };

    current.onclose = () => {
      if (current !== socket || stopped) return;
      socket = null;
      handlers.onState("offline");
      attempt += 1;
      timer = setTimeout(open, retryDelay(attempt));
    };
    // A failed connection also closes; reconnecting is handled there.
    current.onerror = () => undefined;
    current.onopen = () => undefined;
  };

  open();

  return () => {
    stopped = true;
    if (timer !== undefined) clearTimeout(timer);
    const current = socket;
    socket = null;
    current?.close();
  };
}
