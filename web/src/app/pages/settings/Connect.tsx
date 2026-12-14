import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { tagsQuery } from "@/lib/queries";
import type { NotificationActionInput, NotificationField, NotificationInput, NotificationKind, NotificationTestResult, NotificationView, TagDetail } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";

const REFRESH = ["notification", "health"];
const card = "rounded-xl border border-line bg-surface";
const MASK = "********";

const notificationKindsQuery = () =>
  ({
    queryKey: ["notification", "kinds"],
    queryFn: ({ signal }: { signal: AbortSignal }) => apiGet<NotificationKind[]>("/notification/kind", signal),
    // The kinds are fixed for as long as the server runs.
    staleTime: Number.POSITIVE_INFINITY,
  }) as const;

const notificationsQuery = () =>
  ({
    queryKey: ["notification", "list"],
    queryFn: ({ signal }: { signal: AbortSignal }) => apiGet<NotificationView[]>("/notification", signal),
  }) as const;

/** The events a notification can be set to send, with the trigger it is stored under and the kind of announcement that gates it. */
const TRIGGERS = [
  { key: "onGrab", announcement: "grab", label: "On Grab", help: "When a release is sent to a download client" },
  { key: "onDownload", announcement: "download", label: "On Import", help: "When a file is imported" },
  { key: "onImportComplete", announcement: "importComplete", label: "On Import Complete", help: "When every file of a download has been imported" },
  { key: "onUpgrade", announcement: "upgrade", label: "On Upgrade", help: "When a file is imported in place of another", needs: "onDownload" },
  { key: "onRename", announcement: "rename", label: "On Rename", help: "When files are renamed" },
  { key: "onTitleAdded", announcement: "titleAdded", label: "On Title Added", help: "When a title is added to the library" },
  { key: "onTitleDelete", announcement: "titleDelete", label: "On Title Delete", help: "When a title is removed from the library" },
  { key: "onFileDelete", announcement: "fileDelete", label: "On File Delete", help: "When a file is deleted" },
  { key: "onFileDeleteForUpgrade", announcement: "fileDeleteForUpgrade", label: "On File Delete For Upgrade", help: "When a file is deleted to make way for an upgrade", needs: "onFileDelete" },
  { key: "onHealthIssue", announcement: "healthIssue", label: "On Health Issue", help: "When a health check fails" },
  { key: "includeHealthWarnings", announcement: "healthIssue", label: "Include Health Warnings", help: "Also tell about warnings, not only errors", needs: "onHealthIssue" },
  { key: "onHealthRestored", announcement: "healthRestored", label: "On Health Restored", help: "When a health issue is resolved" },
  { key: "onApplicationUpdate", announcement: "applicationUpdate", label: "On Application Update", help: "When the application is updated" },
  { key: "onManualInteractionRequired", announcement: "manualInteractionRequired", label: "On Manual Interaction Required", help: "When a download needs a person to look at it" },
  { key: "onSubtitleDownload", announcement: "subtitleDownload", label: "On Subtitle Download", help: "When a subtitle is downloaded, upgraded, uploaded or translated" },
  { key: "onItemDelete", announcement: "itemDelete", label: "On Album Delete", help: "When an album (or another part of a title) is removed from the library" },
  { key: "onRetag", announcement: "retag", label: "On Track Retag", help: "When the tags of a track file are written" },
  { key: "onDownloadFailure", announcement: "downloadFailure", label: "On Download Failure", help: "When a download fails" },
  { key: "onImportFailure", announcement: "importFailure", label: "On Import Failure", help: "When files of a download could not be imported" },
  { key: "onMaintenance", announcement: "maintenance", label: "On Maintenance", help: "When the TRaSH guide sync or a maintenance rule did something or has something to look at" },
] as const;

type TriggerKey = (typeof TRIGGERS)[number]["key"];
type Triggers = Record<TriggerKey, boolean>;

/** What a control holds while it is edited. */
type Pair = { key: string; value: string };
type Draft = string | boolean | string[] | Pair[];

type Choice = { value: string; label: string; fields?: Record<string, unknown> };

function toDraft(field: NotificationField, value: unknown): Draft {
  switch (field.kind.type) {
    case "checkbox":
      return value === true;
    case "number":
      return typeof value === "number" ? String(value) : "";
    case "textList":
      return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string").join(", ") : "";
    case "multiSelect":
    case "devices":
      return Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : [];
    case "keyValueList":
      return Array.isArray(value) ? (value as Pair[]).map((p) => ({ key: String(p.key ?? ""), value: String(p.value ?? "") })) : [];
    default:
      return typeof value === "string" ? value : "";
  }
}

function fromDraft(field: NotificationField, draft: Draft): { value: unknown } | { error: string } {
  const kind = field.kind;
  switch (kind.type) {
    case "checkbox":
      return { value: draft === true };
    case "number": {
      const text = String(draft).trim();
      const number = Number(text);
      if (text === "" || !Number.isInteger(number)) return { error: "A whole number." };
      if (number < kind.min || number > kind.max) return { error: `From ${kind.min} to ${kind.max}.` };
      return { value: number };
    }
    case "textList": {
      const items = String(draft)
        .split(/[,\n]/)
        .map((item) => item.trim())
        .filter(Boolean);
      if (field.required && items.length === 0) return { error: "Required." };
      return { value: items };
    }
    case "multiSelect":
    case "devices":
      return { value: Array.isArray(draft) ? draft : [] };
    case "keyValueList":
      return { value: (Array.isArray(draft) ? (draft as Pair[]) : []).filter((p) => p.key.trim() !== "") };
    default: {
      const text = String(draft);
      if (field.required && text.trim() === "") return { error: "Required." };
      return { value: text };
    }
  }
}

function settingsOf(fields: NotificationField[], drafts: Record<string, Draft>) {
  const settings: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  for (const field of fields) {
    const draft = drafts[field.key];
    if (draft === undefined) continue;
    const result = fromDraft(field, draft);
    if ("error" in result) errors[field.key] = result.error;
    else settings[field.key] = result.value;
  }
  return { settings, errors };
}

function triggersOf(source: Partial<Triggers> | undefined): Triggers {
  return Object.fromEntries(TRIGGERS.map((t) => [t.key, source?.[t.key] === true])) as Triggers;
}

type Applied = (values: Record<string, unknown>) => void;

/** A step of a sign in that is being waited for. */
type Pending = { title: string; url: string | null; code: string | null; needsCode: boolean };

function SignIn({ field, kind, current, id, apply }: { field: NotificationField; kind: NotificationKind; current: () => Record<string, unknown>; id: number | null; apply: Applied }) {
  const [pending, setPending] = useState<Pending | null>(null);
  const [pin, setPin] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const next = useRef<{ action: string; params: Record<string, string>; interval: number } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const stop = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    next.current = null;
    setPending(null);
  };
  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current);
    },
    [],
  );

  const call = async (action: string, query: Record<string, string>) => {
    const body: NotificationActionInput = { implementation: kind.id, id, settings: current(), query };
    return apiPost<Record<string, unknown>>(`/notification/action/${encodeURIComponent(action)}`, body);
  };

  const poll = async () => {
    const step = next.current;
    if (!step) return;
    try {
      const answer = await call(step.action, step.params);
      if (next.current !== step) return;
      if (answer.pending === true) {
        timer.current = setTimeout(() => void poll(), step.interval * 1000);
        return;
      }
      stop();
      apply((answer.fields as Record<string, unknown> | undefined) ?? {});
    } catch (caught) {
      stop();
      setError(caught instanceof Error ? caught.message : "The sign in failed.");
    }
  };

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      const answer = await call(field.action ?? "startOAuth", {});
      const params = Object.fromEntries(Object.entries((answer.params as Record<string, unknown>) ?? {}).map(([k, v]) => [k, String(v)]));
      const url = typeof answer.url === "string" ? answer.url : null;
      const needsCode = answer.needsCode === true;
      next.current = { action: String(answer.next ?? "getOAuthToken"), params, interval: Number(answer.interval ?? 3) };
      setPending({
        title: needsCode ? "Sign in at the service, then enter the code it shows." : "Waiting for you to sign in at the service.",
        url,
        code: typeof answer.userCode === "string" ? answer.userCode : null,
        needsCode,
      });
      if (url && answer.mode !== "device") window.open(url, "_blank", "noopener,noreferrer");
      if (!needsCode) timer.current = setTimeout(() => void poll(), next.current.interval * 1000);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "The sign in could not be started.");
    } finally {
      setBusy(false);
    }
  };

  const finish = async () => {
    const step = next.current;
    if (!step) return;
    setBusy(true);
    try {
      const answer = await call(step.action, { ...step.params, oauth_verifier: pin.trim() });
      stop();
      apply((answer.fields as Record<string, unknown> | undefined) ?? {});
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "The sign in failed.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3">
      <p className="text-sm font-medium">{field.label}</p>
      {field.help ? <p className="text-sm text-ink-muted">{field.help}</p> : null}
      {pending ? (
        <div className="flex flex-col gap-2" role="status">
          <p className="text-sm">{pending.title}</p>
          {pending.code ? <p className="font-mono text-lg tracking-widest">{pending.code}</p> : null}
          {pending.url ? (
            <a href={pending.url} target="_blank" rel="noreferrer noopener" className="text-sm text-accent underline">
              Open the sign in page
            </a>
          ) : null}
          {pending.needsCode ? (
            <div className="flex items-end gap-2">
              <div className="flex-1">
                <TextField label="Code" value={pin} onChange={(event) => setPin(event.target.value)} autoComplete="off" />
              </div>
              <Button variant="primary" busy={busy} disabled={pin.trim() === ""} onClick={() => void finish()}>
                Finish
              </Button>
            </div>
          ) : null}
          <div>
            <Button onClick={stop}>Cancel</Button>
          </div>
        </div>
      ) : (
        <div>
          <Button icon="play" busy={busy} onClick={() => void start()}>
            {field.label}
          </Button>
        </div>
      )}
      {error ? (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      ) : null}
    </div>
  );
}

/** Asks the service for the choices of a field. */
function useChoices(field: NotificationField, kind: NotificationKind, current: () => Record<string, unknown>, id: number | null) {
  const [choices, setChoices] = useState<Choice[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const load = async () => {
    if (!field.action) return;
    setBusy(true);
    setError(null);
    try {
      const body: NotificationActionInput = { implementation: kind.id, id, settings: current(), query: {} };
      const answer = await apiPost<{ options?: Choice[] }>(`/notification/action/${encodeURIComponent(field.action)}`, body);
      setChoices(answer.options ?? []);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : "The choices could not be loaded.");
    } finally {
      setBusy(false);
    }
  };
  return { choices, error, busy, load };
}

function FieldControl({
  field,
  kind,
  value,
  error,
  current,
  id,
  onChange,
  apply,
}: {
  field: NotificationField;
  kind: NotificationKind;
  value: Draft;
  error: string | undefined;
  current: () => Record<string, unknown>;
  id: number | null;
  onChange: (value: Draft) => void;
  apply: Applied;
}) {
  const type = field.kind.type;
  const loader = useChoices(field, kind, current, id);
  const help = field.help;
  if (type === "oAuth") return <SignIn field={field} kind={kind} current={current} id={id} apply={apply} />;
  if (type === "checkbox") return <Switch label={field.label} help={help} checked={value === true} onChange={onChange} />;
  if (field.kind.type === "multiSelect") {
    const options = field.kind.options;
    const chosen = Array.isArray(value) ? (value as string[]) : [];
    return (
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-sm font-medium">{field.label}</legend>
        {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
        <div className="grid gap-1 sm:grid-cols-2">
          {options.map((option) => (
            <Switch key={option.value} label={option.label} checked={chosen.includes(option.value)} onChange={(on) => onChange(on ? [...chosen, option.value] : chosen.filter((v) => v !== option.value))} />
          ))}
        </div>
      </fieldset>
    );
  }
  if (type === "devices") {
    const chosen = Array.isArray(value) ? (value as string[]) : [];
    return (
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-sm font-medium">{field.label}</legend>
        {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
        <div>
          <Button busy={loader.busy} onClick={() => void loader.load()}>
            Load devices
          </Button>
        </div>
        {loader.error ? (
          <p role="alert" className="text-sm text-danger">
            {loader.error}
          </p>
        ) : null}
        {(loader.choices ?? chosen.map((c) => ({ value: c, label: c }))).map((choice) => (
          <Switch key={choice.value} label={choice.label} checked={chosen.includes(choice.value)} onChange={(on) => onChange(on ? [...chosen, choice.value] : chosen.filter((v) => v !== choice.value))} />
        ))}
      </fieldset>
    );
  }
  if (type === "keyValueList") {
    const pairs = Array.isArray(value) ? (value as Pair[]) : [];
    return (
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-sm font-medium">{field.label}</legend>
        {pairs.map((pair, index) => (
          <div key={index} className="flex items-end gap-2">
            <div className="flex-1">
              <TextField label="Name" value={pair.key} onChange={(event) => onChange(pairs.map((p, i) => (i === index ? { ...p, key: event.target.value } : p)))} autoComplete="off" spellCheck={false} />
            </div>
            <div className="flex-1">
              <TextField label="Value" value={pair.value} onChange={(event) => onChange(pairs.map((p, i) => (i === index ? { ...p, value: event.target.value } : p)))} autoComplete="off" spellCheck={false} />
            </div>
            <IconButton icon="trash" label={`Remove ${pair.key || "pair"}`} onClick={() => onChange(pairs.filter((_, i) => i !== index))} />
          </div>
        ))}
        <div>
          <Button icon="plus" onClick={() => onChange([...pairs, { key: "", value: "" }])}>
            Add
          </Button>
        </div>
      </fieldset>
    );
  }
  if (field.kind.type === "select") {
    const fixed = field.kind.options;
    const loaded = loader.choices;
    const options: Choice[] = loaded ?? fixed;
    const shown = options.some((o) => o.value === value) || value === "" ? options : [{ value: String(value), label: String(value) }, ...options];
    return (
      <div className="flex flex-col gap-2">
        <SelectField
          label={field.label}
          help={help}
          error={error ?? loader.error ?? undefined}
          value={String(value)}
          onChange={(event) => {
            onChange(event.target.value);
            const picked = loaded?.find((o) => o.value === event.target.value);
            if (picked?.fields) apply(picked.fields);
          }}
        >
          {shown.length === 0 || fixed.length === 0 ? <option value="">Choose</option> : null}
          {shown.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        {field.action ? (
          <div>
            <Button busy={loader.busy} onClick={() => void loader.load()}>
              Load choices
            </Button>
          </div>
        ) : null}
      </div>
    );
  }
  const secret = type === "password";
  return (
    <TextField
      label={field.label}
      help={[help, type === "textList" ? "Separate with commas." : ""].filter(Boolean).join(" ")}
      error={error}
      type={secret ? "password" : "text"}
      inputMode={type === "number" ? "numeric" : undefined}
      value={String(value)}
      placeholder={field.placeholder ?? undefined}
      onFocus={(event) => {
        if (secret && event.target.value === MASK) onChange("");
      }}
      onChange={(event) => onChange(event.target.value)}
      autoComplete={secret ? "new-password" : "off"}
      autoCapitalize="none"
      spellCheck={false}
      required={field.required}
    />
  );
}

function ResultLine({ result }: { result: NotificationTestResult }) {
  return result.isValid ? (
    <p role="status" className="rounded-lg border border-ok/50 p-3 text-sm text-ok">
      The test message was sent.
    </p>
  ) : (
    <p role="status" className="rounded-lg border border-danger/50 p-3 text-sm wrap-anywhere text-danger">
      {result.error ?? "The test failed."}
    </p>
  );
}

function NotificationForm({ kind, notification, tags, onClose }: { kind: NotificationKind; notification: NotificationView | null; tags: TagDetail[]; onClose: () => void }) {
  const defaults = kind.defaults as { settings?: Record<string, unknown> };
  const [name, setName] = useState(notification?.name ?? kind.name);
  const [triggers, setTriggers] = useState<Triggers>(() => triggersOf(notification ?? undefined));
  const [chosenTags, setChosenTags] = useState<number[]>(notification?.tags ?? []);
  const [drafts, setDrafts] = useState<Record<string, Draft>>(() => {
    const given = (notification?.settings as Record<string, unknown> | undefined) ?? defaults.settings ?? {};
    return Object.fromEntries(kind.fields.map((field) => [field.key, toDraft(field, field.key in given ? given[field.key] : field.default)]));
  });
  const [advanced, setAdvanced] = useState(false);
  const [tried, setTried] = useState(false);
  const [test, setTest] = useState<NotificationTestResult | null>(null);

  const { settings, errors } = settingsOf(kind.fields, drafts);
  const nameError = name.trim() === "" ? "Required." : undefined;
  const valid = Object.keys(errors).length === 0 && !nameError;
  const input: NotificationInput = { name: name.trim(), implementation: kind.id, settings, tags: chosenTags, ...triggers };

  const save = useAction(() => (notification ? apiPut<NotificationView>(`/notification/${notification.id}`, input) : apiPost<NotificationView>("/notification", input)), {
    refresh: REFRESH,
    done: (saved) => `${saved.name} was saved`,
    failed: "The notification was not saved.",
    onDone: onClose,
  });
  const testing = useAction(() => apiPost<NotificationTestResult>(notification ? `/notification/${notification.id}/test` : "/notification/test", input), {
    refresh: [],
    failed: "The test could not be run.",
    onDone: (result) => setTest(result),
  });

  const supported = new Set<string>(kind.supports);
  const set = (key: TriggerKey, on: boolean) => setTriggers((now) => ({ ...now, [key]: on }));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (valid) save.mutate(undefined);
  };
  const apply: Applied = (values) => {
    setDrafts((now) => {
      const next = { ...now };
      for (const field of kind.fields) {
        if (field.key in values) next[field.key] = toDraft(field, values[field.key]);
      }
      return next;
    });
  };
  const shown = kind.fields.filter((field) => !field.hidden && (advanced || !field.advanced));
  const hasAdvanced = kind.fields.some((field) => field.advanced && !field.hidden);
  const formId = "notification-form";
  const shownErrors = tried ? errors : {};

  return (
    <Dialog
      open
      title={notification ? `Edit ${notification.name}` : `Add ${kind.name}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button
            icon="play"
            busy={testing.isPending}
            disabled={!valid}
            onClick={() => {
              setTried(true);
              setTest(null);
              if (valid) testing.mutate(undefined);
            }}
          >
            Test
          </Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending}>
            Save
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {kind.message ? <p className="rounded-lg border border-warn/50 p-3 text-sm text-warn">{kind.message}</p> : null}
        {kind.link ? (
          <p className="text-sm text-ink-muted">
            <a href={kind.link} target="_blank" rel="noreferrer noopener" className="text-accent underline">
              About {kind.name}
            </a>
          </p>
        ) : null}
        <TextField label="Name" value={name} error={tried ? nameError : undefined} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-sm font-medium">Notification triggers</legend>
          {TRIGGERS.map((trigger) => {
            const allowed = supported.has(trigger.announcement);
            const blocked = "needs" in trigger && !triggers[trigger.needs];
            return (
              <Switch
                key={trigger.key}
                label={trigger.label}
                help={allowed ? trigger.help : `${kind.name} does not support this`}
                checked={allowed && triggers[trigger.key]}
                disabled={!allowed || blocked}
                onChange={(on) => set(trigger.key, on)}
              />
            );
          })}
        </fieldset>
        {shown.map((field) => (
          <FieldControl
            key={field.key}
            field={field}
            kind={kind}
            value={drafts[field.key] ?? ""}
            error={shownErrors[field.key]}
            current={() => settingsOf(kind.fields, drafts).settings}
            id={notification?.id ?? null}
            onChange={(value) => setDrafts((now) => ({ ...now, [field.key]: value }))}
            apply={apply}
          />
        ))}
        {hasAdvanced ? <Switch label="Show advanced settings" checked={advanced} onChange={setAdvanced} /> : null}
        {tags.length > 0 ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">Tags</legend>
            <p className="text-sm text-ink-muted">With tags, only titles that have one of them are told about. Health and update messages are always sent.</p>
            {tags.map((tag) => (
              <Switch key={tag.id} label={tag.label} checked={chosenTags.includes(tag.id)} onChange={(on) => setChosenTags(on ? [...chosenTags, tag.id] : chosenTags.filter((id) => id !== tag.id))} />
            ))}
          </fieldset>
        ) : null}
        {test ? <ResultLine result={test} /> : null}
      </form>
    </Dialog>
  );
}

function KindPicker({ kinds, onPick, onClose }: { kinds: NotificationKind[]; onPick: (kind: NotificationKind) => void; onClose: () => void }) {
  return (
    <Dialog open title="Add a connection" onClose={onClose}>
      <ul className="grid gap-2 sm:grid-cols-2 md:grid-cols-3">
        {kinds.map((kind) => (
          <li key={kind.id}>
            <button type="button" onClick={() => onPick(kind)} className="flex min-h-11 w-full items-center rounded-lg border border-line px-3 py-2 text-left font-medium hover:border-accent">
              {kind.name}
            </button>
          </li>
        ))}
      </ul>
    </Dialog>
  );
}

function ConnectionCard({ notification, kind, onEdit, onRemove }: { notification: NotificationView; kind: NotificationKind | undefined; onEdit: () => void; onRemove: () => void }) {
  const supported = new Set<string>(kind?.supports ?? []);
  const active = TRIGGERS.filter((t) => notification[t.key] && supported.has(t.announcement) && t.key !== "includeHealthWarnings");
  const failing = notification.status?.disabledTill != null && new Date(notification.status.disabledTill) > new Date();
  const test = useAction(() => apiPost<NotificationTestResult>(`/notification/${notification.id}/testsaved`, {}), {
    refresh: ["notification"],
    done: (result) => (result.isValid ? `${notification.name}: the test message was sent` : undefined),
    failed: "The test could not be run.",
    onDone: () => undefined,
  });
  return (
    <li className={`${card} flex flex-col gap-3 p-4`} data-testid="notification">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <p className="font-medium wrap-anywhere">{notification.name}</p>
          <p className="text-sm text-ink-muted">{notification.implementationName}</p>
        </div>
        <div className="flex shrink-0 gap-1">
          <IconButton icon="play" label={`Test ${notification.name}`} busy={test.isPending} onClick={() => test.mutate(undefined)} />
          <IconButton icon="edit" label={`Edit ${notification.name}`} onClick={onEdit} />
          <IconButton icon="trash" label={`Remove ${notification.name}`} onClick={onRemove} />
        </div>
      </div>
      <div className="flex flex-wrap gap-1">
        {active.length === 0 ? <Badge>Nothing is sent</Badge> : active.map((t) => <Badge key={t.key}>{t.label.replace(/^On /, "")}</Badge>)}
        {failing ? <Badge tone="danger">Left alone after failures</Badge> : null}
      </div>
      {test.data && !test.data.isValid ? <p className="text-sm wrap-anywhere text-danger">{test.data.error}</p> : null}
      {notification.status?.lastError ? <p className="text-sm wrap-anywhere text-danger">{notification.status.lastError}</p> : null}
    </li>
  );
}

export function ConnectPage() {
  const kinds = useQuery(notificationKindsQuery());
  const notifications = useQuery(notificationsQuery());
  const tags = useQuery(tagsQuery());
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<{ kind: NotificationKind; notification: NotificationView | null } | null>(null);
  const [removing, setRemoving] = useState<NotificationView | null>(null);
  const remove = useAction((notification: NotificationView) => apiDelete(`/notification/${notification.id}`), {
    refresh: REFRESH,
    done: (_, notification) => `${notification.name} was removed`,
    failed: "The notification was not removed.",
    onDone: () => setRemoving(null),
  });
  const testAll = useAction(() => apiPost<NotificationTestResult[]>("/notification/testall", {}), {
    refresh: ["notification"],
    done: (results) => {
      const failed = results.filter((r) => !r.isValid);
      return failed.length === 0 ? "Every test message was sent" : undefined;
    },
    failed: "The tests could not be run.",
  });

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">Connections tell other services what Mediarr does: messengers, mail, scripts, webhooks, media servers and Trakt.</p>
      <QueryView query={kinds} loading="Loading" failure="The kinds of connection could not be loaded.">
        {(kindList) => (
          <QueryView query={notifications} loading="Loading connections" failure="The connections could not be loaded.">
            {(list) => (
              <section aria-labelledby="connections-heading" className="flex flex-col gap-3">
                <div className="flex items-center justify-between gap-3">
                  <h2 id="connections-heading" className="text-lg font-semibold">
                    Connections
                  </h2>
                  <div className="flex gap-2">
                    {list.length > 0 ? (
                      <Button icon="play" busy={testAll.isPending} onClick={() => testAll.mutate(undefined)}>
                        Test all
                      </Button>
                    ) : null}
                    <Button icon="plus" onClick={() => setPicking(true)}>
                      Add connection
                    </Button>
                  </div>
                </div>
                {testAll.data?.some((r) => !r.isValid) ? (
                  <ul role="status" className="flex flex-col gap-2">
                    {testAll.data
                      .filter((r) => !r.isValid)
                      .map((r) => (
                        <li key={r.id ?? r.name} className="rounded-lg border border-danger/50 p-3 text-sm wrap-anywhere text-danger">
                          {r.name}: {r.error}
                        </li>
                      ))}
                  </ul>
                ) : null}
                {list.length === 0 ? (
                  <EmptyState icon="settings" title="No connection yet">
                    Add one to be told about grabs, imports and problems.
                  </EmptyState>
                ) : (
                  <ul className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
                    {list.map((notification) => {
                      const kind = kindList.find((one) => one.id === notification.implementation);
                      return (
                        <ConnectionCard
                          key={notification.id}
                          notification={notification}
                          kind={kind}
                          onEdit={() => kind && setEditing({ kind, notification })}
                          onRemove={() => setRemoving(notification)}
                        />
                      );
                    })}
                  </ul>
                )}
                {picking ? (
                  <KindPicker
                    kinds={kindList}
                    onClose={() => setPicking(false)}
                    onPick={(kind) => {
                      setPicking(false);
                      setEditing({ kind, notification: null });
                    }}
                  />
                ) : null}
              </section>
            )}
          </QueryView>
        )}
      </QueryView>
      {editing ? <NotificationForm kind={editing.kind} notification={editing.notification} tags={tags.data ?? []} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title="Remove this connection?"
        confirmLabel="Remove connection"
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        Mediarr stops telling {removing?.name} about what happens. Nothing is changed at the service.
      </ConfirmDialog>
    </>
  );
}
