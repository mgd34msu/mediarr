import { Outlet, useLocation } from "@tanstack/react-router";
import { usePageTitle } from "@/lib/usePageTitle";
import { PageHeader } from "@/ui/PageHeader";
import { type SectionTab, SectionTabs } from "./Shell";

const SYSTEM: SectionTab[] = [
  { to: "/system/status", label: "Status", icon: "info" },
  { to: "/system/health", label: "Health", icon: "health" },
  { to: "/system/tasks", label: "Tasks", icon: "tasks" },
  { to: "/system/queue", label: "Queue", icon: "queue" },
  { to: "/system/subtitle-providers", label: "Subtitle providers", icon: "server" },
  { to: "/system/logs", label: "Logs", icon: "logs" },
  { to: "/system/parse", label: "Parse", icon: "search" },
  { to: "/system/backups", label: "Backups", icon: "backup" },
  { to: "/system/updates", label: "Updates", icon: "restore" },
];

const INDEXERS: SectionTab[] = [
  { to: "/indexers/list", label: "Indexers", icon: "indexer" },
  { to: "/indexers/search", label: "Search", icon: "search" },
  { to: "/indexers/stats", label: "Statistics", icon: "stats" },
  { to: "/indexers/history", label: "History", icon: "history" },
  { to: "/indexers/proxies", label: "Proxies", icon: "shield" },
  { to: "/indexers/profiles", label: "App profiles", icon: "tasks" },
  { to: "/indexers/settings", label: "Settings", icon: "settings" },
];

const SETTINGS: SectionTab[] = [
  { to: "/settings/general", label: "General", icon: "settings" },
  { to: "/settings/ui", label: "Interface", icon: "settings" },
  { to: "/settings/media-management", label: "Media management", icon: "folder" },
  { to: "/settings/profiles", label: "Profiles", icon: "tasks" },
  { to: "/settings/quality", label: "Quality", icon: "stats" },
  { to: "/settings/custom-formats", label: "Custom formats", icon: "edit" },
  { to: "/settings/root-folders", label: "Root folders", icon: "folder" },
  { to: "/settings/download-clients", label: "Download clients", icon: "download" },
  { to: "/settings/connect", label: "Connect", icon: "indexer" },
  { to: "/settings/import-lists", label: "Import lists", icon: "library" },
  { to: "/settings/remote-path-mappings", label: "Remote path mappings", icon: "folder" },
  { to: "/settings/tags", label: "Tags", icon: "tag" },
  { to: "/settings/metadata", label: "Metadata", icon: "library" },
  { to: "/settings/media-servers", label: "Media servers", icon: "server" },
  { to: "/settings/subtitles", label: "Subtitles", icon: "logs" },
  { to: "/settings/users", label: "Users", icon: "users" },
  { to: "/settings/trash-guides", label: "TRaSH Guides", icon: "star" },
  { to: "/settings/maintenance", label: "Maintenance rules", icon: "tasks" },
];

const ACTIVITY: SectionTab[] = [
  { to: "/activity/queue", label: "Queue", icon: "download" },
  { to: "/activity/history", label: "History", icon: "history" },
  { to: "/activity/blocklist", label: "Blocklist", icon: "shield" },
  { to: "/activity/subtitles", label: "Subtitle history", icon: "history" },
];

const WANTED: SectionTab[] = [
  { to: "/wanted/missing", label: "Missing", icon: "search" },
  { to: "/wanted/cutoff", label: "Cutoff unmet", icon: "stats" },
  { to: "/wanted/subtitles", label: "Subtitles", icon: "logs" },
  { to: "/wanted/manual-import", label: "Manual import", icon: "folder" },
];

function Section({ title, tabs }: { title: string; tabs: SectionTab[] }) {
  const { pathname } = useLocation();
  const current = tabs.find((tab) => pathname === tab.to || pathname.startsWith(`${tab.to}/`));
  usePageTitle(current?.label, title);
  return (
    <>
      <PageHeader title={title} />
      <SectionTabs label={`${title} pages`} tabs={tabs} />
      <Outlet />
    </>
  );
}

export const SystemSection = () => <Section title="System" tabs={SYSTEM} />;
export const IndexersSection = () => <Section title="Indexers" tabs={INDEXERS} />;
export const SettingsSection = () => <Section title="Settings" tabs={SETTINGS} />;
export const ActivitySection = () => <Section title="Activity" tabs={ACTIVITY} />;
export const WantedSection = () => <Section title="Wanted" tabs={WANTED} />;
