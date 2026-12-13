import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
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
  const refreshed = () => {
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

  it("refreshes the reads of a resource that changed, and of what depends on it", () => {
    const { refreshed } = mount();
    latest().say(hello);
    // A server that said hello may be another version or in another mode than the page knew.
    expect(refreshed()).toEqual([["system"]]);

    latest().say(change(1, "health"));
    expect(refreshed()).toEqual([["health"]]);
    latest().say(change(2, "tag"));
    expect(refreshed()).toEqual([["tag"], ["title"]]);
    latest().say(change(3, "title"));
    expect(refreshed()).toEqual([["title"], ["tag"], ["rootFolder"]]);
    latest().say(change(4, "command"));
    expect(refreshed()).toEqual([["command"], ["task"], ["backup"]]);
    latest().say(change(5, "settings/history"));
    expect(refreshed()).toEqual([["settings/history"]]);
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
    await waitFor(() => expect(queryClient.getQueryData(["tag", "detail"])).toEqual(["anime"]));
    await waitFor(() => expect(queryClient.getQueryData(["task"])).toEqual(["Backup"]));
    latest().say(hello);
    expect([tags.mock.calls.length, tasks.mock.calls.length]).toEqual([1, 1]);

    latest().say(change(1, "tag"));
    await waitFor(() => expect(tags).toHaveBeenCalledTimes(2));
    expect(tasks).toHaveBeenCalledTimes(1);
  });

  it("refreshes everything when changes may have been missed", () => {
    const { refreshed } = mount();
    latest().say(hello);
    latest().say(change(1, "tag"));
    refreshed();

    latest().say({ type: "resync", skipped: 12 });
    expect(refreshed()).toEqual([null]);
    // A number that was skipped: something happened that the page did not hear of.
    latest().say(change(30, "tag"));
    latest().say(change(32, "tag"));
    expect(refreshed()).toEqual([["tag"], ["title"], null, ["tag"], ["title"]]);
  });

  it("connects again after the connection drops, waiting longer each time, and then refreshes everything", () => {
    vi.useFakeTimers();
    // The wait is spread at random between half of its length and all of it; this is the short end.
    vi.spyOn(Math, "random").mockReturnValue(0);
    const { hook, refreshed } = mount();
    latest().say(hello);
    refreshed();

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
    expect(refreshed()).toEqual([]);

    latest().say(hello);
    expect(hook.result.current).toBe("online");
    expect(refreshed()).toEqual([null, ["system"]]);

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
      act(() => void vi.advanceTimersByTime(30_000));
      expect(FakeWebSocket.opened, `attempt ${attempt}`).toHaveLength(attempt + 1);
    }
  });

  it("lets go of the connection when the page is left, and does not come back", () => {
    vi.useFakeTimers();
    const { hook, refreshed } = mount();
    latest().say(hello);
    refreshed();
    const socket = latest();
    hook.unmount();
    expect(socket.closed).toBe(true);
    socket.onmessage?.({ data: JSON.stringify(change(1, "tag")) });
    socket.onclose?.({});
    vi.advanceTimersByTime(60_000);
    expect(FakeWebSocket.opened).toHaveLength(1);
    expect(refreshed()).toEqual([]);
  });
});
