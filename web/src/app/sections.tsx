import { Outlet, useLocation } from "@tanstack/react-router";
import { usePageTitle } from "@/lib/usePageTitle";
import { PageHeader } from "@/ui/PageHeader";
import { type SectionTab, SectionTabs } from "./Shell";

const SYSTEM: SectionTab[] = [
  { to: "/system/status", label: "Status", icon: "info" },
  { to: "/system/health", label: "Health", icon: "health" },
  { to: "/system/tasks", label: "Tasks", icon: "tasks" },
  { to: "/system/queue", label: "Queue", icon: "queue" },
  { to: "/system/logs", label: "Logs", icon: "logs" },
  { to: "/system/backups", label: "Backups", icon: "backup" },
];

const SETTINGS: SectionTab[] = [
  { to: "/settings/general", label: "General", icon: "settings" },
  { to: "/settings/root-folders", label: "Root folders", icon: "folder" },
  { to: "/settings/download-clients", label: "Download clients", icon: "download" },
  { to: "/settings/remote-path-mappings", label: "Remote path mappings", icon: "folder" },
  { to: "/settings/tags", label: "Tags", icon: "tag" },
  { to: "/settings/metadata", label: "Metadata", icon: "library" },
];

const ACTIVITY: SectionTab[] = [
  { to: "/activity/queue", label: "Queue", icon: "download" },
  { to: "/activity/blocklist", label: "Blocklist", icon: "shield" },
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
export const SettingsSection = () => <Section title="Settings" tabs={SETTINGS} />;
export const ActivitySection = () => <Section title="Activity" tabs={ACTIVITY} />;
