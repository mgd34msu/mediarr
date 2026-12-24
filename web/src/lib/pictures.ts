/** The addresses Mediarr serves pictures of the metadata providers at. */
const PROVIDER_PICTURE = /\/api\/v1\/(metadata\/image\?|auth\/backdrops\/)/;
/** How long after each failure a picture is asked for again. */
const WAITS_MS = [4_000, 8_000, 15_000, 30_000, 60_000];

/**
 * Asks again for provider pictures that did not load. The server does not let a page wait for a
 * picture whose host is slow: it answers that the picture is not there yet and goes on fetching
 * it, and a browser does not ask again by itself. Until one has loaded it is marked with
 * `data-missing`, by which the pages hide it and show something in its place.
 */
export function askAgainForPictures(): void {
  const failures = new WeakMap<HTMLImageElement, { src: string; count: number }>();
  // This event does not bubble, so it is caught on its way down.
  document.addEventListener(
    "error",
    ({ target }) => {
      if (!(target instanceof HTMLImageElement) || !PROVIDER_PICTURE.test(target.src)) return;
      target.dataset.missing = "";
      const { src } = target;
      const before = failures.get(target);
      const count = before?.src === src ? before.count : 0;
      const wait = WAITS_MS[count];
      if (wait === undefined) return;
      failures.set(target, { src, count: count + 1 });
      window.setTimeout(() => {
        if (target.isConnected && target.src === src) target.src = src;
      }, wait);
    },
    true,
  );
  document.addEventListener(
    "load",
    ({ target }) => {
      if (target instanceof HTMLImageElement) delete target.dataset.missing;
    },
    true,
  );
}
