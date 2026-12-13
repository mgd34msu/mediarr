// What the API sends, by the names its description gives them.

export interface ItemKind {
  id: string;
  label: string;
  plural: string;
  numbered: boolean;
}

export interface MediaTypeDescriptor {
  id: string;
  area: string;
  label: string;
  plural: string;
  titleLabel: string;
  titlePlural: string;
  icon: string;
  itemKinds: ItemKind[];
  defaultVersionName: string;
}

export interface SystemStatus {
  appName: string;
  version: string;
  safeMode: boolean;
  readOnlyServices: string[];
  startedAt: string;
  os: string;
  arch: string;
  databaseEngine: string;
  databaseVersion: string;
  dataDir: string;
  urlBase: string;
  mediaTypes: MediaTypeDescriptor[];
}

export type HealthLevel = "notice" | "warning" | "error";

export interface HealthIssue {
  source: string;
  level: HealthLevel;
  message: string;
}

export interface DiskSpace {
  path: string;
  label: string;
  freeSpace: number;
  totalSpace: number;
}

export interface Tag {
  id: number;
  label: string;
}

export interface TagDetail extends Tag {
  usage: Record<string, number[]>;
  usageCount: number;
}

export interface UnmappedFolder {
  name: string;
  path: string;
}

export interface RootFolder {
  id: number;
  mediaType: string;
  path: string;
  name: string;
  createdAt: string;
  accessible: boolean;
  freeSpace: number | null;
  totalSpace: number | null;
  unmappedFolders: UnmappedFolder[];
}

export type CommandStatus = "queued" | "started" | "completed" | "failed" | "cancelled" | "orphaned";

export interface Command {
  id: number;
  name: string;
  label: string;
  body: unknown;
  priority: "high" | "normal" | "low";
  status: CommandStatus;
  trigger: "manual" | "scheduled" | "system";
  queuedAt: string;
  startedAt: string | null;
  endedAt: string | null;
  durationMs: number | null;
  message: string | null;
}

export interface Task {
  name: string;
  label: string;
  intervalSecs: number;
  minIntervalSecs: number;
  lastExecution: string | null;
  lastStart: string | null;
  lastDurationMs: number | null;
  nextExecution: string | null;
}

export interface Version {
  id: number;
  titleId: number;
  name: string;
  position: number;
  profileId: number | null;
  rootFolderId: number | null;
  path: string;
  monitored: boolean;
  addedAt: string;
}

export interface Title {
  id: number;
  mediaType: string;
  foreignId: string;
  name: string;
  sortName: string;
  year: number | null;
  overview: string | null;
  data: unknown;
  addedAt: string;
  updatedAt: string;
  tags: number[];
  versions: Version[];
}

export interface Item {
  id: number;
  titleId: number;
  parentId: number | null;
  kind: string;
  number: number | null;
  name: string;
  foreignId: string | null;
  data: unknown;
  monitoredIn: number[];
}

export interface TitleDetail extends Title {
  items: Item[];
}

export interface Page<T> {
  page: number;
  pageSize: number;
  total: number;
  records: T[];
}

export type LogLevel = "trace" | "debug" | "info" | "warn" | "error";

export interface LogRecord {
  id: number;
  time: string;
  level: LogLevel;
  logger: string;
  message: string;
  fields: Record<string, unknown>;
}

export interface LogFile {
  name: string;
  size: number;
  modified: string;
}

export type BackupKind = "manual" | "scheduled" | "update";

export interface BackupInfo {
  id: number;
  name: string;
  kind: BackupKind;
  size: number;
  time: string;
}

export interface PendingRestore {
  backup: string;
  requestedAt: string;
}

export interface RestoreOutcome {
  backup: BackupInfo;
  engine: string;
  restartRequired: boolean;
  pending: boolean;
  message: string;
}
