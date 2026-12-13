import { useQuery } from "@tanstack/react-query";
import { Link, type LinkProps, Outlet, useLocation } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { healthQuery, mediaTypesQuery, statusQuery } from "@/lib/queries";
import type { ConnectionState } from "@/lib/realtime";
import type { HealthIssue, MediaTypeDescriptor } from "@/lib/shapes";
import { chooseTheme, currentTheme, type Theme } from "@/lib/theme";
import { useRealtimeSync } from "@/lib/useRealtimeSync";
import { IconButton } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Dialog } from "@/ui/Dialog";
import { Icon } from "@/ui/Icon";

// The phone's bottom bar has room for this many media areas between Home and More.
const AREAS_IN_BAR = 3;

const item =
  "flex items-center gap-3 rounded-lg px-3 text-ink-muted hover:bg-surface-raised hover:text-ink data-[status=active]:bg-surface-raised data-[status=active]:text-ink";
// In the sidebar: icon over a short label on a tablet, icon beside the label on a desktop.
const sideItem = cn(item, "min-h-11 py-2 md:flex-col md:gap-1 md:px-1 md:text-center md:text-xs lg:flex-row lg:gap-3 lg:px-3 lg:text-left lg:text-sm");
const barItem = "flex min-h-14 min-w-0 flex-1 flex-col items-center justify-center gap-0.5 px-1 text-xs text-ink-muted data-[status=active]:text-accent";
const sheetItem = cn(item, "min-h-12 text-base");

function worst(issues: HealthIssue[]): "error" | "warning" | null {
  if (issues.some((issue) => issue.level === "error")) return "error";
  return issues.some((issue) => issue.level === "warning") ? "warning" : null;
}

function HealthDot({ issues }: { issues: HealthIssue[] }) {
  const level = worst(issues);
  if (!level) return null;
  const count = issues.filter((issue) => issue.level !== "notice").length;
  return (
    <span
      className={cn("inline-flex min-w-5 items-center justify-center rounded-full px-1.5 text-xs font-semibold", level === "error" ? "bg-danger text-on-danger" : "bg-warn text-canvas")}
      data-testid="health-count"
    >
      <span aria-hidden="true">{count}</span>
      <span className="sr-only">
        {count} health {count === 1 ? "issue" : "issues"}
      </span>
    </span>
  );
}

function AreaLink({ type, className, onClick, children }: { type: MediaTypeDescriptor; className: string; onClick?: () => void; children: ReactNode }) {
  return (
    <Link to="/$area" params={{ area: type.area }} className={className} {...(onClick ? { onClick } : {})}>
      {children}
    </Link>
  );
}

function ThemeButton() {
  const [theme, setTheme] = useState<Theme>(currentTheme);
  const other: Theme = theme === "dark" ? "light" : "dark";
  return (
    <IconButton
      icon={theme === "dark" ? "sun" : "moon"}
      label={`Switch to the ${other} theme`}
      onClick={() => {
        chooseTheme(other);
        setTheme(other);
      }}
    />
  );
}

function Connection({ state }: { state: ConnectionState }) {
  if (state !== "offline") return null;
  return (
    <p role="status" className="flex items-center justify-center gap-2 bg-warn/15 px-4 py-2 text-sm" data-testid="offline-notice">
      <Icon name="offline" className="size-4 shrink-0 text-warn" />
      The connection to the server was lost. Trying again
    </p>
  );
}

function Sidebar({ types, issues, version }: { types: MediaTypeDescriptor[]; issues: HealthIssue[]; version: string | undefined }) {
  return (
    <nav aria-label="Main" className="sticky top-0 hidden h-dvh shrink-0 flex-col border-r border-line bg-surface md:flex md:w-24 lg:w-60">
      <div className="flex h-16 items-center gap-2 px-4 md:justify-center lg:justify-start">
        <Icon name="library" className="size-6 shrink-0 text-accent" />
        <span className="text-lg font-semibold md:hidden lg:inline">Mediarr</span>
      </div>
      <div className="flex flex-1 flex-col gap-1 overflow-y-auto p-2">
        <Link to="/" activeOptions={{ exact: true }} className={sideItem}>
          <Icon name="home" />
          Home
        </Link>
        {types.map((type) => (
          <AreaLink key={type.id} type={type} className={sideItem}>
            <Icon name={type.icon} />
            <span className="max-w-full truncate">{type.plural}</span>
          </AreaLink>
        ))}
        <div className="my-2 border-t border-line" />
        <Link to="/system" className={sideItem}>
          <span className="relative">
            <Icon name="system" />
            {/* Beside the label where there is room for it, on the icon where there is not. */}
            {worst(issues) ? <span className={cn("absolute -top-1 -right-1.5 size-2.5 rounded-full lg:hidden", worst(issues) === "error" ? "bg-danger" : "bg-warn")} /> : null}
          </span>
          <span className="flex items-center gap-2">
            System
            <span className="md:sr-only lg:not-sr-only">
              <HealthDot issues={issues} />
            </span>
          </span>
        </Link>
        <Link to="/settings" className={sideItem}>
          <Icon name="settings" />
          Settings
        </Link>
      </div>
      <div className="flex items-center justify-between gap-2 border-t border-line p-2 md:flex-col lg:flex-row">
        <span className="px-2 text-xs text-ink-muted md:hidden lg:inline">{version ? `Version ${version}` : ""}</span>
        <ThemeButton />
      </div>
    </nav>
  );
}

function BottomBar({ types, issues }: { types: MediaTypeDescriptor[]; issues: HealthIssue[] }) {
  const [open, setOpen] = useState(false);
  const shown = types.slice(0, AREAS_IN_BAR);
  const rest = types.slice(AREAS_IN_BAR);
  const close = () => setOpen(false);
  return (
    <>
      <nav aria-label="Main" className="fixed inset-x-0 bottom-0 z-40 flex border-t border-line bg-surface pb-[env(safe-area-inset-bottom)] md:hidden">
        <Link to="/" activeOptions={{ exact: true }} className={barItem}>
          <Icon name="home" />
          Home
        </Link>
        {shown.map((type) => (
          <AreaLink key={type.id} type={type} className={barItem}>
            <Icon name={type.icon} />
            <span className="max-w-full truncate">{type.plural}</span>
          </AreaLink>
        ))}
        <button type="button" className={barItem} aria-haspopup="dialog" onClick={() => setOpen(true)}>
          <span className="relative">
            <Icon name="menu" />
            {worst(issues) ? <span className={cn("absolute -top-1 -right-1.5 size-2.5 rounded-full", worst(issues) === "error" ? "bg-danger" : "bg-warn")} /> : null}
          </span>
          More
        </button>
      </nav>
      <Dialog open={open} title="More" onClose={close}>
        <nav aria-label="More" className="flex flex-col gap-1">
          {rest.map((type) => (
            <AreaLink key={type.id} type={type} className={sheetItem} onClick={close}>
              <Icon name={type.icon} />
              {type.plural}
            </AreaLink>
          ))}
          <Link to="/system" className={sheetItem} onClick={close}>
            <Icon name="system" />
            System <HealthDot issues={issues} />
          </Link>
          <Link to="/settings" className={sheetItem} onClick={close}>
            <Icon name="settings" />
            Settings
          </Link>
        </nav>
      </Dialog>
    </>
  );
}

/** The frame around every page: navigation, and what is true wherever one is. */
export function Shell() {
  const connection = useRealtimeSync();
  const status = useQuery(statusQuery());
  const mediaTypes = useQuery(mediaTypesQuery());
  const health = useQuery(healthQuery());
  const types = mediaTypes.data ?? [];
  const issues = health.data ?? [];

  // After moving to another page, reading starts at its content, not back at the navigation.
  const { pathname } = useLocation();
  const content = useRef<HTMLElement>(null);
  const arrivedAt = useRef(pathname);
  useEffect(() => {
    if (arrivedAt.current === pathname) return;
    arrivedAt.current = pathname;
    content.current?.focus({ preventScroll: true });
  }, [pathname]);

  return (
    <div className="flex min-h-dvh flex-col md:flex-row">
      <a href="#content" className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-lg focus:bg-accent focus:px-4 focus:py-2 focus:text-on-accent">
        Skip to the content
      </a>
      <Sidebar types={types} issues={issues} version={status.data?.version} />
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-14 shrink-0 items-center justify-between border-b border-line bg-surface pr-2 pl-4 md:hidden">
          <span className="flex items-center gap-2 text-lg font-semibold">
            <Icon name="library" className="size-6 text-accent" />
            Mediarr
          </span>
          <ThemeButton />
        </header>
        <main id="content" ref={content} tabIndex={-1} className="flex-1 outline-none">
          {/* Inside the content, so that someone moving from landmark to landmark comes past them. The
              words are in the colour of text: the warning colour on its own tint is too faint to read. */}
          {status.data?.safeMode ? (
            <p role="note" className="flex items-center justify-center gap-2 bg-warn/15 px-4 py-2 text-center text-sm" data-testid="safe-mode-banner">
              <Icon name="shield" className="size-4 shrink-0 text-warn" />
              <span>
                <strong className="font-semibold">Safe mode is on.</strong> Files, download clients and media servers are not changed.
              </span>
            </p>
          ) : null}
          <Connection state={connection} />
          <div className="mx-auto w-full max-w-6xl px-4 pt-6 pb-28 sm:px-6 md:pb-10">
            <Outlet />
          </div>
        </main>
      </div>
      <BottomBar types={types} issues={issues} />
    </div>
  );
}

export interface SectionTab {
  to: NonNullable<LinkProps["to"]>;
  label: string;
  icon: string;
}

/** The pages of one section, as tabs across the top; they scroll sideways when they do not fit. */
export function SectionTabs({ label, tabs }: { label: string; tabs: SectionTab[] }) {
  const { pathname } = useLocation();
  const strip = useRef<HTMLElement>(null);
  // On a narrow screen the tab of the page being shown may be off to the side: bring it in.
  useEffect(() => {
    const current = strip.current?.querySelector<HTMLElement>('[data-status="active"]');
    if (current && typeof current.scrollIntoView === "function") current.scrollIntoView({ block: "nearest", inline: "center" });
  }, [pathname]);
  return (
    <nav ref={strip} aria-label={label} className="-mx-4 mb-6 overflow-x-auto border-b border-line px-4 sm:-mx-6 sm:px-6">
      <ul className="flex gap-1">
        {tabs.map((tab) => (
          <li key={tab.to}>
            <Link
              to={tab.to}
              className="flex min-h-11 items-center gap-2 border-b-2 border-transparent px-3 text-sm whitespace-nowrap text-ink-muted hover:text-ink data-[status=active]:border-accent data-[status=active]:text-ink"
            >
              <Icon name={tab.icon} className="size-4 shrink-0" />
              {tab.label}
            </Link>
          </li>
        ))}
      </ul>
    </nav>
  );
}
