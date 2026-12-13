import { useEffect } from "react";

/** Names the page in the browser's tab and history, most specific part first. */
export function usePageTitle(...parts: (string | undefined)[]): void {
  const title = [...parts.filter(Boolean), "Mediarr"].join(" · ");
  useEffect(() => {
    document.title = title;
  }, [title]);
}
