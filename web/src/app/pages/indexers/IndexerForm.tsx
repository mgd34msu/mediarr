import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useMemo, useState } from "react";
import { apiPost, apiPut } from "@/lib/api";
import {
  appProfilesQuery,
  draftOf,
  editableFields,
  type IndexerDraft,
  type IndexerResource,
  type IndexerSchema,
  inputOf,
  PRIVACY_LABEL,
  PROTOCOL_LABEL,
  type SchemaField,
} from "@/lib/indexers";
import type { TestResult } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, Banner } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";

const REFRESH = ["indexer", "indexerStatus"];

/** Text of a definition's information block, which may carry markup; it is shown as text. */
function plain(text: string): string {
  const doc = new DOMParser().parseFromString(text, "text/html");
  return (doc.body.textContent ?? "").replace(/\s+/g, " ").trim();
}

function FieldInput({ field, value, error, onChange }: { field: SchemaField; value: string | boolean; error: string | undefined; onChange: (value: string | boolean) => void }) {
  const help = field.helpText ? plain(field.helpText) : undefined;
  switch (field.type) {
    case "checkbox":
      return <Switch label={field.label} help={help} checked={value === true} onChange={onChange} />;
    case "select":
      return (
        <SelectField label={field.label} help={help} error={error} value={String(value)} onChange={(event) => onChange(event.target.value)}>
          {(field.options ?? []).map((option) => (
            <option key={option.value} value={option.value}>
              {option.name}
            </option>
          ))}
        </SelectField>
      );
    default:
      return (
        <TextField
          label={field.label}
          help={help}
          error={error}
          type={field.type === "password" ? "password" : field.type === "number" ? "number" : "text"}
          inputMode={field.type === "number" ? "numeric" : undefined}
          value={String(value)}
          onChange={(event) => onChange(event.target.value)}
          autoComplete={field.type === "password" ? "new-password" : "off"}
          autoCapitalize="none"
          spellCheck={false}
        />
      );
  }
}

/** Adds an indexer from what can be added, or changes one that was. */
export function IndexerForm({ source, onClose }: { source: IndexerSchema | IndexerResource; onClose: () => void }) {
  const added = "id" in source;
  const [draft, setDraft] = useState<IndexerDraft>(() => draftOf(source));
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [tested, setTested] = useState<TestResult | null>(null);
  const profiles = useQuery(appProfilesQuery());
  const fields = useMemo(() => editableFields(source.fields), [source.fields]);
  const infos = source.fields.filter((field) => field.type === "info" || field.type === "displayinfo");
  const problems = new Map((tested?.problems ?? []).map((problem) => [problem.field, problem.message]));

  const save = useAction(() => (added ? apiPut<IndexerResource>(`/indexer/${source.id}`, inputOf(source, draft)) : apiPost<IndexerResource>("/indexer", inputOf(source, draft))), {
    refresh: REFRESH,
    done: (saved) => (added ? `${saved.name} was saved` : `${saved.name} was added`),
    failed: added ? "The indexer was not saved." : "The indexer was not added.",
    onDone: onClose,
  });
  const test = useAction(() => apiPost<TestResult>("/indexer/test", inputOf(source, draft)), {
    refresh: [],
    failed: "The indexer could not be tested.",
    onDone: (result) => setTested(result),
  });

  const set = (name: string, value: string | boolean) => setDraft((current) => ({ ...current, values: { ...current.values, [name]: value } }));
  const formId = "indexer-form";
  const ready = draft.name.trim() !== "";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  const shown = fields.filter((field) => showAdvanced || !field.advanced);
  const hasAdvanced = fields.some((field) => field.advanced);

  return (
    <Dialog
      open
      title={added ? `Edit ${source.name}` : `Add ${source.name}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={() => test.mutate(undefined)} busy={test.isPending} disabled={!ready}>
            Test
          </Button>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {added ? "Save" : "Add indexer"}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4">
        <div className="flex flex-wrap gap-2">
          <Badge tone="accent">{PROTOCOL_LABEL[source.protocol] ?? source.protocol}</Badge>
          <Badge>{PRIVACY_LABEL[source.privacy] ?? source.privacy}</Badge>
          {source.language ? <Badge>{source.language}</Badge> : null}
        </div>
        {source.description ? <p className="text-sm text-ink-muted">{source.description}</p> : null}
        {tested ? (
          <Banner tone={tested.ok ? "ok" : "danger"} title={tested.ok ? "The test worked" : "The test failed"}>
            {tested.message}
          </Banner>
        ) : null}
        {infos.map((info) => (
          <p key={info.name} className="rounded-lg border border-line bg-canvas p-3 text-sm text-ink-muted">
            {plain(String(info.value ?? info.helpText ?? ""))}
          </p>
        ))}
        <TextField label="Name" value={draft.name} required onChange={(event) => setDraft({ ...draft, name: event.target.value })} autoComplete="off" />
        <Switch label="Enabled" help="Searches use the indexer only while it is enabled." checked={draft.enable} onChange={(enable) => setDraft({ ...draft, enable })} />
        {shown.map((field) => (
          <FieldInput key={field.name} field={field} value={draft.values[field.name] ?? ""} error={problems.get(field.name)} onChange={(value) => set(field.name, value)} />
        ))}
        <TextField
          label="Priority"
          type="number"
          inputMode="numeric"
          min={1}
          max={50}
          help="From 1 to 50; when two indexers find the same release, the one with the lower number is preferred."
          value={String(draft.priority)}
          onChange={(event) => setDraft({ ...draft, priority: Number(event.target.value) || 25 })}
        />
        <SelectField
          label="App profile"
          help="Which kinds of search the indexer takes part in."
          value={draft.appProfileId === null ? "" : String(draft.appProfileId)}
          onChange={(event) => setDraft({ ...draft, appProfileId: event.target.value === "" ? null : Number(event.target.value) })}
        >
          <option value="">The default profile</option>
          {(profiles.data ?? []).map((profile) => (
            <option key={profile.id} value={profile.id}>
              {profile.name}
            </option>
          ))}
        </SelectField>
        {hasAdvanced ? <Switch label="Show advanced settings" checked={showAdvanced} onChange={setShowAdvanced} /> : null}
      </form>
    </Dialog>
  );
}
