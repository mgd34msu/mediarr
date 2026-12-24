import { useQuery, type UseQueryResult } from "@tanstack/react-query";
import { Link, type LinkProps, Outlet, useLocation } from "@tanstack/react-router";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { authStatusQuery, hasAny, useMe } from "@/lib/auth";
import { healthQuery, mediaTypesQuery, queueStatusQuery, settingsQuery, statusQuery } from "@/lib/queries";
import { keepDefaultUiSettings, setInstanceName, setUiSettings, type UiSettings, useInstanceName, useUiSettings } from "@/lib/uiSettings";
import { applyDefaultTheme } from "@/lib/theme";
import type { ConnectionState } from "@/lib/realtime";
import type { HealthIssue, MediaTypeDescriptor } from "@/lib/shapes";
import { keepKeyboard } from "@/lib/keepKeyboard";
import { chooseTheme, type Theme, useTheme } from "@/lib/theme";
import { useRealtimeSync } from "@/lib/useRealtimeSync";
import { Button, IconButton, Spinner } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Dialog } from "@/ui/Dialog";
import { Icon } from "@/ui/Icon";
import { useArrowKeys } from "@/ui/keys";
import { UserPicture } from "./components/UserPicture";
import { CommandActivity, Shortcuts } from "./ShellExtras";
import { locale, t, tn } from "@/lib/i18n";

// The phone's bottom bar has room for this many media areas between Home and More.
const AREAS_IN_BAR = 3;

const item =
  "flex items-center gap-3 rounded-lg px-3 text-ink-muted hover:bg-surface-raised hover:text-ink data-[status=active]:bg-surface-raised data-[status=active]:text-ink";
// In the sidebar: icon over a short label on a tablet, icon beside the label on a desktop. A
// window too low for all of them scrolls them; none gives up a part of its height.
const sideItem = cn(item, "min-h-11 shrink-0 py-2 md:flex-col md:gap-1 md:px-0 md:text-center md:text-xs md:tracking-tight md:hyphens-auto lg:flex-row lg:gap-3 lg:px-3 lg:text-start lg:text-sm lg:tracking-normal lg:hyphens-manual");
const barItem = "flex min-h-14 min-w-0 flex-1 flex-col items-center justify-center gap-0.5 px-1 text-xs text-ink-muted data-[status=active]:text-accent";
const sheetItem = cn(item, "min-h-12 text-base");

function worst(issues: HealthIssue[]): "error" | "warning" | null {
  if (issues.some((issue) => issue.level === "error")) return "error";
  return issues.some((issue) => issue.level === "warning") ? "warning" : null;
}

/** What is known of the system's health: its issues, or `null` when that could not be read. */
type Health = HealthIssue[] | null;

function HealthDot({ issues }: { issues: Health }) {
  if (issues === null) {
    // Not the same as nothing to report: say that it is not known.
    return (
      <span className="inline-flex min-w-5 items-center justify-center rounded-full border border-line px-1.5 text-xs font-semibold text-ink-muted" data-unknown="" data-testid="health-unknown">
        <span aria-hidden="true">?</span>
        <span className="sr-only">{t("health not known")}</span>
      </span>
    );
  }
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
        {tn("One health issue", "{count} health issues", count)}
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

/** Switches the theme. However many of these a page has, they show the same theme: it is the page's, not the button's. */
export function ThemeButton() {
  const theme = useTheme();
  const other: Theme = theme === "dark" ? "light" : "dark";
  const label = other === "dark" ? t("Switch to the dark theme") : t("Switch to the light theme");
  return <IconButton icon={theme === "dark" ? "sun" : "moon"} label={label} onClick={() => chooseTheme(other)} />;
}

/** Says that updates arrive as they happen, when the UI settings ask for it. */
function LiveBadge({ state }: { state: ConnectionState }) {
  const { showLiveBadge } = useUiSettings();
  if (!showLiveBadge || state !== "online") return null;
  return (
    <span className="inline-flex shrink-0 items-center gap-1 rounded-full bg-accent/15 px-2 py-0.5 text-xs font-semibold text-accent" data-testid="live-badge" title={t("Changes show as they happen")}>
      <span aria-hidden="true" className="size-1.5 rounded-full bg-accent" />
      {t("Live")}
    </span>
  );
}

function Connection({ state }: { state: ConnectionState }) {
  if (state !== "offline") return null;
  return (
    <p role="status" className="flex items-center justify-center gap-2 bg-warn/15 px-4 py-2 text-sm" data-testid="offline-notice">
      <Icon name="offline" className="size-4 shrink-0 text-warn" />
      {t("The connection to the server was lost. Trying again")}
    </p>
  );
}

/** The server was updated under this page: what it runs is the old interface. Reloading is left to the person, who may be in the middle of something. */
function Updated({ version }: { version: string | undefined }) {
  if (version === undefined) return null;
  return (
    <p role="status" className="flex flex-wrap items-center justify-center gap-3 bg-accent/15 px-4 py-2 text-center text-sm" data-testid="updated-notice">
      <span>{t("Mediarr is now version {version}. Reload the page to use it.", { version })}</span>
      <Button icon="refresh" onClick={() => window.location.reload()}>
        {t("Reload")}
      </Button>
    </p>
  );
}

/** The dot on an icon that says something needs attention, where there is no room for the count. */
function AttentionDot({ issues, className }: { issues: Health; className?: string }) {
  const level = issues === null ? null : worst(issues);
  if (issues !== null && !level) return null;
  return <span className={cn("absolute -top-1 -end-1.5 size-2.5 rounded-full", issues === null ? "border border-ink-muted bg-surface" : level === "error" ? "bg-danger" : "bg-warn", className)} />;
}

/** A place the navigation leads to, for those who may go there. */
interface NavLink {
  to: NonNullable<LinkProps["to"]>;
  label: string;
  icon: string;
  exact?: boolean;
  /** How many there are of what the place is about, when that is worth a glance: downloads in the queue. */
  count?: number;
}

/** The number beside a place in the navigation: at the end of its line, or beside its icon where that stands over the label. */
function NavCount({ count }: { count: number | undefined }) {
  if (!count) return null;
  return (
    <span className="ms-auto inline-flex min-w-5 items-center justify-center rounded-full bg-accent px-1.5 text-xs font-semibold text-on-accent md:absolute md:-top-1 md:start-full md:ms-0.5 md:w-max lg:static lg:ms-auto">
      {count > 99 ? "99+" : count}
    </span>
  );
}

/** What the signed-in user may reach: requesting for everyone, the rest by permission. */
function useNav(): { requesting: NavLink[]; managing: NavLink[]; admin: boolean } {
  const me = useMe();
  const permissions = me.user.permissions;
  const admin = hasAny(permissions, "MANAGE_SETTINGS");
  const queue = useQuery({ ...queueStatusQuery(), enabled: admin });
  const requesting: NavLink[] = [];
  if (admin) requesting.push({ to: "/", label: t("Home"), icon: "home", exact: true });
  requesting.push({ to: admin ? "/discover" : "/", label: t("Discover"), icon: "compass", exact: true });
  requesting.push({ to: "/requests", label: t("Requests"), icon: "inbox" });
  if (hasAny(permissions, "VIEW_ISSUES", "CREATE_ISSUES", "MANAGE_ISSUES")) requesting.push({ to: "/issues", label: t("Issues"), icon: "flag" });
  const managing: NavLink[] = [];
  if (hasAny(permissions, "MANAGE_USERS")) managing.push({ to: "/users", label: t("Users"), icon: "users" });
  if (admin) {
    managing.push({ to: "/calendar", label: t("Calendar"), icon: "history" });
    managing.push({ to: "/wanted", label: t("Wanted"), icon: "search" });
    managing.push({ to: "/activity", label: t("Activity"), icon: "download", ...(queue.data ? { count: queue.data.total } : {}) });
    managing.push({ to: "/indexers", label: t("Indexers"), icon: "indexer" });
  }
  return { requesting, managing, admin };
}

/** The signed-in user, leading to their account. */
function Me({ compact = false, onClick }: { compact?: boolean; onClick?: () => void }) {
  const me = useMe();
  return (
    <Link to="/profile" className={compact ? sideItem : sheetItem} {...(onClick ? { onClick } : {})}>
      <UserPicture src={me.user.avatar} className="size-6">
        <Icon name="user" />
      </UserPicture>
      <span className="max-w-full truncate">{me.user.displayName}</span>
    </Link>
  );
}

/** The media types the navigation leads to: the list, or why there is none to show yet. */
type Areas = { types: MediaTypeDescriptor[]; state: "known" | "loading" | "failed" };

/** Stands where the media types would be in the navigation while they are not known. */
function AreasUnknown({ state, className }: { state: "loading" | "failed"; className: string }) {
  if (state === "loading") {
    return (
      <span role="status" data-loading="" className={className}>
        <Spinner className="shrink-0" />
        <span>
          {t("Loading")}<span className="sr-only">{" "}{t("the media types")}</span>
        </span>
      </span>
    );
  }
  return (
    <span className={className} data-unknown="" data-testid="areas-unknown">
      <Icon name="warning" className="size-5 shrink-0 text-danger" />
      <span>
        {t("Not loaded")}<span className="sr-only">{t(": the media types")}</span>
      </span>
    </span>
  );
}

/** A turning mark for what the frame of the page is still reading; words for those who do not see it. */
function ShellLoading({ what }: { what: string[] }) {
  if (what.length === 0) return null;
  return (
    <span role="status" data-loading="" className="inline-flex size-11 shrink-0 items-center justify-center text-ink-muted" data-testid="shell-loading">
      <Spinner />
      <span className="sr-only">{t("Loading {what}", { what: new Intl.ListFormat(locale()).format(what) })}</span>
    </span>
  );
}

function Sidebar({ areas, issues, version, loading }: { areas: Areas; issues: Health; version: string | undefined; loading: string[] }) {
  const nav = useNav();
  const instanceName = useInstanceName();
  // The library is for those who manage it: its figures and every action in it are theirs alone.
  const types = nav.admin ? areas.types : [];
  const arrows = useArrowKeys("vertical");
  return (
    <nav ref={arrows} aria-label={t("Main")} className="sticky top-0 hidden h-dvh shrink-0 flex-col border-e border-line bg-surface md:flex md:w-24 lg:w-60">
      <div className="flex h-16 items-center gap-2 px-4 md:justify-center lg:justify-start">
        <Icon name="library" className="size-6 shrink-0 text-accent" />
        <span className="text-lg font-semibold md:hidden lg:inline">{instanceName}</span>
      </div>
      <div className="flex flex-1 flex-col gap-1 overflow-y-auto p-2 md:px-1 lg:px-2">
        {nav.requesting.map((link) => (
          <Link key={link.label} to={link.to} activeOptions={{ exact: link.exact ?? false }} className={sideItem}>
            <Icon name={link.icon} />
            {link.label}
          </Link>
        ))}
        {types.length > 0 || (nav.admin && areas.state !== "known") ? <div className="my-2 border-t border-line" /> : null}
        {types.map((type) => (
          <AreaLink key={type.id} type={type} className={sideItem}>
            <Icon name={type.icon} />
            <span className="max-w-full truncate">{type.plural}</span>
          </AreaLink>
        ))}
        {nav.admin && areas.state !== "known" ? <AreasUnknown state={areas.state} className={cn(sideItem, "hover:bg-transparent hover:text-ink-muted")} /> : null}
        {nav.managing.length > 0 || nav.admin ? <div className="my-2 border-t border-line" /> : null}
        {nav.managing.map((link) => (
          <Link key={link.label} to={link.to} className={sideItem}>
            <span className="relative">
              <Icon name={link.icon} />
              <span className="lg:hidden">
                <NavCount count={link.count} />
              </span>
            </span>
            {link.label}
            {link.count ? (
              <span className="hidden lg:contents">
                <NavCount count={link.count} />
                <span className="sr-only">{t("{count} in the queue", { count: link.count })}</span>
              </span>
            ) : null}
          </Link>
        ))}
        {nav.admin ? (
          <>
            <Link to="/system" className={sideItem}>
              <span className="relative">
                <Icon name="system" />
                {/* Beside the label where there is room for it, on the icon where there is not. */}
                <AttentionDot issues={issues} className="lg:hidden" />
              </span>
              <span className="flex items-center gap-2">
                {t("System")}
                <span className="md:sr-only lg:not-sr-only">
                  <HealthDot issues={issues} />
                </span>
              </span>
            </Link>
            <Link to="/settings" className={sideItem}>
              <Icon name="settings" />
              {t("Settings")}
            </Link>
          </>
        ) : null}
      </div>
      {nav.admin ? (
        // No room of its own while nothing runs, when it holds only what is said of commands that ended.
        <div className="border-t border-line p-2 not-has-[>button]:border-t-0 not-has-[>button]:p-0">
          <CommandActivity className="w-full justify-center lg:justify-start" />
        </div>
      ) : null}
      <div className="border-t border-line p-2">
        <Me compact />
      </div>
      <div className="flex items-center justify-between gap-2 border-t border-line p-2 md:flex-col lg:flex-row">
        <span className="min-w-0 px-2 text-xs text-ink-muted md:hidden lg:inline">{version ? t("Version {version}", { version }) : ""}</span>
        <ShellLoading what={loading} />
        <ThemeButton />
      </div>
    </nav>
  );
}

function BottomBar({ areas, issues }: { areas: Areas; issues: Health }) {
  const [open, setOpen] = useState(false);
  const nav = useNav();
  const types = nav.admin ? areas.types : [];
  // Room for four between the edges, More included.
  const inBar = nav.requesting.slice(0, 3);
  const rest = nav.requesting.slice(3);
  const shownTypes = types.slice(0, Math.max(0, AREAS_IN_BAR - inBar.length));
  const restTypes = types.slice(shownTypes.length);
  const close = () => setOpen(false);
  const barArrows = useArrowKeys("horizontal");
  const sheetArrows = useArrowKeys("vertical");
  return (
    <>
      <nav ref={barArrows} aria-label={t("Main")} className="fixed inset-x-0 bottom-0 z-40 flex border-t border-line bg-surface/95 pb-[env(safe-area-inset-bottom)] backdrop-blur md:hidden">
        {inBar.map((link) => (
          <Link key={link.label} to={link.to} activeOptions={{ exact: link.exact ?? false }} className={barItem}>
            <Icon name={link.icon} />
            {link.label}
          </Link>
        ))}
        {shownTypes.map((type) => (
          <AreaLink key={type.id} type={type} className={barItem}>
            <Icon name={type.icon} />
            <span className="max-w-full truncate">{type.plural}</span>
          </AreaLink>
        ))}
        {nav.admin && areas.state !== "known" && inBar.length < AREAS_IN_BAR ? <AreasUnknown state={areas.state} className={barItem} /> : null}
        <button type="button" className={barItem} aria-haspopup="dialog" onClick={() => setOpen(true)}>
          <span className="relative">
            <Icon name="menu" />
            {nav.admin ? <AttentionDot issues={issues} /> : null}
          </span>
          {t("More")}
        </button>
      </nav>
      <Dialog open={open} title={t("More")} onClose={close}>
        <nav ref={sheetArrows} aria-label={t("More")} className="flex flex-col gap-1">
          {rest.map((link) => (
            <Link key={link.label} to={link.to} className={sheetItem} onClick={close}>
              <Icon name={link.icon} />
              {link.label}
            </Link>
          ))}
          {restTypes.map((type) => (
            <AreaLink key={type.id} type={type} className={sheetItem} onClick={close}>
              <Icon name={type.icon} />
              {type.plural}
            </AreaLink>
          ))}
          {nav.managing.map((link) => (
            <Link key={link.label} to={link.to} className={sheetItem} onClick={close}>
              <Icon name={link.icon} />
              {link.label}
              <NavCount count={link.count} />
            </Link>
          ))}
          {nav.admin ? (
            <>
              <Link to="/system" className={sheetItem} onClick={close}>
                <Icon name="system" />
                {t("System")}{" "}<HealthDot issues={issues} />
              </Link>
              <Link to="/settings" className={sheetItem} onClick={close}>
                <Icon name="settings" />
                {t("Settings")}
              </Link>
            </>
          ) : null}
          <div className="my-1 border-t border-line" />
          <Me onClick={close} />
        </nav>
      </Dialog>
    </>
  );
}

/** One of the reads the frame itself makes, with what to say about it. */
interface ShellRead {
  query: UseQueryResult<unknown>;
  /** What it is, as in "Loading the media types". */
  what: string;
  /** Said when it failed and there is nothing from before: what the page cannot know now. */
  unknown: string;
  /** Said when it failed but an earlier answer is still shown. */
  kept: string;
}

/**
 * Says which of the frame's own reads failed, what that leaves unknown, and offers to try
 * again. Without this the frame would look the same as when all is well: a shorter
 * navigation, no safe mode banner, no health count.
 */
function ShellProblems({ reads }: { reads: ShellRead[] }) {
  const failed = reads.filter((read) => read.query.isError);
  if (failed.length === 0) return null;
  const busy = failed.some((read) => read.query.isFetching);
  return (
    <div role="alert" className="flex flex-wrap items-center justify-center gap-x-4 gap-y-2 border-b border-danger/40 bg-danger/10 px-4 py-3 text-sm" data-testid="shell-problems">
      <Icon name="warning" className="size-5 shrink-0 text-danger" />
      <ul className="min-w-0 flex-1 basis-60">
        {failed.map((read) => (
          <li key={read.what}>
            <strong className="font-semibold">{read.query.data === undefined ? read.unknown : read.kept}</strong> {read.query.error?.message}
          </li>
        ))}
      </ul>
      <Button
        icon="refresh"
        busy={busy}
        onClick={() => {
          for (const read of failed) void read.query.refetch();
        }}
      >
        {t("Try again")}
      </Button>
    </div>
  );
}

/** The frame around every page: navigation, and what is true wherever one is. */
export function Shell() {
  const { state: connection, updatedTo } = useRealtimeSync();
  const me = useMe();
  const admin = hasAny(me.user.permissions, "MANAGE_SETTINGS");
  const status = useQuery(statusQuery());
  const auth = useQuery(authStatusQuery());
  const ui = useQuery(settingsQuery<UiSettings>("ui"));
  const instanceName = useInstanceName();
  // The frame writes times too, such as when a running command started.
  useUiSettings();
  const emailMissing = auth.data?.userEmailRequired === true && !me.user.email;
  useEffect(() => {
    if (ui.data) {
      setUiSettings(ui.data);
      applyDefaultTheme(ui.data.theme);
    }
  }, [ui.data]);
  useEffect(() => {
    if (ui.isError) keepDefaultUiSettings();
  }, [ui.isError]);
  useEffect(() => {
    if (status.data?.instanceName) setInstanceName(status.data.instanceName);
  }, [status.data?.instanceName]);
  const mediaTypes = useQuery(mediaTypesQuery());
  const health = useQuery({ ...healthQuery(), enabled: admin });
  const areas: Areas = { types: mediaTypes.data ?? [], state: mediaTypes.data !== undefined ? "known" : mediaTypes.isError ? "failed" : "loading" };
  // No answer is not the answer "nothing to report".
  const issues: Health = health.data ?? (health.isError ? null : []);
  const allReads: ShellRead[] = [
    {
      query: mediaTypes,
      what: t("the media types"),
      unknown: t("The media types could not be loaded: the navigation is without them."),
      kept: t("The media types could not be loaded again: the navigation shows them as they were."),
    },
    {
      query: status,
      what: t("the status of the server"),
      unknown: t("The status of the server could not be read: it is not known whether safe mode is on."),
      kept: t("The status of the server could not be read again: safe mode is shown as it was."),
    },
    {
      query: health,
      what: t("the health of the system"),
      unknown: t("The health of the system could not be read: it is not known whether something needs attention."),
      kept: t("The health of the system could not be read again: what is shown of it is from before."),
    },
  ];
  // Only an administrator is told about the health of the system.
  const reads = allReads.filter((read) => admin || read.query !== health);
  // The navigation says for itself that the media types are loading.
  const loading = reads.filter((read) => read.query !== mediaTypes && read.query.data === undefined && !read.query.isError).map((read) => read.what);

  // After moving to another page, reading starts at its content, not back at the navigation.
  const { pathname } = useLocation();
  const content = useRef<HTMLElement>(null);
  const arrivedAt = useRef(pathname);
  useEffect(() => {
    if (arrivedAt.current === pathname) return;
    arrivedAt.current = pathname;
    content.current?.focus({ preventScroll: true });
  }, [pathname]);
  // And when what had the keyboard is taken away, the keyboard comes back to the content.
  useEffect(() => keepKeyboard(() => content.current), []);

  return (
    <div className="flex min-h-dvh flex-col md:flex-row">
      <a href="#content" className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:start-2 focus:z-50 focus:rounded-lg focus:bg-accent focus:px-4 focus:py-2 focus:text-on-accent">
        {t("Skip to the content")}
      </a>
      <Sidebar areas={areas} issues={issues} version={status.data?.version} loading={loading} />
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex min-h-14 shrink-0 flex-wrap items-center justify-between gap-x-2 border-b border-line bg-surface pe-2 ps-4 md:hidden">
          <span className="flex max-w-full items-center gap-2 text-lg font-semibold">
            <Icon name="library" className="size-6 shrink-0 text-accent" />
            <span className="min-w-0 truncate">{instanceName}</span>
            <LiveBadge state={connection} />
          </span>
          {/* On a line of its own only where the words are too large for one. */}
          <span className="flex flex-1 basis-28 items-center justify-end gap-2">
            {admin ? <CommandActivity className="px-2" /> : null}
            <ShellLoading what={loading} />
            <ThemeButton />
          </span>
        </header>
        <main id="content" ref={content} tabIndex={-1} className="flex-1 outline-none">
          {/* Inside the content, so that someone moving from landmark to landmark comes past them. The
              words are in the colour of text: the warning colour on its own tint is too faint to read. */}
          <ShellProblems reads={reads} />
          {emailMissing ? (
            <p role="note" className="flex flex-wrap items-center justify-center gap-2 bg-accent/15 px-4 py-2 text-center text-sm">
              <Icon name="info" className="size-4 shrink-0 text-accent" />
              <span>{t("This installation asks every user for an email address.")}</span>
              <Link to="/profile" className="font-medium text-accent underline">
                {t("Add yours in your profile")}
              </Link>
            </p>
          ) : null}
          {status.data?.safeMode ? (
            <p role="note" className="flex items-center justify-center gap-2 bg-warn/15 px-4 py-2 text-center text-sm" data-testid="safe-mode-banner">
              <Icon name="shield" className="size-4 shrink-0 text-warn" />
              <span>
                <strong className="font-semibold">{t("Safe mode is on.")}</strong>{" "}{t("Files, download clients and media servers are not changed.")}
              </span>
            </p>
          ) : null}
          <Connection state={connection} />
          <Updated version={updatedTo} />
          <div className="mx-auto w-full max-w-6xl px-4 pt-6 pb-28 sm:px-6 md:pb-10" data-testid="page">
            <Outlet />
          </div>
        </main>
      </div>
      <BottomBar areas={areas} issues={issues} />
      <Shortcuts admin={admin} areas={admin ? areas.types : []} />
    </div>
  );
}

export interface SectionTab {
  to: NonNullable<LinkProps["to"]>;
  label: string;
  icon: string;
}

/** The pages of one section, as tabs that wrap onto as many rows as they need: every one is in sight, a long name on several lines. */
export function SectionTabs({ label, tabs }: { label: string; tabs: SectionTab[] }) {
  return (
    <nav aria-label={label} className="mb-6 border-b border-line pb-4">
      <ul className="flex flex-wrap gap-2">
        {tabs.map((tab) => (
          <li key={tab.to} className="max-w-full">
            <Link
              to={tab.to}
              className="flex min-h-10 items-center gap-2 rounded-lg border border-line bg-surface px-3 py-1 text-sm text-ink-muted hover:border-ink-muted hover:text-ink data-[status=active]:border-accent data-[status=active]:bg-accent data-[status=active]:text-on-accent"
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
