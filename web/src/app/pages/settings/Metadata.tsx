import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import type {
  CacheStatistics,
  Command,
  MediaSources,
  ProviderStatus,
  SettingsView,
  SourceOrder,
  TestResult,
} from "@/lib/api-types";
import { formatBytes, formatRelative } from "@/lib/format";
import {
  CAPABILITY_LABEL,
  CLASS_LABEL,
  KIND_LABEL,
  metadataCacheQuery,
  metadataMediaTypesQuery,
  metadataProvidersQuery,
  metadataSettingsQuery,
} from "@/lib/metadata";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState, type Tone } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { MetadataCopies } from "./MetadataCopies";
import { MetadataWriters } from "./MetadataWriters";
import { useUnsaved } from "./unsaved";
import { locale, t, tn } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface p-4";
const PROVIDER_KEYS = ["metadataProvider", "metadataSettings", "health"];

function providerState(provider: ProviderStatus): {
  tone: Tone;
  label: string;
} {
  if (!provider.configured) return { tone: "warn", label: t("Needs a key") };
  if (provider.keyRejected) return { tone: "danger", label: t("Key refused") };
  if (provider.rateLimited) return { tone: "warn", label: t("Rate limited") };
  if (!provider.healthy) return { tone: "danger", label: t("Failing") };
  return { tone: "ok", label: t("Ready") };
}

function limitText(provider: ProviderStatus): string {
  const { requests, perSeconds, source } = provider.limit;
  const per = new Intl.NumberFormat(locale(), {
    style: "unit",
    unit: "second",
    unitDisplay: "long",
  }).format(perSeconds);
  return tn(
    "One request per {per} ({source})",
    "{count} requests per {per} ({source})",
    requests,
    { per, source },
  );
}

// ----- providers -------------------------------------------------------------------------------

function ProviderCard({ provider }: { provider: ProviderStatus }) {
  // What is typed is kept here only: stored values are never sent back by the server.
  const [typed, setTyped] = useState<Record<string, string>>({});
  const [tested, setTested] = useState<TestResult | null>(null);
  const [clearing, setClearing] = useState(false);
  const state = providerState(provider);

  const save = useAction(
    (credentials: Record<string, string | null>) =>
      apiPut<ProviderStatus>(
        `/metadata/provider/${encodeURIComponent(provider.id)}`,
        { credentials },
      ),
    {
      refresh: PROVIDER_KEYS,
      done: (_, credentials) =>
        Object.values(credentials).every((value) => value === null)
          ? t("The keys of {name} were removed", { name: provider.name })
          : t("The keys of {name} were saved", { name: provider.name }),
      failed: t("The keys of {name} were not saved.", { name: provider.name }),
      onDone: () => {
        setTyped({});
        setTested(null);
        setClearing(false);
      },
    },
  );
  const test = useAction(
    () =>
      apiPost<TestResult>(
        `/metadata/provider/${encodeURIComponent(provider.id)}/test`,
      ),
    {
      refresh: PROVIDER_KEYS,
      failed: t("{name} could not be tested.", { name: provider.name }),
      onDone: (result) => setTested(result),
    },
  );

  const changed = Object.values(typed).some((value) => value.trim() !== "");
  const leaving = useUnsaved(changed);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const credentials: Record<string, string> = {};
    for (const [name, value] of Object.entries(typed))
      if (value.trim() !== "") credentials[name] = value.trim();
    if (Object.keys(credentials).length > 0) save.mutate(credentials);
  };

  return (
    <li className={card} data-testid={`provider-${provider.id}`}>
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <h3 className="font-semibold">
            <a
              href={provider.website}
              target="_blank"
              rel="noreferrer noopener"
              className="underline-offset-4 hover:underline"
            >
              {provider.name}
            </a>
          </h3>
          <p className="mt-0.5 text-sm text-ink-muted">
            {provider.kinds.map((kind) => KIND_LABEL[kind] ?? kind).join(", ")}{" "}
            · {limitText(provider)}
          </p>
        </div>
        <Badge tone={state.tone}>{state.label}</Badge>
      </div>
      <p className="mt-2 flex flex-wrap gap-1">
        {provider.capabilities.map((capability) => (
          <Badge key={capability}>
            {CAPABILITY_LABEL[capability] ?? capability}
          </Badge>
        ))}
      </p>
      <dl className="mt-3 grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
        <dt className="text-ink-muted">{t("Last answer")}</dt>
        <dd>
          {provider.lastSuccess
            ? formatRelative(provider.lastSuccess)
            : t("None yet")}
        </dd>
        {provider.lastError ? (
          <>
            <dt className="text-ink-muted">{t("Last error")}</dt>
            <dd className="wrap-anywhere text-danger">
              {provider.lastError}
              {provider.lastErrorAt ? (
                <span className="text-ink-muted">
                  {" "}
                  · {formatRelative(provider.lastErrorAt)}
                </span>
              ) : null}
            </dd>
          </>
        ) : null}
        {provider.rateLimitedUntil ? (
          <>
            <dt className="text-ink-muted">{t("Asked again")}</dt>
            <dd>{formatRelative(provider.rateLimitedUntil)}</dd>
          </>
        ) : null}
      </dl>
      {provider.credentials.length > 0 ? (
        <form
          onSubmit={submit}
          className="mt-4 flex flex-col gap-3 border-t border-line pt-4"
          noValidate
        >
          {provider.credentials.map((credential) => (
            <TextField
              key={credential.name}
              label={
                credential.required
                  ? credential.label
                  : t("{label} (optional)", { label: credential.label })
              }
              help={
                credential.isSet
                  ? t("A value is stored. Type a new one to replace it.")
                  : t("No value is stored.")
              }
              type="password"
              autoComplete="off"
              spellCheck={false}
              value={typed[credential.name] ?? ""}
              placeholder={credential.isSet ? t("Stored") : ""}
              onChange={(event) =>
                setTyped({ ...typed, [credential.name]: event.target.value })
              }
            />
          ))}
          <div className="flex flex-wrap justify-end gap-2">
            {provider.credentials.some((credential) => credential.isSet) ? (
              <Button variant="quiet" onClick={() => setClearing(true)}>
                {t("Clear")}
              </Button>
            ) : null}
            <Button
              variant="primary"
              type="submit"
              busy={save.isPending}
              disabled={!changed}
            >
              {t("Save")}
            </Button>
          </div>
          {leaving}
        </form>
      ) : (
        <p className="mt-4 border-t border-line pt-4 text-sm text-ink-muted">
          {t("Needs no key.")}
        </p>
      )}
      <ConfirmDialog
        open={clearing}
        title={t("Remove the keys of {name}?", { name: provider.name })}
        confirmLabel={t("Remove the keys")}
        destructive
        busy={save.isPending}
        onConfirm={() =>
          save.mutate(
            Object.fromEntries(
              provider.credentials.map((credential) => [credential.name, null]),
            ),
          )
        }
        onClose={() => setClearing(false)}
      >
        {t(
          "Stored keys are never shown again. To use this provider afterwards they have to be entered anew.",
        )}
      </ConfirmDialog>
      <div className="mt-3 flex flex-wrap items-center gap-3">
        <Button
          icon="refresh"
          busy={test.isPending}
          onClick={() => test.mutate(undefined)}
          disabled={!provider.configured || changed}
        >
          {t("Test")}
        </Button>
        {changed ? (
          <p className="text-sm text-ink-muted">
            {t("Save first: the test is made with the stored keys.")}
          </p>
        ) : tested ? (
          <p
            role="status"
            className={tested.ok ? "text-sm text-ok" : "text-sm text-danger"}
          >
            {tested.ok ? t("Works.") + " " : t("Failed.") + " "}
            {tested.message}
          </p>
        ) : null}
      </div>
    </li>
  );
}

function Providers() {
  const providers = useQuery(metadataProvidersQuery());
  return (
    <section aria-labelledby="metadata-providers">
      <h2 id="metadata-providers" className="text-lg font-semibold">
        {t("Providers")}
      </h2>
      <p className="mt-1 text-sm text-ink-muted">
        {t(
          "Metadata comes from these providers with your own keys. Keys are stored and used here only; they are never shown again.",
        )}
      </p>
      <QueryView
        query={providers}
        loading={t("Loading the providers")}
        failure={t("The providers could not be loaded.")}
      >
        {(list) => (
          <ul className="mt-3 grid grid-cols-1 gap-3 lg:grid-cols-2">
            {list.map((provider) => (
              <ProviderCard key={provider.id} provider={provider} />
            ))}
          </ul>
        )}
      </QueryView>
    </section>
  );
}

// ----- source order ----------------------------------------------------------------------------

type ListName = keyof SourceOrder;
const LISTS: { name: ListName; title: string; help: string }[] = [
  {
    name: "lookup",
    title: t("Search and details"),
    help: t(
      "The first provider that knows a title supplies it; the ones after it fill in what it left empty.",
    ),
  },
  {
    name: "artwork",
    title: t("Artwork"),
    help: t(
      "Pictures from these providers are added to the ones the details came with.",
    ),
  },
  {
    name: "mappings",
    title: t("Scene and anime numbering"),
    help: t(
      "How releases number episodes, when that differs from the providers of details.",
    ),
  },
];

function OrderList({
  title,
  help,
  names,
  choices,
  providers,
  onChange,
}: {
  title: string;
  help: string;
  names: string[];
  choices: string[];
  providers: Map<string, ProviderStatus>;
  onChange: (names: string[]) => void;
}) {
  const left = choices.filter((choice) => !names.includes(choice));
  const nameOf = (id: string) => providers.get(id)?.name ?? id;
  const move = (index: number, by: number) => {
    const next = [...names];
    const [taken] = next.splice(index, 1);
    if (taken !== undefined) next.splice(index + by, 0, taken);
    onChange(next);
  };
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <h4 className="text-sm font-medium">{title}</h4>
      <p className="text-sm text-ink-muted">{help}</p>
      {names.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("No provider.")}</p>
      ) : null}
      <ol className="flex flex-col divide-y divide-line rounded-lg border border-line">
        {names.map((name, index) => {
          const provider = providers.get(name);
          const state = provider ? providerState(provider) : undefined;
          return (
            <li
              key={name}
              className="flex min-h-11 flex-wrap items-center justify-end gap-1 px-2 sm:gap-2 sm:px-3"
            >
              <span className="w-5 shrink-0 text-sm text-ink-muted">
                {index + 1}
              </span>
              {/* The state goes under the name: beside it, a narrow screen has no room. */}
              <span className="min-w-0 flex-1 basis-24 py-1">
                <span className="block wrap-anywhere">{nameOf(name)}</span>
                {state && state.tone !== "ok" ? (
                  <Badge tone={state.tone}>{state.label}</Badge>
                ) : null}
              </span>
              <IconButton
                icon="chevronLeft"
                className="rotate-90"
                label={t("Move {of} up", { of: nameOf(name) })}
                disabled={index === 0}
                onClick={() => move(index, -1)}
              />
              <IconButton
                icon="chevronRight"
                className="rotate-90"
                label={t("Move {of} down", { of: nameOf(name) })}
                disabled={index === names.length - 1}
                onClick={() => move(index, 1)}
              />
              <IconButton
                icon="close"
                label={t("Remove {of}", { of: nameOf(name) })}
                onClick={() =>
                  onChange(names.filter((other) => other !== name))
                }
              />
            </li>
          );
        })}
      </ol>
      {left.length > 0 ? (
        <SelectField
          label={t("Add to {title}", { title: title.toLowerCase() })}
          value=""
          onChange={(event) => {
            if (event.target.value) onChange([...names, event.target.value]);
          }}
        >
          <option value="">{t("Choose a provider")}</option>
          {left.map((choice) => (
            <option key={choice} value={choice}>
              {nameOf(choice)}
            </option>
          ))}
        </SelectField>
      ) : null}
    </div>
  );
}

function sameOrder(a: SourceOrder, b: SourceOrder): boolean {
  return LISTS.every(({ name }) => a[name].join(",") === b[name].join(","));
}

function SourceOrders({
  settings,
  mediaTypes,
  providers,
}: {
  settings: SettingsView;
  mediaTypes: MediaSources[];
  providers: ProviderStatus[];
}) {
  const [edited, setEdited] = useState<Record<string, SourceOrder> | null>(
    null,
  );
  const sources = edited ?? settings.sources;
  const byId = new Map(providers.map((provider) => [provider.id, provider]));
  const save = useAction(
    (next: Record<string, SourceOrder>) =>
      apiPut<SettingsView>("/metadata/settings", {
        ...settings,
        sources: next,
      }),
    {
      refresh: PROVIDER_KEYS,
      done: () => t("The order of providers was saved"),
      failed: t("The order of providers was not saved."),
      onDone: () => setEdited(null),
    },
  );
  const leaving = useUnsaved(edited !== null);

  if (mediaTypes.length === 0) {
    return (
      <EmptyState icon="library" title={t("No media type takes metadata")}>
        {t("Media types that take metadata from providers are listed here.")}
      </EmptyState>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      {mediaTypes.map((media) => {
        const order = sources[media.id] ?? media.declared;
        const set = (list: ListName, names: string[]) =>
          setEdited({ ...sources, [media.id]: { ...order, [list]: names } });
        return (
          <div
            key={media.id}
            className={card}
            data-testid={`order-${media.id}`}
          >
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <h3 className="font-semibold">{media.plural}</h3>
              {sameOrder(order, media.declared) ? null : (
                <Button
                  variant="quiet"
                  onClick={() =>
                    setEdited({ ...sources, [media.id]: media.declared })
                  }
                >
                  {t("Use the usual order")}
                </Button>
              )}
            </div>
            {/* As many lists side by side as have room for a row's name and buttons. */}
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(18rem,100%),1fr))] gap-4">
              {LISTS.filter(({ name }) => media.choices[name].length > 0).map(
                ({ name, title, help }) => (
                  <OrderList
                    key={name}
                    title={title}
                    help={help}
                    names={order[name]}
                    choices={media.choices[name]}
                    providers={byId}
                    onChange={(names) => set(name, names)}
                  />
                ),
              )}
            </div>
          </div>
        );
      })}
      <div className="flex flex-wrap justify-end gap-2">
        {edited ? (
          <Button onClick={() => setEdited(null)}>{t("Discard")}</Button>
        ) : null}
        <Button
          variant="primary"
          busy={save.isPending}
          disabled={edited === null}
          onClick={() => edited && save.mutate(edited)}
        >
          {t("Save order")}
        </Button>
      </div>
      {leaving}
    </div>
  );
}

function Order() {
  const settings = useQuery(metadataSettingsQuery());
  const mediaTypes = useQuery(metadataMediaTypesQuery());
  const providers = useQuery(metadataProvidersQuery());
  return (
    <section aria-labelledby="metadata-order">
      <h2 id="metadata-order" className="text-lg font-semibold">
        {t("Order of providers")}
      </h2>
      <p className="mt-1 mb-3 text-sm text-ink-muted">
        {t(
          "For each media type, the providers asked and the order they are asked in. When one has no key, cannot be reached, is rate limited or does not know a title, the next is asked.",
        )}
      </p>
      <QueryView
        query={settings}
        loading={t("Loading the order of providers")}
        failure={t("The order of providers could not be loaded.")}
      >
        {(view) => (
          <QueryView
            query={mediaTypes}
            loading={t("Loading the media types")}
            failure={t("The media types could not be loaded.")}
          >
            {(types) => (
              <QueryView
                query={providers}
                loading={t("Loading the providers")}
                failure={t("The providers could not be loaded.")}
              >
                {(list) => (
                  <SourceOrders
                    settings={view}
                    mediaTypes={types}
                    providers={list}
                  />
                )}
              </QueryView>
            )}
          </QueryView>
        )}
      </QueryView>
    </section>
  );
}

// ----- general -------------------------------------------------------------------------------

interface GeneralDraft {
  contact: string;
  longestWaitSeconds: string;
  maxMegabytes: string;
  keepStaleDays: string;
  imageMaxMegabytes: string;
  imageKeepDays: string;
  hideAdultTitles: boolean;
}

function draftOf(view: SettingsView): GeneralDraft {
  return {
    contact: view.contact,
    longestWaitSeconds: String(view.longestWaitSeconds),
    maxMegabytes: String(view.cache.maxMegabytes),
    keepStaleDays: String(view.cache.keepStaleDays),
    imageMaxMegabytes: String(view.cache.imageMaxMegabytes),
    imageKeepDays: String(view.cache.imageKeepDays),
    hideAdultTitles: view.hideAdultTitles ?? false,
  };
}

function whole(text: string, least: number, most: number): number | string {
  const value = Number(text.trim());
  if (text.trim() === "" || !Number.isInteger(value))
    return t("A whole number.");
  if (value < least || value > most)
    return t("A number from {least} to {most}.", { least, most });
  return value;
}

function GeneralForm({ view }: { view: SettingsView }) {
  const [edited, setEdited] = useState<GeneralDraft | null>(null);
  const draft = edited ?? draftOf(view);
  const checked = {
    longestWaitSeconds: whole(draft.longestWaitSeconds, 0, 120),
    maxMegabytes: whole(draft.maxMegabytes, 1, 1_000_000),
    keepStaleDays: whole(draft.keepStaleDays, 0, 3650),
    imageMaxMegabytes: whole(draft.imageMaxMegabytes, 1, 1_000_000),
    imageKeepDays: whole(draft.imageKeepDays, 1, 3650),
  };
  const errorOf = (key: keyof typeof checked) =>
    edited && typeof checked[key] === "string"
      ? (checked[key] as string)
      : undefined;
  const valid = Object.values(checked).every(
    (value) => typeof value === "number",
  );
  const save = useAction(
    () =>
      apiPut<SettingsView>("/metadata/settings", {
        ...view,
        contact: draft.contact.trim(),
        longestWaitSeconds: checked.longestWaitSeconds as number,
        hideAdultTitles: draft.hideAdultTitles,
        cache: {
          maxMegabytes: checked.maxMegabytes as number,
          keepStaleDays: checked.keepStaleDays as number,
          imageMaxMegabytes: checked.imageMaxMegabytes as number,
          imageKeepDays: checked.imageKeepDays as number,
        },
      }),
    {
      refresh: PROVIDER_KEYS,
      done: () => t("Metadata settings were saved"),
      failed: t("Metadata settings were not saved."),
      onDone: () => setEdited(null),
    },
  );
  const field = (key: Exclude<keyof GeneralDraft, "hideAdultTitles">) => ({
    value: draft[key],
    onChange: (event: { target: { value: string } }) =>
      setEdited({ ...draft, [key]: event.target.value }),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const leaving = useUnsaved(edited !== null);
  return (
    <form
      onSubmit={submit}
      className={`${card} flex max-w-xl flex-col gap-4`}
      noValidate
    >
      <TextField
        label={t("Contact")}
        help={t(
          "An e-mail address or web page sent to providers that ask how to reach the operator, such as MusicBrainz. Nothing is sent when this is empty.",
        )}
        autoComplete="off"
        {...field("contact")}
      />
      <Switch
        label={t("Hide adult titles")}
        help={t(
          "Left out of searches and of the lists to browse. They are still copied, and can still be found by their identifier.",
        )}
        checked={draft.hideAdultTitles}
        onChange={(checked) =>
          setEdited({ ...draft, hideAdultTitles: checked })
        }
      />
      <TextField
        label={t("Longest wait for a rate limit, in seconds")}
        help={t("After this, the next provider or the cache is used.")}
        inputMode="numeric"
        error={errorOf("longestWaitSeconds")}
        {...field("longestWaitSeconds")}
      />
      <TextField
        label={t("Most megabytes of cached answers")}
        inputMode="numeric"
        error={errorOf("maxMegabytes")}
        {...field("maxMegabytes")}
      />
      <TextField
        label={t("Days an out-of-date answer is kept")}
        help={t("Kept answers are served when a provider cannot be reached.")}
        inputMode="numeric"
        error={errorOf("keepStaleDays")}
        {...field("keepStaleDays")}
      />
      <TextField
        label={t("Most megabytes of pictures")}
        inputMode="numeric"
        error={errorOf("imageMaxMegabytes")}
        {...field("imageMaxMegabytes")}
      />
      <TextField
        label={t("Days a picture is kept after it was last shown")}
        inputMode="numeric"
        error={errorOf("imageKeepDays")}
        {...field("imageKeepDays")}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {edited ? (
          <Button onClick={() => setEdited(null)}>{t("Discard")}</Button>
        ) : null}
        <Button
          variant="primary"
          type="submit"
          busy={save.isPending}
          disabled={!edited || !valid}
        >
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

function General() {
  const settings = useQuery(metadataSettingsQuery());
  return (
    <section aria-labelledby="metadata-general">
      <h2 id="metadata-general" className="mb-3 text-lg font-semibold">
        {t("Requests and cache")}
      </h2>
      <QueryView
        query={settings}
        loading={t("Loading metadata settings")}
        failure={t("Metadata settings could not be loaded.")}
      >
        {(view) => <GeneralForm view={view} />}
      </QueryView>
    </section>
  );
}

// ----- cache -----------------------------------------------------------------------------------

type CacheAction = "refresh" | "refreshAll" | "purgeExpired" | "purgeAll";

const CACHE_ACTIONS: Record<
  CacheAction,
  { label: string; path: string; body: object; done: string; confirm?: string }
> = {
  refresh: {
    label: t("Refresh out-of-date answers"),
    path: "/metadata/cache/refresh",
    body: { all: false },
    done: t("Out-of-date answers are being asked for again"),
  },
  refreshAll: {
    label: t("Refresh everything"),
    path: "/metadata/cache/refresh",
    body: { all: true },
    done: t("Every cached answer is being asked for again"),
  },
  purgeExpired: {
    label: t("Remove out-of-date answers"),
    path: "/metadata/cache/purge",
    body: { expiredOnly: true },
    done: t("Out-of-date answers are being removed"),
  },
  purgeAll: {
    label: t("Empty the cache"),
    path: "/metadata/cache/purge",
    body: { images: true },
    done: t("The cache is being emptied"),
    confirm: t(
      "Every cached answer and every kept picture is removed. Until providers are asked again, nothing can be shown while they cannot be reached.",
    ),
  },
};

function CacheTable({ stats }: { stats: CacheStatistics }) {
  const [confirming, setConfirming] = useState<CacheAction | null>(null);
  const run = useAction(
    (action: CacheAction) =>
      apiPost<Command>(CACHE_ACTIONS[action].path, CACHE_ACTIONS[action].body),
    {
      refresh: ["command", "metadataCache"],
      done: (_, action) => CACHE_ACTIONS[action].done,
      failed: t("The cache could not be changed."),
      onDone: () => setConfirming(null),
    },
  );
  const ask = (action: CacheAction) =>
    CACHE_ACTIONS[action].confirm ? setConfirming(action) : run.mutate(action);

  return (
    <div className={card}>
      <dl className="grid grid-cols-2 gap-3 sm:grid-cols-4">
        {[
          [t("Answers"), stats.entries.toLocaleString(locale())],
          [t("Size of answers"), formatBytes(stats.bytes)],
          [t("Pictures"), stats.images.toLocaleString(locale())],
          [t("Size of pictures"), formatBytes(stats.imageBytes)],
        ].map(([label, value]) => (
          <div key={label}>
            <dt className="text-sm text-ink-muted">{label}</dt>
            <dd className="text-lg font-semibold">{value}</dd>
          </div>
        ))}
      </dl>
      {stats.classes.length > 0 ? (
        <div className="mt-4 overflow-x-auto">
          <table className="w-full text-start text-sm">
            <thead className="text-ink-muted">
              <tr>
                <th className="py-2 pe-3 font-medium text-start">{t("Provider")}</th>
                <th className="py-2 pe-3 font-medium text-start">{t("Kind")}</th>
                <th className="py-2 pe-3 text-end font-medium">
                  {t("Answers")}
                </th>
                <th className="py-2 pe-3 text-end font-medium">
                  {t("Not found")}
                </th>
                <th className="py-2 pe-3 text-end font-medium">
                  {t("Out of date")}
                </th>
                <th className="py-2 text-end font-medium">{t("Size")}</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-line">
              {stats.classes.map((row) => (
                <tr key={`${row.provider}-${row.class}`}>
                  <td className="py-2 pe-3">{row.provider}</td>
                  <td className="py-2 pe-3">
                    {CLASS_LABEL[row.class] ?? row.class}
                  </td>
                  <td className="py-2 pe-3 text-end tabular-nums">
                    {row.entries.toLocaleString(locale())}
                  </td>
                  <td className="py-2 pe-3 text-end tabular-nums">
                    {row.notFound.toLocaleString(locale())}
                  </td>
                  <td className="py-2 pe-3 text-end tabular-nums">
                    {row.expired.toLocaleString(locale())}
                  </td>
                  <td className="py-2 text-end tabular-nums">
                    {formatBytes(row.bytes)}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      ) : (
        <p className="mt-4 text-sm text-ink-muted">
          {t("Nothing is cached yet.")}
        </p>
      )}
      <div className="mt-4 flex flex-wrap gap-2">
        {(Object.keys(CACHE_ACTIONS) as CacheAction[]).map((action) => (
          <Button
            key={action}
            variant={action === "purgeAll" ? "danger" : "secondary"}
            busy={run.isPending && run.variables === action}
            onClick={() => ask(action)}
          >
            {CACHE_ACTIONS[action].label}
          </Button>
        ))}
      </div>
      <ConfirmDialog
        open={confirming !== null}
        title={confirming ? CACHE_ACTIONS[confirming].label : ""}
        confirmLabel={confirming ? CACHE_ACTIONS[confirming].label : ""}
        destructive
        busy={run.isPending}
        onConfirm={() => confirming && run.mutate(confirming)}
        onClose={() => setConfirming(null)}
      >
        {confirming ? CACHE_ACTIONS[confirming].confirm : null}
      </ConfirmDialog>
    </div>
  );
}

function Cache() {
  const stats = useQuery(metadataCacheQuery());
  return (
    <section aria-labelledby="metadata-cache">
      <h2 id="metadata-cache" className="mb-3 text-lg font-semibold">
        {t("Cache")}
      </h2>
      <QueryView
        query={stats}
        loading={t("Loading the cache")}
        failure={t("The cache could not be loaded.")}
      >
        {(value) => <CacheTable stats={value} />}
      </QueryView>
    </section>
  );
}

function MissingKeys() {
  const providers = useQuery(metadataProvidersQuery());
  const missing = (providers.data ?? []).filter(
    (provider) => !provider.configured || provider.keyRejected,
  );
  if (missing.length === 0) return null;
  return (
    <Banner tone="warn" title={t("Some providers cannot be used")}>
      {t("{map}. Other providers are asked in their place.", {
        map: missing
          .map((provider) =>
            provider.keyRejected
              ? t("{name} refused its key", { name: provider.name })
              : t("{name} needs a key", { name: provider.name }),
          )
          .join(". "),
      })}
    </Banner>
  );
}

/** Keys, order of providers, and the cache of the metadata gateway. */
export function MetadataSettingsPage() {
  return (
    <div className="flex flex-col gap-10">
      <MissingKeys />
      <Providers />
      <Order />
      <MetadataCopies />
      <General />
      <Cache />
      <div className="border-t border-line pt-10">
        <MetadataWriters />
      </div>
    </div>
  );
}
