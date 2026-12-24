import { keepPreviousData, queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { releaseMediaTypesQuery, ReleaseMediaTypeSelect } from "@/app/pages/releaseMediaTypes";
import { apiGet, apiPost, apiPut } from "@/lib/api";
import type { DecisionSettings, MediaReleaseKind, NamingColonReplacement, NamingConfig, NamingExamples, NamingMultiEpisodeStyle, NamingSummary, NamingToken, ReleaseMediaType } from "@/lib/api-types";
import { settingsQuery } from "@/lib/queries";
import { FileManagement } from "./FileManagement";
import { keepEnter } from "./inputs";
import { useUnsaved, useUnsavedChoice } from "./unsaved";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Dialog } from "@/ui/Dialog";
import { EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface p-4";
const control =
  "min-h-11 w-full rounded-lg border border-line bg-canvas px-3 font-mono text-base text-ink placeholder:text-ink-muted aria-invalid:border-danger sm:text-sm";

type FormatKey =
  | "standardMovieFormat"
  | "movieFolderFormat"
  | "standardEpisodeFormat"
  | "dailyEpisodeFormat"
  | "animeEpisodeFormat"
  | "seriesFolderFormat"
  | "seasonFolderFormat"
  | "specialsFolderFormat"
  | "standardTrackFormat"
  | "multiDiscTrackFormat"
  | "artistFolderFormat";

interface FormatSpec {
  key: FormatKey;
  label: string;
  help: string;
  /** The sample names the preview makes with this format, and what each sample is. */
  examples: [Exclude<keyof NamingExamples, "summary">, string][];
}

const FORMATS: Record<MediaReleaseKind, FormatSpec[]> = {
  movie: [
    { key: "standardMovieFormat", label: t("Movie file format"), help: t("The name of a movie's file, without its extension."), examples: [["movieExample", t("Movie")]] },
    { key: "movieFolderFormat", label: t("Movie folder format"), help: t("The folder a movie is kept in, inside its root folder."), examples: [["movieFolderExample", t("Folder")]] },
  ],
  episode: [
    {
      key: "standardEpisodeFormat",
      label: t("Standard episode format"),
      help: t("Episodes of series numbered by season."),
      examples: [
        ["singleEpisodeExample", t("Single episode")],
        ["multiEpisodeExample", t("Several episodes")],
      ],
    },
    { key: "dailyEpisodeFormat", label: t("Daily episode format"), help: t("Episodes of series known by their air date."), examples: [["dailyEpisodeExample", t("Daily episode")]] },
    {
      key: "animeEpisodeFormat",
      label: t("Anime episode format"),
      help: t("Episodes of anime, which are usually known by their absolute number."),
      examples: [
        ["animeEpisodeExample", t("Single episode")],
        ["animeMultiEpisodeExample", t("Several episodes")],
      ],
    },
    { key: "seriesFolderFormat", label: t("Series folder format"), help: t("The folder a series is kept in, inside its root folder."), examples: [["seriesFolderExample", t("Folder")]] },
    { key: "seasonFolderFormat", label: t("Season folder format"), help: t("The folder of each season, inside the series folder. Empty keeps every episode in the series folder."), examples: [["seasonFolderExample", t("Folder")]] },
    { key: "specialsFolderFormat", label: t("Specials folder format"), help: t("The folder of season 0."), examples: [["specialsFolderExample", t("Folder")]] },
  ],
  music: [
    {
      key: "standardTrackFormat",
      label: t("Track format"),
      help: t("A track's file below the artist folder. A / makes folders, the album's among them."),
      examples: [["singleTrackExample", t("Track")]],
    },
    { key: "multiDiscTrackFormat", label: t("Multi-disc track format"), help: t("The same for albums of more than one disc."), examples: [["multiDiscTrackExample", t("Track")]] },
    { key: "artistFolderFormat", label: t("Artist folder format"), help: t("The folder an artist is kept in, inside its root folder."), examples: [["artistFolderExample", t("Folder")]] },
  ],
};

const COLONS: [NamingColonReplacement, string][] = [
  ["smart", t("Smart: \": \" becomes \" - \", any other colon \"-\"")],
  ["delete", t("Delete")],
  ["dash", t("Replace with a dash")],
  ["spaceDash", t("Replace with a space and a dash")],
  ["spaceDashSpace", t("Replace with a space, a dash and a space")],
  ["custom", t("Replace with my own text")],
];

const MULTI_EPISODE: [NamingMultiEpisodeStyle, string][] = [
  ["extend", t("Extend: S01E01-02-03")],
  ["duplicate", t("Duplicate: S01E01.S01E02")],
  ["repeat", t("Repeat: S01E01E02E03")],
  ["scene", t("Scene: S01E01-E02-E03")],
  ["range", t("Range: S01E01-03")],
  ["prefixedRange", t("Prefixed range: S01E01-E03")],
];

const namingQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["naming", mediaType], queryFn: ({ signal }) => apiGet<NamingConfig>(`/naming?mediaType=${encodeURIComponent(mediaType)}`, signal) });

const tokensQuery = (mediaType: string) =>
  queryOptions({
    queryKey: ["namingTokens", mediaType],
    queryFn: ({ signal }) => apiGet<NamingToken[]>(`/naming/tokens?mediaType=${encodeURIComponent(mediaType)}`, signal),
    staleTime: Number.POSITIVE_INFINITY,
  });

/** What the groups of naming tokens are called; the server gives their code names. */
const GROUP_NAMES: Record<string, string> = {
  fileName: t("File names"),
  fileNameDaily: t("File names (daily)"),
  fileNameAnime: t("File names (anime)"),
  movie: t("Movie"),
  movieId: t("Movie ids"),
  series: t("Series"),
  seriesId: t("Series ids"),
  season: t("Season"),
  episode: t("Episode"),
  episodeTitle: t("Episode title"),
  absolute: t("Absolute episode number"),
  airDate: t("Air date"),
  artist: t("Artist"),
  album: t("Album"),
  medium: t("Medium"),
  mediumFormat: t("Medium format"),
  track: t("Track"),
  trackArtist: t("Track artist"),
  trackTitle: t("Track title"),
  releaseDate: t("Release date"),
  quality: t("Quality"),
  mediaInfo: t("Media info"),
  releaseGroup: t("Release group"),
  edition: t("Edition"),
  customFormats: t("Custom formats"),
  original: t("Original name"),
  other: t("Other"),
  otherAnime: t("Other (anime)"),
};

/** A value that follows another after it has stopped changing for `delay` milliseconds. */
function useSettled<T>(value: T, delay: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), delay);
    return () => window.clearTimeout(timer);
  }, [value, delay]);
  return settled;
}

function TokenPicker({ tokens, open, onPick, onClose, format }: { tokens: NamingToken[]; open: boolean; onPick: (token: string) => void; onClose: () => void; format: string }) {
  const [filter, setFilter] = useState("");
  const groups = useMemo(() => {
    const wanted = filter.trim().toLowerCase();
    const map = new Map<string, NamingToken[]>();
    for (const token of tokens) {
      if (wanted && ![token.token, token.group, GROUP_NAMES[token.group] ?? ""].some((text) => text.toLowerCase().includes(wanted))) continue;
      const list = map.get(token.group) ?? [];
      list.push(token);
      map.set(token.group, list);
    }
    return [...map.entries()];
  }, [tokens, filter]);
  return (
    <Dialog open={open} title={t("Tokens for the {format}", { format: format.toLowerCase() })} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <div className="flex flex-col gap-4">
        <TextField label={t("Find a token")} value={filter} onChange={(event) => setFilter(event.target.value)} onKeyDown={keepEnter} autoComplete="off" />
        {groups.length === 0 ? <p className="text-sm text-ink-muted">{t("No token matches.")}</p> : null}
        {groups.map(([group, list]) => (
          <section key={group} aria-label={GROUP_NAMES[group] ?? group}>
            <h3 className="mb-2 text-sm font-semibold">{GROUP_NAMES[group] ?? group}</h3>
            <ul className="grid gap-1 sm:grid-cols-2">
              {list.map((token) => (
                <li key={token.token}>
                  <button
                    type="button"
                    onClick={() => onPick(token.token)}
                    className="flex min-h-11 w-full flex-col items-start rounded-lg border border-line px-3 py-1.5 text-start hover:border-accent focus-visible:border-accent"
                  >
                    <span className="font-mono text-sm">{token.token}</span>
                    <span className="text-xs text-ink-muted wrap-anywhere">{token.example}</span>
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

function FormatField({
  spec,
  value,
  examples,
  tokens,
  onChange,
}: {
  spec: FormatSpec;
  value: string;
  examples: NamingExamples | undefined;
  tokens: NamingToken[];
  onChange: (value: string) => void;
}) {
  const id = useId();
  const input = useRef<HTMLInputElement>(null);
  const caret = useRef<[number, number]>([value.length, value.length]);
  const [picking, setPicking] = useState(false);

  const open = () => {
    const element = input.current;
    caret.current = element ? [element.selectionStart ?? value.length, element.selectionEnd ?? value.length] : [value.length, value.length];
    setPicking(true);
  };
  const pick = (token: string) => {
    const [start, end] = caret.current;
    const next = value.slice(0, start) + token + value.slice(end);
    const at = start + token.length;
    onChange(next);
    setPicking(false);
    // Back in the field, just after what was put in, once the dialog has given the keyboard back.
    window.setTimeout(() => {
      const element = input.current;
      if (!element) return;
      element.focus();
      element.setSelectionRange(at, at);
    }, 0);
  };

  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {spec.label}
      </label>
      <div className="flex gap-2">
        <input
          id={id}
          ref={input}
          value={value}
          onChange={(event) => onChange(event.target.value)}
          aria-describedby={`${id}-help ${id}-examples`}
          autoComplete="off"
          spellCheck={false}
          className={control}
        />
        <Button onClick={open} aria-label={t("Tokens for the {label}", { label: spec.label.toLowerCase() })}>
          {t("Tokens")}
        </Button>
      </div>
      <p id={`${id}-help`} className="text-sm text-ink-muted">
        {spec.help}
      </p>
      <dl id={`${id}-examples`} className="flex flex-col gap-1 rounded-lg bg-canvas px-3 py-2 text-sm">
        {spec.examples.map(([key, label]) => {
          const example = examples?.[key];
          return (
            <div key={key} className="flex flex-wrap gap-x-2">
              <dt className="text-ink-muted">{label}:</dt>
              <dd className={cn("font-mono wrap-anywhere", !example && "text-ink-muted")}>{example ?? (value.trim() === "" ? t("none") : t("cannot be built"))}</dd>
            </div>
          );
        })}
      </dl>
      <TokenPicker tokens={tokens} open={picking} onPick={pick} onClose={() => setPicking(false)} format={spec.label} />
    </div>
  );
}

/** What the standard file format holds, at a glance. */
function FormatSummary({ summary, kind }: { summary: NamingSummary; kind: MediaReleaseKind }) {
  const name = kind === "movie" ? t("Movie title") : kind === "episode" ? t("Series title") : t("Artist name");
  const rows: [string, string][] = [
    [name, summary.includeTitleName ? t("included") : t("not included")],
    ...(kind === "movie" ? [] : ([[kind === "episode" ? t("Episode title") : t("Album title"), summary.includePartTitle ? t("included") : t("not included")]] as [string, string][])),
    [t("Quality"), summary.includeQuality ? t("included") : t("not included")],
    [t("Spaces in tokens"), summary.replaceSpaces ? t("replaced") : t("kept")],
  ];
  if (summary.separator !== null) rows.push([t("Separator"), `“${summary.separator}”`]);
  if (summary.numberStyle !== null) rows.push([t("Numbers"), summary.numberStyle]);
  return (
    <section aria-label={t("The file format at a glance")} className="rounded-lg border border-line px-3 py-2 text-sm">
      <h3 className="mb-1 font-medium">{t("The file format at a glance")}</h3>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-ink-muted">{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

function NamingForm({ type, stored, tokens }: { type: ReleaseMediaType; stored: NamingConfig; tokens: NamingToken[] }) {
  // Nothing until something is changed here: until then the form shows what is stored.
  const [edited, setEdited] = useState<NamingConfig | null>(null);
  const [error, setError] = useState<string | undefined>(undefined);
  const draft = edited ?? stored;
  const touched = edited !== null;
  const change = (patch: Partial<NamingConfig>) => {
    setError(undefined);
    setEdited({ ...draft, ...patch });
  };

  const draftText = JSON.stringify(draft);
  const settled = useSettled(draftText, 400);
  const preview = useQuery({
    queryKey: ["naming", "preview", type.mediaType, settled],
    queryFn: ({ signal }) => apiPost<NamingExamples>(`/naming/preview?mediaType=${encodeURIComponent(type.mediaType)}`, JSON.parse(settled) as NamingConfig, signal),
    placeholderData: keepPreviousData,
  });

  const save = useAction(() => apiPut<NamingConfig>(`/naming?mediaType=${encodeURIComponent(type.mediaType)}`, draft), {
    refresh: ["naming"],
    done: () => t("Naming of {label} was saved", { label: type.label.toLowerCase() }),
    failed: t("Naming of {label} was not saved.", { label: type.label.toLowerCase() }),
    onDone: () => setEdited(null),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    save.mutate(undefined, { onError: (failure) => setError(failure.message) });
  };
  const leaving = useUnsaved(touched);

  return (
    <form onSubmit={submit} className={cn(card, "flex max-w-3xl flex-col gap-4")} noValidate>
      <Switch
        label={t("Rename files")}
        // The songs of an album share the name of its release, so it cannot name them.
        help={type.kind === "music" ? t("Off, files keep the names they came with.") : t("Off, files are named after their release where it is known, and otherwise keep the names they came with.")}
        checked={draft.rename}
        onChange={(rename) => change({ rename })}
      />
      <Switch
        label={t("Replace illegal characters")}
        help={t("Off, characters a file name cannot hold are removed instead.")}
        checked={draft.replaceIllegalCharacters}
        onChange={(replaceIllegalCharacters) => change({ replaceIllegalCharacters })}
      />
      {draft.replaceIllegalCharacters ? (
        <SelectField
          label={t("Colons")}
          value={draft.colonReplacement ?? "smart"}
          onChange={(event) => change({ colonReplacement: event.target.value as NamingColonReplacement })}
        >
          {COLONS.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </SelectField>
      ) : null}
      {draft.replaceIllegalCharacters && draft.colonReplacement === "custom" ? (
        <TextField
          label={t("A colon becomes")}
          value={draft.customColonReplacement ?? ""}
          onChange={(event) => change({ customColonReplacement: event.target.value })}
          autoComplete="off"
        />
      ) : null}
      {type.kind === "episode" ? (
        <SelectField
          label={t("Files of several episodes")}
          value={draft.multiEpisodeStyle ?? "prefixedRange"}
          onChange={(event) => change({ multiEpisodeStyle: event.target.value as NamingMultiEpisodeStyle })}
        >
          {MULTI_EPISODE.map(([value, label]) => (
            <option key={value} value={value}>
              {label}
            </option>
          ))}
        </SelectField>
      ) : null}
      {FORMATS[type.kind].map((spec) => (
        <FormatField
          key={spec.key}
          spec={spec}
          value={draft[spec.key] ?? ""}
          examples={preview.data}
          tokens={tokens}
          onChange={(value) => change({ [spec.key]: value })}
        />
      ))}
      {preview.data?.summary ? <FormatSummary summary={preview.data.summary} kind={type.kind} /> : null}
      {preview.error ? (
        <p role="alert" className="text-sm text-danger">
          {t("The preview could not be made: {message}", { message: preview.error.message })}
        </p>
      ) : null}
      {error ? (
        <p role="alert" className="text-sm text-danger">
          {error}
        </p>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2">
        {touched ? (
          <Button
            onClick={() => {
              setEdited(null);
              setError(undefined);
            }}
          >
            {t("Discard")}
          </Button>
        ) : null}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!touched}>
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

function Naming({ type }: { type: ReleaseMediaType }) {
  const naming = useQuery(namingQuery(type.mediaType));
  const tokens = useQuery(tokensQuery(type.mediaType));
  return (
    <section aria-labelledby="naming-heading" className="flex flex-col gap-3">
      <h2 id="naming-heading" className="text-lg font-semibold">
        {t("Naming of {label}", { label: type.label.toLowerCase() })}
      </h2>
      <p className="max-w-3xl text-sm text-ink-muted">
        {t("How files and folders are named when they are imported. The samples under each format are rebuilt as you type; nothing changes until it is saved.")}
      </p>
      <QueryView query={naming} loading={t("Loading the naming settings")} failure={t("The naming settings could not be loaded.")}>
        {(stored) => <NamingForm key={type.mediaType} type={type} stored={stored} tokens={tokens.data ?? []} />}
      </QueryView>
    </section>
  );
}

// ----- the release settings --------------------------------------------------------------------

type NumberKey = "minimumAge" | "retention" | "maximumSize" | "availabilityDelay" | "minimumFreeSpace";
type SwitchKey = "preferIndexerFlags" | "allowHardcodedSubs" | "skipFreeSpaceCheck";

const NUMBERS: { key: NumberKey; label: string; help: string; min: number; max?: number }[] = [
  { key: "minimumAge", label: t("Minimum age (minutes)"), help: t("Usenet releases younger than this are not grabbed yet, so that they can spread. 0 turns it off."), min: 0 },
  { key: "retention", label: t("Retention (days)"), help: t("Usenet releases older than this are not grabbed. 0 turns it off."), min: 0 },
  { key: "maximumSize", label: t("Maximum size (MB)"), help: t("Larger releases are not grabbed. 0 turns it off."), min: 0 },
  { key: "availabilityDelay", label: t("Availability delay (days)"), help: t("Days after a movie's minimum availability before it is searched for and grabbed by itself. May be negative."), min: -365, max: 365 },
  { key: "minimumFreeSpace", label: t("Minimum free space (MB)"), help: t("Room that must stay free on the library's disk once a release is imported."), min: 0 },
];

const SWITCHES: { key: SwitchKey; label: string; help: string }[] = [
  { key: "preferIndexerFlags", label: t("Prefer indexer flags"), help: t("Releases the indexer marks as freeleech, internal and the like rank higher.") },
  { key: "allowHardcodedSubs", label: t("Allow hardcoded subtitles"), help: t("Off, releases with subtitles burnt into the picture are refused.") },
  { key: "skipFreeSpaceCheck", label: t("Skip the free space check"), help: t("Grab releases without checking that the library has room for them.") },
];

const PROPERS: [DecisionSettings["downloadPropersAndRepacks"], string][] = [
  ["preferAndUpgrade", t("Prefer and upgrade")],
  ["doNotUpgrade", t("Do not upgrade automatically")],
  ["doNotPrefer", t("Do not prefer")],
];

type Draft = Omit<Required<DecisionSettings>, NumberKey> & Record<NumberKey, string>;

function toDraft(stored: Required<DecisionSettings>): Draft {
  return {
    ...stored,
    minimumAge: String(stored.minimumAge),
    retention: String(stored.retention),
    maximumSize: String(stored.maximumSize),
    availabilityDelay: String(stored.availabilityDelay),
    minimumFreeSpace: String(stored.minimumFreeSpace),
  };
}

function fromDraft(draft: Draft): { document: Required<DecisionSettings>; errors: Partial<Record<NumberKey, string>> } {
  const errors: Partial<Record<NumberKey, string>> = {};
  const numbers = {} as Record<NumberKey, number>;
  for (const spec of NUMBERS) {
    const text = draft[spec.key].trim();
    const value = Number(text);
    if (text === "" || !Number.isInteger(value)) errors[spec.key] = t("A whole number.");
    else if (value < spec.min || (spec.max !== undefined && value > spec.max)) errors[spec.key] = spec.max === undefined ? t("At least {min}.", { min: spec.min }) : t("From {min} to {max}.", { min: spec.min, max: spec.max });
    numbers[spec.key] = value;
  }
  return { document: { ...draft, ...numbers }, errors };
}

const DEFAULTS: Required<DecisionSettings> = {
  minimumAge: 0,
  retention: 0,
  maximumSize: 0,
  downloadPropersAndRepacks: "preferAndUpgrade",
  preferIndexerFlags: false,
  availabilityDelay: 0,
  allowHardcodedSubs: false,
  whitelistedHardcodedSubs: "",
  skipFreeSpaceCheck: false,
  minimumFreeSpace: 100,
  // Not in this form: the switch under File management is the one that counts.
  autoUnmonitorPreviouslyDownloaded: false,
};

function ReleasesForm({ stored }: { stored: Required<DecisionSettings> }) {
  const [edited, setEdited] = useState<Draft | null>(null);
  const draft = edited ?? toDraft(stored);
  const touched = edited !== null;
  const { document, errors } = fromDraft(draft);
  const valid = Object.keys(errors).length === 0;
  const change = (patch: Partial<Draft>) => setEdited({ ...draft, ...patch });
  const save = useAction(() => apiPut<DecisionSettings>("/settings/releases", document), {
    refresh: ["settings/releases"],
    done: () => t("Release settings were saved"),
    failed: t("Release settings were not saved."),
    onDone: () => setEdited(null),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (valid) save.mutate(undefined);
  };
  const leaving = useUnsaved(touched);
  return (
    <form onSubmit={submit} className={cn(card, "flex max-w-3xl flex-col gap-4")} noValidate>
      <SelectField
        label={t("Propers and repacks")}
        help={t("Whether a proper or repack of the quality there is counts as better, and is grabbed as an upgrade.")}
        value={draft.downloadPropersAndRepacks}
        onChange={(event) => change({ downloadPropersAndRepacks: event.target.value as DecisionSettings["downloadPropersAndRepacks"] })}
      >
        {PROPERS.map(([value, label]) => (
          <option key={value} value={value}>
            {label}
          </option>
        ))}
      </SelectField>
      {NUMBERS.map((spec) => (
        <TextField
          key={spec.key}
          label={spec.label}
          help={spec.help}
          error={touched ? errors[spec.key] : undefined}
          inputMode="numeric"
          value={draft[spec.key]}
          onChange={(event) => change({ [spec.key]: event.target.value })}
        />
      ))}
      {SWITCHES.map((spec) => (
        <Switch key={spec.key} label={spec.label} help={spec.help} checked={draft[spec.key]} onChange={(checked) => change({ [spec.key]: checked })} />
      ))}
      {!draft.allowHardcodedSubs ? (
        <TextField
          label={t("Hardcoded subtitles allowed all the same")}
          help={t("Tags such as NLSUB, separated by commas: releases with these are taken.")}
          value={draft.whitelistedHardcodedSubs}
          onChange={(event) => change({ whitelistedHardcodedSubs: event.target.value })}
          autoComplete="off"
        />
      ) : null}
      <div className="flex flex-wrap justify-end gap-2">
        {touched ? <Button onClick={() => setEdited(null)}>{t("Discard")}</Button> : null}
        <Button variant="primary" type="submit" busy={save.isPending} disabled={!touched || !valid}>
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

function ReleaseSettings() {
  const settings = useQuery(settingsQuery<DecisionSettings>("releases"));
  return (
    <section aria-labelledby="release-settings" className="flex flex-col gap-3">
      <h2 id="release-settings" className="text-lg font-semibold">
        {t("Releases")}
      </h2>
      <p className="max-w-3xl text-sm text-ink-muted">{t("Which releases are grabbed, for every media type.")}</p>
      <QueryView query={settings} loading={t("Loading the release settings")} failure={t("The release settings could not be loaded.")}>
        {(stored) => <ReleasesForm stored={{ ...DEFAULTS, ...stored }} />}
      </QueryView>
    </section>
  );
}

/** How files are named, per media type, and which releases are taken. */
export function MediaManagementPage() {
  const types = useQuery(releaseMediaTypesQuery());
  const [chosen, setChosen] = useState<string | undefined>(undefined);
  const naming = useUnsavedChoice();
  return (
    <div className="flex flex-col gap-10">
      <QueryView query={types} loading={t("Loading the media types")} failure={t("The media types could not be loaded.")}>
        {(list) => {
          const type = list.find((candidate) => candidate.mediaType === chosen) ?? list[0];
          if (!type) return <EmptyState icon="library" title={t("No media type has releases")} />;
          return (
            <div className="flex flex-col gap-6">
              <div className="max-w-xs">
                <ReleaseMediaTypeSelect types={list} value={type.mediaType} onChange={(next) => naming.choose(() => setChosen(next))} />
              </div>
              {naming.under(<Naming key={type.mediaType} type={type} />)}
            </div>
          );
        }}
      </QueryView>
      <FileManagement />
      <ReleaseSettings />
      {naming.question}
    </div>
  );
}
