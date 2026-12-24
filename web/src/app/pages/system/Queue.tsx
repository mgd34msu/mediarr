import { useQuery } from "@tanstack/react-query";
import { commandStatusLabel, commandTone } from "@/app/pages/Dashboard";
import { QueryView } from "@/app/QueryView";
import { apiDelete } from "@/lib/api";
import { formatDateTime, formatDuration, formatRelative } from "@/lib/format";
import { commandsQuery } from "@/lib/queries";
import type { Command } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Badge, EmptyState } from "@/ui/feedback";
import { t } from "@/lib/i18n";

const TRIGGER: Record<Command["trigger"], string> = { manual: t("By hand"), scheduled: t("On schedule"), system: t("By the system") };

export function QueuePage() {
  const commands = useQuery(commandsQuery());
  const cancel = useAction((command: Command) => apiDelete<Command>(`/command/${command.id}`), {
    refresh: ["command"],
    // One that runs is only asked to stop: it ends at its next step, or goes on to its end.
    done: (now) => (now.status === "started" ? t("{label} was asked to stop", { label: now.label }) : t("{label} was cancelled", { label: now.label })),
    failed: t("The command was not cancelled."),
  });

  const columns: Column<Command>[] = [
    {
      id: "name",
      header: t("Command"),
      primary: true,
      cell: (command) => (
        <span>
          <span className="block">{command.label}</span>
          {command.message ? <span className="block text-sm font-normal wrap-anywhere text-ink-muted">{command.message}</span> : null}
        </span>
      ),
    },
    { id: "status", header: t("State"), cell: (command) => <Badge tone={commandTone[command.status]}>{commandStatusLabel[command.status]}</Badge> },
    { id: "trigger", header: t("Started"), wideOnly: true, cell: (command) => TRIGGER[command.trigger] },
    {
      id: "queued",
      header: t("Queued"),
      cell: (command) => (
        <time dateTime={command.queuedAt} title={formatDateTime(command.queuedAt)}>
          {formatRelative(command.queuedAt)}
        </time>
      ),
    },
    { id: "took", header: t("Took"), cell: (command) => (command.durationMs === null ? "" : formatDuration(command.durationMs)) },
  ];

  return (
    <QueryView query={commands} loading={t("Loading the queue")} failure={t("The queue could not be loaded.")}>
      {(list) =>
        list.length === 0 ? (
          <EmptyState icon="queue" title={t("Nothing has run yet")}>
            {t("Commands that are waiting, running and recently finished are listed here.")}
          </EmptyState>
        ) : (
          <DataList
            label={t("Commands")}
            columns={columns}
            rows={list}
            rowKey={(command) => command.id}
            actions={(command) =>
              command.status === "queued" || command.status === "started" ? (
                <IconButton icon="close" label={t("Cancel {label}", { label: command.label })} busy={cancel.isPending} onClick={() => cancel.mutate(command)} />
              ) : null
            }
          />
        )
      }
    </QueryView>
  );
}
