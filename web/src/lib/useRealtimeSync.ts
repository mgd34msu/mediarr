import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { urlBase } from "./api";
import { keysFor } from "./queries";
import { type ConnectionState, realtimeUrl, startRealtime } from "./realtime";

/**
 * Keeps what the page shows in step with the server for as long as the component is mounted:
 * each announced change refreshes the reads it affects, and anything that may have been
 * missed (every time the channel is opened, the first included) refreshes everything.
 * Returns the state of the connection.
 */
export function useRealtimeSync(): ConnectionState {
  const queryClient = useQueryClient();
  const [state, setState] = useState<ConnectionState>("connecting");

  useEffect(() => {
    return startRealtime(realtimeUrl(window.location, urlBase()), {
      onChange: (change) => {
        for (const key of keysFor(change.resource)) void queryClient.invalidateQueries({ queryKey: [key] });
      },
      // Also after every greeting: what was read before the page was listening, and what
      // the server is (its version, its mode), may be different from what is on screen. A
      // read that is still on its way began before this moment as well and may bring an
      // answer from before it, so it is given up and asked again with the rest.
      onStale: () => void queryClient.cancelQueries().then(() => queryClient.invalidateQueries()),
      onState: setState,
    });
  }, [queryClient]);

  return state;
}
