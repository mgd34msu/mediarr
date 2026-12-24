import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import { formatDateTime, formatDuration, formatInterval, formatRelative } from "@/lib/format";
import { tasksQuery } from "@/lib/queries";
import type { Command, Task } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Dialog } from "@/ui/Dialog";
import { SelectField, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const UNITS = [
  { name: t("minutes"), seconds: 60 },
  { name: t("hours"), seconds: 3600 },
  { name: t("days"), seconds: 86_400 },
];

/** The largest unit that says the interval as a whole number. */
function inUnits(seconds: number): { amount: string; unit: number } {
  for (const unit of [...UNITS].reverse()) {
    if (seconds >= unit.seconds && seconds % unit.seconds === 0) return { amount: String(seconds / unit.seconds), unit: unit.seconds };
  }
  return { amount: String(Math.max(1, Math.round(seconds / 60))), unit: 60 };
}

function IntervalForm({ task, onClose }: { task: Task; onClose: () => void }) {
  const start = inUnits(task.intervalSecs);
  const [amount, setAmount] = useState(start.amount);
  const [unit, setUnit] = useState(start.unit);
  const seconds = Number(amount) * unit;
  const whole = /^\d+$/.test(amount.trim()) && Number(amount) > 0;
  const tooShort = whole && seconds < task.minIntervalSecs;
  const save = useAction(() => apiPut<Task>(`/task/${encodeURIComponent(task.name)}`, { intervalSecs: seconds }), {
    refresh: ["task"],
    done: () => t("{label} now runs {interval}", { label: task.label, interval: formatInterval(seconds).toLowerCase() }),
    failed: t("The interval was not changed."),
    onDone: onClose,
  });
  const formId = "task-interval";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (whole && !tooShort) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("How often {label} runs", { label: task.label })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!whole || tooShort}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="grid grid-cols-2 gap-4">
        <TextField
          label={t("Every")}
          inputMode="numeric"
          value={amount}
          onChange={(event) => setAmount(event.target.value)}
          error={!whole ? t("A whole number above zero.") : tooShort ? t("Not more often than {interval}.", { interval: formatInterval(task.minIntervalSecs).toLowerCase() }) : undefined}
          required
        />
        <SelectField label={t("Unit")} value={String(unit)} onChange={(event) => setUnit(Number(event.target.value))}>
          {UNITS.map((candidate) => (
            <option key={candidate.seconds} value={candidate.seconds}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
      </form>
    </Dialog>
  );
}

function When({ iso, none }: { iso: string | null; none: string }) {
  if (!iso) return <span className="text-ink-muted">{none}</span>;
  return (
    <time dateTime={iso} title={formatDateTime(iso)}>
      {formatRelative(iso)}
    </time>
  );
}

export function TasksPage() {
  const tasks = useQuery(tasksQuery());
  const [editing, setEditing] = useState<Task | null>(null);
  const run = useAction((task: Task) => apiPost<Command>(`/task/${encodeURIComponent(task.name)}/run`), {
    refresh: ["task", "command"],
    done: (_, task) => t("{label} was started", { label: task.label }),
    failed: t("The task was not started."),
  });

  const columns: Column<Task>[] = [
    { id: "name", header: t("Task"), primary: true, cell: (task) => task.label },
    { id: "interval", header: t("Runs"), cell: (task) => formatInterval(task.intervalSecs) },
    // When the last run began. A task that has not run yet has none, though its next run is
    // already counted from the moment it was first seen.
    { id: "last", header: t("Last run"), cell: (task) => <When iso={task.lastStart} none={t("Never")} /> },
    { id: "took", header: t("Took"), wideOnly: true, cell: (task) => (task.lastDurationMs === null ? "" : formatDuration(task.lastDurationMs)) },
    { id: "next", header: t("Next run"), cell: (task) => <When iso={task.nextExecution} none={t("Not planned")} /> },
  ];

  return (
    <>
      <QueryView query={tasks} loading={t("Loading tasks")} failure={t("The tasks could not be loaded.")}>
        {(list) => (
          <DataList
            label={t("Scheduled tasks")}
            columns={columns}
            rows={list}
            rowKey={(task) => task.name}
            actions={(task) => (
              <>
                <IconButton icon="edit" label={t("Change how often {label} runs", { label: task.label })} onClick={() => setEditing(task)} />
                <IconButton icon="play" label={t("Run {label} now", { label: task.label })} busy={run.isPending} onClick={() => run.mutate(task)} />
              </>
            )}
          />
        )}
      </QueryView>
      {editing ? <IntervalForm task={editing} onClose={() => setEditing(null)} /> : null}
    </>
  );
}
