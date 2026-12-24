import type { RouteComponent } from "@tanstack/react-router";
import { type ComponentType, useEffect, useReducer, useRef, useState } from "react";
import { apiGet } from "@/lib/api";
import { t } from "@/lib/i18n";
import { usePageTitle } from "@/lib/usePageTitle";
import { ErrorState, Loading } from "@/ui/feedback";

/** How long a page whose code could not be fetched waits before it asks for it again. */
const AGAIN_MS = 5000;

// Set while the window has been loaded again for the code of a page and none has come since.
const RELOADED = "mediarr-reloaded-for-page";

/** Whether the window may be loaded again without being asked to: not if that was done already and did not help, or it would go round without end. */
function mayReload(): boolean {
  try {
    if (window.sessionStorage.getItem(RELOADED) !== null) return false;
    window.sessionStorage.setItem(RELOADED, "1");
    return true;
  } catch {
    // A browser that keeps nothing could not say the next time that it was done.
    return false;
  }
}

function arrived(): void {
  try {
    window.sessionStorage.removeItem(RELOADED);
  } catch {
    // Nothing was kept, so there is nothing to forget.
  }
}

/**
 * A page whose code is fetched when it is first visited. The library's own way loads the
 * window again as soon as that fails, and while the server is away nothing comes back in its
 * place but the browser's error page. This one stays inside the frame, says what is wrong and
 * goes on asking.
 */
export function lazyPage<N extends string>(fetchCode: () => Promise<Record<N, unknown>>, name: N): RouteComponent {
  let Page: ComponentType | undefined;
  const load = async () => {
    // Not said in the types: those of a page follow from the routes, which follow from this.
    Page ??= (await fetchCode())[name] as ComponentType;
    arrived();
  };
  const LazyPage = () => {
    const [, drawAgain] = useReducer((count: number) => count + 1, 0);
    return Page ? <Page /> : <PageToCome load={load} onArrival={drawAgain} />;
  };
  // Fetched ahead of a visit, a failure is nobody's concern yet: the visit asks again.
  return Object.assign(LazyPage, { preload: () => load().catch(() => undefined) });
}

/** Asks for the code of a page until it is there. `now` asks at once, because the person wants it. */
function keepAsking(load: () => Promise<void>, onArrival: () => void, onTrouble: (error: Error) => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  const ask = async (wanted: boolean) => {
    clearTimeout(timer);
    try {
      await load();
      if (!stopped) onArrival();
      return;
    } catch {
      // The browser does not say why it failed, so the server is asked for a sign of life.
    }
    try {
      await apiGet("/auth/status");
    } catch (cause) {
      if (stopped) return;
      onTrouble(cause as Error);
      clearTimeout(timer);
      timer = setTimeout(() => void ask(false), AGAIN_MS);
      return;
    }
    if (stopped) return;
    // The server is there. Either it was updated and no longer has the code this window asks
    // for, or the browser holds on to the failure: a fresh start helps with both.
    if (wanted || mayReload()) window.location.reload();
    else onTrouble(new Error(t("The server answers, but the code of this page did not arrive. Something between this browser and the server, such as an ad blocker, may hold it back.")));
  };
  void ask(false);
  return {
    now: () => void ask(true),
    stop: () => {
      stopped = true;
      clearTimeout(timer);
    },
  };
}

/** Stands where a page will be whose code has not arrived. */
function PageToCome({ load, onArrival }: { load: () => Promise<void>; onArrival: () => void }) {
  const [error, setError] = useState<Error>();
  const asking = useRef<ReturnType<typeof keepAsking>>(undefined);
  usePageTitle(error ? t("Page not loaded") : t("Loading the page"));
  useEffect(() => {
    const mine = keepAsking(load, onArrival, setError);
    asking.current = mine;
    return mine.stop;
  }, [load, onArrival]);
  if (!error) return <Loading label={t("Loading the page")} />;
  return (
    <ErrorState
      title={t("This page could not be loaded.")}
      error={error}
      onRetry={() => {
        setError(undefined);
        asking.current?.now();
      }}
    />
  );
}
