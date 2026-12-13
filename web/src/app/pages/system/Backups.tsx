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

const KIND: Record<BackupKind, string> = { manual: "By hand", scheduled: "On schedule", update: "Before an update" };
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
    done: () => "A backup is being made",
    failed: "The backup was not started.",
  });
  const upload = useAction((file: File) => apiUpload<BackupInfo>(`/backup?name=${encodeURIComponent(file.name)}`, file), {
    refresh: REFRESH,
    done: (backup) => `${backup.name} was uploaded`,
    failed: "The file was not accepted.",
  });
  const remove = useAction((backup: BackupInfo) => apiDelete(`/backup/${backup.id}`), {
    refresh: REFRESH,
    done: (_, backup) => `${backup.name} was deleted`,
    failed: "The backup was not deleted.",
    onDone: () => setRemoving(null),
  });
  const restore = useAction((backup: BackupInfo) => apiPost<RestoreOutcome>(`/backup/${backup.id}/restore`), {
    refresh: REFRESH,
    failed: "The backup was not restored.",
    onDone: (outcome) => {
      setRestoring(null);
      setRestored(outcome);
    },
  });
  const giveUp = useAction(() => apiDelete<{ cancelled: boolean }>("/backup/restore"), {
    refresh: REFRESH,
    done: () => "The restore was called off",
    failed: "The restore was not called off.",
  });

  const columns: Column<BackupInfo>[] = [
    { id: "name", header: "Backup", primary: true, cell: (backup) => <span className="wrap-anywhere">{backup.name}</span> },
    { id: "kind", header: "Made", cell: (backup) => <Badge>{KIND[backup.kind]}</Badge> },
    { id: "size", header: "Size", cell: (backup) => formatBytes(backup.size) },
    {
      id: "time",
      header: "When",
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
          <QueryView query={waiting} loading="Looking for a restore that is waiting" failure="Whether a restore is waiting for a restart could not be read." compact>
            {(pending) =>
              pending ? (
                <Banner
                  tone="warn"
                  title="A restore is waiting for a restart"
                  testId="pending-restore"
                  action={
                    <Button busy={giveUp.isPending} onClick={() => giveUp.mutate(undefined)} className="self-center">
                      Call it off
                    </Button>
                  }
                >
                  The data from {pending.backup} replaces the current data the next time Mediarr starts. Until then nothing has changed.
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
          aria-label="Backup file to upload"
          onChange={(event) => {
            const file = event.target.files?.[0];
            if (file) upload.mutate(file);
            // The same file can be chosen again after a refusal.
            event.target.value = "";
          }}
        />
        <Button icon="folder" busy={upload.isPending} onClick={() => picker.current?.click()}>
          Upload a backup
        </Button>
        <Button variant="primary" icon="backup" busy={make.isPending} onClick={() => make.mutate(undefined)}>
          Back up now
        </Button>
      </div>

      <QueryView query={backups} loading="Loading backups" failure="The backups could not be listed.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="backup" title="No backups yet">
              A backup holds the database and the configuration file. One is made on a schedule, and whenever you ask.
            </EmptyState>
          ) : (
            <DataList
              label="Backups"
              columns={columns}
              rows={list}
              rowKey={(backup) => backup.id}
              actions={(backup) => (
                <>
                  <a
                    href={`${urlBase()}/api/v1/backup/${backup.id}/download`}
                    download={backup.name}
                    className="inline-flex size-11 items-center justify-center rounded-lg text-ink hover:bg-surface-raised"
                    aria-label={`Download ${backup.name}`}
                    title={`Download ${backup.name}`}
                  >
                    <Icon name="download" />
                  </a>
                  <IconButton icon="restore" label={`Restore ${backup.name}`} onClick={() => setRestoring(backup)} />
                  <IconButton icon="trash" label={`Delete ${backup.name}`} onClick={() => setRemoving(backup)} />
                </>
              )}
            />
          )
        }
      </QueryView>

      <ConfirmDialog
        open={restoring !== null}
        title="Restore this backup?"
        confirmLabel="Restore"
        destructive
        busy={restore.isPending}
        onConfirm={() => restoring && restore.mutate(restoring)}
        onClose={() => setRestoring(null)}
      >
        Everything in the database is replaced by what {restoring?.name} holds, made {restoring ? formatRelative(restoring.time) : ""}. What changed since then is lost. Mediarr
        has to be restarted afterwards.
      </ConfirmDialog>
      <ConfirmDialog
        open={removing !== null}
        title="Delete this backup?"
        confirmLabel="Delete backup"
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {removing?.name} is deleted from the backup folder. This cannot be undone.
      </ConfirmDialog>
      <Dialog
        open={restored !== null}
        title={restored?.pending ? "Restart Mediarr to finish the restore" : "Restored. Restart Mediarr now"}
        onClose={() => setRestored(null)}
        // Not "Close": the cross in the corner is called that, and two buttons of one name cannot be told apart by ear.
        footer={
          <Button variant="primary" onClick={() => setRestored(null)}>
            Understood
          </Button>
        }
      >
        <p data-testid="restore-outcome">{restored?.message}</p>
      </Dialog>
    </>
  );
}
