import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type Change, type ConnectionState, realtimeUrl, startRealtime } from "./realtime";

class FakeSocket {
  onopen: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: unknown) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  closed = false;
  constructor(readonly url: string) {}
  close() {
    this.closed = true;
  }
  say(frame: unknown) {
    this.onmessage?.({ data: typeof frame === "string" ? frame : JSON.stringify(frame) });
  }
  drop() {
    this.onclose?.({});
  }
}

function change(seq: number, resource = "tag"): Record<string, unknown> {
  return { type: "event", seq, at: "2026-01-01T00:00:00Z", resource, action: "updated", id: 7, body: { id: 7 } };
}

function harness() {
  const sockets: FakeSocket[] = [];
  const changes: Change[] = [];
  const states: ConnectionState[] = [];
  const hellos: { version: string; safeMode: boolean }[] = [];
  let stale = 0;
  const stop = startRealtime(
    "ws://localhost/api/v1/events",
    {
      onChange: (c) => changes.push(c),
      onStale: () => {
        stale += 1;
      },
      onState: (s) => states.push(s),
      onHello: (h) => hellos.push(h),
    },
    {
      connect: (url) => {
        const socket = new FakeSocket(url);
        sockets.push(socket);
        return socket;
      },
      retryDelay: (attempt) => attempt * 1000,
    },
  );
  const latest = () => {
    const socket = sockets.at(-1);
    if (!socket) throw new Error("no connection was made");
    return socket;
  };
  return { sockets, changes, states, hellos, stop, latest, stale: () => stale };
}

describe("the realtime channel", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("lives beside the API, under the URL base, secure when the page is", () => {
    expect(realtimeUrl({ protocol: "http:", host: "nas:7979" }, "")).toBe("ws://nas:7979/api/v1/events");
    expect(realtimeUrl({ protocol: "https:", host: "media.example" }, "/mediarr")).toBe("wss://media.example/mediarr/api/v1/events");
  });

  it("passes on each change once the server has said hello", () => {
    const h = harness();
    expect(h.states).toEqual(["connecting"]);
    h.latest().say({ type: "hello", version: "1.2.3", safeMode: true });
    expect(h.states).toEqual(["connecting", "online"]);
    expect(h.hellos).toEqual([{ version: "1.2.3", safeMode: true }]);

    h.latest().say(change(1));
    h.latest().say(change(2, "command"));
    expect(h.changes.map((c) => [c.seq, c.resource, c.action, c.id])).toEqual([
      [1, "tag", "updated", 7],
      [2, "command", "updated", 7],
    ]);
    expect(h.stale()).toBe(0);
    h.stop();
  });

  it("says everything may be stale when told to resync, when a number is skipped, and when a message makes no sense", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    h.latest().say(change(5));
    expect(h.stale()).toBe(0);

    h.latest().say({ type: "resync", skipped: 40 });
    expect(h.stale()).toBe(1);
    // After a resync the next number is a new beginning, not a gap.
    h.latest().say(change(46));
    expect(h.stale()).toBe(1);

    h.latest().say(change(48));
    expect(h.stale()).toBe(2);
    expect(h.changes.map((c) => c.seq)).toEqual([5, 46, 48]);

    h.latest().say("not json");
    h.latest().say({ type: "event", seq: "49" });
    expect(h.stale()).toBe(4);
    h.stop();
  });

  it("reconnects when the connection drops, waiting longer each time, and refetches once it is back", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    h.latest().drop();
    expect(h.states.at(-1)).toBe("offline");
    expect(h.sockets).toHaveLength(1);

    vi.advanceTimersByTime(999);
    expect(h.sockets).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(h.sockets).toHaveLength(2);

    // The server is still away: the next wait is longer.
    h.latest().drop();
    vi.advanceTimersByTime(1999);
    expect(h.sockets).toHaveLength(2);
    vi.advanceTimersByTime(1);
    expect(h.sockets).toHaveLength(3);

    expect(h.stale()).toBe(0);
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    expect(h.states.at(-1)).toBe("online");
    expect(h.stale()).toBe(1);

    // Back online, the waiting starts short again.
    h.latest().drop();
    vi.advanceTimersByTime(1000);
    expect(h.sockets).toHaveLength(4);
    h.stop();
  });

  it("stops for good when stopped: no reconnect, nothing passed on", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    const socket = h.latest();
    h.stop();
    expect(socket.closed).toBe(true);
    socket.say(change(1));
    socket.drop();
    vi.advanceTimersByTime(60_000);
    expect(h.sockets).toHaveLength(1);
    expect(h.changes).toEqual([]);
  });
});
