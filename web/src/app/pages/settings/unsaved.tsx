// Asking before changes that were not saved are lost. A form says that it holds some with
// `useUnsaved`; whatever would take the form away then asks first.

import { type ShouldBlockFn, useBlocker } from "@tanstack/react-router";
import { createContext, type ReactNode, useContext, useEffect, useState } from "react";
import { t } from "@/lib/i18n";
import { ConfirmDialog } from "@/ui/Dialog";

/** The forms under a choice on the page that hold changes, one mark each. */
const Forms = createContext<Set<symbol> | null>(null);

// A page can hold several forms with changes, and each of them is asked about a departure.
// This is set while one the person has just agreed to passes the others.
let agreed = false;

const leavesPage: ShouldBlockFn = ({ current, next }) => !agreed && current.pathname !== next.pathname;

function Question({ open, onDiscard, onClose }: { open: boolean; onDiscard: () => void; onClose: () => void }) {
  return (
    <ConfirmDialog open={open} title={t("Leave without saving?")} confirmLabel={t("Discard changes")} destructive onConfirm={onDiscard} onClose={onClose}>
      {t("What was changed here has not been saved and will be lost.")}
    </ConfirmDialog>
  );
}

/**
 * While `dirty`, another page is only opened, and this one only reloaded or closed, once the
 * person has agreed to lose what they changed. Returns the question, for the form to draw.
 */
export function useUnsaved(dirty: boolean): ReactNode {
  const forms = useContext(Forms);
  useEffect(() => {
    if (!dirty || !forms) return;
    const mark = Symbol();
    forms.add(mark);
    return () => {
      forms.delete(mark);
    };
  }, [dirty, forms]);
  const blocker = useBlocker({ shouldBlockFn: leavesPage, disabled: !dirty, withResolver: true });
  return (
    <Question
      open={blocker.status === "blocked"}
      onDiscard={() => {
        agreed = true;
        setTimeout(() => {
          agreed = false;
        });
        blocker.proceed?.();
      }}
      onClose={() => blocker.reset?.()}
    />
  );
}

/**
 * For a choice on a page that replaces forms under it, such as the media type: `choose` asks
 * first when one of the forms inside `under` holds changes. `question` is to be drawn.
 */
export function useUnsavedChoice() {
  const [forms] = useState(() => new Set<symbol>());
  const [pending, setPending] = useState<(() => void) | null>(null);
  return {
    choose: (change: () => void) => {
      if (forms.size > 0) setPending(() => change);
      else change();
    },
    under: (children: ReactNode) => <Forms.Provider value={forms}>{children}</Forms.Provider>,
    question: (
      <Question
        open={pending !== null}
        onDiscard={() => {
          pending?.();
          setPending(null);
        }}
        onClose={() => setPending(null)}
      />
    ),
  };
}
