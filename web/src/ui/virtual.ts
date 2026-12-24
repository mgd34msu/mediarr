// Long lists drawn a window at a time. A list of fifty thousand titles has fifty thousand
// rows' worth of height, so the scroll bar is honest, but only the rows near what is in sight
// are on the page; the rest are room. The page itself scrolls, as everywhere else.
//
// Rows may be of any height: each is measured once it is drawn, and rows not drawn yet are
// counted at an estimate until they are.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";

export interface VirtualItem {
  index: number;
  /** Where the row starts, from the top of the list. */
  start: number;
}

export interface WindowVirtual {
  /** The ref of the element the rows are in: where it starts on the page is where row 0 starts. */
  attach: (element: HTMLElement | null) => void;
  /** The rows to draw, in order. */
  items: VirtualItem[];
  /** Room to leave above the first row drawn, and below the last one. */
  before: number;
  after: number;
  /** Put on each row drawn, with `data-index` set to its index, so that it is measured. */
  measure: (element: Element | null) => (() => void) | undefined;
  /** The first row drawn and the one after the last. */
  range: [number, number];
}

export interface WindowVirtualOptions {
  count: number;
  /** The height of a row not yet measured, in pixels. */
  estimate: number;
  /** Rows drawn beyond what is in sight on either side, so that scrolling does not show gaps. */
  overscan?: number;
  /** When it changes, the rows are other rows now, and what was measured of them is their own. */
  resetKey?: unknown;
  /** Whether the row at an index is left out, when some are: it takes no room and is not drawn. */
  hiddenAt?: ((index: number) => boolean) | undefined;
}

/** Binary search: the first index whose end lies below `y`. */
function firstEndingAfter(offsets: Float64Array, count: number, y: number): number {
  let low = 0;
  let high = count;
  while (low < high) {
    const middle = (low + high) >>> 1;
    if ((offsets[middle + 1] ?? 0) <= y) low = middle + 1;
    else high = middle;
  }
  return low;
}

/**
 * What was measured of the rows of the lists seen lately, by address and by what the rows are;
 * kept outside React, which is told when it changes. A list come back to, as by the Back
 * button, is laid out as it was left, so that the scroll position still means the same row.
 */
const remembered = new Map<string, Map<number, number>>();
const REMEMBERED_LISTS = 8;

function measuredOf(key: string): Map<number, number> {
  const sizes = remembered.get(key) ?? new Map<number, number>();
  // The one asked for goes to the end: the first is the one not looked at the longest.
  remembered.delete(key);
  remembered.set(key, sizes);
  const oldest = remembered.keys().next().value;
  if (remembered.size > REMEMBERED_LISTS && oldest !== undefined) remembered.delete(oldest);
  return sizes;
}

/** What scrolls a list: the dialog or panel it is in, or else the window (null). */
function scrollerOf(element: Element): Element | null {
  for (let at = element.parentElement; at && at !== document.body && at !== document.documentElement; at = at.parentElement) {
    if (at.scrollHeight > at.clientHeight && /auto|scroll/.test(getComputedStyle(at).overflowY)) return at;
  }
  return null;
}

/** A list virtualized against the window's scrolling. */
export function useWindowVirtual({ count, estimate, overscan = 6, resetKey, hiddenAt }: WindowVirtualOptions): WindowVirtual {
  const element = useRef<HTMLElement | null>(null);
  const key = `${typeof window === "undefined" ? "" : window.location.pathname}|${String(resetKey)}`;
  const sizes = useMemo(() => measuredOf(key), [key]);
  const [version, setVersion] = useState(0);
  const [view, setView] = useState<{ top: number; bottom: number }>(() => ({ top: 0, bottom: typeof window === "undefined" ? 800 : window.innerHeight }));

  const offsets = useMemo(() => {
    const out = new Float64Array(count + 1);
    for (let index = 0; index < count; index++) {
      // What is left out is not kept with what was measured: the next filter leaves out others.
      const size = hiddenAt?.(index) ? 0 : (sizes.get(index) ?? estimate);
      out[index + 1] = (out[index] ?? 0) + size;
    }
    return out;
    // `version` stands for what was measured, which lives outside React.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [count, estimate, version, sizes, hiddenAt]);

  // Where the list is in sight, measured from its own top, read at most once a frame.
  const frame = useRef(0);
  const read = useCallback(() => {
    frame.current = 0;
    const list = element.current;
    if (!list) return;
    const top = -list.getBoundingClientRect().top;
    const next = { top, bottom: top + window.innerHeight };
    setView((current) => (Math.abs(current.top - next.top) < 1 && Math.abs(current.bottom - next.bottom) < 1 ? current : next));
  }, []);
  const schedule = useCallback(() => {
    if (frame.current === 0) frame.current = window.requestAnimationFrame(read);
  }, [read]);

  useEffect(() => {
    // Captured, so that a list in a scrolling dialog or panel follows that scrolling too: what is
    // in sight is measured against the window either way.
    window.addEventListener("scroll", schedule, { passive: true, capture: true });
    window.addEventListener("resize", schedule);
    return () => {
      window.removeEventListener("scroll", schedule, { capture: true });
      window.removeEventListener("resize", schedule);
      if (frame.current !== 0) window.cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [schedule]);

  // Rows that change height after they are drawn (pictures arriving, text wrapping after a
  // resize). Made when the first row is drawn.
  const pending = useRef(0);
  const observer = useRef<ResizeObserver | null>(null);
  useEffect(
    () => () => {
      observer.current?.disconnect();
      observer.current = null;
      if (pending.current !== 0) window.cancelAnimationFrame(pending.current);
    },
    [],
  );

  // Notes the height of a row; when that changes where rows are, they are laid out anew.
  const note = useCallback(
    (row: Element, height: number) => {
      const index = Number((row as HTMLElement).dataset.index);
      // A row that is not being shown has no height to go by.
      if (!Number.isInteger(index) || height <= 0 || sizes.get(index) === height) return;
      const grown = height - (sizes.get(index) ?? estimate);
      sizes.set(index, height);
      if (grown === 0) return;
      // A row that begins above what is in sight pushes what is in sight along by as much as
      // it differs from what was taken for it: the scroll position follows, so that nothing
      // moves under the eye.
      const scroller = scrollerOf(row);
      if (row.getBoundingClientRect().top < (scroller?.getBoundingClientRect().top ?? 0)) (scroller ?? window).scrollBy(0, grown);
      if (pending.current === 0) {
        pending.current = window.requestAnimationFrame(() => {
          pending.current = 0;
          setVersion((value) => value + 1);
          schedule();
        });
      }
    },
    [estimate, schedule, sizes],
  );
  // The observer lives as long as the list, and reports to the note of what is drawn now: a list
  // laid out for another width has another estimate and other sizes than when it was made.
  const latest = useRef(note);
  useLayoutEffect(() => {
    latest.current = note;
  }, [note]);

  const measure = useCallback(
    (row: Element | null) => {
      if (!row) return undefined;
      note(row, row.getBoundingClientRect().height);
      if (typeof ResizeObserver === "undefined") return undefined;
      observer.current ??= new ResizeObserver((entries) => {
        for (const entry of entries) latest.current(entry.target, entry.borderBoxSize?.[0]?.blockSize ?? entry.target.getBoundingClientRect().height);
      });
      const watching = observer.current;
      watching.observe(row);
      return () => watching.unobserve(row);
    },
    [note],
  );

  const attach = useCallback(
    (list: HTMLElement | null) => {
      element.current = list;
      if (!list) return;
      // The browser's own way of holding the view still would correct the same move again.
      list.style.overflowAnchor = "none";
      schedule();
    },
    [schedule],
  );

  // The list moves on the page when what is above it changes; where it is is read again then.
  useLayoutEffect(() => {
    schedule();
  }, [count, schedule]);

  const visibleStart = firstEndingAfter(offsets, count, Math.max(0, view.top));
  const visibleEnd = Math.min(count, firstEndingAfter(offsets, count, Math.max(0, view.bottom)) + 1);
  const start = Math.max(0, visibleStart - overscan);
  const end = Math.min(count, Math.max(visibleEnd, start) + overscan);
  const items: VirtualItem[] = [];
  // A row without room is one left out: it is not drawn.
  for (let index = start; index < end; index++) if (offsets[index + 1] !== offsets[index]) items.push({ index, start: offsets[index] ?? 0 });
  const total = offsets[count] ?? 0;
  const before = offsets[start] ?? 0;
  const after = Math.max(0, total - (offsets[end] ?? total));
  return { attach, items, before, after, measure, range: [start, end] };
}

/** Whether a media query matches, kept up to date. */
export function useMediaQuery(query: string): boolean {
  const subscribe = useCallback(
    (listener: () => void) => {
      const list = window.matchMedia(query);
      list.addEventListener("change", listener);
      return () => list.removeEventListener("change", listener);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => window.matchMedia(query).matches);
}

/** The width of an element, kept up to date; 0 until it is on the page. */
export function useWidth(): [(element: HTMLElement | null) => void, number] {
  const [width, setWidth] = useState(0);
  const observer = useRef<ResizeObserver | null>(null);
  const ref = useCallback((element: HTMLElement | null) => {
    observer.current?.disconnect();
    observer.current = null;
    if (!element) return;
    setWidth(element.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    observer.current = new ResizeObserver((entries) => {
      const box = entries[0]?.contentRect.width;
      if (box !== undefined) setWidth(box);
    });
    observer.current.observe(element);
  }, []);
  return [ref, width];
}
