/**
 * When the thing that has the keyboard is taken off the page (the row a button was in, once
 * what the button did has been shown), the browser leaves the keyboard nowhere, and the next
 * Tab starts wherever the browser likes. This puts it at `home` instead: the top of the
 * page's content. Nothing is done while a modal dialog is open, which has its own rules, or
 * when the keyboard was left somewhere on purpose. Returns the function that stops it.
 */
export function keepKeyboard(home: () => HTMLElement | null): () => void {
  let last: Element | null = null;
  const remember = (event: FocusEvent) => {
    last = event.target instanceof Element ? event.target : null;
  };
  const observer = new MutationObserver(() => {
    if (last === null || last.isConnected) return;
    last = null;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    if (document.querySelector("dialog[open]")) return;
    home()?.focus({ preventScroll: true });
  });
  document.addEventListener("focusin", remember);
  observer.observe(document.body, { childList: true, subtree: true });
  return () => {
    document.removeEventListener("focusin", remember);
    observer.disconnect();
  };
}
