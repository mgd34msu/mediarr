import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useMemo, useState } from "react";
import { TagPicker } from "@/app/TagPicker";
import { apiPost, apiPut } from "@/lib/api";
import {
  appProfilesQuery,
  CAPTCHA_FIELD,
  type CaptchaAnswer,
  draftOf,
  editableFields,
  type FieldDraftValue,
  type IndexerDraft,
  type IndexerResource,
  type IndexerSchema,
  inputOf,
  PRIVACY_LABEL,
  PROTOCOL_LABEL,
} from "@/lib/indexers";
import type { IndexerTestResult } from "@/lib/api-types";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { Badge, Banner } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { FieldInput, InfoBlocks } from "./fields";

const REFRESH = ["indexer", "indexerStatus"];

/**
 * The captcha a site's login asks for, fetched with the settings as they are in the form, so
 * that the person can read it and type it into the captcha field below.
 */
function CaptchaLoader({ source, draft }: { source: IndexerSchema | IndexerResource; draft: IndexerDraft }) {
  const [answer, setAnswer] = useState<CaptchaAnswer | null>(null);
  const load = useAction(() => apiPost<CaptchaAnswer>("/indexer/action/checkCaptcha", inputOf(source, draft)), {
    refresh: [],
    failed: "The captcha could not be loaded.",
    onDone: setAnswer,
  });
  const captcha = answer?.captchaRequest ?? null;
  return (
    <div className="flex flex-col gap-2 rounded-lg border border-line p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-sm text-ink-muted">The site asks for a captcha when signing in. Load it, then type what it shows below.</p>
        <Button icon="refresh" busy={load.isPending} onClick={() => load.mutate(undefined)}>
          {answer ? "Load again" : "Load captcha"}
        </Button>
      </div>
      <div aria-live="polite">
        {answer === null ? null : captcha ? (
          <img
            src={`data:${captcha.contentType};base64,${captcha.imageData}`}
            alt="The captcha the site shows; type its text into the captcha field"
            className="max-w-full rounded border border-line bg-white"
          />
        ) : (
          <p className="text-sm text-ink-muted">The site asked for no captcha this time; the field can be left empty.</p>
        )}
      </div>
    </div>
  );
}

/** Adds an indexer from what can be added, or changes one that was. */
export function IndexerForm({ source, onClose }: { source: IndexerSchema | IndexerResource; onClose: () => void }) {
  const added = "id" in source;
  const [draft, setDraft] = useState<IndexerDraft>(() => draftOf(source));
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [tested, setTested] = useState<IndexerTestResult | null>(null);
  const profiles = useQuery(appProfilesQuery());
  const fields = useMemo(() => editableFields(source.fields), [source.fields]);
  const problems = new Map((tested?.problems ?? []).map((problem) => [problem.field, problem.message]));

  const save = useAction(() => (added ? apiPut<IndexerResource>(`/indexer/${source.id}`, inputOf(source, draft)) : apiPost<IndexerResource>("/indexer", inputOf(source, draft))), {
    refresh: REFRESH,
    done: (saved) => (added ? `${saved.name} was saved` : `${saved.name} was added`),
    failed: added ? "The indexer was not saved." : "The indexer was not added.",
    onDone: onClose,
  });
  const test = useAction(() => apiPost<IndexerTestResult>("/indexer/test", inputOf(source, draft)), {
    refresh: [],
    failed: "The indexer could not be tested.",
    onDone: (result) => setTested(result),
  });

  const set = (name: string, value: FieldDraftValue) => setDraft((current) => ({ ...current, values: { ...current.values, [name]: value } }));
  const formId = "indexer-form";
  const ready = draft.name.trim() !== "";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  // The captcha is never advanced: a login that needs one cannot do without it.
  const shown = fields.filter((field) => showAdvanced || !field.advanced || field.name === CAPTCHA_FIELD);
  const hasAdvanced = fields.some((field) => field.advanced && field.name !== CAPTCHA_FIELD);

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
        {added && source.definitionMissing ? (
          <Banner tone="warn" title="This indexer is outdated">
            The definition it was added from is no longer available, so it cannot be used. Add the indexer again from a current definition.
          </Banner>
        ) : null}
        {tested ? (
          <Banner tone={tested.ok ? "ok" : "danger"} title={tested.ok ? "The test worked" : "The test failed"}>
            {tested.message}
          </Banner>
        ) : null}
        <InfoBlocks fields={source.fields} />
        <TextField label="Name" value={draft.name} required onChange={(event) => setDraft({ ...draft, name: event.target.value })} autoComplete="off" />
        <Switch label="Enabled" help="Searches use the indexer only while it is enabled." checked={draft.enable} onChange={(enable) => setDraft({ ...draft, enable })} />
        {shown.map((field) => (
          <div key={field.name} className="flex flex-col gap-2">
            {field.name === CAPTCHA_FIELD ? <CaptchaLoader source={source} draft={draft} /> : null}
            <FieldInput field={field} value={draft.values[field.name] ?? (field.type === "multiselect" ? [] : "")} error={problems.get(field.name)} onChange={(value) => set(field.name, value)} />
          </div>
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
        <TagPicker
          value={draft.tags}
          onChange={(tags) => setDraft((current) => ({ ...current, tags }))}
          help="An indexer goes through the proxies that share one of its tags."
        />
        {hasAdvanced ? <Switch label="Show advanced settings" checked={showAdvanced} onChange={setShowAdvanced} /> : null}
      </form>
    </Dialog>
  );
}
