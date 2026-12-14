import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiPut } from "@/lib/api";
import { settingsQuery, settingsSectionsQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { SelectField, Switch, TextField } from "@/ui/form";
import { languageOptions, t } from "@/lib/i18n";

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
  ["trace", t("Trace")],
  ["debug", t("Debug")],
  ["info", t("Info")],
  ["warn", t("Warning")],
  ["error", t("Error")],
];

// What the sections that ship are called. A section not listed here, such as one a media
// type brings, is shown all the same: its fields are named after their keys.
export const SECTIONS: Record<string, SectionSpec> = {
  ui: {
    title: t("Interface"),
    about: t("What everyone sees who has not chosen otherwise in their own profile, and what the sign-in page shows."),
    fields: {
      uiLanguage: {
        label: t("Language"),
        help: t("Each user can choose their own in their profile."),
        options: [["", t("The language each browser asks for")], ...languageOptions()],
      },
    },
  },
  backup: {
    title: t("Backups"),
    about: t("A backup holds the database and the configuration file."),
    fields: {
      folder: { label: t("Folder"), help: t("Where backups are kept. A plain name is a folder inside the data directory.") },
      intervalDays: { label: t("Days between scheduled backups"), whole: true },
      retentionDays: { label: t("Days scheduled backups are kept"), help: t("Backups made by hand are kept until you delete them."), whole: true },
    },
  },
  downloadHandling: {
    title: t("Download handling"),
    about: t("What happens to downloads once a client has finished or given up on them."),
    fields: {
      enableCompletedDownloadHandling: { label: t("Import finished downloads"), help: t("Off, finished downloads wait in the queue until they are imported by hand.") },
      autoRedownloadFailed: { label: t("Search again when a download fails"), help: t("The failed release is blocklisted either way.") },
      autoRedownloadFailedFromInteractiveSearch: { label: t("Also for releases picked by hand"), help: t("When a release chosen from search results fails.") },
      useHardlinks: { label: t("Hard link torrents instead of copying"), help: t("Where the download and the library are on one file system, so that torrents keep seeding without taking space twice.") },
      downloadClientWorkingFolders: { label: t("Working folders"), help: t("Names of folders, separated by |, that clients use while they still unpack or check a download.") },
      downloadClientHistoryLimit: { label: t("History entries read from each client"), whole: true },
    },
  },
  history: {
    title: t("History"),
    fields: { commandHistoryDays: { label: t("Days finished commands are kept"), whole: true } },
  },
  importLists: {
    title: t("Import list options"),
    about: t("What happens to titles that are in the library but on none of the lists. Only done when every list could be read."),
    fields: {
      listSyncLevel: {
        label: t("Clean library level"),
        help: t("Remove and delete removes the files of the title too: with lists that are empty by mistake that can wipe the library."),
        options: [
          ["disabled", t("Disabled")],
          ["logOnly", t("Log only")],
          ["keepAndUnmonitor", t("Keep and unmonitor")],
          ["removeAndKeep", t("Remove and keep files")],
          ["removeAndDelete", t("Remove and delete files")],
        ],
      },
    },
  },
  indexers: {
    title: t("Indexers"),
    fields: {
      searchTimeoutSecs: { label: t("Seconds a search waits for an indexer"), help: t("An indexer that has not answered by then is left out of that search's results."), whole: true },
      historyRetentionDays: { label: t("Days the history of searches and grabs is kept"), help: t("0 keeps it for ever."), whole: true },
    },
  },
  proxy: {
    title: t("Proxy"),
    about: t("The proxy indexers are reached through. An indexer that shares a tag with one of the proxies under Indexers, Proxies goes through that one instead."),
    fields: {
      enabled: { label: t("Use a proxy") },
      kind: {
        label: t("Kind"),
        options: [
          ["http", t("HTTP(S)")],
          ["socks4", t("SOCKS4")],
          ["socks5", t("SOCKS5")],
        ],
      },
      hostname: { label: t("Host name") },
      port: { label: t("Port"), whole: true },
      username: { label: t("User name"), help: t("Left empty when the proxy asks for none.") },
      password: { label: t("Password"), secret: true },
      bypassFilter: {
        label: t("Hosts reached directly"),
        help: t("Separated by commas: names (*.example.org for every subdomain), addresses or networks."),
      },
      bypassLocalAddresses: { label: t("Reach this machine and private networks directly") },
    },
  },
  logs: {
    title: t("Logging"),
    fields: {
      fileLevel: { label: t("Least serious level written to the log files"), options: LOG_LEVELS },
      databaseLevel: { label: t("Least serious level kept in the database"), help: t("What the Logs page shows."), options: LOG_LEVELS },
      rotateSizeBytes: { label: t("Size at which a new log file is started, in megabytes"), scale: 1_048_576, whole: true, storedIn: "bytes" },
      filesKept: { label: t("Log files kept"), whole: true },
      databaseRetentionDays: { label: t("Days records are kept in the database"), whole: true },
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
      if (text === "" || !Number.isFinite(number)) errors[key] = t("A number.");
      else if (field?.whole && !Number.isInteger(number)) errors[key] = field.storedIn ? t("A number that is a whole number of {storedIn}.", { storedIn: field.storedIn }) : t("A whole number.");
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
    done: () => t("{title} settings were saved", { title }),
    failed: t("{title} settings were not saved.", { title }),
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
            <Button onClick={() => setEdited(null)}>{t("Discard")}</Button>
          ) : null}
          <Button variant="primary" type="submit" busy={save.isPending} disabled={!touched || !valid}>
            {t("Save")}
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
    <QueryView query={settings} loading={t("Loading {title} settings", { title: title.toLowerCase() })} failure={t("{title} settings could not be loaded.", { title })}>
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
    <QueryView query={sections} loading={t("Loading settings")} failure={t("The settings could not be loaded.")}>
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
