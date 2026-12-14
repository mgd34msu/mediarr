import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HELLO_WITHIN_MS, SILENCE_MS } from "./realtime";
import { useRealtimeSync } from "./useRealtimeSync";

/** Stands where the browser's WebSocket is: it records what was opened and says what the test tells it to. */
class FakeWebSocket {
  static opened: FakeWebSocket[] = [];
  onopen: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: unknown) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;
  closed = false;
  constructor(readonly url: string) {
    FakeWebSocket.opened.push(this);
  }
  close() {
    this.closed = true;
  }
  say(frame: unknown) {
    act(() => this.onmessage?.({ data: JSON.stringify(frame) }));
  }
  drop() {
    act(() => this.onclose?.({}));
  }
}

const hello = { type: "hello", version: "1.2.3", safeMode: false };
const change = (seq: number, resource: string) => ({ type: "event", seq, at: "2026-01-01T00:00:00Z", resource, action: "updated", id: 7, body: { id: 7 } });

function latest(): FakeWebSocket {
  const socket = FakeWebSocket.opened.at(-1);
  if (!socket) throw new Error("no connection was made");
  return socket;
}

function mount() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const invalidated = vi.spyOn(queryClient, "invalidateQueries");
  const wrapper = ({ children }: { children: ReactNode }) => <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>;
  const hook = renderHook(() => useRealtimeSync(), { wrapper });
  /** The keys refreshed since the last time this was asked; `null` stands for everything. */
  const refreshed = async () => {
    // Refreshing everything first gives up the reads that are on their way, which takes a moment.
    for (let turn = 0; turn < 20; turn += 1) await Promise.resolve();
    const keys = invalidated.mock.calls.map(([filters]) => filters?.queryKey ?? null);
    invalidated.mockClear();
    return keys;
  };
  return { queryClient, hook, refreshed, wrapper };
}

beforeEach(() => {
  FakeWebSocket.opened = [];
  vi.stubGlobal("WebSocket", FakeWebSocket);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  document.head.innerHTML = "";
});

describe("keeping the page in step with the server", () => {
  it("connects to the channel beside the API, under the URL base", () => {
    document.head.innerHTML = '<meta name="mediarr-url-base" content="/mediarr">';
    mount();
    expect(FakeWebSocket.opened).toHaveLength(1);
    expect(latest().url).toBe(`ws://${window.location.host}/mediarr/api/v1/events`);
  });

  it("says whether it is connected", () => {
    const { hook } = mount();
    expect(hook.result.current).toBe("connecting");
    latest().say(hello);
    expect(hook.result.current).toBe("online");
    latest().drop();
    expect(hook.result.current).toBe("offline");
  });

  it("refreshes the reads of a resource that changed, and of what depends on it", async () => {
    const { refreshed } = mount();
    latest().say(hello);
    // Everything, the first time as well: the page read before it listened, and the server
    // that said hello may be another version or in another mode than the page knew.
    expect(await refreshed()).toEqual([null]);

    latest().say(change(1, "health"));
    expect(await refreshed()).toEqual([["health"]]);
    latest().say(change(2, "tag"));
    expect(await refreshed()).toEqual([["tag"], ["title"]]);
    latest().say(change(3, "title"));
    expect(await refreshed()).toEqual([["title"], ["tag"], ["rootFolder"]]);
    latest().say(change(4, "command"));
    expect(await refreshed()).toEqual([["command"], ["task"], ["backup"]]);
    latest().say(change(5, "settings/history"));
    expect(await refreshed()).toEqual([["settings/history"]]);
  });

  it("fetches a shown list again when its resource changes, and leaves the others alone", async () => {
    const { queryClient, wrapper } = mount();
    const tags = vi.fn(async () => ["anime"]);
    const tasks = vi.fn(async () => ["Backup"]);
    renderHook(
      () => {
        useQuery({ queryKey: ["tag", "detail"], queryFn: tags });
        useQuery({ queryKey: ["task"], queryFn: tasks });
      },
      { wrapper },
    );
    latest().say(hello);
    await waitFor(() => expect(queryClient.getQueryData(["tag", "detail"])).toEqual(["anime"]));
    await waitFor(() => expect(queryClient.getQueryData(["task"])).toEqual(["Backup"]));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    const before = [tags.mock.calls.length, tasks.mock.calls.length];

    latest().say(change(1, "tag"));
    await waitFor(() => expect(tags).toHaveBeenCalledTimes((before[0] ?? 0) + 1));
    await waitFor(() => expect(queryClient.isFetching()).toBe(0));
    expect(tasks).toHaveBeenCalledTimes(before[1] ?? 0);
  });

  it("shows a change made between the page's first read and the moment it began to listen", async () => {
    const { queryClient, wrapper } = mount();
    // What the server holds; it changes without a word, because nobody is listening yet.
    let held = ["anime"];
    const read = vi.fn(async () => held);
    const shown = renderHook(() => useQuery({ queryKey: ["tag", "detail"], queryFn: read }).data, { wrapper });
    await waitFor(() => expect(shown.result.current).toEqual(["anime"]));
    held = ["anime", "kids"];
    expect(read).toHaveBeenCalledTimes(1);

    // The channel opens: only from here on are changes announced.
    latest().say(hello);
    await waitFor(() => expect(shown.result.current).toEqual(["anime", "kids"]));
    expect(read).toHaveBeenCalledTimes(2);
    expect(queryClient.getQueryData(["tag", "detail"])).toEqual(["anime", "kids"]);
  });

  it("notices a connection that went silent, makes another, and shows what changed meanwhile", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const { hook, wrapper } = mount();
    let held = ["anime"];
    const read = vi.fn(async () => held);
    const shown = renderHook(() => useQuery({ queryKey: ["tag", "detail"], queryFn: read }).data, { wrapper });
    const first = latest();
    first.say(hello);
    await waitFor(() => expect(shown.result.current).toEqual(["anime"]));
    await waitFor(() => expect(read).toHaveBeenCalledTimes(2));

    // The last thing the server is heard to say. Then the connection dies without closing:
    // nothing arrives any more, not even the change.
    first.say({ type: "ping" });
    held = ["anime", "kids"];
    act(() => void vi.advanceTimersByTime(SILENCE_MS - 1));
    expect(FakeWebSocket.opened).toHaveLength(1);
    expect(shown.result.current).toEqual(["anime"]);
    act(() => void vi.advanceTimersByTime(1));
    expect(FakeWebSocket.opened).toHaveLength(2);
    expect(first.closed).toBe(true);
    expect(hook.result.current).toBe("online");

    latest().say(hello);
    await waitFor(() => expect(shown.result.current).toEqual(["anime", "kids"]));
    expect(read).toHaveBeenCalledTimes(3);
    expect(hook.result.current).toBe("online");
  });

  it("says the connection is lost when a server that went silent does not greet the new connection in time", () => {
    vi.useFakeTimers();
    const { hook } = mount();
    latest().say(hello);
    act(() => void vi.advanceTimersByTime(SILENCE_MS));
    expect(FakeWebSocket.opened).toHaveLength(2);
    expect(hook.result.current).toBe("online");
    act(() => void vi.advanceTimersByTime(HELLO_WITHIN_MS));
    expect(hook.result.current).toBe("offline");
  });

  it("refreshes everything when changes may have been missed", async () => {
    const { refreshed } = mount();
    latest().say(hello);
    latest().say(change(1, "tag"));
    await refreshed();

    latest().say({ type: "resync", skipped: 12 });
    expect(await refreshed()).toEqual([null]);
    // A number that was skipped: something happened that the page did not hear of.
    latest().say(change(30, "tag"));
    latest().say(change(32, "tag"));
    // Everything is refreshed a moment after the gap is seen: the reads on their way are given up first.
    expect(await refreshed()).toEqual([["tag"], ["title"], ["tag"], ["title"], null]);
  });

  it("connects again after the connection drops, waiting longer each time, and then refreshes everything", async () => {
    vi.useFakeTimers();
    // The wait is spread at random between half of its length and all of it; this is the short end.
    vi.spyOn(Math, "random").mockReturnValue(0);
    const { hook, refreshed } = mount();
    latest().say(hello);
    await refreshed();

    latest().drop();
    expect(hook.result.current).toBe("offline");
    act(() => void vi.advanceTimersByTime(249));
    expect(FakeWebSocket.opened).toHaveLength(1);
    act(() => void vi.advanceTimersByTime(1));
    expect(FakeWebSocket.opened).toHaveLength(2);
    expect(hook.result.current).toBe("offline");

    // The server is still away: twice as long, then twice as long again.
    for (const [wait, connections] of [
      [500, 3],
      [1000, 4],
      [2000, 5],
    ] as const) {
      latest().drop();
      act(() => void vi.advanceTimersByTime(wait - 1));
      expect(FakeWebSocket.opened).toHaveLength(connections - 1);
      act(() => void vi.advanceTimersByTime(1));
      expect(FakeWebSocket.opened).toHaveLength(connections);
    }
    expect(await refreshed()).toEqual([]);

    latest().say(hello);
    expect(hook.result.current).toBe("online");
    expect(await refreshed()).toEqual([null]);

    // Once it has been back, the waiting starts short again.
    latest().drop();
    act(() => void vi.advanceTimersByTime(250));
    expect(FakeWebSocket.opened).toHaveLength(6);
  });

  it("never waits longer than half a minute between attempts", () => {
    vi.useFakeTimers();
    // The long end of the spread.
    vi.spyOn(Math, "random").mockReturnValue(0.999_999);
    mount();
    latest().say(hello);
    for (let attempt = 1; attempt <= 12; attempt += 1) {
      latest().drop();
      // Time passes until the next attempt is made; that is never more than thirty seconds.
      let waited = 0;
      while (FakeWebSocket.opened.length === attempt && waited < 30_000) {
        act(() => void vi.advanceTimersByTime(250));
        waited += 250;
      }
      expect(FakeWebSocket.opened, `attempt ${attempt} after ${waited} ms`).toHaveLength(attempt + 1);
    }
  });

  it("lets go of the connection when the page is left, and does not come back", async () => {
    vi.useFakeTimers();
    const { hook, refreshed } = mount();
    latest().say(hello);
    await refreshed();
    const socket = latest();
    hook.unmount();
    expect(socket.closed).toBe(true);
    socket.onmessage?.({ data: JSON.stringify(change(1, "tag")) });
    socket.onclose?.({});
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.opened).toHaveLength(1);
    expect(await refreshed()).toEqual([]);
  });
});
