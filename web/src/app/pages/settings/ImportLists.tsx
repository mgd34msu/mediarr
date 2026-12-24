import { useMutation, useQuery } from "@tanstack/react-query";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, ApiError, apiPost, apiPut } from "@/lib/api";
import { importListExclusionsQuery, importListSchemaQuery, importListsQuery, mediaTypesQuery, rootFoldersQuery, tagsQuery, tasksQuery } from "@/lib/queries";
import type {
  Command,
  ImportListActionResult,
  ImportListExclusionInput,
  ImportListExclusionResource,
  ImportListInput,
  ImportListKindResource,
  ImportListResource,
  ImportListSchema,
  ImportListTestResult,
  ListField,
  MediaTypeDescriptor,
  Task,
  TagDetail,
} from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import type { Column } from "@/ui/DataList";
import { DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { SearchBox } from "@/ui/SearchBox";
import { LoadedSection } from "./General";
import { maskedBox } from "./inputs";
import { useUnsaved } from "./unsaved";
import { qualityProfilesQuery } from "./profiles/common";
import { locale, t, tn } from "@/lib/i18n";

const REFRESH = ["importList", "health"];
const SYNC_TASK = "ImportListSync";
const card = "rounded-xl border border-line bg-surface";

/** What the form holds for a setting: text as typed (numbers too), switches, lists of values; hidden settings as the server gave them. */
type Draft = Record<string, unknown>;

const GROUPS: [string, string][] = [
  ["program", t("Programs")],
  ["tmdb", t("TMDb")],
  ["trakt", t("Trakt")],
  ["plex", t("Plex")],
  ["simkl", t("Simkl")],
  ["lastFm", t("Last.fm")],
  ["spotify", t("Spotify")],
  ["other", t("Other")],
  ["advanced", t("Advanced")],
];

function toDraft(field: ListField, value: unknown): unknown {
  switch (field.kind.type) {
    case "checkbox":
      return value === true;
    case "number":
      return typeof value === "number" ? String(value) : "";
    case "multiSelect":
      return Array.isArray(value) ? value.map(String) : [];
    default:
      return typeof value === "string" ? value : "";
  }
}

function draftOf(fields: ListField[], settings: Record<string, unknown>): Draft {
  const draft: Draft = {};
  for (const field of fields) {
    if (field.kind.type === "signIn") continue;
    draft[field.key] = field.hidden ? (field.key in settings ? settings[field.key] : field.default) : toDraft(field, field.key in settings ? settings[field.key] : field.default);
  }
  return draft;
}

/** The settings to send for the form, and what is wrong with them. */
function settingsOf(fields: ListField[], draft: Draft): { settings: Record<string, unknown>; errors: Record<string, string> } {
  const settings: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  for (const field of fields) {
    const value = draft[field.key];
    const kind = field.kind;
    if (kind.type === "signIn" || value === undefined) continue;
    if (field.hidden) {
      settings[field.key] = value;
    } else if (kind.type === "number") {
      const text = String(value).trim();
      const number = Number(text);
      if (text === "" || !Number.isInteger(number)) errors[field.key] = t("A whole number.");
      else if (number < kind.min || number > kind.max) errors[field.key] = t("From {min} to {max}.", { min: kind.min, max: kind.max });
      else settings[field.key] = number;
    } else {
      if (field.required && typeof value === "string" && value.trim() === "") errors[field.key] = t("Required.");
      settings[field.key] = value;
    }
  }
  return { settings, errors };
}

function OptionBoxes({ label, help, options, value, onChange }: { label: string; help: string; options: { value: string; name: string }[]; value: string[]; onChange: (value: string[]) => void }) {
  return (
    <fieldset className="flex min-w-0 flex-col gap-1.5">
      <legend className="mb-1.5 text-sm font-medium">{label}</legend>
      {options.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("There is nothing to choose from yet.")}</p>
      ) : (
        <ul className="grid gap-x-4 sm:grid-cols-2">
          {options.map((option) => (
            <li key={option.value}>
              <label className="flex min-h-11 cursor-pointer items-center gap-3">
                <input
                  type="checkbox"
                  className="size-5 shrink-0 accent-(--color-accent)"
                  checked={value.includes(option.value)}
                  onChange={(event) => onChange(event.target.checked ? [...value, option.value] : value.filter((other) => other !== option.value))}
                />
                <span className="min-w-0 text-sm wrap-anywhere">{option.name}</span>
              </label>
            </li>
          ))}
        </ul>
      )}
      {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
    </fieldset>
  );
}

/** The choices of a setting that the other service gives, asked for once the connection settings are filled in. */
function ActionChoices({ field, ready, value, onChange, request }: { field: ListField; ready: boolean; value: string[]; onChange: (value: string[]) => void; request: ActionRequest }) {
  const [options, setOptions] = useState<{ value: string; name: string }[]>([]);
  const action = field.kind.type === "multiSelect" ? (field.kind.action ?? "") : "";
  const load = useAction(() => apiPost<ImportListActionResult>(`/importlist/action/${action}`, request), {
    refresh: [],
    failed: t("The choices could not be loaded."),
    onDone: (result) => {
      const data = result.data as { options?: { value: string; name: string }[] };
      setOptions(data.options ?? []);
    },
  });
  return (
    <div className="flex flex-col gap-2">
      <OptionBoxes label={field.label} help={field.help} options={options.length > 0 ? options : value.map((one) => ({ value: one, name: one }))} value={value} onChange={onChange} />
      <div>
        <Button icon="refresh" busy={load.isPending} disabled={!ready} onClick={() => load.mutate(undefined)}>
          {t("Load choices")}
        </Button>
      </div>
    </div>
  );
}

interface ActionRequest {
  implementation: string;
  mediaType: string;
  id: number | null;
  settings: Record<string, unknown>;
  query: Record<string, unknown>;
}

/** Whether asking again could end another way: not after an answer that refuses the sign-in. */
function mayPass(error: Error): boolean {
  if (!(error instanceof ApiError)) return true;
  return error.status < 400 || error.status >= 500 || error.status === 408 || error.status === 429;
}

interface SignInSession {
  data: Record<string, unknown>;
  expiresAt: number;
}

/** The sign-in of a kind: the service gives a code to enter at its site, and this asks until it is entered. */
function SignIn({ field, request, signedIn, onSignedIn }: { field: ListField; request: ActionRequest; signedIn: boolean; onSignedIn: (settings: Record<string, unknown>) => void }) {
  const [session, setSession] = useState<SignInSession | null>(null);
  const [waiting, setWaiting] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  // The sign-in being waited for. An answer about one that was cancelled or replaced is dropped.
  const live = useRef<SignInSession | null>(null);
  const hold = (next: SignInSession | null) => {
    live.current = next;
    setSession(next);
  };
  const end = (why: string | null) => {
    hold(null);
    setWaiting(null);
    setFailure(why);
  };
  const start = useAction(() => apiPost<ImportListActionResult>("/importlist/action/startAuth", request), {
    refresh: [],
    failed: t("The sign-in could not be started."),
    onDone: (result) => {
      const data = result.data as Record<string, unknown>;
      hold({ data, expiresAt: Date.now() + Math.max(60, Number(data.expiresIn ?? 600)) * 1000 });
      setWaiting(t("Waiting for you to approve it."));
      setFailure(null);
    },
  });
  // Asked every few seconds, so what goes wrong is said here, once, and not in a message each time.
  const finish = useMutation({
    mutationFn: (asked: SignInSession) => apiPost<ImportListActionResult>("/importlist/action/finishAuth", { ...request, query: asked.data }),
    onSuccess: (result, asked) => {
      if (asked !== live.current) return;
      if (result.pending) {
        const message = (result.data as { message?: string }).message;
        setWaiting(message ?? t("Waiting for you to approve it."));
        return;
      }
      end(null);
      onSignedIn(result.settings);
    },
    onError: (error, asked) => {
      if (asked !== live.current) return;
      if (mayPass(error)) setWaiting(t("The sign-in could not be checked, trying again: {message}", { message: error.message }));
      else end(error.message);
    },
  });

  const started = session?.data ?? null;
  const interval = Math.max(2, Number(started?.interval ?? 5)) * 1000;
  const polling = session !== null && !finish.isPending;
  const ask = finish.mutate;
  useEffect(() => {
    if (!polling || !session) return;
    const timer = setTimeout(() => {
      if (Date.now() > session.expiresAt) {
        live.current = null;
        setSession(null);
        setWaiting(null);
        setFailure(t("The sign-in ran out; start it again."));
      } else {
        ask(session);
      }
    }, interval);
    return () => clearTimeout(timer);
  }, [polling, session, interval, ask]);

  const url = typeof started?.url === "string" ? started.url : null;
  const code = typeof started?.userCode === "string" ? started.userCode : null;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3">
      <p className="text-sm font-medium">{field.label}</p>
      <p className="text-sm text-ink-muted">{field.help}</p>
      {signedIn && !started ? <Badge tone="ok">{t("Signed in")}</Badge> : null}
      {started ? (
        <div role="status" className="flex flex-col gap-1 text-sm">
          {url ? (
            <p>
              {t("Open")}{" "}
              <a href={url} target="_blank" rel="noreferrer noopener" className="text-accent underline wrap-anywhere">
                {url}
              </a>
              {code ? "" : " " + t("and approve the request.")}
            </p>
          ) : null}
          {code ? (
            <p>
              {t("Enter the code")}{" "}<strong className="font-mono text-base">{code}</strong>{" "}{t("there.")}
            </p>
          ) : null}
          {typeof started.instructions === "string" ? <p className="text-ink-muted">{started.instructions}</p> : null}
          {waiting ? <p className="text-ink-muted">{waiting}</p> : null}
        </div>
      ) : null}
      {failure ? (
        <p role="alert" className="text-sm text-danger">
          {failure}
        </p>
      ) : null}
      <div className="flex flex-wrap gap-2">
        <Button icon="play" busy={start.isPending} onClick={() => start.mutate(undefined)}>
          {signedIn ? t("Sign in again") : t("Sign in")}
        </Button>
        {session ? <Button onClick={() => end(null)}>{t("Cancel the sign-in")}</Button> : null}
      </div>
    </div>
  );
}

function SettingControl({ field, value, error, onChange }: { field: ListField; value: unknown; error: string | undefined; onChange: (value: unknown) => void }) {
  const kind = field.kind;
  const placeholder = field.placeholder ?? undefined;
  switch (kind.type) {
    case "checkbox":
      return <Switch label={field.label} help={field.help} checked={value === true} onChange={onChange} />;
    case "select":
      return (
        <SelectField label={field.label} help={field.help} error={error} value={String(value ?? "")} onChange={(event) => onChange(event.target.value)}>
          {kind.options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
      );
    case "multiSelect":
      return (
        <OptionBoxes
          label={field.label}
          help={field.help}
          options={kind.options.map((option) => ({ value: option.value, name: option.label }))}
          value={Array.isArray(value) ? (value as string[]) : []}
          onChange={onChange}
        />
      );
    default:
      return (
        <TextField
          label={field.label}
          help={field.help}
          error={error}
          type={kind.type === "password" ? "password" : "text"}
          inputMode={kind.type === "number" ? "numeric" : undefined}
          value={String(value ?? "")}
          placeholder={placeholder}
          {...(kind.type === "password" ? maskedBox : {})}
          onChange={(event) => onChange(event.target.value)}
          autoComplete={kind.type === "password" ? "new-password" : "off"}
          autoCapitalize="none"
          spellCheck={false}
          required={field.required}
        />
      );
  }
}

function TestResult({ result }: { result: ImportListTestResult }) {
  if (result.failures.length === 0) {
    return (
      <p role="status" className="rounded-lg border border-ok/50 p-3 text-sm text-ok">
        {tn("The list answered with one title.", "The list answered with {count} titles.", result.count)}
      </p>
    );
  }
  return (
    <ul role="status" className="flex flex-col gap-2">
      {result.failures.map((failure, index) => (
        <li key={`${failure.field ?? ""}-${index}`} className={`rounded-lg border p-3 text-sm ${failure.warning ? "border-warn/50 text-warn" : "border-danger/50 text-danger"}`}>
          {failure.message}
        </li>
      ))}
    </ul>
  );
}

function ListForm({ kind, list, schema, descriptors, tags, onClose }: { kind: ImportListKindResource; list: ImportListResource | null; schema: ImportListSchema; descriptors: MediaTypeDescriptor[]; tags: TagDetail[]; onClose: () => void }) {
  const [mediaType, setMediaType] = useState(list?.mediaType ?? kind.mediaTypes[0] ?? "");
  const media = schema.mediaTypes.find((one) => one.id === mediaType);
  const descriptor = descriptors.find((one) => one.id === mediaType);
  const [name, setName] = useState(list?.name ?? kind.name);
  const [enabled, setEnabled] = useState(list?.enabled ?? true);
  const [enableAuto, setEnableAuto] = useState(list?.enableAuto ?? true);
  const [monitor, setMonitor] = useState(list?.monitor ?? media?.monitorOptions[0]?.value ?? "");
  const [searchOnAdd, setSearchOnAdd] = useState(list?.searchOnAdd ?? true);
  const [rootFolder, setRootFolder] = useState(list?.rootFolderId != null ? String(list.rootFolderId) : "");
  const [profile, setProfile] = useState(list?.profileId != null ? String(list.profileId) : "");
  const [versionData, setVersionData] = useState<Record<string, unknown>>((list?.versionData as Record<string, unknown> | undefined) ?? {});
  const [chosenTags, setChosenTags] = useState<number[]>(list?.tags ?? []);
  const [draft, setDraft] = useState(() => draftOf(kind.fields, (list?.settings as Record<string, unknown> | undefined) ?? {}));
  const [advanced, setAdvanced] = useState(false);
  const [tried, setTried] = useState(false);
  const [test, setTest] = useState<ImportListTestResult | null>(null);
  const roots = useQuery(rootFoldersQuery());
  const profiles = useQuery(qualityProfilesQuery(mediaType));

  const { settings, errors } = settingsOf(kind.fields, draft);
  const nameError = name.trim() === "" ? t("Required.") : undefined;
  const rootError = enableAuto && rootFolder === "" ? t("A list that adds titles needs a root folder.") : undefined;
  const valid = Object.keys(errors).length === 0 && !nameError && !rootError;
  const input: ImportListInput = {
    name: name.trim(),
    implementation: kind.id,
    mediaType,
    enabled,
    enableAuto,
    monitor,
    searchOnAdd,
    rootFolderId: rootFolder === "" ? null : Number(rootFolder),
    profileId: profile === "" ? null : Number(profile),
    versionData,
    settings,
    tags: chosenTags,
  };
  const request: ActionRequest = { implementation: kind.id, mediaType, id: list?.id ?? null, settings, query: {} };

  const save = useAction(() => (list ? apiPut<ImportListResource>(`/importlist/${list.id}`, input) : apiPost<ImportListResource>("/importlist", input)), {
    refresh: REFRESH,
    done: (saved) => t("{name} was saved", { name: saved.name }),
    failed: t("The import list was not saved."),
    onDone: onClose,
  });
  const testing = useAction(() => apiPost<ImportListTestResult>(list ? `/importlist/${list.id}/test` : "/importlist/test", input), {
    refresh: list ? REFRESH : [],
    failed: t("The test could not be run."),
    onDone: (result) => setTest(result),
  });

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
  const visible = kind.fields.filter((field) => !field.hidden && (advanced || !field.advanced));
  const hasAdvanced = kind.fields.some((field) => field.advanced && !field.hidden);
  const rootFolders = (roots.data ?? []).filter((folder) => folder.mediaType === mediaType);
  const connectionReady = kind.fields.filter((field) => field.required && field.kind.type !== "multiSelect").every((field) => String(draft[field.key] ?? "").trim() !== "");
  const formId = "import-list-form";
  const shownErrors = tried ? errors : {};

  return (
    <Dialog
      open
      title={list ? t("Edit {name}", { name: list.name }) : t("Add {name}", { name: kind.name })}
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
              if (Object.keys(errors).length === 0) testing.mutate(undefined);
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
        <p className="text-sm text-ink-muted">
          {kind.description}{" "}
          {kind.infoUrl ? (
            <a href={kind.infoUrl} target="_blank" rel="noreferrer noopener" className="text-accent underline">
              {t("About {name}", { name: kind.name })}
            </a>
          ) : null}
        </p>
        <TextField label={t("Name")} value={name} error={tried ? nameError : undefined} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        {kind.mediaTypes.length > 1 && !list ? (
          <SelectField
            label={t("Media type")}
            value={mediaType}
            onChange={(event) => {
              setMediaType(event.target.value);
              setRootFolder("");
              setProfile("");
              setVersionData({});
              setMonitor(schema.mediaTypes.find((one) => one.id === event.target.value)?.monitorOptions[0]?.value ?? "");
            }}
          >
            {kind.mediaTypes.map((id) => (
              <option key={id} value={id}>
                {schema.mediaTypes.find((one) => one.id === id)?.label ?? id}
              </option>
            ))}
          </SelectField>
        ) : null}
        <Switch label={t("Enabled")} help={t("The list is read on schedule.")} checked={enabled} onChange={setEnabled} />
        <Switch label={t("Add automatically")} help={t("Titles the list returns are added to the library. Off, they are only shown.")} checked={enableAuto} onChange={setEnableAuto} />
        <SelectField label={t("Root folder")} help={t("Where titles from this list are added.")} error={tried ? rootError : undefined} value={rootFolder} onChange={(event) => setRootFolder(event.target.value)}>
          <option value="">{t("None")}</option>
          {rootFolders.map((folder) => (
            <option key={folder.id} value={folder.id}>
              {folder.path}
            </option>
          ))}
        </SelectField>
        <SelectField label={t("Quality profile")} help={t("The first in the list when none is chosen.")} value={profile} onChange={(event) => setProfile(event.target.value)}>
          <option value="">{t("Default")}</option>
          {(profiles.data ?? []).map((one) => (
            <option key={one.id} value={one.id}>
              {one.name}
            </option>
          ))}
        </SelectField>
        <SelectField label={t("Monitor")} help={t("What is monitored of a title that is added.")} value={monitor} onChange={(event) => setMonitor(event.target.value)}>
          {(media?.monitorOptions ?? []).map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        {(descriptor?.versionFields ?? []).map((field) => {
          const current = field.key in versionData ? versionData[field.key] : field.default;
          if (field.kind.type === "oneOf") {
            return (
              <SelectField key={field.key} label={field.label} help={field.help} value={String(current ?? "")} onChange={(event) => setVersionData({ ...versionData, [field.key]: event.target.value })}>
                {field.kind.options.map((option) => (
                  <option key={option.value} value={option.value}>
                    {option.label}
                  </option>
                ))}
              </SelectField>
            );
          }
          if (field.kind.type === "boolean") return <Switch key={field.key} label={field.label} help={field.help} checked={current === true} onChange={(on) => setVersionData({ ...versionData, [field.key]: on })} />;
          return null;
        })}
        {(media?.addFields ?? []).map((field) => (
          <SettingControl key={field.key} field={field} value={versionData[field.key] ?? field.default} error={undefined} onChange={(value) => setVersionData({ ...versionData, [field.key]: value })} />
        ))}
        <Switch label={t("Search on add")} help={t("Look for releases right after a title is added. Not done when nothing is monitored.")} checked={searchOnAdd} onChange={setSearchOnAdd} />
        {visible.map((field) => {
          const kindOfField = field.kind;
          if (kindOfField.type === "signIn") {
            return (
              <SignIn
                key={field.key}
                field={field}
                request={request}
                signedIn={kind.fields.some((other) => other.hidden && other.key === "accessToken" && typeof draft[other.key] === "string" && draft[other.key] !== "")}
                onSignedIn={(got) => setDraft({ ...draft, ...got })}
              />
            );
          }
          if (kindOfField.type === "multiSelect" && kindOfField.action) {
            return (
              <ActionChoices
                key={field.key}
                field={field}
                ready={connectionReady}
                value={Array.isArray(draft[field.key]) ? (draft[field.key] as string[]) : []}
                onChange={(value) => setDraft({ ...draft, [field.key]: value })}
                request={request}
              />
            );
          }
          return <SettingControl key={field.key} field={field} value={draft[field.key]} error={shownErrors[field.key]} onChange={(value) => setDraft({ ...draft, [field.key]: value })} />;
        })}
        {hasAdvanced ? <Switch label={t("Show advanced settings")} checked={advanced} onChange={setAdvanced} /> : null}
        {tags.length > 0 ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">{t("Tags")}</legend>
            <p className="text-sm text-ink-muted">{t("Added to every title this list adds.")}</p>
            {tags.map((tag) => (
              <Switch key={tag.id} label={tag.label} checked={chosenTags.includes(tag.id)} onChange={(on) => setChosenTags(on ? [...chosenTags, tag.id] : chosenTags.filter((id) => id !== tag.id))} />
            ))}
          </fieldset>
        ) : null}
        {test ? <TestResult result={test} /> : null}
      </form>
    </Dialog>
  );
}

function KindPicker({ kinds, onPick, onClose }: { kinds: ImportListKindResource[]; onPick: (kind: ImportListKindResource) => void; onClose: () => void }) {
  return (
    <Dialog open title={t("Add an import list")} onClose={onClose}>
      <div className="flex flex-col gap-6">
        {GROUPS.map(([type, label]) => {
          const list = kinds.filter((kind) => kind.listType === type);
          if (list.length === 0) return null;
          return (
            <section key={type} aria-label={label}>
              <h3 className="mb-2 text-sm font-semibold text-ink-muted">{label}</h3>
              <ul className="grid gap-2 sm:grid-cols-2">
                {list.map((kind) => (
                  <li key={kind.id}>
                    <button type="button" onClick={() => onPick(kind)} className="flex min-h-11 w-full flex-col items-start rounded-lg border border-line px-3 py-2 text-start hover:border-accent">
                      <span className="font-medium">{kind.name}</span>
                      <span className="text-xs text-ink-muted">{kind.description}</span>
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          );
        })}
      </div>
    </Dialog>
  );
}

function ListRow({ list, onEdit, onRemove, onSync }: { list: ImportListResource; onEdit: () => void; onRemove: () => void; onSync: () => void }) {
  const failing = list.health.disabledTill !== null && new Date(list.health.disabledTill) > new Date();
  // Why not every title on the list is known, from a server that tells it. What a disabled
  // list holds counts for nothing: cleaning the library neither asks it nor waits for it.
  const { incomplete }: ImportListResource["health"] & { incomplete?: string | null } = list.health;
  return (
    <li className="flex items-start justify-between gap-3 px-4 py-3" data-testid="import-list">
      <div className="min-w-0 flex-1">
        <p className="font-medium">{list.name}</p>
        <p className="mt-1 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
          <span>{list.implementationName}</span>
          {list.enabled ? <Badge tone="ok">{t("Enabled")}</Badge> : <Badge>{t("Disabled")}</Badge>}
          {list.enableAuto ? <Badge tone="accent">{t("Adds automatically")}</Badge> : <Badge>{t("Only shown")}</Badge>}
          {failing ? <Badge tone="danger">{t("Left alone after failures")}</Badge> : null}
          {list.health.lastSync ? <span>{t("Read {value}", { value: new Date(list.health.lastSync).toLocaleString(locale()) })}</span> : <span>{t("Not read yet")}</span>}
        </p>
        {list.health.lastError ? (
          <p className="mt-1 text-sm wrap-anywhere text-danger">{list.health.lastError}</p>
        ) : list.enabled && incomplete ? (
          <p className="mt-1 text-sm wrap-anywhere text-warn">
            {t("Not everything on this list is known: {reason}. Until it is, titles of the same media type that are on no list are left as they are.", { reason: incomplete })}
          </p>
        ) : null}
      </div>
      <div className="flex shrink-0 gap-1">
        <IconButton icon="refresh" label={t("Read {name} now", { name: list.name })} onClick={onSync} />
        <IconButton icon="edit" label={t("Edit {name}", { name: list.name })} onClick={onEdit} />
        <IconButton icon="trash" label={t("Remove {name}", { name: list.name })} onClick={onRemove} />
      </div>
    </li>
  );
}

/** How often the lists are read: the task's interval, which cannot go below what the services allow. */
function SyncOptions() {
  const tasks = useQuery(tasksQuery());
  const task = tasks.data?.find((one: Task) => one.name === SYNC_TASK);
  const [hours, setHours] = useState<string | null>(null);
  const shown = hours ?? (task ? String(Math.round((task.intervalSecs / 3600) * 100) / 100) : "");
  const number = Number(shown);
  const min = task ? task.minIntervalSecs / 3600 : 6;
  const max = task ? task.maxIntervalSecs / 3600 : 168;
  const error = Number.isFinite(number) && number >= min && number <= max ? undefined : t("From {min} to {max} hours.", { min, max });
  const save = useAction(() => apiPut<Task>(`/task/${SYNC_TASK}`, { intervalSecs: Math.round(number * 3600) }), {
    refresh: ["task"],
    done: () => t("The interval was saved"),
    failed: t("The interval was not saved."),
    onDone: () => setHours(null),
  });
  const sync = useAction(() => apiPost<Command>("/importlist/sync", {}), { refresh: ["command", "importList"], done: () => t("Reading the lists"), failed: t("The lists could not be read.") });
  const leaving = useUnsaved(hours !== null);
  return (
    <section aria-labelledby="sync-heading" className={`${card} flex flex-col gap-3 p-4`}>
      <h2 id="sync-heading" className="text-lg font-semibold">
        {t("Reading the lists")}
      </h2>
      <TextField
        label={t("Hours between readings")}
        help={t("A list is read no more often than its service allows, whatever is set here.")}
        inputMode="decimal"
        value={shown}
        error={error}
        disabled={!task}
        onChange={(event) => setHours(event.target.value)}
      />
      <div className="flex flex-wrap gap-2">
        <Button variant="primary" busy={save.isPending} disabled={!task || error !== undefined || hours === null} onClick={() => save.mutate(undefined)}>
          {t("Save")}
        </Button>
        <Button icon="refresh" busy={sync.isPending} onClick={() => sync.mutate(undefined)}>
          {t("Read lists now")}
        </Button>
      </div>
      {leaving}
    </section>
  );
}

type MediaKind = ImportListSchema["mediaTypes"][number]["kind"];

/** The identifiers by which the titles of each kind are known, and what to say when none is given. */
const EXCLUSION_IDS: Record<MediaKind, { none: string; fields: { source: string; label: string; placeholder?: string }[] }> = {
  movie: {
    none: t("Give the TMDb id or the IMDb id."),
    fields: [
      { source: "tmdb", label: t("TMDb id") },
      { source: "imdb", label: t("IMDb id"), placeholder: "tt0000000" },
    ],
  },
  series: {
    none: t("Give the TVDB, TMDb or IMDb id."),
    fields: [
      { source: "tvdb", label: t("TVDB id") },
      { source: "tmdb", label: t("TMDb id") },
      { source: "imdb", label: t("IMDb id"), placeholder: "tt0000000" },
    ],
  },
  music: {
    none: t("Give the MusicBrainz id of the artist."),
    fields: [{ source: "musicbrainz", label: t("MusicBrainz artist id"), placeholder: "00000000-0000-0000-0000-000000000000" }],
  },
};

function ExclusionForm({ mediaTypes, onClose }: { mediaTypes: ImportListSchema["mediaTypes"]; onClose: () => void }) {
  const [mediaType, setMediaType] = useState(mediaTypes[0]?.id ?? "");
  const [title, setTitle] = useState("");
  const [year, setYear] = useState("");
  const [ids, setIds] = useState<Record<string, string>>({});
  const [tried, setTried] = useState(false);
  const yearNumber = year.trim() === "" ? null : Number(year);
  const yearError = yearNumber === null || (Number.isInteger(yearNumber) && yearNumber > 0 && yearNumber < 10000) ? undefined : t("A four digit year.");
  const wanted = EXCLUSION_IDS[mediaTypes.find((one) => one.id === mediaType)?.kind ?? "movie"];
  const titleError = title.trim() === "" ? t("Required.") : undefined;
  const links: Record<string, string> = {};
  for (const { source } of wanted.fields) {
    const id = (ids[source] ?? "").trim();
    // Lists name MusicBrainz ids in small letters, and an exclusion matches letter for letter.
    if (id) links[source] = source === "musicbrainz" ? id.toLowerCase() : id;
  }
  // The address of an artist's page, say, would be kept and never match anything.
  const shapeError = links.musicbrainz && !/^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/.test(links.musicbrainz) ? t("The id at the end of the artist's address at MusicBrainz.") : undefined;
  const linksError = Object.keys(links).length === 0 ? wanted.none : shapeError;
  const input: ImportListExclusionInput = { mediaType, links, title: title.trim(), year: yearNumber };
  const save = useAction(() => apiPost<ImportListExclusionResource>("/exclusions", input), {
    refresh: ["importListExclusion"],
    done: (saved) => t("{title} is excluded", { title: saved.title }),
    failed: t("The exclusion was not saved."),
    onDone: onClose,
  });
  const valid = !yearError && !linksError && !titleError;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    setTried(true);
    if (valid) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={t("Exclude a title")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form="exclusion-form" busy={save.isPending}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id="exclusion-form" onSubmit={submit} className="flex flex-col gap-4" noValidate>
        {mediaTypes.length > 1 ? (
          <SelectField label={t("Media type")} value={mediaType} onChange={(event) => setMediaType(event.target.value)}>
            {mediaTypes.map((one) => (
              <option key={one.id} value={one.id}>
                {one.label}
              </option>
            ))}
          </SelectField>
        ) : null}
        <TextField label={t("Title")} value={title} error={tried ? titleError : undefined} onChange={(event) => setTitle(event.target.value)} autoComplete="off" required />
        <TextField label={t("Year")} inputMode="numeric" value={year} error={tried ? yearError : undefined} onChange={(event) => setYear(event.target.value)} autoComplete="off" />
        {wanted.fields.map((field, index) => (
          <TextField
            key={field.source}
            label={field.label}
            placeholder={field.placeholder}
            inputMode={field.source === "tmdb" || field.source === "tvdb" ? "numeric" : undefined}
            value={ids[field.source] ?? ""}
            error={tried && index === 0 ? linksError : undefined}
            onChange={(event) => setIds({ ...ids, [field.source]: event.target.value })}
            autoComplete="off"
            autoCapitalize="none"
            spellCheck={false}
          />
        ))}
      </form>
    </Dialog>
  );
}

function Exclusions({ schema }: { schema: ImportListSchema }) {
  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [adding, setAdding] = useState(false);
  const [selected, setSelected] = useState<Set<string | number>>(new Set());
  const [removing, setRemoving] = useState<number[] | null>(null);
  const exclusions = useQuery(importListExclusionsQuery({ page, search }));
  // A later page whose last entry was removed leads back to the last page there is.
  const found = exclusions.data;
  const lastPage = found && found.records.length === 0 ? Math.max(1, Math.ceil(found.total / found.pageSize)) : null;
  if (lastPage !== null && lastPage < page) setPage(lastPage);
  const remove = useAction((ids: number[]) => (ids.length === 1 ? apiDelete(`/exclusions/${ids[0]}`) : apiDelete("/exclusions/bulk", { ids })), {
    refresh: ["importListExclusion"],
    done: (_, ids) => (ids.length === 1 ? t("The exclusion was removed") : t("{length} exclusions were removed", { length: ids.length })),
    failed: t("The exclusions were not removed."),
    onDone: (_, ids) => {
      setRemoving(null);
      // Only what is gone leaves the ticks.
      setSelected((current) => new Set([...current].filter((id) => !ids.includes(Number(id)))));
    },
  });
  const columns: Column<ImportListExclusionResource>[] = [
    { id: "title", header: t("Title"), primary: true, cell: (row) => row.title },
    { id: "year", header: t("Year"), cell: (row) => row.year ?? "" },
    {
      id: "links",
      header: t("Identifiers"),
      wideOnly: true,
      cell: (row) =>
        Object.entries(row.links)
          .map(([source, value]) => `${source}: ${value}`)
          .join(", "),
    },
  ];
  return (
    <section aria-labelledby="exclusions-heading" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="exclusions-heading" className="text-lg font-semibold">
          {t("Exclusions")}
        </h2>
        <div className="flex flex-wrap gap-2">
          {selected.size > 0 ? (
            <Button variant="danger" icon="trash" onClick={() => setRemoving([...selected].map(Number))}>
              {t("Remove {size}", { size: selected.size })}
            </Button>
          ) : null}
          <Button icon="plus" onClick={() => setAdding(true)}>
            {t("Add exclusion")}
          </Button>
        </div>
      </div>
      <p className="text-sm text-ink-muted">{t("Titles on this list are never added by an import list, whichever list returns them.")}</p>
      <SearchBox
        key={search}
        label={t("Search exclusions")}
        value={search}
        onSearch={(text) => {
          setSearch(text);
          setPage(1);
          setSelected(new Set());
        }}
      />
      <QueryView query={exclusions} loading={t("Loading exclusions")} failure={t("The exclusions could not be loaded.")}>
        {(result) =>
          result.records.length === 0 ? (
            <EmptyState icon="shield" title={t("No exclusions")}>
              {search ? t("No exclusion matches the search.") : t("Titles you exclude are listed here.")}
            </EmptyState>
          ) : (
            <>
              <DataList
                label={t("Exclusions")}
                columns={columns}
                rows={result.records}
                rowKey={(row) => row.id}
                actions={(row) => <IconButton icon="trash" label={t("Remove the exclusion of {title}", { title: row.title })} onClick={() => setRemoving([row.id])} />}
                selection={{
                  selected,
                  // What is ticked on other pages stays ticked, also when all of this one are chosen or cleared.
                  onChange: (chosen) => {
                    const shown = new Set<string | number>(result.records.map((row) => row.id));
                    setSelected(new Set([...[...selected].filter((id) => !shown.has(id)), ...chosen]));
                  },
                  label: (row) => t("Select {title}", { title: row.title }),
                }}
              />
              <Pagination page={result.page} pageSize={result.pageSize} total={result.total} onPage={setPage} />
            </>
          )
        }
      </QueryView>
      {adding ? <ExclusionForm mediaTypes={schema.mediaTypes} onClose={() => setAdding(false)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove the exclusions?")}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {tn("Lists may add this title again.", "Lists may add these titles again.", removing?.length ?? 0)}
      </ConfirmDialog>
    </section>
  );
}

export function ImportListsPage() {
  const schema = useQuery(importListSchemaQuery());
  const lists = useQuery(importListsQuery());
  const tags = useQuery(tagsQuery());
  const descriptors = useQuery(mediaTypesQuery());
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<{ kind: ImportListKindResource; list: ImportListResource | null } | null>(null);
  const [removing, setRemoving] = useState<ImportListResource | null>(null);
  const remove = useAction((list: ImportListResource) => apiDelete(`/importlist/${list.id}`), {
    refresh: REFRESH,
    done: (_, list) => t("{name} was removed", { name: list.name }),
    failed: t("The import list was not removed."),
    onDone: () => setRemoving(null),
  });
  const sync = useAction((list: ImportListResource) => apiPost<Command>("/importlist/sync", { listId: list.id }), {
    refresh: ["command", "importList"],
    done: (_, list) => t("Reading {name}", { name: list.name }),
    failed: t("The list could not be read."),
  });

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">{t("Import lists tell Mediarr what to add: the lists of the services you use, and of other programs. Each list is read on schedule and what it returns is added to the library.")}</p>
      <QueryView query={schema} loading={t("Loading")} failure={t("The kinds of import list could not be loaded.")}>
        {(kindSchema) => (
          <div className="flex flex-col gap-10">
            <QueryView query={lists} loading={t("Loading import lists")} failure={t("The import lists could not be loaded.")}>
              {(list) => (
                <section aria-labelledby="lists-heading" className="flex flex-col gap-3">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <h2 id="lists-heading" className="text-lg font-semibold">
                      {t("Import lists")}
                    </h2>
                    <Button icon="plus" onClick={() => setPicking(true)}>
                      {t("Add list")}
                    </Button>
                  </div>
                  {list.length === 0 ? (
                    <EmptyState icon="library" title={t("No import list yet")}>
                      {t("Add one to have titles added from a service or another program.")}
                    </EmptyState>
                  ) : (
                    GROUPS.map(([type, label]) => {
                      const group = list.filter((one) => one.listType === type);
                      if (group.length === 0) return null;
                      return (
                        <div key={type} className="flex flex-col gap-2">
                          <h3 className="text-sm font-semibold text-ink-muted">{label}</h3>
                          <ul className={`${card} divide-y divide-line`}>
                            {group.map((one) => {
                              const kind = kindSchema.kinds.find((k) => k.id === one.implementation);
                              return <ListRow key={one.id} list={one} onEdit={() => kind && setEditing({ kind, list: one })} onRemove={() => setRemoving(one)} onSync={() => sync.mutate(one)} />;
                            })}
                          </ul>
                        </div>
                      );
                    })
                  )}
                </section>
              )}
            </QueryView>
            <SyncOptions />
            <LoadedSection name="importLists" />
            <Exclusions schema={kindSchema} />
            {picking ? (
              <KindPicker
                kinds={kindSchema.kinds}
                onClose={() => setPicking(false)}
                onPick={(kind) => {
                  setPicking(false);
                  setEditing({ kind, list: null });
                }}
              />
            ) : null}
            {editing ? <ListForm kind={editing.kind} list={editing.list} schema={kindSchema} descriptors={descriptors.data ?? []} tags={tags.data ?? []} onClose={() => setEditing(null)} /> : null}
          </div>
        )}
      </QueryView>
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this import list?")}
        confirmLabel={t("Remove list")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Mediarr stops reading {name}. Titles it added stay in the library.", { name: removing?.name })}
      </ConfirmDialog>
    </>
  );
}
