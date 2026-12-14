// Moving through a group of controls with the arrow keys, as through a menu, a toolbar or a row
// of tabs: Tab enters and leaves the group, the arrows move within it, Home and End go to its
// ends. Left and right follow the direction the text runs.

import { useCallback } from "react";

const CONTROLS = ':is(a[href], button, [role="menuitem"], [role="tab"], [role="option"]):not([disabled], [aria-hidden="true"])';

export type Orientation = "horizontal" | "vertical" | "both";

/** Moves the keyboard within `group` for a key pressed in it. Returns the control moved to, if any. */
export function moveFocus(event: KeyboardEvent, group: HTMLElement, orientation: Orientation = "both", selector: string = CONTROLS): HTMLElement | null {
  if (event.altKey || event.ctrlKey || event.metaKey || event.defaultPrevented) return null;
  const controls = [...group.querySelectorAll<HTMLElement>(selector)].filter((element) => element.offsetParent !== null || element === document.activeElement);
  if (controls.length === 0) return null;
  const at = controls.findIndex((element) => element === document.activeElement || element.contains(document.activeElement));
  const rtl = getComputedStyle(group).direction === "rtl";
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  const backward = rtl ? "ArrowRight" : "ArrowLeft";
  let next: number;
  switch (event.key) {
    case "ArrowDown":
      if (orientation === "horizontal") return null;
      next = at + 1;
      break;
    case "ArrowUp":
      if (orientation === "horizontal") return null;
      next = at - 1;
      break;
    case forward:
      if (orientation === "vertical") return null;
      next = at + 1;
      break;
    case backward:
      if (orientation === "vertical") return null;
      next = at - 1;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = controls.length - 1;
      break;
    default:
      return null;
  }
  event.preventDefault();
  const target = controls[(next + controls.length) % controls.length] ?? null;
  target?.focus();
  return target;
}

/**
 * The ref of a group whose controls the arrow keys move between. `onMove` is told where the
 * keyboard went, for groups where moving also chooses (tabs).
 */
export function useArrowKeys(orientation: Orientation = "both", selector: string = CONTROLS, onMove?: (target: HTMLElement) => void): (group: HTMLElement | null) => (() => void) | undefined {
  return useCallback(
    (group: HTMLElement | null) => {
      if (!group) return undefined;
      const onKey = (event: KeyboardEvent) => {
        const target = moveFocus(event, group, orientation, selector);
        if (target) onMove?.(target);
      };
      group.addEventListener("keydown", onKey);
      return () => group.removeEventListener("keydown", onKey);
    },
    [orientation, selector, onMove],
  );
}

/** Whether a key press is meant for what has the keyboard: typing in a field, or a key with a modifier. */
export function typing(event: KeyboardEvent): boolean {
  if (event.ctrlKey || event.metaKey || event.altKey) return true;
  const target = event.target;
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  return target.closest("input, textarea, select, [contenteditable]") !== null;
}
