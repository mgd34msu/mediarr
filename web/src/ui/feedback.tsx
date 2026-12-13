import type { ReactNode } from "react";
import { Button, Spinner } from "./Button";
import { cn } from "./cn";
import { Icon } from "./Icon";

export type Tone = "neutral" | "ok" | "warn" | "danger" | "accent";

const badgeTones: Record<Tone, string> = {
  neutral: "border-line text-ink-muted",
  ok: "border-ok/50 text-ok",
  warn: "border-warn/50 text-warn",
  danger: "border-danger/50 text-danger",
  accent: "border-accent/50 text-accent",
};

export function Badge({ tone = "neutral", children }: { tone?: Tone; children: ReactNode }) {
  return (
    <span className={cn("inline-flex items-center rounded-full border px-2 py-0.5 text-xs font-medium whitespace-nowrap", badgeTones[tone])}>
      {children}
    </span>
  );
}

const bannerTones: Record<Exclude<Tone, "neutral" | "accent">, { box: string; icon: string }> = {
  ok: { box: "border-ok/40 bg-ok/10", icon: "check" },
  warn: { box: "border-warn/40 bg-warn/10", icon: "warning" },
  danger: { box: "border-danger/40 bg-danger/10", icon: "warning" },
};

/** A message that stays on the page, for a condition rather than an event. */
export function Banner({
  tone,
  title,
  children,
  action,
  testId,
}: {
  tone: "ok" | "warn" | "danger";
  title: string;
  children?: ReactNode;
  action?: ReactNode;
  testId?: string;
}) {
  const look = bannerTones[tone];
  return (
    <div role={tone === "danger" ? "alert" : "note"} className={cn("flex gap-3 rounded-xl border p-4", look.box)} data-testid={testId}>
      <Icon name={look.icon} className={cn("mt-0.5 size-5 shrink-0", tone === "ok" ? "text-ok" : tone === "warn" ? "text-warn" : "text-danger")} />
      <div className="min-w-0 flex-1">
        <p className="font-medium">{title}</p>
        {children ? <div className="mt-1 text-sm text-ink-muted">{children}</div> : null}
      </div>
      {action}
    </div>
  );
}

export function Loading({ label }: { label: string }) {
  return (
    <p role="status" className="flex items-center gap-3 py-8 text-ink-muted">
      <Spinner />
      {label}
    </p>
  );
}

/** Shown where a list would be when there is nothing in it. */
export function EmptyState({ icon, title, children, action }: { icon: string; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-line px-6 py-12 text-center">
      <Icon name={icon} className="size-8 text-ink-muted" />
      <p className="font-medium">{title}</p>
      {children ? <p className="max-w-md text-sm text-ink-muted">{children}</p> : null}
      {action}
    </div>
  );
}

/** A failed request, with the reason the server gave and a way to try again. */
export function ErrorState({ title, error, onRetry }: { title: string; error: Error; onRetry?: () => void }) {
  return (
    <Banner
      tone="danger"
      title={title}
      action={
        onRetry ? (
          <Button onClick={onRetry} icon="refresh">
            Try again
          </Button>
        ) : undefined
      }
    >
      {error.message}
    </Banner>
  );
}
