import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiGet, apiPut } from "@/lib/api";
import type { SettingsSection } from "@/lib/api-types";
import {
  mediaTypesQuery,
  settingsQuery,
  settingsSectionsQuery,
  tagsQuery,
} from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { SelectField, Switch, TextField } from "@/ui/form";
import { languageOptions, t } from "@/lib/i18n";
import { maskedBox } from "./inputs";
import { useUnsaved } from "./unsaved";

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
  /**
   * Another setting is meant to be used in its place. It still counts while that one is not
   * set, so it is shown for as long as it holds a value, and can be emptied.
   */
  replaced?: boolean;
}

export interface SectionSpec {
  title: string;
  about?: string;
  fields: Record<string, FieldSpec>;
  /** Settings the server still takes but nothing reads: they are sent back as they came and not shown. */
  unread?: string[];
}

const LOG_LEVELS: [string, string][] = [
  ["trace", t("Trace")],
  ["debug", t("Debug")],
  ["info", t("Info")],
  ["warn", t("Warning")],
  ["error", t("Error")],
];

// The sections that ship with a form here. Media types describe their own (`specOf`).
export const SECTIONS: Record<string, SectionSpec> = {
  backup: {
    title: t("Backups"),
    about: t("A backup holds the database and the configuration file."),
    fields: {
      folder: {
        label: t("Folder"),
        help: t(
          "Where backups are kept. A plain name is a folder inside the data directory.",
        ),
      },
      intervalDays: { label: t("Days between scheduled backups"), whole: true },
      retentionDays: {
        label: t("Days scheduled backups are kept"),
        help: t("Backups made by hand are kept until you delete them."),
        whole: true,
      },
      hour: {
        label: t("Hour of scheduled backups"),
        help: t("On the clock of the machine Mediarr runs on."),
        options: Array.from({ length: 24 }, (_, hour): [string, string] => [
          String(hour),
          `${String(hour).padStart(2, "0")}:00`,
        ]),
      },
      weekday: {
        label: t("Day of scheduled backups"),
        help: t("Used when the days between backups are whole weeks."),
        options: [
          ["0", t("Monday")],
          ["1", t("Tuesday")],
          ["2", t("Wednesday")],
          ["3", t("Thursday")],
          ["4", t("Friday")],
          ["5", t("Saturday")],
          ["6", t("Sunday")],
        ],
      },
    },
  },
  downloadHandling: {
    title: t("Download handling"),
    about: t(
      "What happens to downloads once a client has finished or given up on them.",
    ),
    fields: {
      enableCompletedDownloadHandling: {
        label: t("Import finished downloads"),
        help: t(
          "Off, finished downloads wait in the queue until they are imported by hand.",
        ),
      },
      autoRedownloadFailed: {
        label: t("Search again when a download fails"),
        help: t("The failed release is blocklisted either way."),
      },
      autoRedownloadFailedFromInteractiveSearch: {
        label: t("Also for releases picked by hand"),
        help: t("When a release chosen from search results fails."),
      },
      downloadClientWorkingFolders: {
        label: t("Working folders"),
        help: t(
          "Names of folders, separated by |, that clients use while they still unpack or check a download.",
        ),
      },
      downloadClientHistoryLimit: {
        label: t("History entries read from each client"),
        whole: true,
      },
    },
    // Whether files are hard linked is said under Media management, for every import.
    unread: ["useHardlinks"],
  },
  history: {
    title: t("History"),
    fields: {
      commandHistoryDays: {
        label: t("Days finished commands are kept"),
        whole: true,
      },
    },
  },
  importLists: {
    title: t("Import list options"),
    about: t(
      "What happens to titles that are in the library but on none of the lists. Only done when every list could be read.",
    ),
    fields: {
      listSyncLevel: {
        label: t("Clean library level"),
        help: t(
          "Remove and delete removes the files of the title too: with lists that are empty by mistake that can wipe the library. A title without an id of the kind the lists give, such as a TMDB id, cannot be compared with them and is left as it is.",
        ),
        options: [
          ["disabled", t("Disabled")],
          ["logOnly", t("Log only")],
          ["keepAndUnmonitor", t("Keep and unmonitor")],
          ["keepAndTag", t("Keep and tag")],
          ["removeAndKeep", t("Remove and keep files")],
          ["removeAndDelete", t("Remove and delete files")],
        ],
      },
      listSyncTag: {
        label: t("List sync tag"),
        help: t(
          "The tag titles on no list are given when the level is keep and tag.",
        ),
        tag: true,
      },
    },
  },
  indexers: {
    title: t("Indexers"),
    fields: {
      searchTimeoutSecs: {
        label: t("Seconds a search waits for an indexer"),
        help: t(
          "An indexer that has not answered by then is left out of that search's results.",
        ),
        whole: true,
      },
      historyRetentionDays: {
        label: t("Days the history of searches and grabs is kept"),
        help: t("0 keeps it for ever."),
        whole: true,
      },
    },
  },
  proxy: {
    title: t("Proxy"),
    about: t(
      "The proxy every outside request goes through. An indexer that shares a tag with one of the proxies under Indexers, Proxies goes through that one instead.",
    ),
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
      useSsl: {
        label: t("Reach the proxy over SSL"),
        help: t(
          "For an HTTP proxy that takes connections over TLS (https://).",
        ),
      },
      username: {
        label: t("User name"),
        help: t("Left empty when the proxy asks for none."),
      },
      password: { label: t("Password"), secret: true },
      bypassFilter: {
        label: t("Hosts reached directly"),
        help: t(
          "Separated by commas: names (*.example.org for every subdomain), addresses or networks.",
        ),
      },
      bypassLocalAddresses: {
        label: t("Reach this machine and private networks directly"),
      },
    },
  },
  network: {
    title: t("Network"),
    about: t("How requests go out to the internet."),
    fields: {
      forceIpv4First: {
        label: t("Try IPv4 addresses first"),
        help: t("For networks where IPv6 is offered but does not work."),
      },
      apiRequestTimeoutSecs: {
        label: t("Seconds a call to a metadata provider may take"),
        help: t("Also for downloading artwork."),
        whole: true,
      },
      dnsCacheEnabled: {
        label: t("DNS cache"),
        help: t(
          "Keep looked-up addresses longer or shorter than the usual minute. The cached names are listed under System, Status.",
        ),
      },
      dnsCacheMinTtlSecs: {
        label: t("Seconds a lookup is kept at least"),
        whole: true,
      },
      dnsCacheMaxTtlSecs: {
        label: t("Seconds a lookup is kept at most"),
        help: t("-1 for no limit."),
        whole: true,
      },
    },
  },
  ui: {
    title: t("Interface"),
    about: t(
      "How dates, times and lists are shown, for everyone who uses this installation.",
    ),
    fields: {
      theme: {
        label: t("Theme"),
        help: t("For browsers where nobody picked one with the theme button."),
        options: [
          ["auto", t("As the device is set")],
          ["dark", t("Dark")],
          ["light", t("Light")],
        ],
      },
      uiLanguage: {
        label: t("Language"),
        help: t("Each user can choose their own in their profile."),
        options: [
          ["", t("The language each browser asks for")],
          ...languageOptions(),
        ],
      },
      firstDayOfWeek: {
        label: t("First day of the week"),
        options: [
          ["0", t("Sunday")],
          ["1", t("Monday")],
        ],
      },
      calendarWeekColumnHeader: {
        label: t("Day headings in the calendar's week view"),
        options: [
          ["ddd M/D", t("Tue 3/25")],
          ["ddd MM/DD", t("Tue 03/25")],
          ["ddd D/M", t("Tue 25/3")],
          ["ddd DD/MM", t("Tue 25/03")],
        ],
      },
      shortDateFormat: {
        label: t("Short dates"),
        options: [
          ["MMM D YYYY", t("Mar 25 2026")],
          ["DD MMM YYYY", t("25 Mar 2026")],
          ["MM/D/YYYY", "03/25/2026"],
          ["MM/DD/YYYY", t("03/25/2026 (padded)")],
          ["DD/MM/YYYY", "25/03/2026"],
          ["YYYY-MM-DD", "2026-03-25"],
        ],
      },
      longDateFormat: {
        label: t("Long dates"),
        options: [
          ["dddd, MMMM D YYYY", t("Tuesday, March 25 2026")],
          ["dddd, D MMMM YYYY", t("Tuesday, 25 March 2026")],
        ],
      },
      timeFormat: {
        label: t("Times"),
        options: [
          ["h(:mm)a", t("5pm / 5:30pm")],
          ["HH:mm", "17:00 / 17:30"],
        ],
      },
      showRelativeDates: {
        label: t("Relative dates"),
        help: t("Today, yesterday, in 3 days, instead of the date."),
      },
      enableColorImpairedMode: {
        label: t("Colour-impaired mode"),
        help: t(
          "Colours that people with colour vision deficiency tell apart.",
        ),
      },
      movieRuntimeFormat: {
        label: t("Running times"),
        options: [
          ["hoursMinutes", t("1h 47m")],
          ["minutes", t("107 mins")],
        ],
      },
      pageSize: { label: t("Rows on a page of a long table"), whole: true },
      showLiveBadge: {
        label: t("Show a Live badge while changes arrive as they happen"),
      },
      expandAlbumByDefault: { label: t("Open an artist's albums") },
      expandSingleByDefault: { label: t("Open an artist's singles") },
      expandEPByDefault: { label: t("Open an artist's EPs") },
      expandBroadcastByDefault: { label: t("Open an artist's broadcasts") },
      expandOtherByDefault: { label: t("Open an artist's other releases") },
      applicationTitle: {
        label: t("Application title"),
        help: t(
          "Counts only while the instance name under General is Mediarr. Set the name there and empty this box, which then goes away.",
        ),
        replaced: true,
      },
      applicationUrl: {
        label: t("Application URL"),
        help: t(
          "Counts only while the application URL under General is empty. Set the address there and empty this box, which then goes away.",
        ),
        replaced: true,
      },
    },
  },
  host: {
    title: t("Host"),
    about: t(
      "How this installation presents itself and serves. HTTPS changes take effect when Mediarr is restarted (System, Status).",
    ),
    fields: {
      instanceName: {
        label: t("Instance name"),
        help: t(
          "What this installation is called: in the browser, on the sign-in page, in notifications and in email.",
        ),
      },
      applicationUrl: {
        label: t("Application URL"),
        help: t(
          "The address this installation is reached at from outside, such as https://media.example.org. Links in notifications and email, the redirect address of single sign-on and the webhook address for Plex are made from it. Empty: links lead to the address Mediarr listens on.",
        ),
      },
      launchBrowser: {
        label: t("Open the browser when Mediarr starts"),
        help: t("Only when Mediarr runs in a desktop session."),
      },
      certificateValidation: {
        label: t("Certificate validation"),
        help: t(
          "How strictly the HTTPS certificates of download clients, indexers and other services are checked. Do not change this unless you understand the risks.",
        ),
        options: [
          ["enabled", t("Enabled")],
          ["disabledForLocalAddresses", t("Disabled for local addresses")],
          ["disabled", t("Disabled")],
        ],
      },
      enableSsl: {
        label: t("Serve over HTTPS too"),
        help: t(
          "On the HTTPS port below, besides the HTTP port. Needs a restart.",
        ),
      },
      sslPort: { label: t("HTTPS port"), whole: true },
      sslCertPath: {
        label: t("Certificate file"),
        help: t("PEM, with the full chain."),
      },
      sslKeyPath: {
        label: t("Key file"),
        help: t(
          "The certificate's private key, PEM. An encrypted key (ENCRYPTED PRIVATE KEY) is opened with the key password below.",
        ),
      },
      corsEnabled: {
        label: t("Allow other sites to call the API"),
        help: t(
          "Pages of other sites may call the API with an API key. The sign-in cookie is never accepted from them.",
        ),
      },
      allowIframeEmbedding: {
        label: t("Allow other sites to show Mediarr in a frame"),
      },
    },
  },
  clockCheck: {
    title: t("Clock check"),
    about: t(
      "Whether this machine's clock is right, asked of a time server. Indexer sign-ins and signed requests fail when the clock is off: a warning at five minutes, an error at a day. Point it at your router or NAS to keep the question on your network.",
    ),
    fields: {
      enabled: { label: t("Check the clock") },
      server: {
        label: t("Time server"),
        help: t(
          "A host name or address, with :port when it is not 123. pool.ntp.org by default.",
        ),
      },
    },
  },
  logs: {
    title: t("Logging"),
    fields: {
      consoleLevel: {
        label: t("Least serious level shown on the console"),
        help: t("Empty keeps the level Mediarr was started with."),
        options: [["", t("As started")], ...LOG_LEVELS],
        nullable: true,
      },
      logSql: {
        label: t("Log database statements"),
        help: t("At the debug level; for finding problems only."),
      },
      logIndexerResponse: {
        label: t("Log indexer answers"),
        help: t("At the debug level, to find out why a search found nothing."),
      },
      viewIncludeFilter: {
        label: t("Logs page: only records containing"),
        help: t("Empty shows every record."),
      },
      viewExcludeFilter: {
        label: t("Logs page: leave out records containing"),
      },
      viewUseRegex: { label: t("Logs page filters are regular expressions") },
      viewIgnoreCase: { label: t("Logs page filters ignore case") },
      fileLevel: {
        label: t("Least serious level written to the log files"),
        options: LOG_LEVELS,
      },
      databaseLevel: {
        label: t("Least serious level kept in the database"),
        help: t("What the Logs page shows."),
        options: LOG_LEVELS,
      },
      rotateSizeBytes: {
        label: t("Size at which a new log file is started, in megabytes"),
        scale: 1_048_576,
        whole: true,
        storedIn: "bytes",
      },
      filesKept: { label: t("Log files kept"), whole: true },
      databaseRetentionDays: {
        label: t("Days records are kept in the database"),
        whole: true,
      },
    },
  },
};

/** The form of a section a media type brings, as the type describes its settings. */
function specOf(section: SettingsSection): SectionSpec {
  const fields: Record<string, FieldSpec> = {};
  for (const { key, label, help, kind } of section.fields) {
    fields[key] = { label, help };
    if (kind.type === "oneOf")
      fields[key].options = kind.options.map((option) => [
        option.value,
        option.label,
      ]);
    if (kind.type === "integer") fields[key].whole = true;
  }
  return { title: section.label, fields };
}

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
function TagField({
  value,
  spec,
  onChange,
}: {
  value: unknown;
  spec: FieldSpec;
  onChange: (value: unknown) => void;
}) {
  const tags = useQuery(tagsQuery());
  return (
    <SelectField
      label={spec.label}
      help={spec.help}
      value={typeof value === "number" ? String(value) : ""}
      onChange={(event) =>
        onChange(event.target.value === "" ? null : Number(event.target.value))
      }
    >
      <option value="">{t("None")}</option>
      {(tags.data ?? []).map((tag) => (
        <option key={tag.id} value={String(tag.id)}>
          {tag.label}
        </option>
      ))}
    </SelectField>
  );
}

function Field({
  value,
  numeric,
  spec,
  error,
  onChange,
}: {
  value: unknown;
  numeric: boolean;
  spec: FieldSpec;
  error: string | undefined;
  onChange: (value: unknown) => void;
}) {
  if (spec.tag)
    return <TagField value={value} spec={spec} onChange={onChange} />;
  if (typeof value === "boolean")
    return (
      <Switch
        label={spec.label}
        help={spec.help}
        checked={value}
        onChange={onChange}
      />
    );
  if (spec.options) {
    return (
      <SelectField
        label={spec.label}
        help={spec.help}
        value={value === null || value === undefined ? "" : String(value)}
        onChange={(event) =>
          onChange(
            spec.nullable && event.target.value === ""
              ? null
              : event.target.value,
          )
        }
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
    return (
      <TextField
        label={spec.label}
        help={spec.help}
        error={error}
        inputMode="decimal"
        value={String(value)}
        onChange={(event) => onChange(event.target.value)}
      />
    );
  }
  return (
    <TextField
      label={spec.label}
      help={spec.help}
      error={error}
      type={spec.secret ? "password" : "text"}
      value={typeof value === "string" ? value : ""}
      {...(spec.secret ? maskedBox : {})}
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
export function toDraft(
  document: Document,
  spec: SectionSpec | undefined,
): Document {
  const draft: Document = {};
  for (const [key, value] of Object.entries(document)) {
    draft[key] =
      typeof value === "number"
        ? String(value / (spec?.fields[key]?.scale ?? 1))
        : value;
  }
  return draft;
}

export function fromDraft(
  draft: Document,
  stored: Document,
  spec: SectionSpec | undefined,
): { document: Document; errors: Record<string, string> } {
  const document: Document = {};
  const errors: Record<string, string> = {};
  for (const [key, value] of Object.entries(draft)) {
    if (typeof stored[key] === "number") {
      const field = spec?.fields[key];
      const text = String(value).trim();
      const number = Number(text) * (field?.scale ?? 1);
      if (text === "" || !Number.isFinite(number)) errors[key] = t("A number.");
      else if (field?.whole && !Number.isInteger(number))
        errors[key] = field.storedIn
          ? t("A number that is a whole number of {storedIn}.", {
              storedIn: field.storedIn,
            })
          : t("A whole number.");
      else document[key] = number;
    } else {
      document[key] = value;
    }
  }
  return { document, errors };
}

function Section({
  name,
  spec,
  stored,
}: {
  name: string;
  spec: SectionSpec | undefined;
  stored: Document;
}) {
  const title = spec?.title ?? wordsOf(name);
  // Nothing until something is changed here: until then the form shows what is stored, and
  // follows it when it is saved from somewhere else.
  const [edited, setEdited] = useState<Document | null>(null);
  const touched = edited !== null;
  const draft = edited ?? toDraft(stored, spec);

  const { document, errors } = fromDraft(draft, stored, spec);
  const valid = Object.keys(errors).length === 0;
  const save = useAction(
    () => apiPut<Document>(`/settings/${encodeURIComponent(name)}`, document),
    {
      // The sign-in status carries the installation's language and name.
      refresh: [`settings/${name}`, "task", "authStatus"],
      done: () => t("{title} settings were saved", { title }),
      failed: t("{title} settings were not saved.", { title }),
      onDone: () => setEdited(null),
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const leaving = useUnsaved(touched);

  return (
    <section
      aria-labelledby={`settings-${name}`}
      data-testid={`settings-${name}`}
    >
      <h2 id={`settings-${name}`} className="text-lg font-semibold">
        {title}
      </h2>
      {spec?.about ? (
        <p className="mt-1 text-sm text-ink-muted">{spec.about}</p>
      ) : null}
      <form
        onSubmit={submit}
        className="mt-3 flex max-w-xl flex-col gap-4 rounded-xl border border-line bg-surface p-4"
        noValidate
      >
        {Object.keys(draft)
          .filter((key) => !spec?.unread?.includes(key))
          .filter((key) => !spec?.fields[key]?.replaced || stored[key] !== "")
          // A list or a group of values has no single box to be typed in: it is sent back
          // as it came.
          .filter((key) => draft[key] === null || typeof draft[key] !== "object")
          .map((key) => (
            <Field
              key={key}
              value={draft[key]}
              numeric={typeof stored[key] === "number"}
              spec={spec?.fields[key] ?? { label: wordsOf(key) }}
              error={touched ? errors[key] : undefined}
              onChange={(value) => setEdited({ ...draft, [key]: value })}
            />
          ))}
        <div className="flex flex-wrap justify-end gap-2">
          {touched ? (
            <Button onClick={() => setEdited(null)}>{t("Discard")}</Button>
          ) : null}
          <Button
            variant="primary"
            type="submit"
            busy={save.isPending}
            disabled={!touched || !valid}
          >
            {t("Save")}
          </Button>
        </div>
      </form>
      {leaving}
    </section>
  );
}

interface KeyPasswordState {
  set: boolean;
}

const keyPasswordQuery = () =>
  queryOptions({
    queryKey: ["settings/hostSecrets"],
    queryFn: ({ signal }) =>
      apiGet<KeyPasswordState>("/system/tls/password", signal),
  });

/** The password of an encrypted HTTPS key: kept apart from the host settings, never shown. */
function KeyPassword() {
  const state = useQuery(keyPasswordQuery());
  const [password, setPassword] = useState("");
  const [removing, setRemoving] = useState(false);
  const save = useAction(
    (value: string) =>
      apiPut<KeyPasswordState>("/system/tls/password", { password: value }),
    {
      refresh: ["settings/hostSecrets"],
      done: (_, value) =>
        value === ""
          ? t("The key password was removed")
          : t("The key password was saved"),
      failed: t("The key password was not saved."),
      onDone: () => {
        setPassword("");
        setRemoving(false);
      },
    },
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate(password);
  };
  const leaving = useUnsaved(password !== "");
  return (
    <form
      onSubmit={submit}
      className="mt-4 flex max-w-xl flex-col gap-4 rounded-xl border border-line bg-surface p-4"
      noValidate
      data-testid="settings-host-key-password"
    >
      <TextField
        label={t("Key password")}
        help={
          state.data?.set
            ? t(
                "A password is kept. Type a new one to replace it. Takes effect when Mediarr is restarted.",
              )
            : t(
                "For an encrypted key file only. Takes effect when Mediarr is restarted.",
              )
        }
        type="password"
        autoComplete="new-password"
        value={password}
        onChange={(event) => setPassword(event.target.value)}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {state.data?.set ? (
          <Button onClick={() => setRemoving(true)}>
            {t("Remove password")}
          </Button>
        ) : null}
        <Button
          variant="primary"
          type="submit"
          busy={save.isPending && save.variables !== ""}
          disabled={password === ""}
        >
          {t("Save password")}
        </Button>
      </div>
      <ConfirmDialog
        open={removing}
        title={t("Remove the key password?")}
        confirmLabel={t("Remove password")}
        destructive
        busy={save.isPending}
        onConfirm={() => save.mutate("")}
        onClose={() => setRemoving(false)}
      >
        {t(
          "It is never shown again. Without it an encrypted key file cannot be opened, so HTTPS fails at the next restart until it is entered anew.",
        )}
      </ConfirmDialog>
      {leaving}
    </form>
  );
}

/** One section of settings, loaded by itself: for pages that show a section of their own. */
export function LoadedSection({
  name,
  spec = SECTIONS[name],
}: {
  name: string;
  spec?: SectionSpec | undefined;
}) {
  const settings = useQuery(settingsQuery<Document>(name));
  const title = spec?.title ?? wordsOf(name);
  return (
    <QueryView
      query={settings}
      loading={t("Loading {title} settings", { title: title.toLowerCase() })}
      failure={t("{title} settings could not be loaded.", { title })}
    >
      {(stored) => (
        <>
          <Section name={name} spec={spec} stored={stored} />
          {name === "host" ? <KeyPassword /> : null}
        </>
      )}
    </QueryView>
  );
}

/** Sections whose form is shown on another page. */
const ELSEWHERE = new Set(["ui", "downloadHandling", "importLists"]);

/**
 * The sections of settings without a page of their own, the ones media types bring included.
 * A section nobody describes is left out: it is set on another page, or it is what the program
 * keeps for itself, such as a saved secret, and is not to be shown or typed over here.
 */
export function GeneralSettingsPage() {
  const sections = useQuery(settingsSectionsQuery());
  const mediaTypes = useQuery(mediaTypesQuery());
  return (
    <QueryView
      query={sections}
      loading={t("Loading settings")}
      failure={t("The settings could not be loaded.")}
    >
      {(names) => (
        <QueryView
          query={mediaTypes}
          loading={t("Loading settings")}
          failure={t("The settings could not be loaded.")}
        >
          {(types) => {
            const specs = new Map(Object.entries(SECTIONS));
            for (const section of types.flatMap((type) => type.settings))
              specs.set(section.key, specOf(section));
            return (
              <div className="flex flex-col gap-10">
                {[...specs]
                  .filter(
                    ([name]) => names.includes(name) && !ELSEWHERE.has(name),
                  )
                  .sort(([, a], [, b]) => a.title.localeCompare(b.title))
                  .map(([name, spec]) => (
                    <LoadedSection key={name} name={name} spec={spec} />
                  ))}
              </div>
            );
          }}
        </QueryView>
      )}
    </QueryView>
  );
}
