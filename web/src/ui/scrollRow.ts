/**
 * Moves a row that scrolls sideways on by most of a screenful, or back, the way its text runs.
 * It glides there, except for those who asked their system for less movement.
 */
export function scrollRow(row: HTMLElement, direction: 1 | -1): void {
  const rtl = getComputedStyle(row).direction === "rtl";
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  row.scrollBy({ left: direction * (rtl ? -1 : 1) * row.clientWidth * 0.85, behavior: reduce ? "auto" : "smooth" });
}
