import { createContext, type ReactNode, useCallback, useContext, useMemo, useRef, useState } from "react";
import { IconButton } from "./Button";
import { cn } from "./cn";
import { Icon } from "./Icon";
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
      setToasts((current) => [...current.slice(-3), { id, tone, message }]);
      // A failure is not taken away before it was read.
      if (tone !== "danger") window.setTimeout(() => dismiss(id), LIFETIME_MS);
    },
    [dismiss],
  );

  const value = useMemo(() => ({ show }), [show]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      {/* Above the phone's bottom navigation, clear of the home indicator. */}
      <div
        aria-live="polite"
        className="pointer-events-none fixed inset-x-0 bottom-[calc(5rem+env(safe-area-inset-bottom))] z-50 flex flex-col items-center gap-2 px-4 lg:bottom-6 lg:items-end lg:px-6"
      >
        {toasts.map((toast) => {
          const look = tones[toast.tone];
          return (
            <div
              key={toast.id}
              role={toast.tone === "danger" ? "alert" : "status"}
              className={cn("pointer-events-auto flex max-h-[40dvh] w-full max-w-sm items-center gap-3 overflow-y-auto rounded-xl border bg-surface-raised py-1 pe-1 ps-4 shadow-lg", look.box)}
            >
              <Icon name={look.icon} className={cn("size-5 shrink-0", look.iconColor)} />
              <p className="min-w-0 flex-1 py-2 text-sm">{toast.message}</p>
              <IconButton icon="close" label={t("Dismiss")} onClick={() => dismiss(toast.id)} />
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}

export function useToast(): Toasts {
  const toasts = useContext(ToastContext);
  if (!toasts) throw new Error("useToast needs a ToastProvider above it");
  return toasts;
}
