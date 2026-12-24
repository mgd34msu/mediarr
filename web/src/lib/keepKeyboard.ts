/** What the keyboard can reach and use. */
const USABLE = ':is(a[href], button, input, select, textarea, summary, [tabindex]):not([disabled], [tabindex="-1"], [type="hidden"])';

/**
 * Where reading starts in a dialog: at the first thing in its body that can be used, or else
 * at its first button below, and at the cross in its corner only when there is nothing else.
 */
export function startOfDialog(dialog: HTMLElement): HTMLElement | null {
  return (
    dialog.querySelector<HTMLElement>(`[data-dialog-body] ${USABLE}`) ??
    dialog.querySelector<HTMLElement>(`[data-dialog-footer] ${USABLE}`) ??
    dialog.querySelector<HTMLElement>(USABLE)
  );
}

function usableIn(within: HTMLElement): HTMLElement[] {
  return [...within.querySelectorAll<HTMLElement>(USABLE)].filter((one) => one.getClientRects().length > 0);
}

/** The place in a dialog of what has the keyboard there. */
interface Place {
  dialog: HTMLDialogElement;
  /** The part of the dialog it is in: its body, or the buttons below. */
  part: HTMLElement;
  /** What can be used in that part. */
  usable: HTMLElement[];
  /** How many of those come before it. */
  before: number;
}

function placeOf(element: Element): Place | null {
  const dialog = element.closest("dialog");
  if (!dialog) return null;
  const part = element.closest<HTMLElement>("[data-dialog-body], [data-dialog-footer]") ?? dialog;
  const usable = usableIn(part);
  return { dialog, part, usable, before: usable.filter((one) => (element.compareDocumentPosition(one) & Node.DOCUMENT_POSITION_PRECEDING) !== 0).length };
}

/**
 * What takes the place of a thing that has gone from a dialog: what now stands where it stood,
 * so that the button for removing a row is followed by the one of the next row. It stays in
 * the same part of the dialog, since a second Enter must not end up on the button that saves.
 * When all of that part has been replaced, as by the next step, it is the dialog's start.
 */
function successor({ dialog, part, usable, before }: Place): HTMLElement | null {
  const now = part.isConnected && usable.some((one) => one.isConnected) ? usableIn(part) : [];
  return now[Math.min(before, now.length - 1)] ?? startOfDialog(dialog);
}

/**
 * When the thing that has the keyboard is taken off the page (the row a button was in, once
 * what the button did has been shown), the browser leaves the keyboard nowhere, and the next
 * Tab starts wherever the browser likes. This puts it at `home` instead, the top of the page's
 * content; or, when the thing was in a dialog that is still open, at what has taken its place
 * there. Nothing is done when the keyboard was left somewhere on purpose, or when the dialog
 * itself has gone, which knows where the keyboard was before. Returns the function that stops it.
 */
export function keepKeyboard(home: () => HTMLElement | null): () => void {
  let last: Element | null = null;
  let place: Place | null = null;
  const remember = (event: FocusEvent) => {
    last = event.target instanceof Element ? event.target : null;
    place = last && placeOf(last);
  };
  const observer = new MutationObserver(() => {
    if (last === null) return;
    if (last.isConnected) {
      // Rows may have come or gone around it since it was reached.
      if (place) place = placeOf(last);
      return;
    }
    const was = place;
    last = null;
    place = null;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    if (was?.dialog.isConnected && was.dialog.open) successor(was)?.focus();
    else if (!document.querySelector("dialog[open]")) home()?.focus({ preventScroll: true });
  });
  document.addEventListener("focusin", remember);
  observer.observe(document.body, { childList: true, subtree: true });
  return () => {
    document.removeEventListener("focusin", remember);
    observer.disconnect();
  };
}
