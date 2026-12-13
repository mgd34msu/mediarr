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

const TRIGGER: Record<Command["trigger"], string> = { manual: "By hand", scheduled: "On schedule", system: "By the system" };

export function QueuePage() {
  const commands = useQuery(commandsQuery());
  const cancel = useAction((command: Command) => apiDelete(`/command/${command.id}`), {
    refresh: ["command"],
    done: (_, command) => `${command.label} was cancelled`,
    failed: "The command was not cancelled.",
  });

  const columns: Column<Command>[] = [
    {
      id: "name",
      header: "Command",
      primary: true,
      cell: (command) => (
        <span>
          <span className="block">{command.label}</span>
          {command.message ? <span className="block text-sm font-normal wrap-anywhere text-ink-muted">{command.message}</span> : null}
        </span>
      ),
    },
    { id: "status", header: "State", cell: (command) => <Badge tone={commandTone[command.status]}>{commandStatusLabel[command.status]}</Badge> },
    { id: "trigger", header: "Started", wideOnly: true, cell: (command) => TRIGGER[command.trigger] },
    {
      id: "queued",
      header: "Queued",
      cell: (command) => (
        <time dateTime={command.queuedAt} title={formatDateTime(command.queuedAt)}>
          {formatRelative(command.queuedAt)}
        </time>
      ),
    },
    { id: "took", header: "Took", cell: (command) => (command.durationMs === null ? "" : formatDuration(command.durationMs)) },
  ];

  return (
    <QueryView query={commands} loading="Loading the queue" failure="The queue could not be loaded.">
      {(list) =>
        list.length === 0 ? (
          <EmptyState icon="queue" title="Nothing has run yet">
            Commands that are waiting, running and recently finished are listed here.
          </EmptyState>
        ) : (
          <DataList
            label="Commands"
            columns={columns}
            rows={list}
            rowKey={(command) => command.id}
            actions={(command) =>
              command.status === "queued" || command.status === "started" ? (
                <IconButton icon="close" label={`Cancel ${command.label}`} disabled={cancel.isPending} onClick={() => cancel.mutate(command)} />
              ) : null
            }
          />
        )
      }
    </QueryView>
  );
}
