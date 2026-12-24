import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { mediaTypesQuery, tagsQuery } from "@/lib/queries";
import type { AppriseServiceView, NotificationActionInput, NotificationField, NotificationInput, NotificationKind, NotificationTestResult, NotificationType, NotificationView, TagDetail, WebhookVariables } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextAreaField, TextField } from "@/ui/form";
import { NOTIFICATION_LABEL } from "@/lib/requests";
import { t } from "@/lib/i18n";
import { keepEnter, maskedBox } from "./inputs";

const REFRESH = ["notification", "health"];
const card = "rounded-xl border border-line bg-surface";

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
  { key: "onGrab", announcement: "grab", label: t("On Grab"), help: t("When a release is sent to a download client") },
  { key: "onDownload", announcement: "download", label: t("On Import"), help: t("When a file is imported") },
  { key: "onImportComplete", announcement: "importComplete", label: t("On Import Complete"), help: t("When every file of a download has been imported") },
  { key: "onUpgrade", announcement: "upgrade", label: t("On Upgrade"), help: t("When a file is imported in place of another"), needs: "onDownload" },
  { key: "onRename", announcement: "rename", label: t("On Rename"), help: t("When files are renamed") },
  { key: "onTitleAdded", announcement: "titleAdded", label: t("On Title Added"), help: t("When a title is added to the library") },
  { key: "onTitleDelete", announcement: "titleDelete", label: t("On Title Delete"), help: t("When a title is removed from the library") },
  { key: "onFileDelete", announcement: "fileDelete", label: t("On File Delete"), help: t("When a file is deleted") },
  { key: "onFileDeleteForUpgrade", announcement: "fileDeleteForUpgrade", label: t("On File Delete For Upgrade"), help: t("When a file is deleted to make way for an upgrade"), needs: "onFileDelete" },
  { key: "onHealthIssue", announcement: "healthIssue", label: t("On Health Issue"), help: t("When a health check fails") },
  { key: "includeHealthWarnings", announcement: "healthIssue", label: t("Include Health Warnings"), help: t("Also tell about warnings, not only errors"), needs: "onHealthIssue" },
  { key: "onHealthRestored", announcement: "healthRestored", label: t("On Health Restored"), help: t("When a health issue is resolved") },
  { key: "onApplicationUpdate", announcement: "applicationUpdate", label: t("On Application Update"), help: t("When the application is updated") },
  { key: "onManualInteractionRequired", announcement: "manualInteractionRequired", label: t("On Manual Interaction Required"), help: t("When a download needs a person to look at it") },
  { key: "onSubtitleDownload", announcement: "subtitleDownload", label: t("On Subtitle Download"), help: t("When a subtitle is downloaded, upgraded, uploaded or translated") },
  { key: "onItemDelete", announcement: "itemDelete", label: t("On Album Delete"), help: t("When an album (or another part of a title) is removed from the library") },
  { key: "onRetag", announcement: "retag", label: t("On Track Retag"), help: t("When the tags of a track file are written") },
  { key: "onDownloadFailure", announcement: "downloadFailure", label: t("On Download Failure"), help: t("When a download fails") },
  { key: "onImportFailure", announcement: "importFailure", label: t("On Import Failure"), help: t("When files of a download could not be imported") },
  { key: "onMaintenance", announcement: "maintenance", label: t("On Maintenance"), help: t("When the TRaSH guide sync or a maintenance rule did something or has something to look at") },
  { key: "onRequest", announcement: "request", label: t("On Request and Issue"), help: t("When a request or an issue is made, approved, declined, available, failed, commented on or resolved") },
] as const;

/**
 * The ids of the media types whose titles a notification is told about; none for every one.
 * Optional, so that an answer without the field counts as no limit.
 */
interface MediaTypeLimit {
  mediaTypes?: string[];
}

function mediaTypesOf(notification: (NotificationView & MediaTypeLimit) | null): string[] {
  return notification?.mediaTypes ?? [];
}

/** The request and issue events a notification can be limited to. */
const REQUEST_TYPES = (Object.keys(NOTIFICATION_LABEL) as NotificationType[]).filter((type) => type !== "testNotification");

/** How each kind that reaches people one by one does it, for the form. */
const PERSONAL: Record<string, string> = {
  Email: t("Request notices also go to each user's own email address, when they want them by email."),
  MailGun: t("Request notices also go to each user's own email address, when they want them by email."),
  SendGrid: t("Request notices also go to each user's own email address, when they want them by email."),
  Discord: t("Users who gave their Discord id in their profile are mentioned in the notices they want."),
  Telegram: t("Request notices also go to each user's own Telegram chat, when they gave one in their profile."),
  Pushover: t("Request notices also go to each user's own Pushover key, when they gave one in their profile."),
  PushBullet: t("Request notices also go to each user's own Pushbullet token, when they gave one in their profile."),
  WebPush: t("Request notices go to the browsers of each user who allowed notifications in their profile."),
};

const appriseServicesQuery = () =>
  ({
    queryKey: ["notification", "apprise"],
    queryFn: ({ signal }: { signal: AbortSignal }) => apiGet<AppriseServiceView[]>("/notification/apprise/service", signal),
    staleTime: Number.POSITIVE_INFINITY,
  }) as const;

const webhookVariablesQuery = () =>
  ({
    queryKey: ["notification", "webhookVariables"],
    queryFn: ({ signal }: { signal: AbortSignal }) => apiGet<WebhookVariables>("/notification/webhook/variables", signal),
    staleTime: Number.POSITIVE_INFINITY,
  }) as const;

/** Every service Apprise delivers to, with how its URLs are written. */
function AppriseServices() {
  const services = useQuery(appriseServicesQuery());
  const [filter, setFilter] = useState("");
  const wanted = filter.trim().toLowerCase();
  const shown = (services.data ?? []).filter((service) => wanted === "" || service.name.toLowerCase().includes(wanted) || service.schemes.some((scheme) => scheme.includes(wanted)) || service.id.includes(wanted));
  return (
    <details className="rounded-lg border border-line p-3">
      <summary className="cursor-pointer text-sm font-medium">{t("Services and their URL schemes ({count})", { count: services.data?.length ?? 0 })}</summary>
      <div className="mt-3 flex flex-col gap-3">
        <TextField label={t("Find a service")} value={filter} onChange={(event) => setFilter(event.target.value)} onKeyDown={keepEnter} autoComplete="off" />
        <ul className="flex max-h-96 flex-col gap-3 overflow-y-auto">
          {shown.map((service) => (
            <li key={`${service.id}-${service.name}`} className="text-sm">
              <p className="font-medium">
                {service.name} <span className="text-ink-muted">({service.schemes.map((scheme) => `${scheme}://`).join(", ")})</span>
              </p>
              <ul className="ms-4 list-disc font-mono text-xs text-ink-muted">
                {service.templates.slice(0, 4).map((template) => (
                  <li key={template}>{template.replace("{schema}", service.schemes[0] ?? "")}</li>
                ))}
              </ul>
              {service.setupUrl ? (
                <a href={service.setupUrl} target="_blank" rel="noreferrer noopener" className="text-xs text-accent underline">
                  {t("How to set it up")}
                </a>
              ) : null}
            </li>
          ))}
        </ul>
      </div>
    </details>
  );
}

/** The variables a webhook's request template can hold. */
function WebhookHelp() {
  const variables = useQuery(webhookVariablesQuery());
  return (
    <details className="rounded-lg border border-line p-3">
      <summary className="cursor-pointer text-sm font-medium">{t("Template variables for request notices")}</summary>
      <p className="mt-2 text-sm text-ink-muted">{t("Write a variable in double braces, such as {example}. The keys {keys} become null when the notice has no such part.", { example: "{{subject}}", keys: "{{media}}, {{request}}, {{issue}}, {{comment}}" })}</p>
      <p className="mt-2 font-mono text-xs text-ink-muted">{(variables.data?.variables ?? []).map((v) => `{{${v}}}`).join("  ")}</p>
    </details>
  );
}

type TriggerKey = (typeof TRIGGERS)[number]["key"];
/** The trigger switches that are switched; the request types are kept apart. */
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
      if (text === "" || !Number.isInteger(number)) return { error: t("A whole number.") };
      if (number < kind.min || number > kind.max) return { error: t("From {min} to {max}.", { min: kind.min, max: kind.max }) };
      return { value: number };
    }
    case "textList": {
      const items = String(draft)
        .split(/[,\n]/)
        .map((item) => item.trim())
        .filter(Boolean);
      if (field.required && items.length === 0) return { error: t("Required.") };
      return { value: items };
    }
    case "multiSelect":
    case "devices":
      return { value: Array.isArray(draft) ? draft : [] };
    case "keyValueList":
      return { value: (Array.isArray(draft) ? (draft as Pair[]) : []).filter((p) => p.key.trim() !== "") };
    default: {
      const text = String(draft);
      if (field.required && text.trim() === "") return { error: t("Required.") };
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
      setError(caught instanceof Error ? caught.message : t("The sign in failed."));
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
        title: needsCode ? t("Sign in at the service, then enter the code it shows.") : t("Waiting for you to sign in at the service."),
        url,
        code: typeof answer.userCode === "string" ? answer.userCode : null,
        needsCode,
      });
      if (url && answer.mode !== "device") window.open(url, "_blank", "noopener,noreferrer");
      if (!needsCode) timer.current = setTimeout(() => void poll(), next.current.interval * 1000);
    } catch (caught) {
      setError(caught instanceof Error ? caught.message : t("The sign in could not be started."));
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
      setError(caught instanceof Error ? caught.message : t("The sign in failed."));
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
              {t("Open the sign in page")}
            </a>
          ) : null}
          {pending.needsCode ? (
            <div className="flex items-end gap-2">
              <div className="flex-1">
                <TextField
                  label={t("Code")}
                  value={pin}
                  onChange={(event) => setPin(event.target.value)}
                  onKeyDown={(event) => {
                    keepEnter(event);
                    if (event.key === "Enter" && pin.trim() !== "" && !busy) void finish();
                  }}
                  autoComplete="off"
                />
              </div>
              <Button variant="primary" busy={busy} disabled={pin.trim() === ""} onClick={() => void finish()}>
                {t("Finish")}
              </Button>
            </div>
          ) : null}
          <div>
            <Button onClick={stop}>{t("Cancel")}</Button>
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
      setError(caught instanceof Error ? caught.message : t("The choices could not be loaded."));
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
            {t("Load devices")}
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
              <TextField label={t("Name")} value={pair.key} onChange={(event) => onChange(pairs.map((p, i) => (i === index ? { ...p, key: event.target.value } : p)))} autoComplete="off" spellCheck={false} />
            </div>
            <div className="flex-1">
              <TextField label={t("Value")} value={pair.value} onChange={(event) => onChange(pairs.map((p, i) => (i === index ? { ...p, value: event.target.value } : p)))} autoComplete="off" spellCheck={false} />
            </div>
            <IconButton icon="trash" label={t("Remove {value}", { value: pair.key || t("pair") })} onClick={() => onChange(pairs.filter((_, i) => i !== index))} />
          </div>
        ))}
        <div>
          <Button icon="plus" onClick={() => onChange([...pairs, { key: "", value: "" }])}>
            {t("Add")}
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
          {shown.length === 0 || fixed.length === 0 ? <option value="">{t("Choose")}</option> : null}
          {shown.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        {field.action ? (
          <div>
            <Button busy={loader.busy} onClick={() => void loader.load()}>
              {t("Load choices")}
            </Button>
          </div>
        ) : null}
      </div>
    );
  }
  if (type === "textArea") {
    return <TextAreaField label={field.label} help={help} error={error} value={String(value)} placeholder={field.placeholder ?? undefined} onChange={(event) => onChange(event.target.value)} spellCheck={false} />;
  }
  const secret = type === "password";
  return (
    <TextField
      label={field.label}
      help={[help, type === "textList" ? t("Separate with commas.") : ""].filter(Boolean).join(" ")}
      error={error}
      type={secret ? "password" : "text"}
      inputMode={type === "number" ? "numeric" : undefined}
      value={String(value)}
      placeholder={field.placeholder ?? undefined}
      {...(secret ? maskedBox : {})}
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
      {t("The test message was sent.")}
    </p>
  ) : (
    <p role="status" className="rounded-lg border border-danger/50 p-3 text-sm wrap-anywhere text-danger">
      {result.error ?? t("The test failed.")}
    </p>
  );
}

function NotificationForm({ kind, notification, tags, onClose }: { kind: NotificationKind; notification: NotificationView | null; tags: TagDetail[]; onClose: () => void }) {
  const defaults = kind.defaults as { settings?: Record<string, unknown> };
  const [name, setName] = useState(notification?.name ?? kind.name);
  const [triggers, setTriggers] = useState<Triggers>(() => triggersOf(notification ?? undefined));
  const [requestTypes, setRequestTypes] = useState<NotificationType[]>(notification?.requestTypes ?? []);
  const mediaTypes = useQuery(mediaTypesQuery());
  const [chosenTypes, setChosenTypes] = useState<string[]>(mediaTypesOf(notification));
  const [chosenTags, setChosenTags] = useState<number[]>(notification?.tags ?? []);
  const [drafts, setDrafts] = useState<Record<string, Draft>>(() => {
    const given = (notification?.settings as Record<string, unknown> | undefined) ?? defaults.settings ?? {};
    return Object.fromEntries(kind.fields.map((field) => [field.key, toDraft(field, field.key in given ? given[field.key] : field.default)]));
  });
  const [advanced, setAdvanced] = useState(false);
  const [tried, setTried] = useState(false);
  const [test, setTest] = useState<NotificationTestResult | null>(null);

  const { settings, errors } = settingsOf(kind.fields, drafts);
  const nameError = name.trim() === "" ? t("Required.") : undefined;
  const valid = Object.keys(errors).length === 0 && !nameError;
  const input: NotificationInput & MediaTypeLimit = { name: name.trim(), implementation: kind.id, settings, tags: chosenTags, mediaTypes: chosenTypes, ...triggers, requestTypes };

  const save = useAction(() => (notification ? apiPut<NotificationView>(`/notification/${notification.id}`, input) : apiPost<NotificationView>("/notification", input)), {
    refresh: REFRESH,
    done: (saved) => t("{name} was saved", { name: saved.name }),
    failed: t("The notification was not saved."),
    onDone: onClose,
  });
  const testing = useAction(() => apiPost<NotificationTestResult>(notification ? `/notification/${notification.id}/test` : "/notification/test", input), {
    refresh: [],
    failed: t("The test could not be run."),
    onDone: (result) => setTest(result),
  });

  const supported = new Set<string>(kind.supports);
  const set = (key: TriggerKey, on: boolean) => setTriggers((now) => ({ ...now, [key]: on }));
  // Shows what is wrong: what is wrong with an advanced setting is only seen with them shown.
  const showErrors = () => {
    setTried(true);
    if (kind.fields.some((field) => field.advanced && errors[field.key])) setAdvanced(true);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    showErrors();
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
      title={notification ? t("Edit {name}", { name: notification.name }) : t("Add {name}", { name: kind.name })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            icon="play"
            busy={testing.isPending}
            onClick={() => {
              showErrors();
              setTest(null);
              if (valid) testing.mutate(undefined);
            }}
          >
            {t("Test")}
          </Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {kind.message ? <p className="rounded-lg border border-warn/50 p-3 text-sm text-warn">{kind.message}</p> : null}
        {kind.link ? (
          <p className="text-sm text-ink-muted">
            <a href={kind.link} target="_blank" rel="noreferrer noopener" className="text-accent underline">
              {t("About {name}", { name: kind.name })}
            </a>
          </p>
        ) : null}
        <TextField label={t("Name")} value={name} error={tried ? nameError : undefined} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        <fieldset className="flex flex-col gap-2">
          <legend className="mb-1 text-sm font-medium">{t("Notification triggers")}</legend>
          {TRIGGERS.map((trigger) => {
            const allowed = supported.has(trigger.announcement);
            const blocked = "needs" in trigger && !triggers[trigger.needs];
            return (
              <Switch
                key={trigger.key}
                label={trigger.label}
                help={allowed ? trigger.help : t("{name} does not support this", { name: kind.name })}
                checked={allowed && triggers[trigger.key]}
                disabled={!allowed || blocked}
                onChange={(on) => set(trigger.key, on)}
              />
            );
          })}
        </fieldset>
        {supported.has("request") && triggers.onRequest ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">{t("Request and issue events")}</legend>
            <p className="text-sm text-ink-muted">{t("With none chosen, every event is sent.")}</p>
            {PERSONAL[kind.id] ? <p className="text-sm text-ink-muted">{PERSONAL[kind.id]}</p> : null}
            <div className="grid gap-1 sm:grid-cols-2">
              {REQUEST_TYPES.map((type) => (
                <Switch key={type} label={NOTIFICATION_LABEL[type]} checked={requestTypes.includes(type)} onChange={(on) => setRequestTypes(on ? [...requestTypes, type] : requestTypes.filter((one) => one !== type))} />
              ))}
            </div>
          </fieldset>
        ) : null}
        {kind.id === "Apprise" ? <AppriseServices /> : null}
        {kind.id === "Webhook" && triggers.onRequest ? <WebhookHelp /> : null}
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
        {hasAdvanced ? <Switch label={t("Show advanced settings")} checked={advanced} onChange={setAdvanced} /> : null}
        {mediaTypes.data ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">{t("Media types")}</legend>
            <p className="text-sm text-ink-muted">{t("With some chosen, only titles of these kinds are told about; with none, titles of every kind. Health, update and maintenance messages, requests and issues are always sent.")}</p>
            {mediaTypes.data.map((type) => (
              <Switch key={type.id} label={type.plural} checked={chosenTypes.includes(type.id)} onChange={(on) => setChosenTypes(on ? [...chosenTypes, type.id] : chosenTypes.filter((id) => id !== type.id))} />
            ))}
          </fieldset>
        ) : null}
        {tags.length > 0 ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">{t("Tags")}</legend>
            <p className="text-sm text-ink-muted">{t("With tags, only titles that have one of them are told about. Health and update messages are always sent.")}</p>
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
    <Dialog open title={t("Add a connection")} onClose={onClose}>
      <ul className="grid gap-2 sm:grid-cols-2 md:grid-cols-3">
        {kinds.map((kind) => (
          <li key={kind.id}>
            <button type="button" onClick={() => onPick(kind)} className="flex min-h-11 w-full items-center rounded-lg border border-line px-3 py-2 text-start font-medium hover:border-accent">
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
  const mediaTypes = useQuery(mediaTypesQuery());
  const limit = mediaTypesOf(notification);
  const only = mediaTypes.data ? mediaTypes.data.filter((type) => limit.includes(type.id)).map((type) => type.plural) : limit;
  const failing = notification.status?.disabledTill != null && new Date(notification.status.disabledTill) > new Date();
  const test = useAction(() => apiPost<NotificationTestResult>(`/notification/${notification.id}/testsaved`, {}), {
    refresh: ["notification"],
    done: (result) => (result.isValid ? t("{name}: the test message was sent", { name: notification.name }) : undefined),
    failed: t("The test could not be run."),
    onDone: () => undefined,
  });
  return (
    <li className={`${card} flex flex-col gap-3 p-4`} data-testid="notification">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1 basis-32">
          <p className="font-medium wrap-anywhere">{notification.name}</p>
          <p className="text-sm text-ink-muted">{notification.implementationName}</p>
          {only.length > 0 ? <p className="text-sm text-ink-muted">{t("Only for {kinds}", { kinds: only.join(", ") })}</p> : null}
        </div>
        <div className="flex max-w-full flex-wrap gap-1">
          <IconButton icon="play" label={t("Test {name}", { name: notification.name })} busy={test.isPending} onClick={() => test.mutate(undefined)} />
          <IconButton icon="edit" label={t("Edit {name}", { name: notification.name })} onClick={onEdit} />
          <IconButton icon="trash" label={t("Remove {name}", { name: notification.name })} onClick={onRemove} />
        </div>
      </div>
      <div className="flex flex-wrap gap-1">
        {active.length === 0 ? <Badge>{t("Nothing is sent")}</Badge> : active.map((t) => <Badge key={t.key}>{t.label.replace(/^On /, "")}</Badge>)}
        {failing ? <Badge tone="danger">{t("Left alone after failures")}</Badge> : null}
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
    done: (_, notification) => t("{name} was removed", { name: notification.name }),
    failed: t("The notification was not removed."),
    onDone: () => setRemoving(null),
  });
  const testAll = useAction(() => apiPost<NotificationTestResult[]>("/notification/testall", {}), {
    refresh: ["notification"],
    done: (results) => {
      const failed = results.filter((r) => !r.isValid);
      return failed.length === 0 ? t("Every test message was sent") : undefined;
    },
    failed: t("The tests could not be run."),
  });

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">{t("Connections tell other services what Mediarr does: messengers, mail, scripts, webhooks, media servers and Trakt.")}</p>
      <QueryView query={kinds} loading={t("Loading")} failure={t("The kinds of connection could not be loaded.")}>
        {(kindList) => (
          <QueryView query={notifications} loading={t("Loading connections")} failure={t("The connections could not be loaded.")}>
            {(list) => (
              <section aria-labelledby="connections-heading" className="flex flex-col gap-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <h2 id="connections-heading" className="text-lg font-semibold">
                    {t("Connections")}
                  </h2>
                  <div className="flex flex-wrap gap-2">
                    {list.length > 0 ? (
                      <Button icon="play" busy={testAll.isPending} onClick={() => testAll.mutate(undefined)}>
                        {t("Test all")}
                      </Button>
                    ) : null}
                    <Button icon="plus" onClick={() => setPicking(true)}>
                      {t("Add connection")}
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
                  <EmptyState icon="settings" title={t("No connection yet")}>
                    {t("Add one to be told about grabs, imports and problems.")}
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
        title={t("Remove this connection?")}
        confirmLabel={t("Remove connection")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Mediarr stops telling {name} about what happens. Nothing is changed at the service.", { name: removing?.name })}
      </ConfirmDialog>
    </>
  );
}
