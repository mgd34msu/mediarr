import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useToast } from "@/ui/toast";

export interface ActionOptions<Value, Result> {
  /** First parts of the query keys this changes. The server announces changes too; this covers a lost connection. */
  refresh: string[];
  /** Said when it worked; nothing is said when this is left out or returns nothing. */
  done?: (result: Result, value: Value) => string | undefined;
  /** Said, with the server's reason after it, when it did not work. */
  failed: string;
  onDone?: (result: Result, value: Value) => void;
}

/** Something the person does that changes the server: runs it, reports how it went, refreshes what it changed. */
export function useAction<Value, Result>(run: (value: Value) => Promise<Result>, options: ActionOptions<Value, Result>) {
  const queryClient = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: run,
    onSuccess: (result, value) => {
      for (const key of options.refresh) void queryClient.invalidateQueries({ queryKey: [key] });
      const message = options.done?.(result, value);
      if (message) toast.show("ok", message);
      options.onDone?.(result, value);
    },
    onError: (error) => toast.show("danger", `${options.failed} ${error.message}`),
  });
}
