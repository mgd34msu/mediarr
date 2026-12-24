// What the text boxes of the settings forms share.

import type { KeyboardEvent, SyntheticEvent } from "react";
import { SECRET_MASK } from "@/lib/indexers";

/** Enter in a box that searches inside a form belongs to the search: it does not send the form around it. */
export function keepEnter(event: KeyboardEvent<HTMLInputElement>): void {
  if (event.key === "Enter") event.preventDefault();
}

/**
 * The mask of a saved secret stands for all of it, so it is only ever selected as a whole:
 * what is typed takes its place, and a box that is only passed through keeps the secret.
 */
function selectMask(event: SyntheticEvent<HTMLInputElement>): void {
  const box = event.currentTarget;
  if (box.value !== SECRET_MASK) return;
  // A click into what is already selected places the cursor after all of its events, and
  // tells of it to no one; taking the release from it keeps the selection.
  if (event.type === "mouseup") event.preventDefault();
  if (box.selectionStart !== 0 || box.selectionEnd !== box.value.length) box.select();
}

/**
 * For the box of a saved secret. Entering the box is told of by `onFocus` too: `onSelect` says
 * nothing when the cursor later comes back to where it was on entering.
 */
export const maskedBox = { onFocus: selectMask, onSelect: selectMask, onMouseUp: selectMask };
