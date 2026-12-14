import { useEffect } from "react";
import { useInstanceName } from "./uiSettings";

/** Names the page in the browser's tab and history, most specific part first. */
export function usePageTitle(...parts: (string | undefined)[]): void {
  const instance = useInstanceName();
  const title = [...parts.filter(Boolean), instance].join(" · ");
  useEffect(() => {
    document.title = title;
  }, [title]);
}
