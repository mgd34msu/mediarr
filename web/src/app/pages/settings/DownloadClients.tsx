import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { downloadClientKindsQuery, downloadClientsQuery, tagsQuery } from "@/lib/queries";
import type { ClientField, ClientScope, DownloadClientActionOption, DownloadClientInput, DownloadClientKind, DownloadClientTest, DownloadClientView, TagDetail } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { LoadedSection } from "./General";
import { t, tn } from "@/lib/i18n";
import { maskedBox } from "./inputs";

const REFRESH = ["downloadClient", "health"];
const card = "rounded-xl border border-line bg-surface";

/** What a control holds while it is being edited: numbers and lists as the text typed. */
type FormValue = string | boolean;
type FieldDraft = FormValue | Record<string, FormValue>;

function toForm(field: ClientField, value: unknown): FormValue {
  switch (field.kind.type) {
    case "checkbox":
      return value === true;
    case "number":
    case "decimal":
      return typeof value === "number" ? String(value) : "";
    case "textList":
      return Array.isArray(value) ? value.filter((item): item is string => typeof item === "string").join(", ") : "";
    default:
      return typeof value === "string" ? value : "";
  }
}

/** The value to send for what was typed, or why it cannot be sent. */
function fromForm(field: ClientField, value: FormValue): { value: unknown } | { error: string } {
  const kind = field.kind;
  switch (kind.type) {
    case "checkbox":
      return { value: value === true };
    case "number":
    case "decimal": {
      const text = String(value).trim();
      const number = Number(text);
      if (text === "" || !Number.isFinite(number)) return { error: t("A number.") };
      if (kind.type === "number" && !Number.isInteger(number)) return { error: t("A whole number.") };
      if (number < kind.min || number > kind.max) return { error: t("From {min} to {max}.", { min: kind.min, max: kind.max }) };
      return { value: number };
    }
    case "textList":
      return {
        value: String(value)
          .split(/[,\n]/)
          .map((item) => item.trim())
          .filter(Boolean),
      };
    default: {
      const text = String(value);
      if (field.required && text.trim() === "") return { error: t("Required.") };
      return { value: text };
    }
  }
}

function draftOf(fields: ClientField[], settings: Record<string, unknown>, scopes: ClientScope[]): Record<string, FieldDraft> {
  const draft: Record<string, FieldDraft> = {};
  for (const field of fields) {
    const value = field.key in settings ? settings[field.key] : field.default;
    if (field.perMedia) {
      const values = value && typeof value === "object" && !Array.isArray(value) ? (value as Record<string, unknown>) : {};
      const defaults = field.default && typeof field.default === "object" ? (field.default as Record<string, unknown>) : {};
      draft[field.key] = Object.fromEntries(scopes.map((scope) => [scope.id, toForm(field, scope.id in values ? values[scope.id] : defaults[scope.id])]));
    } else {
      draft[field.key] = toForm(field, value);
    }
  }
  return draft;
}

function settingsOf(fields: ClientField[], draft: Record<string, FieldDraft>): { settings: Record<string, unknown>; errors: Record<string, string> } {
  const settings: Record<string, unknown> = {};
  const errors: Record<string, string> = {};
  for (const field of fields) {
    const value = draft[field.key];
    if (value === undefined) continue;
    if (field.perMedia && typeof value === "object") {
      const out: Record<string, unknown> = {};
      for (const [scope, one] of Object.entries(value)) {
        const result = fromForm(field, one);
        if ("error" in result) errors[`${field.key}.${scope}`] = result.error;
        else out[scope] = result.value;
      }
      settings[field.key] = out;
    } else if (typeof value !== "object") {
      const result = fromForm(field, value);
      if ("error" in result) errors[field.key] = result.error;
      else settings[field.key] = result.value;
    }
  }
  return { settings, errors };
}

/** The id of the list of the client's own categories, offered in its category fields. */
const CATEGORY_LIST = "download-client-categories";

function isCategory(field: ClientField): boolean {
  return field.key.toLowerCase().includes("category");
}

function Control({ field, label, value, error, onChange, categories }: { field: ClientField; label: string; value: FormValue; error: string | undefined; onChange: (value: FormValue) => void; categories: boolean }) {
  const kind = field.kind;
  const help = [field.help, field.unit ? t("In {unit}.", { unit: field.unit }) : ""].filter(Boolean).join(" ");
  if (kind.type === "checkbox") return <Switch label={label} help={help} checked={value === true} onChange={onChange} />;
  if (kind.type === "select") {
    return (
      <SelectField label={label} help={help} error={error} value={String(value)} onChange={(event) => onChange(event.target.value)}>
        {kind.options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </SelectField>
    );
  }
  const numeric = kind.type === "number" || kind.type === "decimal";
  return (
    <TextField
      label={label}
      help={help}
      error={error}
      type={kind.type === "password" ? "password" : "text"}
      inputMode={numeric ? "decimal" : undefined}
      value={String(value)}
      placeholder={field.placeholder ?? undefined}
      {...(kind.type === "password" ? maskedBox : {})}
      onChange={(event) => onChange(event.target.value)}
      autoComplete={kind.type === "password" ? "new-password" : "off"}
      autoCapitalize="none"
      spellCheck={false}
      required={field.required}
      list={categories && isCategory(field) && kind.type === "text" ? CATEGORY_LIST : undefined}
    />
  );
}

function SettingField({
  field,
  scopes,
  value,
  errors,
  onChange,
  categories,
}: {
  field: ClientField;
  scopes: ClientScope[];
  value: FieldDraft;
  errors: Record<string, string>;
  onChange: (value: FieldDraft) => void;
  categories: boolean;
}) {
  if (field.perMedia && typeof value === "object") {
    return (
      <fieldset className="flex flex-col gap-3 rounded-lg border border-line p-3">
        <legend className="px-1 text-sm font-medium">{field.label}</legend>
        {scopes.map((scope) => (
          <Control
            key={scope.id}
            field={{ ...field, help: "" }}
            label={scope.label}
            value={value[scope.id] ?? ""}
            error={errors[`${field.key}.${scope.id}`]}
            onChange={(one) => onChange({ ...value, [scope.id]: one })}
            categories={categories}
          />
        ))}
        {field.help ? <p className="text-sm text-ink-muted">{field.help}</p> : null}
      </fieldset>
    );
  }
  if (typeof value === "object") return null;
  return <Control field={field} label={field.label} value={value} error={errors[field.key]} onChange={onChange} categories={categories} />;
}

function TestResult({ result }: { result: DownloadClientTest }) {
  if (result.failures.length === 0) {
    return (
      <p role="status" className="rounded-lg border border-ok/50 p-3 text-sm text-ok">
        {t("The client answered and everything checked is in order.")}
      </p>
    );
  }
  return (
    <ul role="status" className="flex flex-col gap-2">
      {result.failures.map((failure, index) => (
        <li key={`${failure.field ?? ""}-${index}`} className={`rounded-lg border p-3 text-sm ${failure.warning ? "border-warn/50 text-warn" : "border-danger/50 text-danger"}`}>
          <p>{failure.message}</p>
          {failure.detail ? <p className="mt-1 text-ink-muted">{failure.detail}</p> : null}
        </li>
      ))}
    </ul>
  );
}

function ClientForm({ kind, client, tags, onClose }: { kind: DownloadClientKind; client: DownloadClientView | null; tags: TagDetail[]; onClose: () => void }) {
  const [name, setName] = useState(client?.name ?? kind.name);
  const [enable, setEnable] = useState(client?.enable ?? true);
  const [priority, setPriority] = useState(String(client?.priority ?? 1));
  const [removeCompleted, setRemoveCompleted] = useState(client?.removeCompletedDownloads ?? true);
  const [removeFailed, setRemoveFailed] = useState(client?.removeFailedDownloads ?? true);
  const [chosenTags, setChosenTags] = useState<number[]>(client?.tags ?? []);
  const [draft, setDraft] = useState(() => draftOf(kind.fields, (client?.settings as Record<string, unknown> | undefined) ?? {}, kind.scopes));
  const [advanced, setAdvanced] = useState(false);
  const [tried, setTried] = useState(false);
  const [test, setTest] = useState<DownloadClientTest | null>(null);
  const [categories, setCategories] = useState<string[] | null>(null);

  const { settings, errors } = settingsOf(kind.fields, draft);
  const priorityNumber = Number(priority);
  const priorityError = Number.isInteger(priorityNumber) && priorityNumber >= 1 && priorityNumber <= 50 ? undefined : t("A whole number from 1 to 50.");
  const nameError = name.trim() === "" ? t("Required.") : undefined;
  const valid = Object.keys(errors).length === 0 && !priorityError && !nameError;
  const input: DownloadClientInput = {
    name: name.trim(),
    implementation: kind.id,
    enable,
    priority: priorityNumber,
    removeCompletedDownloads: removeCompleted,
    removeFailedDownloads: removeFailed,
    settings,
    tags: chosenTags,
  };

  const save = useAction(() => (client ? apiPut<DownloadClientView>(`/downloadclient/${client.id}`, input) : apiPost<DownloadClientView>("/downloadclient", input)), {
    refresh: REFRESH,
    done: (saved) => t("{name} was saved", { name: saved.name }),
    failed: t("The download client was not saved."),
    onDone: onClose,
  });
  const testing = useAction(() => apiPost<DownloadClientTest>(client ? `/downloadclient/${client.id}/test` : "/downloadclient/test", input), {
    refresh: [],
    failed: t("The test could not be run."),
    onDone: (result) => setTest(result),
  });

  const listCategories = useAction(() => apiPost<DownloadClientActionOption[]>(`/downloadclient/action/categories${client ? `?id=${client.id}` : ""}`, input), {
    refresh: [],
    failed: t("The client's categories could not be listed."),
    onDone: (options) => setCategories(options.map((option) => option.value)),
  });
  const hasCategories = kind.fields.some(isCategory);

  // Shows what is wrong: what is wrong with an advanced setting, the client priority among
  // them, is only seen with them shown.
  const showErrors = () => {
    setTried(true);
    const hidden = kind.fields.filter((field) => field.advanced).map((field) => field.key);
    // A setting of several media types has one error for each, under "key.mediaType".
    if (priorityError || Object.keys(errors).some((key) => hidden.includes(key.split(".")[0] ?? key))) setAdvanced(true);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    showErrors();
    if (valid) save.mutate(undefined);
  };
  const shown = kind.fields.filter((field) => advanced || !field.advanced);
  const hasAdvanced = kind.fields.some((field) => field.advanced);
  const formId = "download-client-form";
  const shownErrors = tried ? errors : {};

  return (
    <Dialog
      open
      title={client ? t("Edit {name}", { name: client.name }) : t("Add {name}", { name: kind.name })}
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
        <p className="text-sm text-ink-muted">
          {kind.description}{" "}
          {kind.infoUrl ? (
            <a href={kind.infoUrl} target="_blank" rel="noreferrer noopener" className="text-accent underline">
              {t("About {name}", { name: kind.name })}
            </a>
          ) : null}
        </p>
        {kind.message ? (
          <p
            role={kind.message.type === "info" ? "note" : "alert"}
            className={`rounded-lg border p-3 text-sm ${kind.message.type === "error" ? "border-danger/50 text-danger" : kind.message.type === "warning" ? "border-warn/50 text-warn" : "border-line text-ink-muted"}`}
          >
            {kind.message.message}
          </p>
        ) : null}
        <TextField label={t("Name")} value={name} error={tried ? nameError : undefined} onChange={(event) => setName(event.target.value)} autoComplete="off" required />
        <Switch label={t("Enabled")} help={t("Releases are sent to it and its downloads are followed.")} checked={enable} onChange={setEnable} />
        {shown.map((field) => (
          <SettingField
            key={field.key}
            field={field}
            scopes={kind.scopes}
            value={draft[field.key] ?? ""}
            errors={shownErrors}
            onChange={(value) => setDraft({ ...draft, [field.key]: value })}
            categories={categories !== null}
          />
        ))}
        {hasCategories ? (
          <div className="flex flex-wrap items-center gap-3">
            <Button icon="refresh" busy={listCategories.isPending} disabled={!valid} onClick={() => listCategories.mutate(undefined)}>
              {t("List the client's categories")}
            </Button>
            {categories !== null ? (
              <span className="text-sm text-ink-muted">{categories.length === 0 ? t("The client has no categories yet.") : tn("{count} category is offered in the category fields.", "{count} categories are offered in the category fields.", categories.length)}</span>
            ) : null}
            <datalist id={CATEGORY_LIST}>
              {(categories ?? []).map((category) => (
                <option key={category} value={category} />
              ))}
            </datalist>
          </div>
        ) : null}
        {hasAdvanced ? (
          <Switch label={t("Show advanced settings")} checked={advanced} onChange={setAdvanced} />
        ) : null}
        {advanced || !hasAdvanced ? (
          <>
            <TextField
              label={t("Client priority")}
              help={t("1 to 50. Clients with a lower number are used first; clients with the same number take turns.")}
              inputMode="numeric"
              value={priority}
              error={tried ? priorityError : undefined}
              onChange={(event) => setPriority(event.target.value)}
            />
            <Switch label={t("Remove completed downloads")} help={t("Once imported and done seeding, the download is removed from the client.")} checked={removeCompleted} onChange={setRemoveCompleted} />
            <Switch label={t("Remove failed downloads")} help={t("A failed download is removed from the client once it is blocklisted.")} checked={removeFailed} onChange={setRemoveFailed} />
          </>
        ) : null}
        {tags.length > 0 ? (
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-sm font-medium">{t("Tags")}</legend>
            <p className="text-sm text-ink-muted">{t("With tags, the client only takes releases for titles that have one of them. Without, it takes releases for titles no tagged client takes.")}</p>
            {tags.map((tag) => (
              <Switch
                key={tag.id}
                label={tag.label}
                checked={chosenTags.includes(tag.id)}
                onChange={(on) => setChosenTags(on ? [...chosenTags, tag.id] : chosenTags.filter((id) => id !== tag.id))}
              />
            ))}
          </fieldset>
        ) : null}
        {test ? <TestResult result={test} /> : null}
      </form>
    </Dialog>
  );
}

function KindPicker({ kinds, onPick, onClose }: { kinds: DownloadClientKind[]; onPick: (kind: DownloadClientKind) => void; onClose: () => void }) {
  const groups: [string, DownloadClientKind[]][] = [
    [t("Usenet"), kinds.filter((kind) => kind.protocol === "usenet")],
    [t("Torrents"), kinds.filter((kind) => kind.protocol === "torrent")],
  ];
  return (
    <Dialog open title={t("Add a download client")} onClose={onClose}>
      <div className="flex flex-col gap-6">
        {groups.map(([label, list]) => (
          <section key={label} aria-label={label}>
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
        ))}
      </div>
    </Dialog>
  );
}

function ClientRow({ client, onEdit, onRemove }: { client: DownloadClientView; onEdit: () => void; onRemove: () => void }) {
  const failing = client.health.disabledTill !== null && new Date(client.health.disabledTill) > new Date();
  return (
    <li className="flex items-start justify-between gap-3 px-4 py-3" data-testid="download-client">
      <div className="min-w-0 flex-1">
        <p className="font-medium">{client.name}</p>
        <p className="mt-1 flex flex-wrap items-center gap-2 text-sm text-ink-muted">
          <span>{client.implementationName}</span>
          <Badge tone={client.protocol === "torrent" ? "accent" : "neutral"}>{client.protocol === "torrent" ? t("Torrent") : t("Usenet")}</Badge>
          {client.enable ? <Badge tone="ok">{t("Enabled")}</Badge> : <Badge>{t("Disabled")}</Badge>}
          <span>{t("Priority {priority}", { priority: client.priority })}</span>
          {failing ? <Badge tone="danger">{t("Left alone after failures")}</Badge> : null}
        </p>
        {client.health.lastError ? <p className="mt-1 text-sm wrap-anywhere text-danger">{client.health.lastError}</p> : null}
      </div>
      <div className="flex shrink-0 gap-1">
        <IconButton icon="edit" label={t("Edit {name}", { name: client.name })} onClick={onEdit} />
        <IconButton icon="trash" label={t("Remove {name}", { name: client.name })} onClick={onRemove} />
      </div>
    </li>
  );
}

export function DownloadClientsPage() {
  const kinds = useQuery(downloadClientKindsQuery());
  const clients = useQuery(downloadClientsQuery());
  const tags = useQuery(tagsQuery());
  const [picking, setPicking] = useState(false);
  const [editing, setEditing] = useState<{ kind: DownloadClientKind; client: DownloadClientView | null } | null>(null);
  const [removing, setRemoving] = useState<DownloadClientView | null>(null);
  const remove = useAction((client: DownloadClientView) => apiDelete(`/downloadclient/${client.id}`), {
    refresh: REFRESH,
    done: (_, client) => t("{name} was removed", { name: client.name }),
    failed: t("The download client was not removed."),
    onDone: () => setRemoving(null),
  });

  return (
    <>
      <p className="mb-6 max-w-3xl text-ink-muted">{t("Download clients fetch the releases Mediarr grabs. Mediarr follows each download and imports it when it is done.")}</p>
      <QueryView query={kinds} loading={t("Loading")} failure={t("The kinds of download client could not be loaded.")}>
        {(kindList) => (
          <QueryView query={clients} loading={t("Loading download clients")} failure={t("The download clients could not be loaded.")}>
            {(list) => (
              <section aria-labelledby="clients-heading" className="flex flex-col gap-3">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <h2 id="clients-heading" className="text-lg font-semibold">
                    {t("Download clients")}
                  </h2>
                  <Button icon="plus" onClick={() => setPicking(true)}>
                    {t("Add client")}
                  </Button>
                </div>
                {list.length === 0 ? (
                  <EmptyState icon="download" title={t("No download client yet")}>
                    {t("Add one to download releases.")}
                  </EmptyState>
                ) : (
                  <ul className={`${card} divide-y divide-line`}>
                    {list.map((client) => {
                      const kind = kindList.find((one) => one.id === client.implementation);
                      return <ClientRow key={client.id} client={client} onEdit={() => kind && setEditing({ kind, client })} onRemove={() => setRemoving(client)} />;
                    })}
                  </ul>
                )}
                {picking ? (
                  <KindPicker
                    kinds={kindList}
                    onClose={() => setPicking(false)}
                    onPick={(kind) => {
                      setPicking(false);
                      setEditing({ kind, client: null });
                    }}
                  />
                ) : null}
              </section>
            )}
          </QueryView>
        )}
      </QueryView>
      <div className="mt-10">
        <LoadedSection name="downloadHandling" />
      </div>
      {editing ? <ClientForm kind={editing.kind} client={editing.client} tags={tags.data ?? []} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this download client?")}
        confirmLabel={t("Remove client")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Mediarr stops sending releases to {name} and stops following its downloads. What is in the client stays there.", { name: removing?.name })}
      </ConfirmDialog>
    </>
  );
}
