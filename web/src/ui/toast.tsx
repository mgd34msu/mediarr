import { createContext, type ReactNode, useCallback, useContext, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { IconButton } from "./Button";
import { cn } from "./cn";
import { Icon } from "./Icon";
import { useTopDialog } from "./topDialog";
import { t } from "@/lib/i18n";

export type ToastTone = "ok" | "danger" | "info";

interface Toast {
  id: number;
  tone: ToastTone;
  message: string;
}

interface Toasts {
  /** Says briefly that something happened. Errors stay until dismissed. */
  show: (tone: ToastTone, message: string) => void;
}

const ToastContext = createContext<Toasts | null>(null);

const LIFETIME_MS = 5000;

// How many messages are shown before the older ones that are not failures give way.
const SHOWN = 4;

const tones: Record<ToastTone, { box: string; icon: string; iconColor: string }> = {
  ok: { box: "border-ok/50", icon: "check", iconColor: "text-ok" },
  danger: { box: "border-danger/50", icon: "warning", iconColor: "text-danger" },
  info: { box: "border-line", icon: "info", iconColor: "text-accent" },
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((current) => current.filter((toast) => toast.id !== id));
  }, []);

  const show = useCallback(
    (tone: ToastTone, message: string) => {
      const id = nextId.current++;
      setToasts((current) => {
        // The same words again take the place of the earlier ones.
        const others = current.filter((toast) => toast.tone !== tone || toast.message !== message);
        let over = others.length + 1 - SHOWN;
        return [...others.filter((toast) => toast.tone === "danger" || over-- <= 0), { id, tone, message }];
      });
      // A failure is not taken away before it was read.
      if (tone !== "danger") window.setTimeout(() => dismiss(id), LIFETIME_MS);
    },
    [dismiss],
  );

  const value = useMemo(() => ({ show }), [show]);

  // While a dialog is open the messages are part of it: outside it they would lie under it,
  // where they can neither be seen nor dismissed nor read out. They are at the top then, as the
  // buttons of a dialog are at the bottom.
  const dialog = useTopDialog();
  const region = (
    <div
      aria-live="polite"
      className={cn(
        // More failures than the screen holds are scrolled through, the newest in view.
        "pointer-events-none fixed inset-x-0 z-50 flex max-h-[calc(100dvh-7rem)] items-center gap-2 overflow-y-auto px-4 lg:items-end lg:px-6",
        // Else above the phone's bottom navigation, clear of the home indicator.
        dialog ? "top-[max(0.5rem,env(safe-area-inset-top))] flex-col lg:top-6" : "bottom-[calc(5rem+env(safe-area-inset-bottom))] flex-col-reverse lg:bottom-6",
      )}
    >
      {/* Newest first: at the bottom of the screen the column runs upwards from it. */}
      {toasts.toReversed().map((toast) => {
        const look = tones[toast.tone];
        return (
          <div
            key={toast.id}
            role={toast.tone === "danger" ? "alert" : "status"}
            className={cn("pointer-events-auto flex max-h-[40dvh] w-full max-w-sm items-center gap-3 overflow-y-auto rounded-xl border bg-surface-raised py-1 pe-1 ps-4 text-ink shadow-lg", look.box)}
          >
            <Icon name={look.icon} className={cn("size-5 shrink-0", look.iconColor)} />
            <p className="min-w-0 flex-1 py-2 text-sm">{toast.message}</p>
            <IconButton icon="close" label={t("Dismiss")} onClick={() => dismiss(toast.id)} />
          </div>
        );
      })}
    </div>
  );

  return (
    <ToastContext.Provider value={value}>
      {children}
      {dialog ? createPortal(region, dialog) : region}
    </ToastContext.Provider>
  );
}

export function useToast(): Toasts {
  const toasts = useContext(ToastContext);
  if (!toasts) throw new Error("useToast needs a ToastProvider above it");
  return toasts;
}
