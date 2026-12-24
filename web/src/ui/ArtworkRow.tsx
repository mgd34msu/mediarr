import { type ReactNode, useCallback, useEffect, useId, useRef, useState } from "react";
import { t } from "@/lib/i18n";
import { IconButton } from "./Button";

/**
 * A row of pictures that scrolls sideways, as streaming services show them. A finger swipes it,
 * a mouse or the keyboard moves it a screenful at a time with the buttons beside the heading
 * (always there, not only on hover), and Tab walks through what is in it, bringing each into
 * sight. Its children are the items of a list.
 */
export function ArtworkRow({ title, action, children, className }: { title: string; action?: ReactNode; children: ReactNode; className?: string }) {
  const id = useId();
  const strip = useRef<HTMLUListElement>(null);
  const [ends, setEnds] = useState({ start: true, end: false });

  const read = useCallback(() => {
    const list = strip.current;
    if (!list) return;
    // Measured from the start of the text, so that a language written right to left reads the same.
    const scrolled = Math.abs(list.scrollLeft);
    setEnds({ start: scrolled < 4, end: scrolled + list.clientWidth >= list.scrollWidth - 4 });
  }, []);

  useEffect(() => {
    read();
    const list = strip.current;
    if (!list || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(read);
    observer.observe(list);
    return () => observer.disconnect();
  }, [read]);

  const move = (direction: 1 | -1) => {
    const list = strip.current;
    if (!list) return;
    const rtl = getComputedStyle(list).direction === "rtl";
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    list.scrollBy({ left: direction * (rtl ? -1 : 1) * list.clientWidth * 0.85, behavior: reduce ? "auto" : "smooth" });
  };

  return (
    <section aria-labelledby={id} className={className ?? "mb-10"}>
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 id={id} className="text-xl font-semibold tracking-tight">
          {title}
        </h2>
        <div className="flex items-center gap-1">
          {action}
          <IconButton icon="chevronLeft" label={t("Scroll back")} variant="quiet" disabled={ends.start} onClick={() => move(-1)} className="max-sm:hidden" />
          <IconButton icon="chevronRight" label={t("Scroll on")} variant="quiet" disabled={ends.end} onClick={() => move(1)} className="max-sm:hidden" />
        </div>
      </div>
      <ul
        ref={strip}
        onScroll={read}
        onFocus={(event) => {
          if (event.target !== strip.current && typeof event.target.scrollIntoView === "function") event.target.scrollIntoView({ block: "nearest", inline: "nearest" });
        }}
        className="relative -mx-4 flex snap-x snap-mandatory scroll-px-4 gap-3 overflow-x-auto overscroll-x-contain px-4 pb-3 sm:-mx-6 sm:scroll-px-6 sm:gap-4 sm:px-6 [&>li]:snap-start"
      >
        {children}
      </ul>
    </section>
  );
}
