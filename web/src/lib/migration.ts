// Reads for the importer of existing installs, and the words for what they hold. As in
// queries.ts, the first part of each key is the realtime resource name: `migration` is what a
// running import announces as it goes, `migrationRun` a run that ended.

import { queryOptions } from "@tanstack/react-query";
import { apiGet } from "./api";
import { withQuery } from "./queries";
import type {
  MigrationAccess,
  MigrationLiveSource,
  MigrationRunDetail,
  MigrationRunSummary,
  MigrationSourceApp,
  MigrationStatus,
} from "./shapes";
import { t } from "@/lib/i18n";

export const migrationStatusQuery = () =>
  queryOptions({
    queryKey: ["migration", "status"],
    queryFn: ({ signal }) =>
      apiGet<MigrationStatus>("/migration/status", signal),
  });

export const migrationLiveSourcesQuery = () =>
  queryOptions({
    queryKey: ["migration", "live"],
    queryFn: ({ signal }) =>
      apiGet<MigrationLiveSource[]>("/migration/live-source", signal),
    staleTime: Infinity,
  });

export const migrationRunsQuery = (limit = 50) =>
  queryOptions({
    queryKey: ["migrationRun", "list", limit],
    queryFn: ({ signal }) =>
      apiGet<MigrationRunSummary[]>(
        withQuery("/migration/run", { limit }),
        signal,
      ),
  });

export const migrationRunQuery = (id: number) =>
  queryOptions({
    queryKey: ["migrationRun", "one", id],
    queryFn: ({ signal }) =>
      apiGet<MigrationRunDetail>(`/migration/run/${id}`, signal),
  });

export const APP_LABEL: Record<MigrationSourceApp, string> = {
  radarr: t("Radarr"),
  sonarr: t("Sonarr"),
  lidarr: t("Lidarr"),
  prowlarr: t("Prowlarr"),
  bazarr: t("Bazarr"),
  jellyseerr: t("Jellyseerr"),
  overseerr: t("Overseerr"),
};

export const APP_HELP: Record<MigrationSourceApp, string> = {
  radarr: t(
    "Movies, their files, profiles, custom formats, indexers, download clients, lists, history and blocklist",
  ),
  sonarr: t(
    "Series, episodes, their files, profiles, release profiles, indexers, download clients, lists, history and blocklist",
  ),
  lidarr: t(
    "Artists, albums, tracks, their files, metadata profiles, indexers, download clients, lists, history and blocklist",
  ),
  prowlarr: t(
    "Indexers, proxies and app profiles; these take the place of the indexers the other installs have",
  ),
  bazarr: t(
    "Subtitle settings, language profiles, providers and the subtitle history of each file",
  ),
  jellyseerr: t(
    "Users and their permissions, requests, issues, request settings and media server connections",
  ),
  overseerr: t(
    "Users and their permissions, requests, issues, request settings and media server connections",
  ),
};

export const ACCESS_LABEL: Record<MigrationAccess, string> = {
  api: t("API"),
  sqlite: t("Database copy"),
};

export const RUN_STATUS_LABEL: Record<string, string> = {
  running: t("Running"),
  completed: t("Completed"),
  failed: t("Failed"),
  refused: t("Refused"),
};

/** An install as the form holds it before it becomes part of a plan. */
export interface SourceDraft {
  key: number;
  app: MigrationSourceApp;
  instance: string;
  /** How it is reached: its API by address and key, an entry of .env.live, or a database copy. */
  mode: "api" | "live" | "sqlite";
  url: string;
  apiKey: string;
  liveEnv: string;
  sqlitePath: string;
}

/** What is missing from a draft before it can be part of a plan; empty when nothing. */
/** The port each application listens on unless told otherwise. */
export const DEFAULT_PORT: Record<MigrationSourceApp, number> = {
  radarr: 7878,
  sonarr: 8989,
  lidarr: 8686,
  prowlarr: 9696,
  bazarr: 6767,
  jellyseerr: 5055,
  overseerr: 5055,
};

/** Whether the text is an address, with or without http:// or https://; without, Mediarr tries https and then http. */
export function isAddress(raw: string): boolean {
  const given = raw.trim();
  if (given === "" || /\s/.test(given)) return false;
  const schemed = /^[a-z][a-z0-9+.-]*:\/\//i.test(given);
  try {
    const url = new URL(schemed ? given : `https://${given}`);
    return (
      (url.protocol === "http:" || url.protocol === "https:") &&
      url.hostname !== ""
    );
  } catch {
    return false;
  }
}

export function draftProblem(draft: SourceDraft): string {
  if (draft.instance.length > 60 || !/^[A-Za-z0-9_-]*$/.test(draft.instance))
    return t(
      "The instance name is at most 60 letters, digits, dashes and underscores, such as 4k or anime.",
    );
  switch (draft.mode) {
    case "api":
      if (draft.url.trim() === "") return t("Give the install's address.");
      if (!isAddress(draft.url))
        return t("This is not an address, such as 192.168.0.10:{port}.", {
          port: DEFAULT_PORT[draft.app],
        });
      if (draft.apiKey.trim() === "") return t("The API key is needed.");
      return "";
    case "live":
      return draft.liveEnv === "" ? t("Choose an entry of .env.live.") : "";
    case "sqlite":
      return draft.sqlitePath.trim() === ""
        ? t("Give the path of the database copy.")
        : "";
  }
}

/** What a later import left as it is in Mediarr; an older run has none of it. */
export interface LeftAlone {
  unchanged?: number;
  leftRemoved?: number;
}

/** How a run's counts read in one line. */
export function runLine(run: MigrationRunSummary & LeftAlone): string {
  const parts = [
    t("{count} imported", { count: run.imported }),
    t("{count} merged", { count: run.merged }),
    t("{count} skipped", { count: run.skipped }),
  ];
  if (run.unchanged)
    parts.push(t("{count} unchanged", { count: run.unchanged }));
  if (run.leftRemoved)
    parts.push(t("{count} left removed", { count: run.leftRemoved }));
  if (run.failed > 0) parts.push(t("{count} failed", { count: run.failed }));
  return parts.join(", ");
}
