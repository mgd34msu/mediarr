import { LoadedSection } from "@/app/pages/settings/General";

/** The settings of the indexer service, and the proxy every request goes through. */
export function IndexerSettingsPage() {
  return (
    <div className="flex flex-col gap-10">
      <LoadedSection name="indexers" />
      <LoadedSection name="proxy" />
    </div>
  );
}
