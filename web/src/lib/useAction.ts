import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef } from "react";
import { useToast } from "@/ui/toast";

export interface ActionOptions<Value, Result> {
  /** First parts of the query keys this changes. The server announces changes too; this covers a lost connection. */
  refresh: string[];
  /**
   * Said when it worked; nothing is said when this is left out or returns nothing. The server may
   * also answer that not all of it worked, which is a `failure`.
   */
  done?: (result: Result, value: Value) => string | { failure: string } | undefined;
  /** Said, with the server's reason after it, when it did not work. */
  failed: string;
  /**
   * What the form or page does with it, such as closing. Left out when it is gone by then: the
   * person may have closed it and have another one open, which would be closed in its place.
   * What the person has to hear does not belong here, but in `done` or `away`.
   */
  onDone?: (result: Result, value: Value) => void;
  /** The failure to tell when the form or page, which would have shown it itself, is gone by then. */
  away?: (result: Result, value: Value) => string | undefined;
  /**
   * Goes on somewhere else, also when what asked for it is gone by then: the server's notice
   * that something was removed can take its page away before the answer is here.
   */
  leave?: (result: Result, value: Value) => void;
}

/** Something the person does that changes the server: runs it, reports how it went, refreshes what it changed. */
export function useAction<Value, Result>(run: (value: Value) => Promise<Result>, options: ActionOptions<Value, Result>) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const here = useRef(true);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  return useMutation({
    mutationFn: run,
    onSuccess: (result, value) => {
      for (const key of options.refresh) void queryClient.invalidateQueries({ queryKey: [key] });
      const message = options.done?.(result, value);
      if (typeof message === "object") toast.show("danger", message.failure);
      else if (message) toast.show("ok", message);
      if (here.current) {
        options.onDone?.(result, value);
      } else {
        const missed = options.away?.(result, value);
        if (missed) toast.show("danger", missed);
      }
      options.leave?.(result, value);
    },
    onError: (error) => toast.show("danger", `${options.failed} ${error.message}`),
  });
}
