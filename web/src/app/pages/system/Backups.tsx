import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiUpload, urlBase } from "@/lib/api";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { backupsQuery, pendingRestoreQuery } from "@/lib/queries";
import type { BackupInfo, BackupKind, Command, RestoreOutcome } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { Icon } from "@/ui/Icon";
import { t } from "@/lib/i18n";

const KIND: Record<BackupKind, string> = { manual: t("By hand"), scheduled: t("On schedule"), update: t("Before an update") };
const REFRESH = ["backup", "command"];

export function BackupsPage() {
  const backups = useQuery(backupsQuery());
  const waiting = useQuery(pendingRestoreQuery());
  const [restoring, setRestoring] = useState<BackupInfo | null>(null);
  const [removing, setRemoving] = useState<BackupInfo | null>(null);
  const [restored, setRestored] = useState<RestoreOutcome | null>(null);
  const picker = useRef<HTMLInputElement>(null);

  const make = useAction(() => apiPost<Command>("/command", { name: "Backup", body: { kind: "manual" } }), {
    refresh: REFRESH,
    done: () => t("A backup is being made"),
    failed: t("The backup was not started."),
  });
  const upload = useAction((file: File) => apiUpload<BackupInfo>(`/backup?name=${encodeURIComponent(file.name)}`, file), {
    refresh: REFRESH,
    done: (backup) => t("{name} was uploaded", { name: backup.name }),
    failed: t("The file was not accepted."),
  });
  const remove = useAction((backup: BackupInfo) => apiDelete(`/backup/${backup.id}`), {
    refresh: REFRESH,
    done: (_, backup) => t("{name} was deleted", { name: backup.name }),
    failed: t("The backup was not deleted."),
    onDone: () => setRemoving(null),
  });
  const restore = useAction((backup: BackupInfo) => apiPost<RestoreOutcome>(`/backup/${backup.id}/restore`), {
    refresh: REFRESH,
    failed: t("The backup was not restored."),
    onDone: (outcome) => {
      setRestoring(null);
      setRestored(outcome);
    },
  });
  const giveUp = useAction(() => apiDelete<{ cancelled: boolean }>("/backup/restore"), {
    refresh: REFRESH,
    done: () => t("The restore was called off"),
    failed: t("The restore was not called off."),
  });

  const columns: Column<BackupInfo>[] = [
    { id: "name", header: t("Backup"), primary: true, cell: (backup) => <span className="wrap-anywhere">{backup.name}</span> },
    { id: "kind", header: t("Made"), cell: (backup) => <Badge>{KIND[backup.kind]}</Badge> },
    { id: "size", header: t("Size"), cell: (backup) => formatBytes(backup.size) },
    {
      id: "time",
      header: t("When"),
      cell: (backup) => (
        <time dateTime={backup.time} title={formatDateTime(backup.time)}>
          {formatRelative(backup.time)}
        </time>
      ),
    },
  ];

  return (
    <>
      {/* No banner means that no restore is waiting, so it must not also be what is shown before that is known. */}
      {waiting.data === null && !waiting.isError ? null : (
        <div className="mb-4">
          <QueryView query={waiting} loading={t("Looking for a restore that is waiting")} failure={t("Whether a restore is waiting for a restart could not be read.")} compact>
            {(pending) =>
              pending ? (
                <Banner
                  tone="warn"
                  title={t("A restore is waiting for a restart")}
                  testId="pending-restore"
                  action={
                    <Button busy={giveUp.isPending} onClick={() => giveUp.mutate(undefined)} className="self-center">
                      {t("Call it off")}
                    </Button>
                  }
                >
                  {t("The data from {backup} replaces the current data the next time Mediarr starts. Until then nothing has changed.", { backup: pending.backup })}
                </Banner>
              ) : null
            }
          </QueryView>
        </div>
      )}

      <div className="mb-4 flex flex-wrap justify-end gap-2">
        <input
          ref={picker}
          type="file"
          accept=".zip,application/zip"
          className="sr-only"
          tabIndex={-1}
          aria-label={t("Backup file to upload")}
          onChange={(event) => {
            const file = event.target.files?.[0];
            if (file) upload.mutate(file);
            // The same file can be chosen again after a refusal.
            event.target.value = "";
          }}
        />
        <Button icon="folder" busy={upload.isPending} onClick={() => picker.current?.click()}>
          {t("Upload a backup")}
        </Button>
        <Button variant="primary" icon="backup" busy={make.isPending} onClick={() => make.mutate(undefined)}>
          {t("Back up now")}
        </Button>
      </div>

      <QueryView query={backups} loading={t("Loading backups")} failure={t("The backups could not be listed.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="backup" title={t("No backups yet")}>
              {t("A backup holds the database and the configuration file. One is made on a schedule, and whenever you ask.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("Backups")}
              columns={columns}
              rows={list}
              rowKey={(backup) => backup.id}
              actions={(backup) => (
                <>
                  <a
                    href={`${urlBase()}/api/v1/backup/${backup.id}/download`}
                    download={backup.name}
                    className="inline-flex size-11 items-center justify-center rounded-lg text-ink hover:bg-surface-raised"
                    aria-label={t("Download {name}", { name: backup.name })}
                    title={t("Download {name}", { name: backup.name })}
                  >
                    <Icon name="download" />
                  </a>
                  <IconButton icon="restore" label={t("Restore {name}", { name: backup.name })} onClick={() => setRestoring(backup)} />
                  <IconButton icon="trash" label={t("Delete {name}", { name: backup.name })} onClick={() => setRemoving(backup)} />
                </>
              )}
            />
          )
        }
      </QueryView>

      <ConfirmDialog
        open={restoring !== null}
        title={t("Restore this backup?")}
        confirmLabel={t("Restore")}
        destructive
        busy={restore.isPending}
        onConfirm={() => restoring && restore.mutate(restoring)}
        onClose={() => setRestoring(null)}
      >
        {t("Everything in the database is replaced by what {name} holds, made {relative}. What changed since then is lost. Mediarr has to be restarted afterwards.", { name: restoring?.name, relative: restoring ? formatRelative(restoring.time) : "" })}
      </ConfirmDialog>
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete this backup?")}
        confirmLabel={t("Delete backup")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("{name} is deleted from the backup folder. This cannot be undone.", { name: removing?.name })}
      </ConfirmDialog>
      <Dialog
        open={restored !== null}
        title={restored?.pending ? t("Restart Mediarr to finish the restore") : t("Restored. Restart Mediarr now")}
        onClose={() => setRestored(null)}
        // Not "Close": the cross in the corner is called that, and two buttons of one name cannot be told apart by ear.
        footer={
          <Button variant="primary" onClick={() => setRestored(null)}>
            {t("Understood")}
          </Button>
        }
      >
        <p data-testid="restore-outcome">{restored?.message}</p>
      </Dialog>
    </>
  );
}
