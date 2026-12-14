// What the API sends, under the names the interface uses for it. Everything here is the
// generated description of the API (api-types.ts); nothing is written by hand.

import type * as Api from "./api-types";

export type {
  BlocklistItem,
  BlocklistRemoved,
  ClientField,
  ClientFieldOption,
  ClientScope,
  DownloadClientInput,
  DownloadClientKind,
  DownloadClientTest,
  DownloadClientView,
  DownloadHandling,
  DownloadItemStatus,
  DownloadProtocol,
  QueueItem,
  QueueSummary,
  RemotePathMapping,
  RemotePathMappingInput,
  StatusMessage,
  TestFailure,
  TrackedState,
  TrackedStatus,
  BackupDetail,
  BackupInfo,
  BackupKind,
  Command,
  DiskSpace,
  HealthIssue,
  Item,
  ItemKind,
  LogFile,
  LogLevel,
  LogRecord,
  MediaTypeDescriptor,
  Page,
  PendingRestore,
  RestoreOutcome,
  RootFolder,
  SystemStatus,
  Tag,
  TagDetail,
  Task,
  Title,
  TitleDetail,
  UnmappedFolder,
  Version,
} from "./api-types";

export type HealthLevel = Api.Level;
export type CommandStatus = Api.Status;
