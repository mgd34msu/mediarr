import type { ReactNode } from "react";
import { Button, Spinner } from "./Button";
import { cn } from "./cn";
import { Icon } from "./Icon";
import { t } from "@/lib/i18n";

export type Tone = "neutral" | "ok" | "warn" | "danger" | "accent";

const badgeTones: Record<Tone, string> = {
  neutral: "border-line text-ink-muted",
  ok: "border-ok/50 text-ok",
  warn: "border-warn/50 text-warn",
  danger: "border-danger/50 text-danger",
  accent: "border-accent/50 text-accent",
};

/**
 * A word or a short name in a pill. It keeps to one line and is never squeezed; a name too
 * long for the room there is, or for a pill at all, is cut short with an ellipsis.
 */
export function Badge({ tone = "neutral", children }: { tone?: Tone; children: ReactNode }) {
  return (
    // Two limits, each its own element's: never wider than the room there is, and never
    // wider than a pill should be however much room there is. The pill is also where words
    // kept for screen readers are placed: left to the page, they would sit at the end of the
    // whole name, past what is cut off, and widen the page.
    <span className="inline-flex max-w-full shrink-0 align-middle">
      <span className={cn("relative max-w-64 min-w-0 truncate rounded-full border px-2 py-0.5 text-xs font-medium", badgeTones[tone])}>{children}</span>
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
    <div role={tone === "danger" ? "alert" : "note"} className={cn("flex flex-wrap gap-3 rounded-xl border p-4", look.box)} data-testid={testId}>
      <Icon name={look.icon} className={cn("mt-0.5 size-5 shrink-0", tone === "ok" ? "text-ok" : tone === "warn" ? "text-warn" : "text-danger")} />
      <div className="min-w-0 flex-1 basis-40">
        <p className="font-medium">{title}</p>
        {children ? <div className="mt-1 text-sm text-ink-muted">{children}</div> : null}
      </div>
      {action}
    </div>
  );
}

/**
 * Says that something is on its way. `compact` is for a part of a page, where the usual room
 * around it would push everything else about.
 */
export function Loading({ label, compact = false }: { label: string; compact?: boolean }) {
  return (
    <p role="status" data-loading="" className={cn("flex items-center gap-3 text-ink-muted", compact ? "text-sm" : "py-8")}>
      <Spinner className="shrink-0" />
      {label}
    </p>
  );
}

/** Shown where a list would be when there is nothing in it. */
export function EmptyState({ icon, title, children, action }: { icon: string; title: string; children?: ReactNode; action?: ReactNode }) {
  return (
    <div data-empty="" className="flex flex-col items-center gap-3 rounded-xl border border-dashed border-line px-6 py-12 text-center">
      <Icon name={icon} className="size-8 text-ink-muted" />
      <p className="font-medium">{title}</p>
      {children ? <p className="max-w-md text-sm text-ink-muted">{children}</p> : null}
      {action}
    </div>
  );
}

/**
 * A failed request, with the reason the server gave and a way to try again. `stale` says
 * that what was loaded before is still shown beside it.
 */
export function ErrorState({ title, error, onRetry, stale = false }: { title: string; error: Error; onRetry?: () => void; stale?: boolean }) {
  return (
    <Banner
      tone="danger"
      title={title}
      action={
        onRetry ? (
          <Button onClick={onRetry} icon="refresh" className="self-center">
            {t("Try again")}
          </Button>
        ) : undefined
      }
    >
      {error.message}
      {stale ? " " + t("What is shown is what was loaded before, and may have changed since.") : null}
    </Banner>
  );
}
