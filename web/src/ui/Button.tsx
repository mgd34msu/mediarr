import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cn } from "./cn";
import { Icon } from "./Icon";

type Variant = "primary" | "secondary" | "quiet" | "danger";

const variants: Record<Variant, string> = {
  primary: "bg-accent text-on-accent hover:bg-accent-strong",
  secondary: "border border-line bg-surface-raised text-ink hover:bg-line",
  quiet: "text-ink hover:bg-surface-raised",
  danger: "bg-danger text-on-danger hover:opacity-90",
};

// 44 pixels is the smallest target a finger hits reliably; the default size keeps to it. A
// button is as wide as what it says and is not squeezed by what stands beside it, but never
// wider than the room it is in: words too long for that go onto more lines.
const base =
  "inline-flex min-h-11 max-w-full shrink-0 items-center justify-center gap-2 rounded-lg px-4 py-1.5 text-sm font-medium select-none disabled:cursor-not-allowed disabled:opacity-50 aria-disabled:cursor-progress aria-disabled:opacity-50";

/** The look of a button, for a link that should look like one: it still goes somewhere, as a link does. */
export function buttonClass(variant: Variant = "secondary", className?: string): string {
  return cn(base, variants[variant], className);
}

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  icon?: string;
  /** Shows that the action is under way and keeps it from being started twice. */
  busy?: boolean;
  children: ReactNode;
}

/**
 * A button with words. While its action is under way it refuses to be pressed again, but it
 * stays where the keyboard can be: a button that is switched off while it has the keyboard
 * drops it, and someone who pressed it with the keyboard would be left nowhere.
 */
export function Button({ variant = "secondary", icon, busy = false, disabled, className, children, onClick, ...rest }: ButtonProps) {
  const waiting = busy && disabled !== true;
  return (
    <button
      type="button"
      {...rest}
      disabled={disabled === true}
      aria-disabled={waiting || undefined}
      aria-busy={busy || undefined}
      onClick={(event) => {
        // Also what a form would do on Enter in one of its fields: the press is not taken.
        if (waiting) event.preventDefault();
        else onClick?.(event);
      }}
      className={cn(base, variants[variant], className)}
    >
      {busy ? <Spinner /> : icon ? <Icon name={icon} /> : null}
      {children}
    </button>
  );
}

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  icon: string;
  /** What the button does; read by screen readers and shown as a tooltip. */
  label: string;
  variant?: Variant;
  /** Its action is under way: it is not taken again, and the button keeps the keyboard as `Button` does. */
  busy?: boolean;
}

/** A button that shows only an icon. It still has a name. */
export function IconButton({ icon, label, variant = "quiet", busy = false, disabled, className, onClick, ...rest }: IconButtonProps) {
  const waiting = busy && disabled !== true;
  return (
    <button
      type="button"
      {...rest}
      disabled={disabled === true}
      aria-disabled={waiting || undefined}
      aria-busy={busy || undefined}
      onClick={(event) => {
        if (waiting) event.preventDefault();
        else onClick?.(event);
      }}
      aria-label={label}
      title={label}
      className={cn(
        "inline-flex size-11 shrink-0 items-center justify-center rounded-lg disabled:cursor-not-allowed disabled:opacity-50 aria-disabled:cursor-progress aria-disabled:opacity-50",
        variants[variant],
        className,
      )}
    >
      {busy ? <Spinner /> : <Icon name={icon} />}
    </button>
  );
}

export function Spinner({ className }: { className?: string }) {
  return (
    <span
      aria-hidden="true"
      className={cn("inline-block size-4 animate-spin rounded-full border-2 border-current border-e-transparent", className)}
    />
  );
}
