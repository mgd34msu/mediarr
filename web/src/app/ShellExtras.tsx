// What the frame of every page does besides leading somewhere: the keyboard's shortcuts and
// their help, and what the server is working on, as it works on it.

import { useQuery } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useEffect, useRef, useState } from "react";
import { formatRelative } from "@/lib/format";
import { formatNumber, t } from "@/lib/i18n";
import { commandsQuery } from "@/lib/queries";
import type { Command, MediaTypeDescriptor } from "@/lib/shapes";
import { Spinner } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { typing } from "@/ui/keys";

/** Where `g` followed by a key leads. */
interface Jump {
  key: string;
  to: string;
  label: string;
}

function jumps(admin: boolean, areas: MediaTypeDescriptor[]): Jump[] {
  const out: Jump[] = [
    { key: "h", to: "/", label: t("Home") },
    { key: "d", to: admin ? "/discover" : "/", label: t("Discover") },
    { key: "r", to: "/requests", label: t("Requests") },
    { key: "p", to: "/profile", label: t("Your profile") },
  ];
  areas.slice(0, 9).forEach((type, index) => out.push({ key: String(index + 1), to: `/${type.area}`, label: type.plural }));
  if (admin) {
    out.push(
      { key: "c", to: "/calendar", label: t("Calendar") },
      { key: "w", to: "/wanted", label: t("Wanted") },
      { key: "a", to: "/activity", label: t("Activity") },
      { key: "i", to: "/indexers", label: t("Indexers") },
      { key: "y", to: "/system", label: t("System") },
      { key: "s", to: "/settings", label: t("Settings") },
    );
  }
  return out;
}

/** Puts the keyboard in the page's own search, or leads to the search of Discover where the page has none. */
function focusSearch(navigate: ReturnType<typeof useNavigate>): void {
  const field = document.querySelector<HTMLInputElement>("[data-search-shortcut]");
  if (field && field.offsetParent !== null) {
    field.focus();
    field.select();
    return;
  }
  void navigate({ to: "/discover/search", search: { q: "" } }).then(() => {
    window.requestAnimationFrame(() => document.querySelector<HTMLInputElement>("[data-search-shortcut]")?.focus());
  });
}

const kbd = "inline-flex min-w-7 items-center justify-center rounded border border-line bg-surface-raised px-1.5 py-0.5 font-mono text-xs";

/**
 * The keyboard shortcuts of every page: `/` searches, `?` shows them all, `g` and then a key
 * goes somewhere. None of them is taken while something is being typed.
 */
export function Shortcuts({ admin, areas }: { admin: boolean; areas: MediaTypeDescriptor[] }) {
  const navigate = useNavigate();
  const [help, setHelp] = useState(false);
  const pendingG = useRef(0);
  const list = jumps(admin, areas);
  const listRef = useRef(list);
  useEffect(() => {
    listRef.current = list;
  });

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || typing(event) || document.querySelector("dialog[open]")) return;
      const now = Date.now();
      if (now - pendingG.current < 1500) {
        pendingG.current = 0;
        const jump = listRef.current.find((one) => one.key === event.key.toLowerCase());
        if (jump) {
          event.preventDefault();
          void navigate({ to: jump.to });
        }
        return;
      }
      if (event.key === "/") {
        event.preventDefault();
        focusSearch(navigate);
      } else if (event.key === "?") {
        event.preventDefault();
        setHelp(true);
      } else if (event.key === "g" && !event.shiftKey) {
        pendingG.current = now;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [navigate]);

  return (
    <Dialog open={help} title={t("Keyboard shortcuts")} onClose={() => setHelp(false)}>
      <dl className="grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-2 text-sm">
        <dt>
          <kbd className={kbd}>/</kbd>
        </dt>
        <dd>{t("Search: the page's own search, else Discover")}</dd>
        <dt>
          <kbd className={kbd}>?</kbd>
        </dt>
        <dd>{t("Show these shortcuts")}</dd>
        <dt>
          <kbd className={kbd}>Esc</kbd>
        </dt>
        <dd>{t("Close a dialog, the keyboard goes back to where it was")}</dd>
        <dt className="flex gap-1">
          <kbd className={kbd}>←</kbd>
          <kbd className={kbd}>→</kbd>
        </dt>
        <dd>{t("Move between tabs, and within the navigation, a menu or a row of buttons")}</dd>
        {list.map((jump) => (
          <div key={jump.key} className="contents">
            <dt className="flex gap-1">
              <kbd className={kbd}>g</kbd>
              <kbd className={kbd}>{jump.key}</kbd>
            </dt>
            <dd>{t("Go to {place}", { place: jump.label })}</dd>
          </div>
        ))}
      </dl>
    </Dialog>
  );
}

const RUNNING: ReadonlySet<Command["status"]> = new Set(["queued", "started"]);

/**
 * What the server is working on, as it works: a count beside the navigation, a list of the
 * commands with how far each has come, and a word for screen readers when one ends. It is
 * kept current by the realtime channel, which announces every change to a command.
 */
export function CommandActivity({ className }: { className?: string }) {
  const commands = useQuery(commandsQuery());
  const [open, setOpen] = useState(false);
  const all = commands.data ?? [];
  const running = all.filter((command) => RUNNING.has(command.status));
  const ids = running.map((command) => command.id).join(",");
  // What ended since the last look is said once, as it ends.
  const [previous, setPrevious] = useState<{ ids: string; running: Command[] }>({ ids: "", running: [] });
  const [said, setSaid] = useState("");
  if (previous.ids !== ids) {
    const ended = previous.running
      .filter((before) => !running.some((now) => now.id === before.id))
      .map((before) => all.find((now) => now.id === before.id))
      .filter((command): command is Command => command !== undefined && !RUNNING.has(command.status));
    setPrevious({ ids, running });
    if (ended.length > 0) {
      setSaid(ended.map((command) => (command.status === "completed" ? t("{label} finished", { label: command.label }) : t("{label} did not finish", { label: command.label }))).join(". "));
    }
  }

  return (
    <>
      <span role="status" className="sr-only">
        {said}
      </span>
      {running.length > 0 ? (
        <button
          type="button"
          aria-haspopup="dialog"
          onClick={() => setOpen(true)}
          className={cn("inline-flex min-h-11 items-center gap-2 rounded-lg px-3 text-sm text-ink-muted hover:bg-surface-raised hover:text-ink", className)}
        >
          <Spinner className="shrink-0 text-accent" />
          <span>{t("{count} running", { count: formatNumber(running.length) })}</span>
        </button>
      ) : null}
      <Dialog open={open} title={t("What the server is doing")} onClose={() => setOpen(false)}>
        {running.length === 0 ? (
          <p className="text-sm text-ink-muted">{t("Nothing is running now.")}</p>
        ) : (
          <ul className="flex flex-col gap-3" aria-live="polite">
            {running.map((command) => (
              <li key={command.id} className="rounded-lg border border-line p-3">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium">{command.label}</span>
                  <Badge tone={command.status === "started" ? "accent" : "neutral"}>{command.status === "started" ? t("Running") : t("Queued")}</Badge>
                </div>
                {command.message ? <p className="mt-1 text-sm text-ink-muted">{command.message}</p> : null}
                <p className="mt-1 text-xs text-ink-muted">
                  {command.startedAt ? t("Started {when}", { when: formatRelative(command.startedAt) }) : t("Queued {when}", { when: formatRelative(command.queuedAt) })}
                </p>
                {command.status === "started" ? (
                  <div className="mt-2 h-1 overflow-hidden rounded-full bg-line" role="progressbar" aria-label={command.label} aria-valuetext={command.message ?? t("Running")}>
                    <div className="h-full w-1/3 animate-[indeterminate_1.4s_ease-in-out_infinite] rounded-full bg-accent motion-reduce:w-full motion-reduce:animate-none" />
                  </div>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </Dialog>
    </>
  );
}
