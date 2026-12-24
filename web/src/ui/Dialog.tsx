import { type ReactNode, useEffect, useId, useRef } from "react";
import { Button, IconButton } from "./Button";
import { dialogShown } from "./topDialog";
import { t } from "@/lib/i18n";

// What the keyboard can reach and use.
const USABLE = ':is(a[href], button, input, select, textarea, summary, [tabindex]):not([disabled], [tabindex="-1"], [type="hidden"])';

export interface DialogProps {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  /** Buttons at the bottom; on a phone they sit above the thumb. */
  footer?: ReactNode;
}

/**
 * A modal dialog. It is the browser's own dialog element, so focus stays inside it, Escape
 * closes it and the page behind is inert without any of that being reimplemented here. On a
 * phone it is a sheet rising from the bottom edge; on larger screens a centred panel.
 *
 * When it opens, reading starts at what the dialog is for: the first thing in its body that
 * can be used, or else its first button below (the one that changes nothing), and at the
 * cross in its corner only when there is nothing else. When it closes, the reader is back where they were: on what opened
 * it, or at the top of the page's content when that is no longer there.
 */
export function Dialog({ open, title, onClose, children, footer }: DialogProps) {
  const ref = useRef<HTMLDialogElement>(null);
  const titleId = useId();

  useEffect(() => {
    const dialog = ref.current;
    if (!dialog || !open) return;
    const opener = document.activeElement instanceof HTMLElement && document.activeElement !== document.body ? document.activeElement : null;
    if (!dialog.open) dialog.showModal();
    const gone = dialogShown(dialog);
    const first =
      dialog.querySelector<HTMLElement>(`[data-dialog-body] ${USABLE}`) ??
      dialog.querySelector<HTMLElement>(`[data-dialog-footer] ${USABLE}`) ??
      dialog.querySelector<HTMLElement>(USABLE);
    first?.focus();
    // Runs when the dialog closes and when it is taken off the page while open.
    return () => {
      gone();
      if (dialog.open) dialog.close();
      const back = opener?.isConnected && !opener.matches(":disabled") ? opener : document.querySelector<HTMLElement>("main");
      back?.focus();
    };
  }, [open]);

  // A press outside the panel closes the dialog; it lands on the dialog element itself, whose
  // backdrop it is. The keyboard's way to do the same is Escape, which the browser provides.
  // It has to begin and end out there: a drag that selects a field's text and ends beyond the
  // panel is also a click on the dialog element, the nearest one holding both its ends.
  const pressed = useRef<{ down: EventTarget | null; up: EventTarget | null }>({ down: null, up: null });
  useEffect(() => {
    const dialog = ref.current;
    if (!dialog) return;
    const onDown = (event: MouseEvent) => {
      pressed.current = { down: event.target, up: null };
    };
    const onUp = (event: MouseEvent) => {
      pressed.current.up = event.target;
    };
    const onPress = (event: MouseEvent) => {
      if (event.target === dialog && pressed.current.down === dialog && pressed.current.up === dialog) onClose();
    };
    dialog.addEventListener("mousedown", onDown);
    dialog.addEventListener("mouseup", onUp);
    dialog.addEventListener("click", onPress);
    return () => {
      dialog.removeEventListener("mousedown", onDown);
      dialog.removeEventListener("mouseup", onUp);
      dialog.removeEventListener("click", onPress);
    };
  }, [onClose]);

  return (
    <dialog
      ref={ref}
      aria-labelledby={titleId}
      // Escape and the dialog's own close both end here, so the owner's state stays the truth.
      // React hands both on to the dialogs this one is nested in; they are not theirs.
      onClose={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
      onCancel={(event) => {
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        onClose();
      }}
      className="m-0 mt-auto w-full max-w-none rounded-t-2xl border border-line bg-surface p-0 text-ink sm:m-auto sm:max-w-lg sm:rounded-2xl"
    >
      {open ? (
        <div className="flex max-h-[85dvh] flex-col">
          <header className="flex items-center justify-between gap-3 border-b border-line py-2 pe-2 ps-5">
            <h2 id={titleId} className="min-w-0 text-lg font-semibold">
              {title}
            </h2>
            <IconButton icon="close" label={t("Close")} onClick={onClose} />
          </header>
          {/* Positioned, so that what is hidden from sight in it, such as the box of a switch, scrolls with it and does not make the dialog itself longer. */}
          <div data-dialog-body="" className="relative overflow-y-auto px-5 py-4">
            {children}
          </div>
          {footer ? (
            <footer
              data-dialog-footer=""
              className="flex flex-col-reverse gap-2 border-t border-line px-5 py-3 pb-[max(0.75rem,env(safe-area-inset-bottom))] sm:flex-row sm:flex-wrap sm:justify-end"
            >
              {footer}
            </footer>
          ) : null}
        </div>
      ) : null}
    </dialog>
  );
}

export interface ConfirmDialogProps {
  open: boolean;
  title: string;
  children: ReactNode;
  confirmLabel: string;
  /** Marks an action that cannot be undone. */
  destructive?: boolean;
  busy?: boolean;
  /** Left out when the action cannot be taken now: the dialog then only says why, and closes. */
  onConfirm?: (() => void) | undefined;
  onClose: () => void;
}

/** Asks before something that cannot be taken back. */
export function ConfirmDialog({ open, title, children, confirmLabel, destructive = false, busy = false, onConfirm, onClose }: ConfirmDialogProps) {
  return (
    <Dialog
      open={open}
      title={title}
      onClose={onClose}
      footer={
        onConfirm ? (
          <>
            <Button onClick={onClose}>{t("Cancel")}</Button>
            <Button variant={destructive ? "danger" : "primary"} busy={busy} onClick={onConfirm}>
              {confirmLabel}
            </Button>
          </>
        ) : (
          <Button variant="primary" onClick={onClose}>
            {t("Understood")}
          </Button>
        )
      }
    >
      <div className="text-sm text-ink-muted">{children}</div>
    </Dialog>
  );
}
