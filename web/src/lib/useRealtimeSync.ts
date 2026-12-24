import { type Query, type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { urlBase } from "./api";
import { keysFor } from "./queries";
import { type ConnectionState, realtimeUrl, startRealtime } from "./realtime";

/** How long announced changes are gathered before what they affect is read again. */
const GATHER_MS = 500;

// The version of the server the page was first connected to: the one whose code it runs.
let loadedFrom: string | undefined;

/** A search that goes out to the indexers is made when the person asks and at no other time. */
function refreshes(query: Query): boolean {
  return query.meta?.onlyOnRequest !== true;
}

/** Whether a read on screen was answered too recently to be made again (`meta.everyMs`). */
function tooSoon(query: Query): boolean {
  const every = query.meta?.everyMs;
  return typeof every === "number" && query.isActive() && Date.now() - query.state.dataUpdatedAt < every;
}

/**
 * Reads again what announced changes affect. A job announces a change for every title or file,
 * so they are gathered over a moment and each read is made once for all of them. A read on its
 * way is left to arrive and made once more afterwards, rather than given up: a page keeps up
 * with a stream of changes instead of waiting for its end.
 */
function gatherChanges(queryClient: QueryClient) {
  // The first parts of the keys announced since the last run, or everything.
  const changed = new Set<unknown>();
  let everything = false;
  // Reads that could not be made then: they are made as soon as they can be.
  let behind = new Set<Query>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  const run = () => {
    timer = undefined;
    const due = new Set<Query>();
    const later = new Set<Query>();
    for (const query of queryClient.getQueryCache().getAll()) {
      if (!refreshes(query) || !(everything || changed.has(query.queryKey[0]) || behind.has(query))) continue;
      if (query.state.fetchStatus === "fetching" || tooSoon(query)) later.add(query);
      else due.add(query);
    }
    changed.clear();
    everything = false;
    behind = later;
    if (due.size > 0) void queryClient.invalidateQueries({ predicate: (query) => due.has(query) }, { cancelRefetch: false });
    if (behind.size > 0) schedule();
  };
  const schedule = () => {
    timer ??= setTimeout(run, GATHER_MS);
  };
  const forget = () => {
    if (timer !== undefined) clearTimeout(timer);
    timer = undefined;
    changed.clear();
    everything = false;
    behind = new Set();
  };

  return {
    changed(resource: string) {
      for (const key of keysFor(resource)) changed.add(key);
      schedule();
    },
    all() {
      everything = true;
      schedule();
    },
    // After a new connection: what was read before the page was listening, and what the server
    // is (its version, its mode), may be different from what is on screen. A read that is still
    // on its way began before this moment as well and may bring an answer from before it, or
    // none at all, so it is given up and asked again with the rest.
    now() {
      forget();
      void queryClient.cancelQueries({ predicate: refreshes }).then(() => queryClient.invalidateQueries({ predicate: refreshes }));
    },
    stop: forget,
  };
}

export interface RealtimeSync {
  state: ConnectionState;
  /** The server's version when it is not the one this page was loaded from. */
  updatedTo: string | undefined;
}

/**
 * Keeps what the page shows in step with the server for as long as the component is mounted:
 * announced changes refresh the reads they affect, and anything that may have been missed
 * (every time the channel is opened, the first included) refreshes everything.
 */
export function useRealtimeSync(): RealtimeSync {
  const queryClient = useQueryClient();
  const [state, setState] = useState<ConnectionState>("connecting");
  const [updatedTo, setUpdatedTo] = useState<string>();

  useEffect(() => {
    const changes = gatherChanges(queryClient);
    const stop = startRealtime(realtimeUrl(window.location, urlBase()), {
      onChange: (change) => changes.changed(change.resource),
      onStale: (connected) => (connected ? changes.now() : changes.all()),
      onHello: ({ version }) => {
        loadedFrom ??= version;
        setUpdatedTo(version === loadedFrom ? undefined : version);
      },
      onState: (next) => {
        setState(next);
        // A refused channel looks like a server that is away: the browser does not say why. So
        // who is signed in is asked as well, which leads to the sign-in when the session has
        // ended, and changes nothing while the server gives no answer.
        if (next === "offline") void queryClient.invalidateQueries({ queryKey: ["authMe"] }, { cancelRefetch: false });
      },
    });
    return () => {
      stop();
      changes.stop();
    };
  }, [queryClient]);

  return { state, updatedTo };
}
