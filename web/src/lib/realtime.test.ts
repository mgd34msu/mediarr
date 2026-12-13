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
      helloWithin: 15_000,
      silence: 75_000,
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
    const afterHello = h.stale();

    h.latest().say(change(1));
    h.latest().say(change(2, "command"));
    expect(h.changes.map((c) => [c.seq, c.resource, c.action, c.id])).toEqual([
      [1, "tag", "updated", 7],
      [2, "command", "updated", 7],
    ]);
    // A change that is announced is not a reason to doubt everything else.
    expect(h.stale()).toBe(afterHello);
    h.stop();
  });

  it("says everything may be stale at the first hello already: the page read before it listened", () => {
    const h = harness();
    expect(h.stale()).toBe(0);
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    expect(h.stale()).toBe(1);
    // And said to be online before that, so that what is fetched again is fetched from a server known to be there.
    expect(h.states).toEqual(["connecting", "online"]);
    h.stop();
  });

  it("says everything may be stale when told to resync, when a number is skipped, and when a message makes no sense", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    h.latest().say(change(5));
    expect(h.stale()).toBe(1);

    h.latest().say({ type: "resync", skipped: 40 });
    expect(h.stale()).toBe(2);
    // After a resync the next number is a new beginning, not a gap.
    h.latest().say(change(46));
    expect(h.stale()).toBe(2);

    h.latest().say(change(48));
    expect(h.stale()).toBe(3);
    expect(h.changes.map((c) => c.seq)).toEqual([5, 46, 48]);

    h.latest().say("not json");
    h.latest().say({ type: "event", seq: "49" });
    expect(h.stale()).toBe(5);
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

    // Nothing is fetched again while the server is away: only its hello says that it is back.
    expect(h.stale()).toBe(1);
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    expect(h.states.at(-1)).toBe("online");
    expect(h.stale()).toBe(2);

    // Back online, the waiting starts short again.
    h.latest().drop();
    vi.advanceTimersByTime(1000);
    expect(h.sockets).toHaveLength(4);
    h.stop();
  });

  it("makes a new connection when the server has said nothing for longer than a live server would, and fetches again once that one says hello", () => {
    const h = harness();
    const first = h.latest();
    first.say({ type: "hello", version: "1", safeMode: false });
    expect(h.stale()).toBe(1);

    // Just short of the limit nothing happens; at the limit the silent connection is let go and another is made.
    vi.advanceTimersByTime(74_999);
    expect(h.sockets).toHaveLength(1);
    expect(first.closed).toBe(false);
    vi.advanceTimersByTime(1);
    expect(h.sockets).toHaveLength(2);
    expect(first.closed).toBe(true);
    // A server with nothing to say is not a lost server: the page does not say "offline" for this.
    expect(h.states).toEqual(["connecting", "online"]);
    expect(h.stale()).toBe(1);

    // What the connection that was let go says afterwards is not listened to.
    first.say(change(1));
    first.drop();
    expect(h.changes).toEqual([]);
    expect(h.sockets).toHaveLength(2);

    h.latest().say({ type: "hello", version: "1", safeMode: false });
    expect(h.stale()).toBe(2);
    expect(h.states.at(-1)).toBe("online");
    expect(h.states).not.toContain("offline");
    h.stop();
  });

  it("takes anything the server says as a sign that it is there, also a message it does not know", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    // A message every 25 seconds, of a kind this page has no other use for.
    for (let said = 0; said < 8; said += 1) {
      vi.advanceTimersByTime(25_000);
      h.latest().say({ type: "ping" });
    }
    vi.advanceTimersByTime(74_999);
    expect(h.sockets).toHaveLength(1);
    // Such a message is not a change and not a reason to fetch anything again.
    expect(h.stale()).toBe(1);
    expect(h.changes).toEqual([]);
    // A change counts as well.
    h.latest().say(change(1));
    vi.advanceTimersByTime(74_999);
    expect(h.sockets).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(h.sockets).toHaveLength(2);
    h.stop();
  });

  it("says offline when the connection made after a silence is not greeted either, and keeps trying", () => {
    const h = harness();
    h.latest().say({ type: "hello", version: "1", safeMode: false });
    vi.advanceTimersByTime(75_000);
    expect(h.sockets).toHaveLength(2);
    expect(h.states.at(-1)).toBe("online");

    // The new connection opens onto nothing: no hello comes.
    vi.advanceTimersByTime(14_999);
    expect(h.states.at(-1)).toBe("online");
    vi.advanceTimersByTime(1);
    expect(h.states.at(-1)).toBe("offline");
    expect(h.latest().closed).toBe(true);
    expect(h.sockets).toHaveLength(2);
    // Then the usual waiting, longer each time.
    vi.advanceTimersByTime(1000);
    expect(h.sockets).toHaveLength(3);
    h.stop();
  });

  it("gives up on a first connection that never says hello, and tries again", () => {
    const h = harness();
    // Anything else it says before the hello does not make it a connection.
    h.latest().say({ type: "ping" });
    vi.advanceTimersByTime(14_999);
    expect(h.sockets).toHaveLength(1);
    expect(h.states).toEqual(["connecting"]);
    vi.advanceTimersByTime(1);
    expect(h.sockets[0]?.closed).toBe(true);
    expect(h.states).toEqual(["connecting", "offline"]);
    vi.advanceTimersByTime(1000);
    expect(h.sockets).toHaveLength(2);
    // Never having been connected, it is still connecting for the first time.
    expect(h.states).toEqual(["connecting", "offline", "connecting"]);
    expect(h.stale()).toBe(0);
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
    // Longer than any wait there is: neither the silence nor a retry brings it back.
    vi.advanceTimersByTime(600_000);
    expect(h.sockets).toHaveLength(1);
    expect(h.changes).toEqual([]);
  });
});
