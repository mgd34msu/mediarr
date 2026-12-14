import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPut } from "@/lib/api";
import { settingsQuery, settingsSectionsQuery, tagsQuery } from "@/lib/queries";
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
  /** The setting may be unset: the empty option stands for that, and is stored as null. */
  nullable?: boolean;
  /** The setting is the id of a tag, or null for none. */
  tag?: boolean;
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
      hour: {
        label: "Hour of scheduled backups",
        help: "On the clock of the machine Mediarr runs on.",
        options: Array.from({ length: 24 }, (_, hour): [string, string] => [String(hour), `${String(hour).padStart(2, "0")}:00`]),
      },
      weekday: {
        label: "Day of scheduled backups",
        help: "Used when the days between backups are whole weeks.",
        options: [
          ["0", "Monday"],
          ["1", "Tuesday"],
          ["2", "Wednesday"],
          ["3", "Thursday"],
          ["4", "Friday"],
          ["5", "Saturday"],
          ["6", "Sunday"],
        ],
      },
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
          ["keepAndTag", "Keep and tag"],
          ["removeAndKeep", "Remove and keep files"],
          ["removeAndDelete", "Remove and delete files"],
        ],
      },
      listSyncTag: {
        label: "List sync tag",
        help: "The tag titles on no list are given when the level is keep and tag.",
        tag: true,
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
  ui: {
    title: "Interface",
    about: "How dates, times and lists are shown, for everyone who uses this installation.",
    fields: {
      theme: { label: "Theme", help: "For browsers where nobody picked one with the theme button.", options: [["auto", "As the device is set"], ["dark", "Dark"], ["light", "Light"]] },
      uiLanguage: { label: "Language and region of dates and numbers", help: "A language tag such as en-GB or de; empty uses the browser's." },
      firstDayOfWeek: { label: "First day of the week", options: [["0", "Sunday"], ["1", "Monday"]] },
      calendarWeekColumnHeader: { label: "Day headings in the calendar's week view", options: [["ddd M/D", "Tue 3/25"], ["ddd MM/DD", "Tue 03/25"], ["ddd D/M", "Tue 25/3"], ["ddd DD/MM", "Tue 25/03"]] },
      shortDateFormat: {
        label: "Short dates",
        options: [
          ["MMM D YYYY", "Mar 25 2026"],
          ["DD MMM YYYY", "25 Mar 2026"],
          ["MM/D/YYYY", "03/25/2026"],
          ["MM/DD/YYYY", "03/25/2026 (padded)"],
          ["DD/MM/YYYY", "25/03/2026"],
          ["YYYY-MM-DD", "2026-03-25"],
        ],
      },
      longDateFormat: { label: "Long dates", options: [["dddd, MMMM D YYYY", "Tuesday, March 25 2026"], ["dddd, D MMMM YYYY", "Tuesday, 25 March 2026"]] },
      timeFormat: { label: "Times", options: [["h(:mm)a", "5pm / 5:30pm"], ["HH:mm", "17:00 / 17:30"]] },
      showRelativeDates: { label: "Relative dates", help: "Today, yesterday, in 3 days, instead of the date." },
      enableColorImpairedMode: { label: "Colour-impaired mode", help: "Colours that people with colour vision deficiency tell apart." },
      movieRuntimeFormat: { label: "Running times", options: [["hoursMinutes", "1h 47m"], ["minutes", "107 mins"]] },
      pageSize: { label: "Rows on a page of a long table", whole: true },
      showLiveBadge: { label: "Show a Live badge while changes arrive as they happen" },
      expandAlbumByDefault: { label: "Open an artist's albums" },
      expandSingleByDefault: { label: "Open an artist's singles" },
      expandEPByDefault: { label: "Open an artist's EPs" },
      expandBroadcastByDefault: { label: "Open an artist's broadcasts" },
      expandOtherByDefault: { label: "Open an artist's other releases" },
    },
  },
  host: {
    title: "Host",
    about: "How this installation presents itself and serves. HTTPS changes take effect when Mediarr is restarted (System, Status).",
    fields: {
      instanceName: { label: "Instance name", help: "Shown in the browser's tab and in notifications." },
      applicationUrl: { label: "Application URL", help: "The address this installation is reached at from outside, such as https://media.example.org. Links in notifications and webhook addresses are made from it." },
      launchBrowser: { label: "Open the browser when Mediarr starts", help: "Only when Mediarr runs in a desktop session." },
      certificateValidation: {
        label: "Certificate validation",
        help: "How strictly the HTTPS certificates of download clients, indexers and other services are checked. Do not change this unless you understand the risks.",
        options: [
          ["enabled", "Enabled"],
          ["disabledForLocalAddresses", "Disabled for local addresses"],
          ["disabled", "Disabled"],
        ],
      },
      enableSsl: { label: "Serve over HTTPS too", help: "On the HTTPS port below, besides the HTTP port. Needs a restart." },
      sslPort: { label: "HTTPS port", whole: true },
      sslCertPath: { label: "Certificate file", help: "PEM, with the full chain." },
      sslKeyPath: { label: "Key file", help: "The certificate's private key, PEM. An encrypted key (ENCRYPTED PRIVATE KEY) is opened with the key password below." },
      corsEnabled: { label: "Allow other sites to call the API", help: "Pages of other sites may call the API with an API key. The sign-in cookie is never accepted from them." },
      allowIframeEmbedding: { label: "Allow other sites to show Mediarr in a frame" },
    },
  },
  logs: {
    title: "Logging",
    fields: {
      consoleLevel: { label: "Least serious level shown on the console", help: "Empty keeps the level Mediarr was started with.", options: [["", "As started"], ...LOG_LEVELS], nullable: true },
      logSql: { label: "Log database statements", help: "At the debug level; for finding problems only." },
      logIndexerResponse: { label: "Log indexer answers", help: "At the debug level, to find out why a search found nothing." },
      viewIncludeFilter: { label: "Logs page: only records containing", help: "Empty shows every record." },
      viewExcludeFilter: { label: "Logs page: leave out records containing" },
      viewUseRegex: { label: "Logs page filters are regular expressions" },
      viewIgnoreCase: { label: "Logs page filters ignore case" },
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

/** A setting that names one tag, or none. */
function TagField({ value, spec, onChange }: { value: unknown; spec: FieldSpec; onChange: (value: unknown) => void }) {
  const tags = useQuery(tagsQuery());
  return (
    <SelectField label={spec.label} help={spec.help} value={typeof value === "number" ? String(value) : ""} onChange={(event) => onChange(event.target.value === "" ? null : Number(event.target.value))}>
      <option value="">None</option>
      {(tags.data ?? []).map((tag) => (
        <option key={tag.id} value={String(tag.id)}>
          {tag.label}
        </option>
      ))}
    </SelectField>
  );
}

function Field({ value, numeric, spec, error, onChange }: { value: unknown; numeric: boolean; spec: FieldSpec; error: string | undefined; onChange: (value: unknown) => void }) {
  if (spec.tag) return <TagField value={value} spec={spec} onChange={onChange} />;
  if (typeof value === "boolean") return <Switch label={spec.label} help={spec.help} checked={value} onChange={onChange} />;
  if (spec.options) {
    return (
      <SelectField
        label={spec.label}
        help={spec.help}
        value={value === null || value === undefined ? "" : String(value)}
        onChange={(event) => onChange(spec.nullable && event.target.value === "" ? null : event.target.value)}
      >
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

interface KeyPasswordState {
  set: boolean;
}

const keyPasswordQuery = () =>
  queryOptions({ queryKey: ["settings/hostSecrets"], queryFn: ({ signal }) => apiGet<KeyPasswordState>("/system/tls/password", signal) });

/** The password of an encrypted HTTPS key: kept apart from the host settings, never shown. */
function KeyPassword() {
  const state = useQuery(keyPasswordQuery());
  const [password, setPassword] = useState("");
  const save = useAction((value: string) => apiPut<KeyPasswordState>("/system/tls/password", { password: value }), {
    refresh: ["settings/hostSecrets"],
    done: (_, value) => (value === "" ? "The key password was removed" : "The key password was saved"),
    failed: "The key password was not saved.",
    onDone: () => setPassword(""),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate(password);
  };
  return (
    <form onSubmit={submit} className="mt-4 flex max-w-xl flex-col gap-4 rounded-xl border border-line bg-surface p-4" noValidate data-testid="settings-host-key-password">
      <TextField
        label="Key password"
        help={state.data?.set ? "A password is kept. Type a new one to replace it. Takes effect when Mediarr is restarted." : "For an encrypted key file only. Takes effect when Mediarr is restarted."}
        type="password"
        autoComplete="new-password"
        value={password}
        onChange={(event) => setPassword(event.target.value)}
      />
      <div className="flex justify-end gap-2">
        {state.data?.set ? (
          <Button busy={save.isPending && save.variables === ""} onClick={() => save.mutate("")}>
            Remove password
          </Button>
        ) : null}
        <Button variant="primary" type="submit" busy={save.isPending && save.variables !== ""} disabled={password === ""}>
          Save password
        </Button>
      </div>
    </form>
  );
}

/** One section of settings, loaded by itself: for pages that show a section of their own. */
export function LoadedSection({ name }: { name: string }) {
  const settings = useQuery(settingsQuery<Document>(name));
  const title = SECTIONS[name]?.title ?? wordsOf(name);
  return (
    <QueryView query={settings} loading={`Loading ${title.toLowerCase()} settings`} failure={`${title} settings could not be loaded.`}>
      {(stored) => (
        <>
          <Section name={name} stored={stored} />
          {name === "host" ? <KeyPassword /> : null}
        </>
      )}
    </QueryView>
  );
}

/** Sections shown on a page of their own instead. */
const ELSEWHERE = new Set(["ui", "downloadHandling", "releases", "auth", "requests", "mediaServerClient", "mediaManagement", "importLists"]);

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
