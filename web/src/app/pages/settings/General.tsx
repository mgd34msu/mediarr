import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPut } from "@/lib/api";
import { settingsQuery, settingsSectionsQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { SelectField, Switch, TextField } from "@/ui/form";

export type Document = Record<string, unknown>;

interface FieldSpec {
  label: string;
  help?: string;
  /** Values to choose from, with what each is called. */
  options?: [string, string][];
  /** The stored number is this many times the number shown (bytes shown as megabytes). */
  scale?: number;
  /** The stored number is a whole number: the server takes no fraction for it. */
  whole?: boolean;
  /** What the stored number counts, when that is not what is shown: "bytes". */
  storedIn?: string;
  /** A password: shown as dots. */
  secret?: boolean;
}

export interface SectionSpec {
  title: string;
  about?: string;
  fields: Record<string, FieldSpec>;
}

const LOG_LEVELS: [string, string][] = [
  ["trace", "Trace"],
  ["debug", "Debug"],
  ["info", "Info"],
  ["warn", "Warning"],
  ["error", "Error"],
];

// What the sections that ship are called. A section not listed here, such as one a media
// type brings, is shown all the same: its fields are named after their keys.
export const SECTIONS: Record<string, SectionSpec> = {
  backup: {
    title: "Backups",
    about: "A backup holds the database and the configuration file.",
    fields: {
      folder: { label: "Folder", help: "Where backups are kept. A plain name is a folder inside the data directory." },
      intervalDays: { label: "Days between scheduled backups", whole: true },
      retentionDays: { label: "Days scheduled backups are kept", help: "Backups made by hand are kept until you delete them.", whole: true },
    },
  },
  downloadHandling: {
    title: "Download handling",
    about: "What happens to downloads once a client has finished or given up on them.",
    fields: {
      enableCompletedDownloadHandling: { label: "Import finished downloads", help: "Off, finished downloads wait in the queue until they are imported by hand." },
      autoRedownloadFailed: { label: "Search again when a download fails", help: "The failed release is blocklisted either way." },
      autoRedownloadFailedFromInteractiveSearch: { label: "Also for releases picked by hand", help: "When a release chosen from search results fails." },
      useHardlinks: { label: "Hard link torrents instead of copying", help: "Where the download and the library are on one file system, so that torrents keep seeding without taking space twice." },
      downloadClientWorkingFolders: { label: "Working folders", help: "Names of folders, separated by |, that clients use while they still unpack or check a download." },
      downloadClientHistoryLimit: { label: "History entries read from each client", whole: true },
    },
  },
  history: {
    title: "History",
    fields: { commandHistoryDays: { label: "Days finished commands are kept", whole: true } },
  },
  importLists: {
    title: "Import list options",
    about: "What happens to titles that are in the library but on none of the lists. Only done when every list could be read.",
    fields: {
      listSyncLevel: {
        label: "Clean library level",
        help: "Remove and delete removes the files of the title too: with lists that are empty by mistake that can wipe the library.",
        options: [
          ["disabled", "Disabled"],
          ["logOnly", "Log only"],
          ["keepAndUnmonitor", "Keep and unmonitor"],
          ["removeAndKeep", "Remove and keep files"],
          ["removeAndDelete", "Remove and delete files"],
        ],
      },
    },
  },
  indexers: {
    title: "Indexers",
    fields: {
      searchTimeoutSecs: { label: "Seconds a search waits for an indexer", help: "An indexer that has not answered by then is left out of that search's results.", whole: true },
      historyRetentionDays: { label: "Days the history of searches and grabs is kept", help: "0 keeps it for ever.", whole: true },
    },
  },
  proxy: {
    title: "Proxy",
    about: "The proxy indexers are reached through. An indexer that shares a tag with one of the proxies under Indexers, Proxies goes through that one instead.",
    fields: {
      enabled: { label: "Use a proxy" },
      kind: {
        label: "Kind",
        options: [
          ["http", "HTTP(S)"],
          ["socks4", "SOCKS4"],
          ["socks5", "SOCKS5"],
        ],
      },
      hostname: { label: "Host name" },
      port: { label: "Port", whole: true },
      username: { label: "User name", help: "Left empty when the proxy asks for none." },
      password: { label: "Password", secret: true },
      bypassFilter: {
        label: "Hosts reached directly",
        help: "Separated by commas: names (*.example.org for every subdomain), addresses or networks.",
      },
      bypassLocalAddresses: { label: "Reach this machine and private networks directly" },
    },
  },
  logs: {
    title: "Logging",
    fields: {
      fileLevel: { label: "Least serious level written to the log files", options: LOG_LEVELS },
      databaseLevel: { label: "Least serious level kept in the database", help: "What the Logs page shows.", options: LOG_LEVELS },
      rotateSizeBytes: { label: "Size at which a new log file is started, in megabytes", scale: 1_048_576, whole: true, storedIn: "bytes" },
      filesKept: { label: "Log files kept", whole: true },
      databaseRetentionDays: { label: "Days records are kept in the database", whole: true },
    },
  },
};

/** "checkHistoryDays" → "Check history days". */
export function wordsOf(key: string): string {
  const spaced = key
    .replace(/[_-]+/g, " ")
    .replace(/([a-z0-9])([A-Z])/g, "$1 $2")
    .trim()
    .toLowerCase();
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

function Field({ value, numeric, spec, error, onChange }: { value: unknown; numeric: boolean; spec: FieldSpec; error: string | undefined; onChange: (value: unknown) => void }) {
  if (typeof value === "boolean") return <Switch label={spec.label} help={spec.help} checked={value} onChange={onChange} />;
  if (spec.options) {
    return (
      <SelectField label={spec.label} help={spec.help} value={String(value)} onChange={(event) => onChange(event.target.value)}>
        {spec.options.map(([option, label]) => (
          <option key={option} value={option}>
            {label}
          </option>
        ))}
      </SelectField>
    );
  }
  if (numeric) {
    return <TextField label={spec.label} help={spec.help} error={error} inputMode="decimal" value={String(value)} onChange={(event) => onChange(event.target.value)} />;
  }
  return (
    <TextField
      label={spec.label}
      help={spec.help}
      error={error}
      type={spec.secret ? "password" : "text"}
      value={typeof value === "string" ? value : value === null || value === undefined ? "" : JSON.stringify(value)}
      onChange={(event) => onChange(event.target.value)}
      autoComplete={spec.secret ? "new-password" : "off"}
    />
  );
}

/**
 * The form holds numbers as the text being typed. `toDraft` turns a stored document into
 * that; `fromDraft` turns it back, or says which fields cannot be sent as they are: text that
 * is not a number, and a fraction where the setting is a whole number. A number is sent as
 * it was typed and never rounded: what is saved is what the person asked for or nothing.
 * Where it is not known here whether a setting takes fractions (a section a media type
 * brings), the number is sent and the server says so if it does not.
 */
export function toDraft(document: Document, spec: SectionSpec | undefined): Document {
  const draft: Document = {};
  for (const [key, value] of Object.entries(document)) {
    draft[key] = typeof value === "number" ? String(value / (spec?.fields[key]?.scale ?? 1)) : value;
  }
  return draft;
}

export function fromDraft(draft: Document, stored: Document, spec: SectionSpec | undefined): { document: Document; errors: Record<string, string> } {
  const document: Document = {};
  const errors: Record<string, string> = {};
  for (const [key, value] of Object.entries(draft)) {
    if (typeof stored[key] === "number") {
      const field = spec?.fields[key];
      const text = String(value).trim();
      const number = Number(text) * (field?.scale ?? 1);
      if (text === "" || !Number.isFinite(number)) errors[key] = "A number.";
      else if (field?.whole && !Number.isInteger(number)) errors[key] = field.storedIn ? `A number that is a whole number of ${field.storedIn}.` : "A whole number.";
      else document[key] = number;
    } else {
      document[key] = value;
    }
  }
  return { document, errors };
}

function Section({ name, stored }: { name: string; stored: Document }) {
  const spec = SECTIONS[name];
  const title = spec?.title ?? wordsOf(name);
  // Nothing until something is changed here: until then the form shows what is stored, and
  // follows it when it is saved from somewhere else.
  const [edited, setEdited] = useState<Document | null>(null);
  const touched = edited !== null;
  const draft = edited ?? toDraft(stored, spec);

  const { document, errors } = fromDraft(draft, stored, spec);
  const valid = Object.keys(errors).length === 0;
  const save = useAction(() => apiPut<Document>(`/settings/${encodeURIComponent(name)}`, document), {
    refresh: [`settings/${name}`, "task"],
    done: () => `${title} settings were saved`,
    failed: `${title} settings were not saved.`,
    onDone: () => setEdited(null),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };

  return (
    <section aria-labelledby={`settings-${name}`} data-testid={`settings-${name}`}>
      <h2 id={`settings-${name}`} className="text-lg font-semibold">
        {title}
      </h2>
      {spec?.about ? <p className="mt-1 text-sm text-ink-muted">{spec.about}</p> : null}
      <form onSubmit={submit} className="mt-3 flex max-w-xl flex-col gap-4 rounded-xl border border-line bg-surface p-4" noValidate>
        {Object.keys(draft).map((key) => (
          <Field
            key={key}
            value={draft[key]}
            numeric={typeof stored[key] === "number"}
            spec={spec?.fields[key] ?? { label: wordsOf(key) }}
            error={touched ? errors[key] : undefined}
            onChange={(value) => setEdited({ ...draft, [key]: value })}
          />
        ))}
        <div className="flex justify-end gap-2">
          {touched ? (
            <Button onClick={() => setEdited(null)}>Discard</Button>
          ) : null}
          <Button variant="primary" type="submit" busy={save.isPending} disabled={!touched || !valid}>
            Save
          </Button>
        </div>
      </form>
    </section>
  );
}

/** One section of settings, loaded by itself: for pages that show a section of their own. */
export function LoadedSection({ name }: { name: string }) {
  const settings = useQuery(settingsQuery<Document>(name));
  const title = SECTIONS[name]?.title ?? wordsOf(name);
  return (
    <QueryView query={settings} loading={`Loading ${title.toLowerCase()} settings`} failure={`${title} settings could not be loaded.`}>
      {(stored) => <Section name={name} stored={stored} />}
    </QueryView>
  );
}

/** Sections shown on a page of their own instead. */
const ELSEWHERE = new Set(["downloadHandling", "releases", "auth", "requests", "mediaServerClient", "mediaManagement", "importLists"]);

/** Every section of settings the server has, the ones media types bring included. */
export function GeneralSettingsPage() {
  const sections = useQuery(settingsSectionsQuery());
  return (
    <QueryView query={sections} loading="Loading settings" failure="The settings could not be loaded.">
      {(names) => (
        <div className="flex flex-col gap-10">
          {names
            .filter((name) => !ELSEWHERE.has(name))
            .sort((a, b) => (SECTIONS[a]?.title ?? wordsOf(a)).localeCompare(SECTIONS[b]?.title ?? wordsOf(b)))
            .map((name) => (
              <LoadedSection key={name} name={name} />
            ))}
        </div>
      )}
    </QueryView>
  );
}
