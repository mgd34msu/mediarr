import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { urlBase } from "./api";
import { keysFor } from "./queries";
import { type ConnectionState, realtimeUrl, startRealtime } from "./realtime";

/**
 * Keeps what the page shows in step with the server for as long as the component is mounted:
 * each announced change refreshes the reads it affects, and anything that may have been
 * missed refreshes everything. Returns the state of the connection.
 */
export function useRealtimeSync(): ConnectionState {
  const queryClient = useQueryClient();
  const [state, setState] = useState<ConnectionState>("connecting");

  useEffect(() => {
    return startRealtime(realtimeUrl(window.location, urlBase()), {
      onChange: (change) => {
        for (const key of keysFor(change.resource)) void queryClient.invalidateQueries({ queryKey: [key] });
      },
      onStale: () => void queryClient.invalidateQueries(),
      onState: setState,
      // A server that came back in another mode or version is a different server.
      onHello: () => void queryClient.invalidateQueries({ queryKey: ["system"] }),
    });
  }, [queryClient]);

  return state;
}
