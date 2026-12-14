import { type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes, type TextareaHTMLAttributes, useId } from "react";
import { cn } from "./cn";

const control =
  "min-h-11 w-full rounded-lg border border-edge bg-canvas px-3 text-base text-ink placeholder:text-ink-muted disabled:opacity-50 aria-invalid:border-danger sm:text-sm";

interface FieldProps {
  label: string;
  /** Explains what the value does; shown under the control. */
  help?: ReactNode;
  /** Why the value was not accepted. */
  error?: string | undefined;
}

function FieldFrame({ id, label, help, error, children }: FieldProps & { id: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      {children}
      {help ? (
        <p id={`${id}-help`} className="text-sm text-ink-muted">
          {help}
        </p>
      ) : null}
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-sm text-danger">
          {error}
        </p>
      ) : null}
    </div>
  );
}

function describedBy(id: string, help: ReactNode, error: string | undefined): string | undefined {
  const ids = [help ? `${id}-help` : "", error ? `${id}-error` : ""].filter(Boolean).join(" ");
  return ids || undefined;
}

export type TextFieldProps = FieldProps & Omit<InputHTMLAttributes<HTMLInputElement>, "id">;

/** A labelled input. The 16 pixel text on phones keeps iOS from zooming in on focus. */
export function TextField({ label, help, error, className, ...rest }: TextFieldProps) {
  const id = useId();
  return (
    <FieldFrame id={id} label={label} help={help} error={error}>
      <input id={id} {...rest} aria-invalid={error ? true : undefined} aria-describedby={describedBy(id, help, error)} className={cn(control, className)} />
    </FieldFrame>
  );
}

export type TextAreaFieldProps = FieldProps & Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, "id">;

/** A labelled text of several lines. */
export function TextAreaField({ label, help, error, className, ...rest }: TextAreaFieldProps) {
  const id = useId();
  return (
    <FieldFrame id={id} label={label} help={help} error={error}>
      <textarea id={id} {...rest} aria-invalid={error ? true : undefined} aria-describedby={describedBy(id, help, error)} className={cn(control, "min-h-40 py-2 font-mono", className)} />
    </FieldFrame>
  );
}

export type SelectFieldProps = FieldProps & Omit<SelectHTMLAttributes<HTMLSelectElement>, "id"> & { children: ReactNode };

export function SelectField({ label, help, error, className, children, ...rest }: SelectFieldProps) {
  const id = useId();
  return (
    <FieldFrame id={id} label={label} help={help} error={error}>
      <select id={id} {...rest} aria-invalid={error ? true : undefined} aria-describedby={describedBy(id, help, error)} className={cn(control, className)}>
        {children}
      </select>
    </FieldFrame>
  );
}

export interface SwitchProps {
  label: string;
  help?: ReactNode;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  /**
   * The last change is still being made: another is not taken until it is, but the switch
   * keeps the keyboard (a switch that is switched off while it has the keyboard drops it).
   */
  busy?: boolean;
}

/** An on/off setting. The whole row is the target. */
export function Switch({ label, help, checked, onChange, disabled = false, busy = false }: SwitchProps) {
  const id = useId();
  const waiting = busy && !disabled;
  return (
    <label
      htmlFor={id}
      className={cn("flex min-h-11 cursor-pointer items-center justify-between gap-4", disabled && "cursor-not-allowed opacity-50", waiting && "cursor-progress opacity-50")}
    >
      <span className="flex flex-col">
        <span className="text-sm font-medium">{label}</span>
        {help ? (
          <span id={`${id}-help`} className="text-sm text-ink-muted">
            {help}
          </span>
        ) : null}
      </span>
      <input
        id={id}
        type="checkbox"
        role="switch"
        checked={checked}
        disabled={disabled}
        aria-disabled={waiting || undefined}
        aria-busy={waiting || undefined}
        aria-describedby={help ? `${id}-help` : undefined}
        // While busy the change is not passed on, and the switch shows what it showed before.
        onChange={(event) => {
          if (!waiting) onChange(event.target.checked);
        }}
        className="peer sr-only"
      />
      <span
        aria-hidden="true"
        className="relative h-7 w-12 shrink-0 rounded-full bg-edge transition-colors peer-checked:bg-accent peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-accent after:absolute after:top-1 after:start-1 after:size-5 after:rounded-full after:bg-ink after:transition-transform peer-checked:after:translate-x-5 rtl:peer-checked:after:-translate-x-5 peer-checked:after:bg-on-accent"
      />
    </label>
  );
}
