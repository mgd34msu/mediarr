// The modal dialogs that are open, in the order they were shown. Everything outside the last
// one lies under it, inert: what must be seen and pressed while it is open has to be inside it.

import { useSyncExternalStore } from "react";

const shown: HTMLDialogElement[] = [];
const listeners = new Set<() => void>();

function tell(): void {
  for (const listener of listeners) listener();
}

function forget(dialog: HTMLDialogElement): void {
  const at = shown.lastIndexOf(dialog);
  if (at < 0) return;
  shown.splice(at, 1);
  tell();
}

/** Says that a dialog has been shown as a modal one. Returns what says that it is gone. */
export function dialogShown(dialog: HTMLDialogElement): () => void {
  // The browser may close it by itself. The event of an earlier closing can also arrive
  // after it was shown again, so what the dialog is now is what counts.
  const closed = () => {
    if (!dialog.open) forget(dialog);
  };
  dialog.addEventListener("close", closed);
  shown.push(dialog);
  tell();
  return () => {
    dialog.removeEventListener("close", closed);
    forget(dialog);
  };
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The dialog on top of everything, when one is open. */
export function topDialog(): HTMLDialogElement | null {
  return shown[shown.length - 1] ?? null;
}

/** The same, kept up to date. */
export function useTopDialog(): HTMLDialogElement | null {
  return useSyncExternalStore(subscribe, topDialog);
}
