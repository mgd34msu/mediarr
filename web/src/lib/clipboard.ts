import { topDialog } from "@/ui/topDialog";

/**
 * Puts text on the clipboard, and says whether that worked. Browsers offer the clipboard only
 * to pages read over HTTPS or from the same machine; on a home network over plain HTTP the
 * older way is taken: the text is selected in a field of its own and copied from there.
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // Not offered here, or refused.
  }
  const held = document.activeElement;
  const field = document.createElement("textarea");
  field.value = text;
  field.readOnly = true;
  field.style.position = "fixed";
  field.style.opacity = "0";
  // Inside the dialog on top when one is open: nothing outside it can be selected.
  (topDialog() ?? document.body).append(field);
  field.select();
  let copied = false;
  try {
    copied = document.execCommand("copy");
  } catch {
    // The browser has no such command any more.
  }
  field.remove();
  if (held instanceof HTMLElement) held.focus();
  return copied;
}
