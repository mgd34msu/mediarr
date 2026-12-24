import { Outlet, useLocation } from "@tanstack/react-router";
import { useCan } from "@/lib/auth";
import { usePageTitle } from "@/lib/usePageTitle";
import { PageHeader } from "@/ui/PageHeader";
import { type SectionTab, SectionTabs } from "./Shell";
import { t } from "@/lib/i18n";

const SYSTEM: SectionTab[] = [
  { to: "/system/status", label: t("Status"), icon: "info" },
  { to: "/system/health", label: t("Health"), icon: "health" },
  { to: "/system/tasks", label: t("Tasks"), icon: "tasks" },
  { to: "/system/queue", label: t("Queue"), icon: "queue" },
  {
    to: "/system/subtitle-providers",
    label: t("Subtitle providers"),
    icon: "server",
  },
  { to: "/system/logs", label: t("Logs"), icon: "logs" },
  { to: "/system/parse", label: t("Parse"), icon: "search" },
  { to: "/system/backups", label: t("Backups"), icon: "backup" },
  { to: "/system/updates", label: t("Updates"), icon: "restore" },
];

const INDEXERS: SectionTab[] = [
  { to: "/indexers/list", label: t("Indexers"), icon: "indexer" },
  { to: "/indexers/search", label: t("Search"), icon: "search" },
  { to: "/indexers/stats", label: t("Statistics"), icon: "stats" },
  { to: "/indexers/history", label: t("History"), icon: "history" },
  { to: "/indexers/proxies", label: t("Proxies"), icon: "shield" },
  { to: "/indexers/profiles", label: t("App profiles"), icon: "tasks" },
  { to: "/indexers/settings", label: t("Settings"), icon: "settings" },
];

const SETTINGS: SectionTab[] = [
  {
    to: "/settings/migration",
    label: t("Migrate from arr apps"),
    icon: "restore",
  },
  { to: "/settings/general", label: t("General"), icon: "settings" },
  { to: "/settings/ui", label: t("Interface"), icon: "settings" },
  {
    to: "/settings/media-management",
    label: t("Media management"),
    icon: "folder",
  },
  { to: "/settings/profiles", label: t("Profiles"), icon: "tasks" },
  { to: "/settings/quality", label: t("Quality"), icon: "stats" },
  { to: "/settings/custom-formats", label: t("Custom formats"), icon: "edit" },
  { to: "/settings/root-folders", label: t("Root folders"), icon: "folder" },
  {
    to: "/settings/download-clients",
    label: t("Download clients"),
    icon: "download",
  },
  { to: "/settings/connect", label: t("Connect"), icon: "indexer" },
  { to: "/settings/import-lists", label: t("Import lists"), icon: "library" },
  {
    to: "/settings/remote-path-mappings",
    label: t("Remote path mappings"),
    icon: "folder",
  },
  { to: "/settings/tags", label: t("Tags"), icon: "tag" },
  { to: "/settings/metadata", label: t("Metadata"), icon: "library" },
  { to: "/settings/media-servers", label: t("Media servers"), icon: "server" },
  { to: "/settings/subtitles", label: t("Subtitles"), icon: "logs" },
  { to: "/settings/users", label: t("Users"), icon: "users" },
  { to: "/settings/trash-guides", label: t("TRaSH Guides"), icon: "star" },
  { to: "/settings/maintenance", label: t("Maintenance rules"), icon: "tasks" },
];

const ACTIVITY: SectionTab[] = [
  { to: "/activity/queue", label: t("Queue"), icon: "download" },
  { to: "/activity/history", label: t("History"), icon: "history" },
  { to: "/activity/blocklist", label: t("Blocklist"), icon: "shield" },
  { to: "/activity/subtitles", label: t("Subtitle history"), icon: "history" },
];

const WANTED: SectionTab[] = [
  { to: "/wanted/missing", label: t("Missing"), icon: "search" },
  { to: "/wanted/cutoff", label: t("Cutoff unmet"), icon: "stats" },
  { to: "/wanted/subtitles", label: t("Subtitles"), icon: "logs" },
  { to: "/wanted/manual-import", label: t("Manual import"), icon: "folder" },
];

function Section({
  title,
  tabs,
  icon,
}: {
  title: string;
  tabs: SectionTab[];
  icon: string;
}) {
  const { pathname } = useLocation();
  const current = tabs.find(
    (tab) => pathname === tab.to || pathname.startsWith(`${tab.to}/`),
  );
  usePageTitle(current?.label, title);
  return (
    <>
      <PageHeader title={title} icon={icon} />
      <SectionTabs label={t("{title} pages", { title })} tabs={tabs} />
      <Outlet />
    </>
  );
}

/** What the server answers only administrators about, not everyone who manages settings. */
const ADMIN_ONLY = ["/system/backups", "/system/updates"];

export function SystemSection() {
  const can = useCan();
  const tabs = can("ADMIN") ? SYSTEM : SYSTEM.filter((tab) => !ADMIN_ONLY.includes(tab.to));
  return <Section title={t("System")} icon="system" tabs={tabs} />;
}
export const IndexersSection = () => (
  <Section title={t("Indexers")} icon="indexer" tabs={INDEXERS} />
);
export const SettingsSection = () => (
  <Section title={t("Settings")} icon="settings" tabs={SETTINGS} />
);
export const ActivitySection = () => (
  <Section title={t("Activity")} icon="download" tabs={ACTIVITY} />
);
export const WantedSection = () => (
  <Section title={t("Wanted")} icon="search" tabs={WANTED} />
);
