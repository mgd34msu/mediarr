import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { type ReactNode, useId, useMemo, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { releaseMediaTypesQuery } from "@/app/pages/releaseMediaTypes";
import { apiDelete, apiGet, apiPost, apiPut, urlBase } from "@/lib/api";
import type {
  AutopulseConfig,
  PlexWebhookState,
  SubtitleProfile,
  SubtitleProfileGroup,
  SubtitleProfileInput,
  SubtitleProfileItem,
  SubtitleProviderField,
  SubtitleProviderView,
  SubtitleSecretsChange,
  SubtitleSecretsView,
  SubtitleSettings,
  SubtitleTestResult,
} from "@/lib/api-types";
import { copyText } from "@/lib/clipboard";
import {
  subtitleLanguagesQuery,
  subtitleModsQuery,
  subtitleProfilesQuery,
  subtitleProvidersQuery,
  subtitleSecretsQuery,
  subtitleSettingsQuery,
} from "@/lib/subtitles";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { useToast } from "@/ui/toast";
import { t, tn } from "@/lib/i18n";
import { useUnsaved } from "../settings/unsaved";
import { type SubtitleTab, SUBTITLE_TABS } from "./settingsTabs";

const card = "rounded-xl border border-line bg-surface p-4";

type Edit = (change: (draft: SubtitleSettings) => void) => void;

/** A profile item, group and profile with every field there, as the editor holds them. */
type Item = Required<SubtitleProfileItem>;
type Group = Omit<Required<SubtitleProfileGroup>, "items"> & { items: Item[] };
type ProfileDraft = Omit<Required<SubtitleProfileInput>, "items" | "groups"> & { items: Item[]; groups: Group[] };
type SecretsDraft = Partial<SubtitleSecretsChange>;

function fullItem(item: SubtitleProfileItem): Item {
  return {
    id: item.id,
    language: item.language,
    forced: item.forced ?? false,
    hi: item.hi ?? "normal",
    audioExclude: item.audioExclude ?? false,
    audioOnlyInclude: item.audioOnlyInclude ?? false,
  };
}

function fullGroup(group: SubtitleProfileGroup): Group {
  return { id: group.id, name: group.name ?? "", operator: group.operator ?? "and", items: group.items.map(fullItem) };
}

// ----- small controls ----------------------------------------------------------------------

function Group({ title, children, help }: { title: string; children: ReactNode; help?: ReactNode }) {
  return (
    <fieldset className={cn(card, "mb-4 flex flex-col gap-3")}>
      <legend className="px-1 text-sm font-semibold">{title}</legend>
      {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
      {children}
    </fieldset>
  );
}

function NumberField({ label, help, value, onChange, step }: { label: string; help?: string | undefined; value: number; onChange: (value: number) => void; step?: number }) {
  const [text, setText] = useState(String(value));
  // A value changed from outside (undone, or saved and read again) replaces what is typed.
  const [shown, setShown] = useState(value);
  if (shown !== value) {
    setShown(value);
    if (Number(text) !== value) setText(String(value));
  }
  return (
    <TextField
      label={label}
      help={help}
      inputMode="decimal"
      value={text}
      step={step}
      onChange={(event) => {
        setText(event.target.value);
        const parsed = Number(event.target.value);
        if (event.target.value.trim() !== "" && Number.isFinite(parsed)) onChange(parsed);
      }}
      // An emptied field, or one with something that is no number, keeps its value: it says so.
      onBlur={() => setText(String(value))}
    />
  );
}

/**
 * A list of words, added one at a time. The word in the box is part of `values` from its first
 * letter, so that Save is there for it and stores it without a press on Add. Its place in the
 * row is kept free meanwhile: the box is left by the very press on Save, and a row that grew
 * then would push the button away from under the pointer before it is let go.
 */
function Chips({ label, help, values, onChange, placeholder }: { label: string; help?: string | undefined; values: string[]; onChange: (values: string[]) => void; placeholder?: string }) {
  const [text, setText] = useState("");
  // The word in the box as it stands in `values`; null when the list has it anyway.
  const [typed, setTyped] = useState<string | null>(null);
  const id = useId();
  const box = useRef<HTMLInputElement>(null);
  const type = (next: string) => {
    const word = next.trim();
    const others = values.filter((value) => value !== typed);
    const added = word === "" || others.includes(word) ? null : word;
    setText(next);
    setTyped(added);
    if (added !== typed) onChange(added === null ? others : [...others, added]);
  };
  const add = () => {
    const word = text.trim();
    // The list may have been replaced while the word was typed.
    if (word && !values.includes(word)) onChange([...values, word]);
    setText("");
    setTyped(null);
  };
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      <div
        className="flex gap-2"
        // A word that was typed and left without a press on Add is meant to be in the list. Going
        // on to Add, or to another window with the word half typed, is not leaving it.
        onBlur={(event) => {
          if (event.currentTarget.contains(event.relatedTarget) || document.activeElement === event.target) return;
          add();
        }}
      >
        <input
          ref={box}
          id={id}
          value={text}
          placeholder={placeholder}
          onChange={(event) => type(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
          className="min-h-11 w-full rounded-lg border border-edge bg-canvas px-3 text-base text-ink sm:text-sm"
        />
        <Button
          disabled={!text.trim()}
          onClick={() => {
            add();
            // Add is off again now and cannot hold the keyboard: it is back for the next word.
            box.current?.focus();
          }}
        >
          {t("Add")}
        </Button>
      </div>
      {values.length > 0 ? (
        <ul className="flex flex-wrap gap-1.5" aria-label={label}>
          {values.map((value) => (
            <li key={value} className={cn("inline-flex items-center gap-1 rounded-full border border-line bg-surface-raised py-0.5 pe-1 ps-3 text-sm", value === typed && "invisible")}>
              <span className="wrap-anywhere">{value}</span>
              <IconButton icon="close" label={t("Remove {value}", { value })} className="min-h-8 min-w-8" onClick={() => onChange(values.filter((v) => v !== value))} />
            </li>
          ))}
        </ul>
      ) : null}
      {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
    </div>
  );
}

function LanguageSelect({ label, value, onChange, empty, help }: { label: string; value: string; onChange: (code: string) => void; empty?: string; help?: string }) {
  const languages = useQuery(subtitleLanguagesQuery());
  return (
    <SelectField label={label} help={help} value={value} onChange={(event) => onChange(event.target.value)}>
      {empty !== undefined ? <option value="">{empty}</option> : null}
      {(languages.data ?? []).map((l) => (
        <option key={l.code} value={l.code}>
          {l.name}
        </option>
      ))}
    </SelectField>
  );
}

function TestOutcome({ result }: { result: SubtitleTestResult | null }) {
  if (!result) return null;
  return (
    <Banner tone={result.ok ? "ok" : "danger"} title={result.ok ? t("It works") : t("It did not work")}>
      {result.message}
    </Banner>
  );
}

// ----- secrets -------------------------------------------------------------------------------

type SecretKey = Exclude<keyof SubtitleSecretsChange, "geminiKeys" | "deathByCaptchaUsername">;

function SecretField({ label, name, view, change, onChange }: { label: string; name: SecretKey; view: SubtitleSecretsView; change: SecretsDraft; onChange: (change: SecretsDraft) => void }) {
  const set = view[name];
  const value = change[name];
  const cleared = value === "";
  return (
    <div className="flex items-end gap-2">
      <div className="flex-1">
        <TextField
          label={label}
          type="password"
          autoComplete="new-password"
          placeholder={!set ? t("Not set") : cleared ? t("Removed when you save") : t("Saved; type to replace")}
          value={value ?? ""}
          // An emptied box is one nothing was typed into: what is saved stays, unless Clear says otherwise.
          onChange={(event) => onChange(event.target.value === "" ? without(change, name) : { ...change, [name]: event.target.value })}
        />
      </div>
      {set && !cleared ? (
        <Button variant="quiet" onClick={() => onChange({ ...change, [name]: "" })}>
          {t("Clear")}
        </Button>
      ) : null}
    </div>
  );
}

/** Keys and passwords typed in, less one. */
function without(change: SecretsDraft, name: keyof SecretsDraft): SecretsDraft {
  return Object.fromEntries(Object.entries(change).filter(([key]) => key !== name));
}

/** The keys and passwords, which are saved apart from the settings and never shown again. */
function useSecrets() {
  const secrets = useQuery(subtitleSecretsQuery());
  const [change, setChange] = useState<SecretsDraft>({});
  const save = useAction((value: SecretsDraft) => apiPut<SubtitleSecretsView>("/subtitle/secrets", value), {
    refresh: ["settings"],
    done: () => t("The keys were saved"),
    failed: t("The keys were not saved."),
    onDone: (_, sent) => setChange((now) => (now === sent ? {} : now)),
  });
  /** Whether one of these was typed in or is to be removed. */
  const typed = (...names: (keyof SecretsDraft)[]) => names.some((name) => change[name] !== undefined);
  return { secrets, change, setChange, save, typed };
}

type Keys = ReturnType<typeof useSecrets>;

// ----- general ---------------------------------------------------------------------------------

function General({ draft, edit, keys }: { draft: SubtitleSettings; edit: Edit; keys: Keys }) {
  const mods = useQuery(subtitleModsQuery());
  const { secrets, change, setChange, save, typed } = keys;
  const [webhookTest, setWebhookTest] = useState<SubtitleTestResult | null>(null);
  const testWebhook = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-webhook", { settings: draft }), {
    refresh: [],
    failed: t("The webhook was not called."),
    onDone: setWebhookTest,
  });
  return (
    <>
      <Group title={t("Subtitle files")}>
        <SelectField label={t("Where subtitles are written")} value={draft.folder} onChange={(event) => edit((d) => void (d.folder = event.target.value as SubtitleSettings["folder"]))}>
          <option value="current">{t("Beside the media file")}</option>
          <option value="relative">{t("In a folder below the media file's")}</option>
          <option value="absolute">{t("In one folder for every media file")}</option>
        </SelectField>
        {draft.folder !== "current" ? <TextField label={t("Folder")} value={draft.folderCustom} onChange={(event) => edit((d) => void (d.folderCustom = event.target.value))} /> : null}
        <Switch label={t("One language only")} help={t("Write Movie.srt instead of Movie.en.srt. Only one subtitle per media file can then be kept.")} checked={draft.singleLanguage} onChange={(v) => edit((d) => void (d.singleLanguage = v))} />
        <SelectField label={t("Mark of hearing-impaired subtitles")} value={draft.hiExtension} onChange={(event) => edit((d) => void (d.hiExtension = event.target.value as SubtitleSettings["hiExtension"]))}>
          <option value="hi">{t(".hi")}</option>
          <option value="cc">{t(".cc")}</option>
          <option value="sdh">{t(".sdh")}</option>
        </SelectField>
        <Switch label={t("UN M.49 codes for regional variants")} help={t("es-419 instead of es-MX.")} checked={draft.useM49LanguageTag} onChange={(v) => edit((d) => void (d.useM49LanguageTag = v))} />
        <Switch label={t("Encode as UTF-8")} help={t("Otherwise the encoding the subtitle came in is kept.")} checked={draft.utf8Encode} onChange={(v) => edit((d) => void (d.utf8Encode = v))} />
        <Switch label={t("Set file permissions")} checked={draft.chmodEnabled} onChange={(v) => edit((d) => void (d.chmodEnabled = v))} />
        {draft.chmodEnabled ? <TextField label={t("Permissions (octal)")} value={draft.chmod} onChange={(event) => edit((d) => void (d.chmod = event.target.value))} /> : null}
      </Group>
      <Group title={t("Searching")}>
        <Switch label={t("Use the release name")} help={t("Match subtitles against the name the file was downloaded as, not only its name now.")} checked={draft.useSceneName} onChange={(v) => edit((d) => void (d.useSceneName = v))} />
        <Switch label={t("Search on import")} help={t("Search for a media file's missing subtitles as soon as it is imported.")} checked={draft.searchOnImport} onChange={(v) => edit((d) => void (d.searchOnImport = v))} />
        <p className="text-sm text-ink-muted">
          {t("To search when playback starts in Plex, add this webhook under Plex › Settings › Webhooks, with an API key of yours:")}{" "}
          <code className="break-all">{`${window.location.origin}${urlBase()}/api/v1/subtitle/webhook/plex?apikey=…`}</code>
        </p>
        <PlexWebhook />
        <Switch label={t("Adaptive searching")} help={t("Media files not found for long are searched less often.")} checked={draft.adaptiveSearching} onChange={(v) => edit((d) => void (d.adaptiveSearching = v))} />
        {draft.adaptiveSearching ? (
          <div className="grid gap-3 sm:grid-cols-2">
            <TextField label={t("After")} help={t("3w, 10d, 12h")} value={draft.adaptiveSearchingDelay} onChange={(event) => edit((d) => void (d.adaptiveSearchingDelay = event.target.value))} />
            <TextField label={t("Search only every")} value={draft.adaptiveSearchingDelta} onChange={(event) => edit((d) => void (d.adaptiveSearchingDelta = event.target.value))} />
          </div>
        ) : null}
        <Switch label={t("Ask providers at the same time")} checked={draft.multithreading} onChange={(v) => edit((d) => void (d.multithreading = v))} />
        <NumberField label={t("Media files searched at once")} value={draft.concurrentJobs} onChange={(v) => edit((d) => void (d.concurrentJobs = v))} />
        <Switch label={t("Don't verify provider certificates")} help={t("For providers whose certificates are broken; the connection is still encrypted but its other end is not checked.")} checked={draft.disableSslVerify} onChange={(v) => edit((d) => void (d.disableSslVerify = v))} />
        <Switch label={t("Skip hashing")} help={t("Hashes make matches surer but read the file; skip them for files on slow storage.")} checked={draft.skipHashing} onChange={(v) => edit((d) => void (d.skipHashing = v))} />
        <Switch label={t("Upgrade subtitles")} help={t("Look for better subtitles than those downloaded lately.")} checked={draft.upgradeSubs} onChange={(v) => edit((d) => void (d.upgradeSubs = v))} />
        {draft.upgradeSubs ? (
          <>
            <NumberField label={t("Days after downloading")} value={draft.daysToUpgradeSubs} onChange={(v) => edit((d) => void (d.daysToUpgradeSubs = v))} />
            <Switch label={t("Upgrade those chosen by hand too")} checked={draft.upgradeManual} onChange={(v) => edit((d) => void (d.upgradeManual = v))} />
          </>
        ) : null}
      </Group>
      <Group title={t("Subtitles inside media files")}>
        <Switch label={t("Count embedded subtitles")} checked={draft.useEmbeddedSubs} onChange={(v) => edit((d) => void (d.useEmbeddedSubs = v))} />
        <Switch label={t("Ignore PGS")} checked={draft.ignorePgsSubs} onChange={(v) => edit((d) => void (d.ignorePgsSubs = v))} />
        <Switch label={t("Ignore VobSub")} checked={draft.ignoreVobsubSubs} onChange={(v) => edit((d) => void (d.ignoreVobsubSubs = v))} />
        <Switch label={t("Ignore ASS")} checked={draft.ignoreAssSubs} onChange={(v) => edit((d) => void (d.ignoreAssSubs = v))} />
        <Switch label={t("Show only embedded subtitles the profile wants")} checked={draft.embeddedSubsShowDesired} onChange={(v) => edit((d) => void (d.embeddedSubsShowDesired = v))} />
        <SelectField label={t("Reader")} value={draft.embeddedParser} onChange={(event) => edit((d) => void (d.embeddedParser = event.target.value as SubtitleSettings["embeddedParser"]))}>
          <option value="ffprobe">{t("ffprobe")}</option>
          <option value="mediainfo">{t("mediainfo")}</option>
        </SelectField>
        <LanguageSelect label={t("Language of untagged subtitle tracks")} empty={t("Leave them out")} value={draft.defaultUndEmbeddedSubtitlesLang} onChange={(v) => edit((d) => void (d.defaultUndEmbeddedSubtitlesLang = v))} />
        <LanguageSelect label={t("Language of untagged audio tracks")} empty={t("Unknown")} value={draft.defaultUndAudioLang} onChange={(v) => edit((d) => void (d.defaultUndAudioLang = v))} />
        <Switch label={t("Read the audio languages from the file")} checked={draft.parseEmbeddedAudioTrack} onChange={(v) => edit((d) => void (d.parseEmbeddedAudioTrack = v))} />
        <Switch label={t(".strm files")} checked={draft.enableStrmSupport} onChange={(v) => edit((d) => void (d.enableStrmSupport = v))} />
      </Group>
      <Group title={t("Programs")} help={t("Left empty, each is looked for on the PATH.")}>
        <TextField label="ffprobe" value={draft.tools.ffprobe} onChange={(event) => edit((d) => void (d.tools.ffprobe = event.target.value))} />
        <TextField label="ffmpeg" value={draft.tools.ffmpeg} onChange={(event) => edit((d) => void (d.tools.ffmpeg = event.target.value))} />
        <TextField label="mediainfo" value={draft.tools.mediainfo} onChange={(event) => edit((d) => void (d.tools.mediainfo = event.target.value))} />
      </Group>
      <Group title={t("Modifications of every downloaded subtitle")}>
        {(mods.data ?? []).map((mod) => {
          const on = draft.mods.some((m) => m === mod.id || m.startsWith(`${mod.id}(`));
          return (
            <Switch
              key={mod.id}
              label={mod.name}
              help={mod.description}
              checked={on}
              onChange={(v) => edit((d) => void (d.mods = v ? [...d.mods, mod.id] : d.mods.filter((m) => m !== mod.id && !m.startsWith(`${mod.id}(`))))}
            />
          );
        })}
        <Chips label={t("With settings")} help={t("color(name=yellow), change_FPS(from=25,to=23.976), shift_offset(s=2,ms=500)")} values={draft.mods} onChange={(v) => edit((d) => void (d.mods = v))} />
      </Group>
      <Group title={t("Telling others")}>
        <Switch label={t("Ask the media servers to look")} checked={draft.refreshMediaServers} onChange={(v) => edit((d) => void (d.refreshMediaServers = v))} />
        <Switch
          label={t("Films with a new subtitle count as just added on Plex")}
          help={t("So that they show among what was added recently.")}
          checked={draft.plexSetMovieAdded}
          onChange={(v) => edit((d) => void (d.plexSetMovieAdded = v))}
        />
        <Switch
          label={t("Episodes with a new subtitle count as just added on Plex")}
          help={t("So that they show among what was added recently.")}
          checked={draft.plexSetEpisodeAdded}
          onChange={(v) => edit((d) => void (d.plexSetEpisodeAdded = v))}
        />
        <Switch label={t("Do not notify about what is done by hand")} checked={draft.dontNotifyManualActions} onChange={(v) => edit((d) => void (d.dontNotifyManualActions = v))} />
        <Switch label={t("External webhook")} help={t("Calls a service such as autopulse with the subtitle's path.")} checked={draft.externalWebhook.enabled} onChange={(v) => edit((d) => void (d.externalWebhook.enabled = v))} />
        {draft.externalWebhook.enabled ? (
          <>
            <TextField label={t("Address")} value={draft.externalWebhook.url} onChange={(event) => edit((d) => void (d.externalWebhook.url = event.target.value))} />
            <TextField label={t("User name")} value={draft.externalWebhook.username} onChange={(event) => edit((d) => void (d.externalWebhook.username = event.target.value))} />
            {secrets.data ? <SecretField label={t("Password")} name="externalWebhookPassword" view={secrets.data} change={change} onChange={setChange} /> : null}
            <div className="flex gap-2">
              <Button busy={testWebhook.isPending} onClick={() => testWebhook.mutate(undefined)}>
                {t("Test")}
              </Button>
              {typed("externalWebhookPassword") ? (
                <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(change)}>
                  {t("Save the password")}
                </Button>
              ) : null}
            </div>
            <TestOutcome result={webhookTest} />
            <AutopulseConfigPanel />
          </>
        ) : null}
      </Group>
      <Group title={t("Captcha solving")} help={t("Some providers ask for a captcha; a solving service answers it.")}>
        <SelectField label={t("Service")} value={draft.captcha} onChange={(event) => edit((d) => void (d.captcha = event.target.value as SubtitleSettings["captcha"]))}>
          <option value="none">{t("None")}</option>
          <option value="antiCaptcha">{t("Anti-Captcha")}</option>
          <option value="deathByCaptcha">{t("DeathByCaptcha")}</option>
          <option value="captchaAi">{t("CaptchaAI")}</option>
        </SelectField>
        {secrets.data && draft.captcha === "antiCaptcha" ? <SecretField label={t("Anti-Captcha key")} name="antiCaptchaKey" view={secrets.data} change={change} onChange={setChange} /> : null}
        {secrets.data && draft.captcha === "captchaAi" ? <SecretField label={t("CaptchaAI key")} name="captchaaiKey" view={secrets.data} change={change} onChange={setChange} /> : null}
        {secrets.data && draft.captcha === "deathByCaptcha" ? (
          <>
            <TextField
              label={t("DeathByCaptcha user name")}
              placeholder={t("Not set")}
              value={change.deathByCaptchaUsername ?? secrets.data.deathByCaptchaUsername}
              onChange={(event) =>
                setChange(event.target.value === secrets.data?.deathByCaptchaUsername ? without(change, "deathByCaptchaUsername") : { ...change, deathByCaptchaUsername: event.target.value })
              }
            />
            <SecretField label={t("DeathByCaptcha password")} name="deathByCaptchaPassword" view={secrets.data} change={change} onChange={setChange} />
          </>
        ) : null}
        {typed("antiCaptchaKey", "captchaaiKey", "deathByCaptchaUsername", "deathByCaptchaPassword") ? (
          <div>
            <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(change)}>
              {t("Save the keys")}
            </Button>
          </div>
        ) : null}
      </Group>
      <Group title={t("AniDB")} help={t("Lets providers of anime subtitles find episodes by their AniDB numbers.")}>
        <Switch label={t("Use AniDB")} checked={draft.anidb.enabled} onChange={(v) => edit((d) => void (d.anidb.enabled = v))} />
        {draft.anidb.enabled ? (
          <>
            <TextField label={t("Client")} value={draft.anidb.client} onChange={(event) => edit((d) => void (d.anidb.client = event.target.value))} />
            <TextField label={t("Client version")} value={draft.anidb.clientVersion} onChange={(event) => edit((d) => void (d.anidb.clientVersion = event.target.value))} />
          </>
        ) : null}
      </Group>
      <Group title={t("Whisper fallback")} help={t("When no provider has a subtitle, have the Whisper provider make one from the audio.")}>
        <Switch label={t("For films")} checked={draft.whisperFallback.movies} onChange={(v) => edit((d) => void (d.whisperFallback.movies = v))} />
        <Switch label={t("For episodes")} checked={draft.whisperFallback.episodes} onChange={(v) => edit((d) => void (d.whisperFallback.episodes = v))} />
        <Switch label={t("Also right after import")} checked={draft.whisperFallback.onImport} onChange={(v) => edit((d) => void (d.whisperFallback.onImport = v))} />
      </Group>
    </>
  );
}

// ----- languages and profiles ----------------------------------------------------------------

/** The cutoff that any language (or group) of a profile meets. */
const ANY_CUTOFF = 65535;

const emptyProfile: ProfileDraft = {
  name: "",
  profileType: "basic",
  items: [],
  groups: [],
  cutoff: null,
  originalFormat: false,
  mustContain: [],
  mustNotContain: [],
  tag: null,
};

function nextId(items: { id: number }[]): number {
  return items.reduce((most, item) => Math.max(most, item.id), 0) + 1;
}

function ItemsEditor({ items, onChange, firstId }: { items: Item[]; onChange: (items: Item[]) => void; firstId: number }) {
  const languages = useQuery(subtitleLanguagesQuery());
  const names = new Map((languages.data ?? []).map((l) => [l.code, l.name]));
  const [code, setCode] = useState("");
  const update = (id: number, change: Partial<Item>) => onChange(items.map((item) => (item.id === id ? { ...item, ...change } : item)));
  return (
    <div className="flex flex-col gap-2">
      {items.map((item) => (
        <div key={item.id} className="flex flex-col gap-2 rounded-lg border border-line p-3">
          <div className="flex items-center justify-between gap-2">
            <span className="font-medium">{names.get(item.language) ?? item.language}</span>
            <IconButton icon="trash" label={t("Remove {value}", { value: names.get(item.language) ?? item.language })} onClick={() => onChange(items.filter((i) => i.id !== item.id))} />
          </div>
          <div className="grid gap-2 sm:grid-cols-2">
            <SelectField label={t("Hearing impaired")} value={item.hi} onChange={(event) => update(item.id, { hi: event.target.value as Item["hi"] })}>
              <option value="normal">{t("Either")}</option>
              <option value="required">{t("Only hearing impaired")}</option>
              <option value="excluded">{t("Never hearing impaired")}</option>
            </SelectField>
            <Switch label={t("Forced")} checked={item.forced} onChange={(v) => update(item.id, { forced: v })} />
            <Switch label={t("Not when the audio is in this language")} checked={item.audioExclude} onChange={(v) => update(item.id, { audioExclude: v, audioOnlyInclude: v ? false : item.audioOnlyInclude })} />
            <Switch label={t("Only when the audio is in this language")} checked={item.audioOnlyInclude} onChange={(v) => update(item.id, { audioOnlyInclude: v, audioExclude: v ? false : item.audioExclude })} />
          </div>
        </div>
      ))}
      <div className="flex items-end gap-2">
        <div className="flex-1">
          <LanguageSelect label={t("Add a language")} empty={t("Choose")} value={code} onChange={setCode} />
        </div>
        <Button
          disabled={!code}
          onClick={() => {
            onChange([...items, { id: Math.max(firstId, nextId(items)), language: code, forced: false, hi: "normal", audioExclude: false, audioOnlyInclude: false }]);
            setCode("");
          }}
        >
          {t("Add")}
        </Button>
      </div>
    </div>
  );
}

function ProfileEditor({ profile, onClose }: { profile: SubtitleProfile | null; onClose: () => void }) {
  const [draft, setDraft] = useState<ProfileDraft>(() =>
    profile
      ? {
          name: profile.name,
          profileType: profile.profileType,
          items: profile.items.map(fullItem),
          groups: profile.groups.map(fullGroup),
          cutoff: profile.cutoff,
          originalFormat: profile.originalFormat,
          mustContain: profile.mustContain,
          mustNotContain: profile.mustNotContain,
          tag: profile.tag,
        }
      : emptyProfile,
  );
  const languages = useQuery(subtitleLanguagesQuery());
  const names = new Map((languages.data ?? []).map((l) => [l.code, l.name]));
  const save = useAction(
    (input: ProfileDraft) => (profile ? apiPut<SubtitleProfile>(`/subtitle/profile/${profile.id}`, input) : apiPost<SubtitleProfile>("/subtitle/profile", input)),
    { refresh: ["subtitleProfile", "subtitle", "subtitleWanted"], done: (saved) => t("{name} was saved", { name: saved.name }), failed: t("The profile was not saved."), onDone: onClose },
  );
  const allItems = draft.profileType === "enhanced" ? draft.groups.flatMap((g) => g.items) : draft.items;
  const languageOf = (item: Item) => `${names.get(item.language) ?? item.language}${item.forced ? " " + t("(forced)") : item.hi === "required" ? " " + t("(HI)") : ""}`;
  const setGroup = (id: number, change: Partial<Group>) => setDraft((d) => ({ ...d, groups: d.groups.map((g) => (g.id === id ? { ...g, ...change } : g)) }));
  return (
    <Dialog
      open
      title={profile ? t("Edit {name}", { name: profile.name }) : t("New language profile")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} disabled={!draft.name.trim()} onClick={() => save.mutate(draft)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <TextField label={t("Name")} value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
        <SelectField
          label={t("Kind")}
          help={t("An enhanced profile groups languages; a group joined with OR is met by any one of its languages.")}
          value={draft.profileType}
          // A basic profile's cutoff is one of its languages and an enhanced one's is a group:
          // the number of one means nothing, or something else, in the other.
          onChange={(event) => setDraft({ ...draft, profileType: event.target.value as ProfileDraft["profileType"], cutoff: draft.cutoff === ANY_CUTOFF ? ANY_CUTOFF : null })}
        >
          <option value="basic">{t("Basic: a list of languages")}</option>
          <option value="enhanced">{t("Enhanced: groups of languages")}</option>
        </SelectField>
        {draft.profileType === "basic" ? (
          <ItemsEditor
            items={draft.items}
            // A cutoff goes with its language: the next one added may get the same number.
            onChange={(items) => setDraft({ ...draft, items, cutoff: draft.cutoff === ANY_CUTOFF || items.some((item) => item.id === draft.cutoff) ? draft.cutoff : null })}
            firstId={1}
          />
        ) : (
          <>
            {draft.groups.map((group) => (
              <div key={group.id} className="flex flex-col gap-2 rounded-lg border border-line p-3">
                <div className="flex items-end gap-2">
                  <div className="flex-1">
                    <TextField label={t("Group name")} value={group.name} onChange={(event) => setGroup(group.id, { name: event.target.value })} />
                  </div>
                  <div className="w-32">
                    <SelectField label={t("Joined with")} value={group.operator} onChange={(event) => setGroup(group.id, { operator: event.target.value as Group["operator"] })}>
                      <option value="and">{t("AND")}</option>
                      <option value="or">{t("OR")}</option>
                    </SelectField>
                  </div>
                  <IconButton icon="trash" label={t("Remove {name}", { name: group.name })} onClick={() => setDraft((d) => ({ ...d, groups: d.groups.filter((g) => g.id !== group.id), cutoff: d.cutoff === group.id ? null : d.cutoff }))} />
                </div>
                <ItemsEditor items={group.items} onChange={(items) => setGroup(group.id, { items })} firstId={nextId(allItems)} />
              </div>
            ))}
            <div>
              <Button icon="plus" onClick={() => setDraft((d) => ({ ...d, groups: [...d.groups, { id: nextId(d.groups), name: t("Group {number}", { number: d.groups.length + 1 }), operator: "and", items: [] }] }))}>
                {t("Add a group")}
              </Button>
            </div>
          </>
        )}
        <SelectField
          label={t("Cutoff")}
          help={t("Once a media file has this, no more of the profile's languages are searched for.")}
          value={draft.cutoff === null ? "" : String(draft.cutoff)}
          onChange={(event) => setDraft({ ...draft, cutoff: event.target.value === "" ? null : Number(event.target.value) })}
        >
          <option value="">{t("None")}</option>
          <option value={ANY_CUTOFF}>{t("Any language of the profile")}</option>
          {draft.profileType === "enhanced"
            ? draft.groups.map((group) => (
                <option key={group.id} value={group.id}>
                  {group.items.length === 0 ? group.name : `${group.name} (${group.items.map(languageOf).join(", ")})`}
                </option>
              ))
            : draft.items.map((item) => (
                <option key={item.id} value={item.id}>
                  {languageOf(item)}
                </option>
              ))}
        </SelectField>
        <Switch label={t("Keep the original format")} help={t("Otherwise every subtitle is turned into SubRip.")} checked={draft.originalFormat} onChange={(v) => setDraft({ ...draft, originalFormat: v })} />
        <Chips label={t("Release must contain")} values={draft.mustContain} onChange={(v) => setDraft({ ...draft, mustContain: v })} />
        <Chips label={t("Release must not contain")} values={draft.mustNotContain} onChange={(v) => setDraft({ ...draft, mustNotContain: v })} />
        <TextField label={t("Tag")} help={t("Titles with this tag get the profile when their media type's default goes by tags.")} value={draft.tag ?? ""} onChange={(event) => setDraft({ ...draft, tag: event.target.value || null })} />
      </div>
    </Dialog>
  );
}

function Languages({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const profiles = useQuery(subtitleProfilesQuery());
  const types = useQuery(releaseMediaTypesQuery());
  const languages = useQuery(subtitleLanguagesQuery());
  const names = useMemo(() => new Map((languages.data ?? []).map((l) => [l.code, l.name])), [languages.data]);
  const [editing, setEditing] = useState<SubtitleProfile | "new" | null>(null);
  const [removing, setRemoving] = useState<SubtitleProfile | null>(null);
  const remove = useAction((profile: SubtitleProfile) => apiDelete(`/subtitle/profile/${profile.id}`), {
    refresh: ["subtitleProfile", "subtitle", "subtitleWanted"],
    done: (_, profile) => t("{name} was removed", { name: profile.name }),
    failed: t("The profile was not removed."),
    onDone: () => setRemoving(null),
  });
  const subtitled = (types.data ?? []).filter((t) => t.kind === "movie" || t.kind === "episode");
  return (
    <>
      <Group title={t("Language profiles")}>
        <QueryView query={profiles} loading={t("Loading the profiles")} failure={t("The profiles could not be loaded.")} compact>
          {(list) =>
            list.length === 0 ? (
              <EmptyState icon="tasks" title={t("No language profile yet")}>
                {t("A profile says which subtitles a title wants.")}
              </EmptyState>
            ) : (
              <ul className="divide-y divide-line rounded-lg border border-line">
                {list.map((profile) => (
                  <li key={profile.id} className="flex flex-wrap items-center gap-2 px-3 py-2">
                    <span className="min-w-0 flex-1">
                      <span className="font-medium">{profile.name}</span>
                      <span className="ms-2 inline-flex flex-wrap gap-1">
                        {(profile.profileType === "enhanced" ? profile.groups.flatMap((g) => g.items) : profile.items).map((item) => (
                          <Badge key={item.id}>
                            {names.get(item.language) ?? item.language}
                            {item.forced ? " " + t("forced") : item.hi === "required" ? " " + t("HI") : ""}
                          </Badge>
                        ))}
                      </span>
                      <span className="block text-xs text-ink-muted">{t("{titles} title(s)", { titles: profile.titles })}</span>
                    </span>
                    <IconButton icon="edit" label={t("Edit {name}", { name: profile.name })} onClick={() => setEditing(profile)} />
                    <IconButton icon="trash" label={t("Remove {name}", { name: profile.name })} onClick={() => setRemoving(profile)} />
                  </li>
                ))}
              </ul>
            )
          }
        </QueryView>
        <div>
          <Button icon="plus" onClick={() => setEditing("new")}>
            {t("New profile")}
          </Button>
        </div>
      </Group>
      <Group title={t("Default profiles")} help={t("The profile a title gets unless one is chosen for it.")}>
        {subtitled.length === 0 ? <p className="text-sm text-ink-muted">{t("No media type has subtitles.")}</p> : null}
        {subtitled.map((type) => {
          const current = draft.defaultProfiles[type.mediaType] ?? { enabled: false, profileId: null, byTag: false };
          const setDefault = (change: Partial<typeof current>) => edit((d) => void (d.defaultProfiles[type.mediaType] = { ...current, ...change }));
          return (
            <div key={type.mediaType} className="flex flex-col gap-2 rounded-lg border border-line p-3">
              <Switch label={type.label} checked={current.enabled} onChange={(v) => setDefault({ enabled: v })} />
              {current.enabled ? (
                <>
                  <SelectField label={t("Profile")} value={current.profileId === null ? "" : String(current.profileId)} onChange={(event) => setDefault({ profileId: event.target.value ? Number(event.target.value) : null })}>
                    <option value="">{t("None")}</option>
                    {(profiles.data ?? []).map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </SelectField>
                  <Switch label={t("By tag first")} help={t("A title tagged with a profile's tag gets that profile.")} checked={current.byTag} onChange={(v) => setDefault({ byTag: v })} />
                </>
              ) : null}
            </div>
          );
        })}
        <Chips label={t("Tags removed once they set a profile")} values={draft.removeProfileTags} onChange={(v) => edit((d) => void (d.removeProfileTags = v))} />
        <Chips label={t("Titles with these tags get no automatic searches")} values={draft.excludedTags} onChange={(v) => edit((d) => void (d.excludedTags = v))} />
        <fieldset className="flex flex-col gap-2">
          <legend className="text-sm font-medium">{t("Series types that get no automatic searches")}</legend>
          {(
            [
              ["standard", t("Standard")],
              ["daily", t("Daily")],
              ["anime", t("Anime")],
            ] as const
          ).map(([type, name]) => (
            <Switch
              key={type}
              label={name}
              checked={draft.excludedSeriesTypes.includes(type)}
              onChange={(on) => edit((d) => void (d.excludedSeriesTypes = on ? [...d.excludedSeriesTypes.filter((x) => x !== type), type] : d.excludedSeriesTypes.filter((x) => x !== type)))}
            />
          ))}
        </fieldset>
        <Switch label={t("Only monitored titles")} help={t("Leave unmonitored titles and episodes out of the wanted searches.")} checked={draft.onlyMonitored} onChange={(v) => edit((d) => void (d.onlyMonitored = v))} />
        <Switch label={t("No automatic searches for specials")} help={t("Season 0 of a series is left out of the wanted list.")} checked={draft.excludeSpecials} onChange={(v) => edit((d) => void (d.excludeSpecials = v))} />
      </Group>
      <Group title={t("Equal languages")} help={t("Subtitles in the first language count as the second: pt:pb, en@hi:en, fr:fr@forced.")}>
        <Chips label={t("Pairs")} values={draft.languageEquals} placeholder="pt:pb" onChange={(v) => edit((d) => void (d.languageEquals = v))} />
      </Group>
      {editing ? <ProfileEditor profile={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog open={removing !== null} title={t("Remove this profile?")} confirmLabel={t("Remove")} destructive busy={remove.isPending} onConfirm={() => removing && remove.mutate(removing)} onClose={() => setRemoving(null)}>
        {(removing?.titles ?? 0) > 0
          ? tn(
              "{count} title uses this profile. It is left without one: no subtitles are wanted for it until you choose another profile.",
              "{count} titles use this profile. They are left without one: no subtitles are wanted for them until you choose another profile.",
              removing?.titles ?? 0,
            )
          : t("No title uses it.")}
      </ConfirmDialog>
    </>
  );
}

// ----- providers -----------------------------------------------------------------------------

function fieldValue(field: SubtitleProviderField, values: Record<string, unknown>): unknown {
  return values[field.key] ?? field.default;
}

function ProviderForm({ provider, onClose }: { provider: SubtitleProviderView; onClose: () => void }) {
  const toast = useToast();
  const [enabled, setEnabled] = useState(provider.enabled);
  const [priority, setPriority] = useState(provider.priority);
  const [values, setValues] = useState<Record<string, unknown>>(() => {
    const out: Record<string, unknown> = {};
    for (const field of provider.fields) out[field.key] = field.kind === "password" ? "" : fieldValue(field, provider.values as Record<string, unknown>);
    return out;
  });
  const [result, setResult] = useState<SubtitleTestResult | null>(null);
  const body = () => ({ enabled, priority, values });
  const save = useAction(() => apiPut<SubtitleProviderView>(`/subtitle/provider/${provider.key}`, body()), {
    refresh: ["subtitleProvider"],
    // A password set to null is one to remove; the answer says whether it is still saved.
    done: (saved) =>
      provider.fields.some((field) => field.kind === "password" && values[field.key] === null && (saved.values as Record<string, unknown>)[field.key] === true)
        ? t("{name} was saved, but the saved password could not be removed", { name: provider.name })
        : t("{name} was saved", { name: provider.name }),
    failed: t("The provider was not saved."),
    onDone: onClose,
  });
  const test = useAction(() => apiPost<SubtitleTestResult>(`/subtitle/provider/${provider.key}/test`, body()), {
    refresh: [],
    failed: t("The provider was not tried."),
    onDone: (outcome) => {
      setResult(outcome);
      if (!outcome.ok) toast.show("danger", outcome.message);
    },
  });
  const set = (key: string, value: unknown) => setValues((old) => ({ ...old, [key]: value }));
  return (
    <Dialog
      open
      title={provider.name}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
            {t("Test")}
          </Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm text-ink-muted">
          {provider.description}{" "}
          {provider.url ? (
            <a href={provider.url} target="_blank" rel="noreferrer noopener" className="text-accent underline-offset-4 hover:underline">
              {provider.url}
            </a>
          ) : null}
        </p>
        {provider.message ? <Banner tone="warn" title={t("Note")}>{provider.message}</Banner> : null}
        {provider.retired ? <Banner tone="danger" title={t("Retired")}>{t("The site is gone; the provider is never asked.")}</Banner> : null}
        <Switch label={t("On")} checked={enabled} onChange={setEnabled} />
        <NumberField label={t("Priority")} help={t("When two subtitles score the same, the provider with the lower number wins.")} value={priority} onChange={setPriority} />
        {provider.fields.map((field) => {
          const value = values[field.key];
          const savedSecret = field.kind === "password" && (provider.values as Record<string, unknown>)[field.key] === true;
          switch (field.kind) {
            case "switch":
              return <Switch key={field.key} label={field.label} help={field.help || undefined} checked={value === true} onChange={(v) => set(field.key, v)} />;
            case "number":
              return <NumberField key={field.key} label={field.label} help={field.help || undefined} value={Number(value ?? 0)} onChange={(v) => set(field.key, v)} />;
            case "select":
              return (
                <SelectField key={field.key} label={field.label} help={field.help || undefined} value={String(value ?? "")} onChange={(event) => set(field.key, event.target.value)}>
                  {field.options.map(([option, label]) => (
                    <option key={option} value={option}>
                      {label}
                    </option>
                  ))}
                </SelectField>
              );
            case "chips":
              return <Chips key={field.key} label={field.label} help={field.help || undefined} values={Array.isArray(value) ? (value as string[]) : []} onChange={(v) => set(field.key, v)} />;
            case "password":
              return (
                <div key={field.key} className="flex items-end gap-2">
                  <div className="flex-1">
                    <TextField
                      label={field.label}
                      help={field.help || undefined}
                      type="password"
                      autoComplete="new-password"
                      placeholder={savedSecret ? (value === null ? t("Removed when you save") : t("Saved; type to replace")) : ""}
                      value={String(value ?? "")}
                      onChange={(event) => set(field.key, event.target.value)}
                    />
                  </div>
                  {savedSecret && value !== null ? (
                    <Button variant="quiet" onClick={() => set(field.key, null)}>
                      {t("Clear")}
                    </Button>
                  ) : null}
                </div>
              );
            default:
              return <TextField key={field.key} label={field.label} help={field.help || undefined} value={String(value ?? "")} onChange={(event) => set(field.key, event.target.value)} />;
          }
        })}
        <TestOutcome result={result} />
      </div>
    </Dialog>
  );
}

function Providers() {
  const providers = useQuery(subtitleProvidersQuery());
  const [editing, setEditing] = useState<SubtitleProviderView | null>(null);
  const [filter, setFilter] = useState("");
  const toggle = useAction(
    (provider: SubtitleProviderView) => apiPut<SubtitleProviderView>(`/subtitle/provider/${provider.key}`, { enabled: !provider.enabled, priority: provider.priority, values: {} }),
    { refresh: ["subtitleProvider"], done: (saved) => t("{name} is {value}", { name: saved.name, value: saved.enabled ? t("on") : t("off") }), failed: t("The provider was not changed.") },
  );
  return (
    <>
      <div className="mb-3 max-w-sm">
        <TextField label={t("Find a provider")} value={filter} onChange={(event) => setFilter(event.target.value)} />
      </div>
      <QueryView query={providers} loading={t("Loading the providers")} failure={t("The providers could not be loaded.")}>
        {(list) => (
          <ul className="grid gap-2 md:grid-cols-2">
            {list
              .filter((p) => !filter.trim() || p.name.toLowerCase().includes(filter.trim().toLowerCase()))
              .map((provider) => (
                <li key={provider.key} className={cn(card, "flex flex-col gap-2")}>
                  <div className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 font-medium">{provider.name}</span>
                    {provider.retired ? <Badge tone="danger">{t("Retired")}</Badge> : null}
                    {provider.enabled ? <Badge tone="ok">{t("On")}</Badge> : null}
                  </div>
                  <p className="text-sm text-ink-muted">{provider.description}</p>
                  <p className="text-xs text-ink-muted">
                    {provider.movies && provider.episodes ? t("Films and episodes") : provider.movies ? t("Films") : provider.episodes ? t("Episodes") : ""}
                    {provider.languages.length > 0 ? " " + t("· {length} language(s)", { length: provider.languages.length }) : ""}
                    {provider.hashes.length > 0 ? " " + t("· hashes: {hashes}", { hashes: provider.hashes.join(", ") }) : ""}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    <Button busy={toggle.isPending && toggle.variables?.key === provider.key} disabled={provider.retired} onClick={() => toggle.mutate(provider)}>
                      {provider.enabled ? t("Turn off") : t("Turn on")}
                    </Button>
                    <Button icon="edit" onClick={() => setEditing(provider)}>
                      {t("Settings")}
                    </Button>
                  </div>
                </li>
              ))}
          </ul>
        )}
      </QueryView>
      {editing ? <ProviderForm provider={editing} onClose={() => setEditing(null)} /> : null}
    </>
  );
}

// ----- scoring -------------------------------------------------------------------------------

function ScoreTable({ title, table, onChange }: { title: string; table: Record<string, number>; onChange: (key: string, value: number) => void }) {
  const total = Object.entries(table)
    .filter(([key]) => key !== "hash")
    .reduce((sum, [, value]) => sum + value, 0);
  return (
    <Group title={title} help={t("Without the hash a subtitle can score {total} points.", { total })}>
      <div className="grid gap-3 sm:grid-cols-3">
        {Object.entries(table).map(([key, value]) => (
          <NumberField key={key} label={key.replace(/_/g, " ")} value={value} onChange={(v) => onChange(key, v)} />
        ))}
      </div>
    </Group>
  );
}

function Scoring({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  return (
    <>
      <Group title={t("Minimum scores")} help={t("The lowest score, in percent, a subtitle needs to be downloaded without being chosen by hand.")}>
        <NumberField label={t("Episodes")} value={draft.minimumScoreEpisode} onChange={(v) => edit((d) => void (d.minimumScoreEpisode = v))} />
        <NumberField label={t("Films")} value={draft.minimumScoreMovie} onChange={(v) => edit((d) => void (d.minimumScoreMovie = v))} />
      </Group>
      <ScoreTable title={t("Points for episodes")} table={draft.scores.episode} onChange={(key, v) => edit((d) => void (d.scores.episode[key] = v))} />
      <ScoreTable title={t("Points for films")} table={draft.scores.movie} onChange={(key, v) => edit((d) => void (d.scores.movie[key] = v))} />
    </>
  );
}

// ----- sync ----------------------------------------------------------------------------------

function Sync({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const providers = useQuery(subtitleProvidersQuery());
  const [result, setResult] = useState<SubtitleTestResult | null>(null);
  const test = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-lapse", { settings: draft }), {
    refresh: [],
    failed: t("lapse was not asked."),
    onDone: setResult,
  });
  const sync = draft.sync;
  return (
    <>
      <Group title={t("Syncing downloaded subtitles to the audio")}>
        <Switch label={t("Sync automatically")} checked={sync.enabled} onChange={(v) => edit((d) => void (d.sync.enabled = v))} />
        <SelectField label={t("Aligner")} value={sync.engine} onChange={(event) => edit((d) => void (d.sync.engine = event.target.value as SubtitleSettings["sync"]["engine"]))}>
          <option value="builtin">{t("Built in")}</option>
          <option value="ffsubsync">{t("ffsubsync")}</option>
          <option value="alass">{t("alass")}</option>
          <option value="lapse">{t("lapse")}</option>
        </SelectField>
        {sync.engine === "ffsubsync" ? <TextField label={t("ffsubsync program")} value={sync.ffsubsyncPath} onChange={(event) => edit((d) => void (d.sync.ffsubsyncPath = event.target.value))} /> : null}
        {sync.engine === "alass" ? <TextField label={t("alass program")} value={sync.alassPath} onChange={(event) => edit((d) => void (d.sync.alassPath = event.target.value))} /> : null}
        {sync.engine === "lapse" ? (
          <>
            <TextField label={t("lapse program")} value={sync.lapsePath} onChange={(event) => edit((d) => void (d.sync.lapsePath = event.target.value))} />
            <TextField label={t("or lapse service address")} value={sync.lapseUrl} onChange={(event) => edit((d) => void (d.sync.lapseUrl = event.target.value))} />
            <div>
              <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
                {t("Check lapse")}
              </Button>
            </div>
            <TestOutcome result={result} />
          </>
        ) : null}
        <Switch label={t("Only episodes scoring below")} checked={sync.useThresholdEpisode} onChange={(v) => edit((d) => void (d.sync.useThresholdEpisode = v))} />
        {sync.useThresholdEpisode ? <NumberField label={t("Episode threshold (%)")} value={sync.thresholdEpisode} onChange={(v) => edit((d) => void (d.sync.thresholdEpisode = v))} /> : null}
        <Switch label={t("Only films scoring below")} checked={sync.useThresholdMovie} onChange={(v) => edit((d) => void (d.sync.useThresholdMovie = v))} />
        {sync.useThresholdMovie ? <NumberField label={t("Film threshold (%)")} value={sync.thresholdMovie} onChange={(v) => edit((d) => void (d.sync.thresholdMovie = v))} /> : null}
      </Group>
      <Group title={t("How")}>
        <Switch label={t("Align to the audio, never to an embedded subtitle")} checked={sync.forceAudio} onChange={(v) => edit((d) => void (d.sync.forceAudio = v))} />
        <Switch label={t("Use the audio track in the original language")} checked={sync.useOriginalLanguage} onChange={(v) => edit((d) => void (d.sync.useOriginalLanguage = v))} />
        <Switch label={t("Pick that track by itself")} checked={sync.autoUseOriginalLanguage} onChange={(v) => edit((d) => void (d.sync.autoUseOriginalLanguage = v))} />
        <Switch label={t("Do not fix the frame rate")} checked={sync.noFixFramerate} onChange={(v) => edit((d) => void (d.sync.noFixFramerate = v))} />
        <Switch label={t("Golden-section search")} checked={sync.gss} onChange={(v) => edit((d) => void (d.sync.gss = v))} />
        <NumberField label={t("Largest offset (seconds)")} value={sync.maxOffsetSeconds} onChange={(v) => edit((d) => void (d.sync.maxOffsetSeconds = v))} />
        <NumberField label={t("Syncs at once")} value={sync.concurrentSyncs} onChange={(v) => edit((d) => void (d.sync.concurrentSyncs = v))} />
        {/* Only ffsubsync has working files to keep; of the other programs the setting logs what
            they print, and the built-in aligner has nothing to do with it. */}
        {sync.engine === "builtin" ? null : (
          <Switch label={sync.engine === "ffsubsync" ? t("Keep the aligner's working files") : t("Log what the aligner prints")} checked={sync.debug} onChange={(v) => edit((d) => void (d.sync.debug = v))} />
        )}
      </Group>
      <Group title={t("Quality checks")} help={t("A sync that does not pass these is not kept.")}>
        {/* alass and lapse tell no score. */}
        {sync.engine === "builtin" ? <NumberField label={t("Lowest score")} help={t("From -1 to 1: how well the lines lie over the speech. 0 keeps every clear match.")} step={0.01} value={sync.qualityMinScore} onChange={(v) => edit((d) => void (d.sync.qualityMinScore = v))} /> : null}
        {sync.engine === "ffsubsync" ? <NumberField label={t("Lowest score")} help={t("In ffsubsync's own scale, which has no upper end. Below 0, more of the subtitle is out of time than in time.")} value={sync.qualityMinScore} onChange={(v) => edit((d) => void (d.sync.qualityMinScore = v))} /> : null}
        <NumberField label={t("Largest offset kept (seconds)")} value={sync.qualityMaxOffsetSeconds} onChange={(v) => edit((d) => void (d.sync.qualityMaxOffsetSeconds = v))} />
        <NumberField label={t("Largest frame-rate change")} step={0.001} value={sync.qualityMaxFramerateDeviation} onChange={(v) => edit((d) => void (d.sync.qualityMaxFramerateDeviation = v))} />
      </Group>
      <Group title={t("Never synced")}>
        <SelectField label={t("Add a provider")} value="" onChange={(event) => event.target.value && edit((d) => void (d.sync.blacklistedProviders = [...new Set([...d.sync.blacklistedProviders, event.target.value])]))}>
          <option value="">{t("Choose")}</option>
          {(providers.data ?? []).map((p) => (
            <option key={p.key} value={p.key}>
              {p.name}
            </option>
          ))}
        </SelectField>
        <Chips label={t("Providers")} values={sync.blacklistedProviders} onChange={(v) => edit((d) => void (d.sync.blacklistedProviders = v))} />
        <Chips label={t("Languages (two-letter codes)")} values={sync.blacklistedLanguages} onChange={(v) => edit((d) => void (d.sync.blacklistedLanguages = v))} />
      </Group>
    </>
  );
}

// ----- translation ---------------------------------------------------------------------------

function Translation({ draft, edit, keys }: { draft: SubtitleSettings; edit: Edit; keys: Keys }) {
  const { secrets, change, setChange, save, typed } = keys;
  const [result, setResult] = useState<SubtitleTestResult | null>(null);
  const test = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-translation", { settings: draft }), {
    refresh: [],
    failed: t("The translator was not tried."),
    onDone: setResult,
  });
  const translation = draft.translation;
  const removingKeys = change.geminiKeys?.length === 0;
  return (
    <>
      <Group title={t("Translator")}>
        <SelectField label={t("Service")} value={translation.translator} onChange={(event) => edit((d) => void (d.translation.translator = event.target.value as SubtitleSettings["translation"]["translator"]))}>
          <option value="googleTranslate">{t("Google Translate")}</option>
          <option value="gemini">{t("Gemini")}</option>
          <option value="openaiCompatible">{t("OpenAI-compatible")}</option>
          <option value="lingarr">{t("Lingarr")}</option>
        </SelectField>
        {translation.translator === "gemini" ? (
          <>
            <TextField label={t("Model")} value={translation.geminiModel} onChange={(event) => edit((d) => void (d.translation.geminiModel = event.target.value))} />
            <NumberField label={t("Lines per request")} value={translation.geminiBatchSize} onChange={(v) => edit((d) => void (d.translation.geminiBatchSize = v))} />
            <Chips
              label={removingKeys ? t("API keys (the saved ones are removed when you save)") : t("API keys ({value} saved; the list given replaces them)", { value: secrets.data?.geminiKeys ?? 0 })}
              values={change.geminiKeys ?? []}
              onChange={(values) => setChange(values.length > 0 ? { ...change, geminiKeys: values } : without(change, "geminiKeys"))}
            />
            {secrets.data && secrets.data.geminiKeys > 0 && !removingKeys ? (
              <div>
                <Button variant="quiet" onClick={() => setChange({ ...change, geminiKeys: [] })}>
                  {t("Remove the saved keys")}
                </Button>
              </div>
            ) : null}
          </>
        ) : null}
        {translation.translator === "openaiCompatible" ? (
          <>
            <TextField label={t("Address")} value={translation.openaiBaseUrl} onChange={(event) => edit((d) => void (d.translation.openaiBaseUrl = event.target.value))} />
            <TextField label={t("Model")} value={translation.openaiModel} onChange={(event) => edit((d) => void (d.translation.openaiModel = event.target.value))} />
            <NumberField label={t("Lines per request")} value={translation.openaiBatchSize} onChange={(v) => edit((d) => void (d.translation.openaiBatchSize = v))} />
            <NumberField label={t("Time limit (seconds)")} value={translation.openaiTimeout} onChange={(v) => edit((d) => void (d.translation.openaiTimeout = v))} />
            {secrets.data ? <SecretField label={t("API key")} name="openaiApiKey" view={secrets.data} change={change} onChange={setChange} /> : null}
          </>
        ) : null}
        {translation.translator === "lingarr" ? (
          <>
            <TextField label={t("Address")} value={translation.lingarrUrl} onChange={(event) => edit((d) => void (d.translation.lingarrUrl = event.target.value))} />
            <NumberField label={t("Time limit (seconds)")} value={translation.lingarrTimeout} onChange={(v) => edit((d) => void (d.translation.lingarrTimeout = v))} />
            {secrets.data ? <SecretField label={t("Token")} name="lingarrToken" view={secrets.data} change={change} onChange={setChange} /> : null}
          </>
        ) : null}
        {typed("geminiKeys", "openaiApiKey", "lingarrToken") ? (
          <div>
            <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(change)}>
              {t("Save the keys")}
            </Button>
          </div>
        ) : null}
        <NumberField label={t("Score of a translated subtitle (%)")} value={translation.defaultScore} onChange={(v) => edit((d) => void (d.translation.defaultScore = v))} />
        <Switch label={t("Say in the subtitle that it was translated")} checked={translation.translatorInfo} onChange={(v) => edit((d) => void (d.translation.translatorInfo = v))} />
        <div>
          <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
            {t("Test")}
          </Button>
        </div>
        <TestOutcome result={result} />
      </Group>
      <Group title={t("Translating when nothing is found")} help={t("When no provider has a language, translate a subtitle the media file has.")}>
        <Switch label={t("Translate as a last resort")} checked={translation.fallbackEnabled} onChange={(v) => edit((d) => void (d.translation.fallbackEnabled = v))} />
        {translation.fallbackEnabled ? <LanguageSelect label={t("From")} empty={t("Choose")} value={translation.fallbackSourceLanguage} onChange={(v) => edit((d) => void (d.translation.fallbackSourceLanguage = v))} /> : null}
      </Group>
    </>
  );
}

// ----- post-processing -----------------------------------------------------------------------

const VARIABLES: [string, string][] = [
  ["{{directory}}", t("The media file's folder")],
  ["{{episode}}", t("The media file's path")],
  ["{{episode_name}}", t("The media file's name without extension")],
  ["{{subtitles}}", t("The subtitle's path")],
  ["{{subtitles_language}}", t("The subtitle's language")],
  ["{{subtitles_language_code2}}", t("Its two-letter code")],
  ["{{subtitles_language_code3}}", t("Its three-letter code")],
  ["{{subtitles_language_code2_dot}}", t("Its two-letter code with a dot: en.forced")],
  ["{{subtitles_language_code3_dot}}", t("Its three-letter code with a dot")],
  ["{{episode_language}}", t("The audio language")],
  ["{{episode_language_code2}}", t("Its two-letter code")],
  ["{{episode_language_code3}}", t("Its three-letter code")],
  ["{{score}}", t("The score in percent")],
  ["{{subtitle_id}}", t("The subtitle's id at its provider")],
  ["{{provider}}", t("The provider")],
  ["{{uploader}}", t("Who uploaded it")],
  ["{{release_info}}", t("The releases it is for")],
  ["{{series_id}}", t("The title's id")],
  ["{{episode_id}}", t("The media file's id")],
];

function PostProcessing({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const pp = draft.postProcessing;
  return (
    <Group title={t("A command run after each subtitle is written")}>
      <Switch label={t("Run a command")} checked={pp.enabled} onChange={(v) => edit((d) => void (d.postProcessing.enabled = v))} />
      <TextField label={t("Command")} value={pp.command} onChange={(event) => edit((d) => void (d.postProcessing.command = event.target.value))} />
      <NumberField label={t("Time limit (seconds)")} value={pp.timeout} onChange={(v) => edit((d) => void (d.postProcessing.timeout = v))} />
      <Switch label={t("Only episodes scoring below")} checked={pp.useThresholdEpisode} onChange={(v) => edit((d) => void (d.postProcessing.useThresholdEpisode = v))} />
      {pp.useThresholdEpisode ? <NumberField label={t("Episode threshold (%)")} value={pp.thresholdEpisode} onChange={(v) => edit((d) => void (d.postProcessing.thresholdEpisode = v))} /> : null}
      <Switch label={t("Only films scoring below")} checked={pp.useThresholdMovie} onChange={(v) => edit((d) => void (d.postProcessing.useThresholdMovie = v))} />
      {pp.useThresholdMovie ? <NumberField label={t("Film threshold (%)")} value={pp.thresholdMovie} onChange={(v) => edit((d) => void (d.postProcessing.thresholdMovie = v))} /> : null}
      <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1 text-sm">
        {VARIABLES.map(([name, meaning]) => (
          <div key={name} className="contents">
            <dt className="font-mono">{name}</dt>
            <dd className="text-ink-muted">{meaning}</dd>
          </div>
        ))}
      </dl>
    </Group>
  );
}

// ----- the page ------------------------------------------------------------------------------

function SettingsForm({ saved, tab }: { saved: SubtitleSettings; tab: SubtitleTab }) {
  const [draft, setDraft] = useState(saved);
  // Settings read again (saved here or elsewhere) replace the draft.
  const [base, setBase] = useState(saved);
  if (base !== saved) {
    setBase(saved);
    setDraft(saved);
  }
  const edit: Edit = (change) =>
    setDraft((old) => {
      const next = structuredClone(old);
      change(next);
      return next;
    });
  const changed = JSON.stringify(draft) !== JSON.stringify(saved);
  const save = useAction((value: SubtitleSettings) => apiPut<SubtitleSettings>("/subtitle/settings", value), {
    refresh: ["settings", "subtitle", "subtitleWanted", "health"],
    done: () => t("The subtitle settings were saved"),
    failed: t("The settings were not saved."),
  });
  // Kept here, so that what was typed is still there after a look at another tab.
  const keys = useSecrets();
  const keysTyped = Object.keys(keys.change).length > 0;
  const unsaved = useUnsaved(changed || keysTyped);
  return (
    <>
      {unsaved}
      {tab === "general" ? <General draft={draft} edit={edit} keys={keys} /> : null}
      {tab === "languages" ? <Languages draft={draft} edit={edit} /> : null}
      {tab === "providers" ? <Providers /> : null}
      {tab === "scoring" ? <Scoring draft={draft} edit={edit} /> : null}
      {tab === "sync" ? <Sync draft={draft} edit={edit} /> : null}
      {tab === "translation" ? <Translation draft={draft} edit={edit} keys={keys} /> : null}
      {tab === "postprocessing" ? <PostProcessing draft={draft} edit={edit} /> : null}
      {tab !== "providers" ? (
        <div
          data-save-bar=""
          className="sticky bottom-[calc(3.5rem+env(safe-area-inset-bottom))] z-10 flex flex-wrap justify-end gap-2 border-t border-line bg-canvas py-3 md:bottom-0"
        >
          <Button
            disabled={!changed && !keysTyped}
            onClick={() => {
              setDraft(saved);
              keys.setChange({});
            }}
          >
            {t("Undo changes")}
          </Button>
          <Button
            variant="primary"
            disabled={!changed && !keysTyped}
            busy={save.isPending || keys.save.isPending}
            onClick={() => {
              if (changed) save.mutate(draft);
              if (keysTyped) keys.save.mutate(keys.change);
            }}
          >
            {t("Save")}
          </Button>
        </div>
      ) : null}
    </>
  );
}

/** Settings › Subtitles. */
export function SubtitleSettingsPage() {
  const { tab } = useSearch({ from: "/settings/subtitles" });
  const navigate = useNavigate({ from: "/settings/subtitles" });
  const settings = useQuery(subtitleSettingsQuery());
  return (
    <>
      <nav aria-label={t("Subtitle settings")} className="mb-4 flex flex-wrap gap-1">
        {SUBTITLE_TABS.map((t) => (
          <button
            key={t.id}
            type="button"
            aria-current={t.id === tab ? "page" : undefined}
            onClick={() => void navigate({ search: { tab: t.id } })}
            className={cn("min-h-11 rounded-lg px-3 text-sm", t.id === tab ? "bg-accent text-on-accent" : "border border-line bg-surface hover:bg-surface-raised")}
          >
            {t.label}
          </button>
        ))}
      </nav>
      <QueryView query={settings} loading={t("Loading the subtitle settings")} failure={t("The subtitle settings could not be loaded.")}>
        {(saved) => <SettingsForm saved={saved} tab={tab} />}
      </QueryView>
    </>
  );
}

/** The Plex webhook, added to or removed from the Plex account of the first Plex server. */
function PlexWebhook() {
  const [asked, setAsked] = useState(false);
  const state = useQuery({
    queryKey: ["subtitlePlexWebhook"],
    queryFn: ({ signal }) => apiGet<PlexWebhookState>("/subtitle/plex/webhook", signal),
    enabled: asked,
    retry: false,
  });
  const create = useAction(() => apiPost<PlexWebhookState>("/subtitle/plex/webhook"), {
    refresh: ["subtitlePlexWebhook"],
    done: () => t("The webhook was added to the Plex account."),
    failed: t("The webhook could not be added:"),
  });
  const remove = useAction(() => apiDelete<PlexWebhookState>("/subtitle/plex/webhook"), {
    refresh: ["subtitlePlexWebhook"],
    done: () => t("The webhook was removed from the Plex account."),
    failed: t("The webhook could not be removed:"),
  });
  if (!asked) {
    return (
      <div>
        <Button variant="secondary" onClick={() => setAsked(true)}>
          {t("Look at the Plex account's webhooks")}
        </Button>
      </div>
    );
  }
  if (state.isPending) return <p className="text-sm text-ink-muted">{t("Asking plex.tv…")}</p>;
  if (state.isError) return <Banner tone="danger" title={t("plex.tv could not be asked")}>{state.error.message}</Banner>;
  const hook = state.data;
  return (
    <div className="grid gap-2 text-sm">
      <p>
        {hook.registered ? t("The Plex account of {server} has the webhook.", { server: hook.server }) : t("The Plex account of {server} does not have the webhook.", { server: hook.server })}
        {hook.others.length > 0 ? ` ${tn("It has {count} other webhook.", "It has {count} other webhooks.", hook.others.length)}` : ""}
      </p>
      {hook.address ? null : <p className="text-ink-muted">{t("Set the application URL under Settings › General first: Plex calls Mediarr at that address.")}</p>}
      <div className="flex gap-2">
        {hook.registered ? (
          <Button variant="secondary" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            {t("Remove the webhook")}
          </Button>
        ) : (
          <Button variant="secondary" busy={create.isPending} disabled={!hook.address} onClick={() => create.mutate(undefined)}>
            {t("Add the webhook")}
          </Button>
        )}
      </div>
    </div>
  );
}

/** The autopulse configuration for the first Plex server, written from autopulse's template. */
function AutopulseConfigPanel() {
  const toast = useToast();
  const [config, setConfig] = useState<AutopulseConfig | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const copy = async (text: string) => {
    if (await copyText(text)) toast.show("ok", t("The configuration was copied"));
    else {
      field.current?.select();
      toast.show("info", t("The browser did not let the configuration be copied. It is selected: copy it by hand."));
    }
  };
  const make = useAction(() => apiGet<AutopulseConfig>("/subtitle/plex/autopulse"), {
    refresh: [],
    failed: t("The autopulse configuration could not be written:"),
    onDone: (result) => setConfig(result),
  });
  return (
    <div className="grid gap-2 text-sm">
      <div>
        <Button busy={make.isPending} onClick={() => make.mutate(undefined)}>
          {t("Write an autopulse configuration for Plex")}
        </Button>
      </div>
      {config ? (
        <>
          <p className="text-ink-muted">
            {t("{info}, for {server}. Saved settings are used.", { info: config.templateInfo, server: config.serverName })}
          </p>
          {config.rewriteSuggestion ? <Banner tone="warn" title={t("Folders are rewritten")}>{config.rewriteSuggestion}</Banner> : null}
          <textarea ref={field} readOnly aria-label={t("Autopulse configuration")} className="h-64 w-full rounded-lg border border-line bg-canvas px-3 py-2 font-mono text-xs text-ink" value={config.config} />
          <div>
            <Button onClick={() => void copy(config.config)}>{t("Copy")}</Button>
          </div>
        </>
      ) : null}
    </div>
  );
}
