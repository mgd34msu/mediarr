import { useQuery } from "@tanstack/react-query";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { type ReactNode, useId, useMemo, useState } from "react";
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

const card = "rounded-xl border border-line bg-surface p-4";

const TABS = [
  { id: "general", label: "General" },
  { id: "languages", label: "Languages & profiles" },
  { id: "providers", label: "Providers" },
  { id: "scoring", label: "Scoring" },
  { id: "sync", label: "Sync" },
  { id: "translation", label: "Translation" },
  { id: "postprocessing", label: "Post-processing" },
] as const;

type TabId = (typeof TABS)[number]["id"];

export function subtitleTabFrom(value: unknown): TabId {
  return TABS.some((tab) => tab.id === value) ? (value as TabId) : "general";
}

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
    />
  );
}

/** A list of words, added one at a time. */
function Chips({ label, help, values, onChange, placeholder }: { label: string; help?: string | undefined; values: string[]; onChange: (values: string[]) => void; placeholder?: string }) {
  const [text, setText] = useState("");
  const id = useId();
  const add = () => {
    const value = text.trim();
    if (value && !values.includes(value)) onChange([...values, value]);
    setText("");
  };
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={id} className="text-sm font-medium">
        {label}
      </label>
      <div className="flex gap-2">
        <input
          id={id}
          value={text}
          placeholder={placeholder}
          onChange={(event) => setText(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              event.preventDefault();
              add();
            }
          }}
          className="min-h-11 w-full rounded-lg border border-line bg-canvas px-3 text-base text-ink sm:text-sm"
        />
        <Button onClick={add} disabled={!text.trim()}>
          Add
        </Button>
      </div>
      {values.length > 0 ? (
        <ul className="flex flex-wrap gap-1.5" aria-label={label}>
          {values.map((value) => (
            <li key={value} className="inline-flex items-center gap-1 rounded-full border border-line bg-surface-raised py-0.5 pr-1 pl-3 text-sm">
              <span className="wrap-anywhere">{value}</span>
              <IconButton icon="close" label={`Remove ${value}`} className="min-h-8 min-w-8" onClick={() => onChange(values.filter((v) => v !== value))} />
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
    <Banner tone={result.ok ? "ok" : "danger"} title={result.ok ? "It works" : "It did not work"}>
      {result.message}
    </Banner>
  );
}

// ----- secrets -------------------------------------------------------------------------------

type SecretKey = Exclude<keyof SubtitleSecretsChange, "geminiKeys" | "deathByCaptchaUsername">;

function SecretField({ label, name, view, change, onChange }: { label: string; name: SecretKey; view: SubtitleSecretsView; change: SecretsDraft; onChange: (change: SecretsDraft) => void }) {
  const set = view[name] as boolean;
  const value = change[name];
  return (
    <div className="flex items-end gap-2">
      <div className="flex-1">
        <TextField
          label={label}
          type="password"
          autoComplete="new-password"
          placeholder={set ? "Saved; type to replace" : "Not set"}
          value={value ?? ""}
          onChange={(event) => onChange({ ...change, [name]: event.target.value })}
        />
      </div>
      {set ? (
        <Button variant="quiet" onClick={() => onChange({ ...change, [name]: "" })}>
          Clear
        </Button>
      ) : null}
    </div>
  );
}

function useSecrets() {
  const secrets = useQuery(subtitleSecretsQuery());
  const [change, setChange] = useState<SecretsDraft>({});
  const save = useAction((value: SecretsDraft) => apiPut<SubtitleSecretsView>("/subtitle/secrets", value), {
    refresh: ["settings"],
    done: () => "The keys were saved",
    failed: "The keys were not saved.",
    onDone: () => setChange({}),
  });
  return { secrets, change, setChange, save };
}

// ----- general ---------------------------------------------------------------------------------

function General({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const mods = useQuery(subtitleModsQuery());
  const { secrets, change, setChange, save } = useSecrets();
  const [webhookTest, setWebhookTest] = useState<SubtitleTestResult | null>(null);
  const testWebhook = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-webhook", { settings: draft }), {
    refresh: [],
    failed: "The webhook was not called.",
    onDone: setWebhookTest,
  });
  return (
    <>
      <Group title="Subtitle files">
        <SelectField label="Where subtitles are written" value={draft.folder} onChange={(event) => edit((d) => void (d.folder = event.target.value as SubtitleSettings["folder"]))}>
          <option value="current">Beside the media file</option>
          <option value="relative">In a folder below the media file's</option>
          <option value="absolute">In one folder for every media file</option>
        </SelectField>
        {draft.folder !== "current" ? <TextField label="Folder" value={draft.folderCustom} onChange={(event) => edit((d) => void (d.folderCustom = event.target.value))} /> : null}
        <Switch label="One language only" help="Write Movie.srt instead of Movie.en.srt. Only one subtitle per media file can then be kept." checked={draft.singleLanguage} onChange={(v) => edit((d) => void (d.singleLanguage = v))} />
        <SelectField label="Mark of hearing-impaired subtitles" value={draft.hiExtension} onChange={(event) => edit((d) => void (d.hiExtension = event.target.value as SubtitleSettings["hiExtension"]))}>
          <option value="hi">.hi</option>
          <option value="cc">.cc</option>
          <option value="sdh">.sdh</option>
        </SelectField>
        <Switch label="UN M.49 codes for regional variants" help="es-419 instead of es-MX." checked={draft.useM49LanguageTag} onChange={(v) => edit((d) => void (d.useM49LanguageTag = v))} />
        <Switch label="Encode as UTF-8" help="Otherwise the encoding the subtitle came in is kept." checked={draft.utf8Encode} onChange={(v) => edit((d) => void (d.utf8Encode = v))} />
        <Switch label="Set file permissions" checked={draft.chmodEnabled} onChange={(v) => edit((d) => void (d.chmodEnabled = v))} />
        {draft.chmodEnabled ? <TextField label="Permissions (octal)" value={draft.chmod} onChange={(event) => edit((d) => void (d.chmod = event.target.value))} /> : null}
      </Group>
      <Group title="Searching">
        <Switch label="Use the release name" help="Match subtitles against the name the file was downloaded as, not only its name now." checked={draft.useSceneName} onChange={(v) => edit((d) => void (d.useSceneName = v))} />
        <Switch label="Search on import" help="Search for a media file's missing subtitles as soon as it is imported." checked={draft.searchOnImport} onChange={(v) => edit((d) => void (d.searchOnImport = v))} />
        <p className="text-sm text-ink-muted">
          To search when playback starts in Plex, add this webhook under Plex › Settings › Webhooks, with an API key of yours:{" "}
          <code className="break-all">{`${window.location.origin}${urlBase()}/api/v1/subtitle/webhook/plex?apikey=…`}</code>
        </p>
        <PlexWebhook />
        <Switch label="Adaptive searching" help="Media files not found for long are searched less often." checked={draft.adaptiveSearching} onChange={(v) => edit((d) => void (d.adaptiveSearching = v))} />
        {draft.adaptiveSearching ? (
          <div className="grid gap-3 sm:grid-cols-2">
            <TextField label="After" help="3w, 10d, 12h" value={draft.adaptiveSearchingDelay} onChange={(event) => edit((d) => void (d.adaptiveSearchingDelay = event.target.value))} />
            <TextField label="Search only every" value={draft.adaptiveSearchingDelta} onChange={(event) => edit((d) => void (d.adaptiveSearchingDelta = event.target.value))} />
          </div>
        ) : null}
        <Switch label="Ask providers at the same time" checked={draft.multithreading} onChange={(v) => edit((d) => void (d.multithreading = v))} />
        <NumberField label="Media files searched at once" value={draft.concurrentJobs} onChange={(v) => edit((d) => void (d.concurrentJobs = v))} />
        <Switch label="Don't verify provider certificates" help="For providers whose certificates are broken; the connection is still encrypted but its other end is not checked." checked={draft.disableSslVerify} onChange={(v) => edit((d) => void (d.disableSslVerify = v))} />
        <Switch label="Skip hashing" help="Hashes make matches surer but read the file; skip them for files on slow storage." checked={draft.skipHashing} onChange={(v) => edit((d) => void (d.skipHashing = v))} />
        <Switch label="Upgrade subtitles" help="Look for better subtitles than those downloaded lately." checked={draft.upgradeSubs} onChange={(v) => edit((d) => void (d.upgradeSubs = v))} />
        {draft.upgradeSubs ? (
          <>
            <NumberField label="Days after downloading" value={draft.daysToUpgradeSubs} onChange={(v) => edit((d) => void (d.daysToUpgradeSubs = v))} />
            <Switch label="Upgrade those chosen by hand too" checked={draft.upgradeManual} onChange={(v) => edit((d) => void (d.upgradeManual = v))} />
          </>
        ) : null}
      </Group>
      <Group title="Subtitles inside media files">
        <Switch label="Count embedded subtitles" checked={draft.useEmbeddedSubs} onChange={(v) => edit((d) => void (d.useEmbeddedSubs = v))} />
        <Switch label="Ignore PGS" checked={draft.ignorePgsSubs} onChange={(v) => edit((d) => void (d.ignorePgsSubs = v))} />
        <Switch label="Ignore VobSub" checked={draft.ignoreVobsubSubs} onChange={(v) => edit((d) => void (d.ignoreVobsubSubs = v))} />
        <Switch label="Ignore ASS" checked={draft.ignoreAssSubs} onChange={(v) => edit((d) => void (d.ignoreAssSubs = v))} />
        <Switch label="Show only embedded subtitles the profile wants" checked={draft.embeddedSubsShowDesired} onChange={(v) => edit((d) => void (d.embeddedSubsShowDesired = v))} />
        <SelectField label="Reader" value={draft.embeddedParser} onChange={(event) => edit((d) => void (d.embeddedParser = event.target.value as SubtitleSettings["embeddedParser"]))}>
          <option value="ffprobe">ffprobe</option>
          <option value="mediainfo">mediainfo</option>
        </SelectField>
        <LanguageSelect label="Language of untagged subtitle tracks" empty="Leave them out" value={draft.defaultUndEmbeddedSubtitlesLang} onChange={(v) => edit((d) => void (d.defaultUndEmbeddedSubtitlesLang = v))} />
        <LanguageSelect label="Language of untagged audio tracks" empty="Unknown" value={draft.defaultUndAudioLang} onChange={(v) => edit((d) => void (d.defaultUndAudioLang = v))} />
        <Switch label="Read the audio languages from the file" checked={draft.parseEmbeddedAudioTrack} onChange={(v) => edit((d) => void (d.parseEmbeddedAudioTrack = v))} />
        <Switch label=".strm files" checked={draft.enableStrmSupport} onChange={(v) => edit((d) => void (d.enableStrmSupport = v))} />
      </Group>
      <Group title="Programs" help="Left empty, each is looked for on the PATH.">
        <TextField label="ffprobe" value={draft.tools.ffprobe} onChange={(event) => edit((d) => void (d.tools.ffprobe = event.target.value))} />
        <TextField label="ffmpeg" value={draft.tools.ffmpeg} onChange={(event) => edit((d) => void (d.tools.ffmpeg = event.target.value))} />
        <TextField label="mediainfo" value={draft.tools.mediainfo} onChange={(event) => edit((d) => void (d.tools.mediainfo = event.target.value))} />
      </Group>
      <Group title="Modifications of every downloaded subtitle">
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
        <Chips label="With settings" help="color(name=yellow), change_FPS(from=25,to=23.976), shift_offset(s=2,ms=500)" values={draft.mods} onChange={(v) => edit((d) => void (d.mods = v))} />
      </Group>
      <Group title="Telling others">
        <Switch label="Ask the media servers to look" checked={draft.refreshMediaServers} onChange={(v) => edit((d) => void (d.refreshMediaServers = v))} />
        <Switch
          label="Films with a new subtitle count as just added on Plex"
          help="So that they show among what was added recently."
          checked={draft.plexSetMovieAdded}
          onChange={(v) => edit((d) => void (d.plexSetMovieAdded = v))}
        />
        <Switch
          label="Episodes with a new subtitle count as just added on Plex"
          help="So that they show among what was added recently."
          checked={draft.plexSetEpisodeAdded}
          onChange={(v) => edit((d) => void (d.plexSetEpisodeAdded = v))}
        />
        <Switch label="Do not notify about what is done by hand" checked={draft.dontNotifyManualActions} onChange={(v) => edit((d) => void (d.dontNotifyManualActions = v))} />
        <Switch label="External webhook" help="Calls a service such as autopulse with the subtitle's path." checked={draft.externalWebhook.enabled} onChange={(v) => edit((d) => void (d.externalWebhook.enabled = v))} />
        {draft.externalWebhook.enabled ? (
          <>
            <TextField label="Address" value={draft.externalWebhook.url} onChange={(event) => edit((d) => void (d.externalWebhook.url = event.target.value))} />
            <TextField label="User name" value={draft.externalWebhook.username} onChange={(event) => edit((d) => void (d.externalWebhook.username = event.target.value))} />
            {secrets.data ? <SecretField label="Password" name="externalWebhookPassword" view={secrets.data} change={change} onChange={setChange} /> : null}
            <div className="flex gap-2">
              <Button busy={testWebhook.isPending} onClick={() => testWebhook.mutate(undefined)}>
                Test
              </Button>
              {Object.keys(change).length > 0 ? (
                <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(change)}>
                  Save the password
                </Button>
              ) : null}
            </div>
            <TestOutcome result={webhookTest} />
            <AutopulseConfigPanel />
          </>
        ) : null}
      </Group>
      <Group title="Captcha solving" help="Some providers ask for a captcha; a solving service answers it.">
        <SelectField label="Service" value={draft.captcha} onChange={(event) => edit((d) => void (d.captcha = event.target.value as SubtitleSettings["captcha"]))}>
          <option value="none">None</option>
          <option value="antiCaptcha">Anti-Captcha</option>
          <option value="deathByCaptcha">DeathByCaptcha</option>
          <option value="captchaAi">CaptchaAI</option>
        </SelectField>
        {secrets.data && draft.captcha === "antiCaptcha" ? <SecretField label="Anti-Captcha key" name="antiCaptchaKey" view={secrets.data} change={change} onChange={setChange} /> : null}
        {secrets.data && draft.captcha === "captchaAi" ? <SecretField label="CaptchaAI key" name="captchaaiKey" view={secrets.data} change={change} onChange={setChange} /> : null}
        {secrets.data && draft.captcha === "deathByCaptcha" ? (
          <>
            <TextField
              label="DeathByCaptcha user name"
              placeholder={secrets.data.deathByCaptchaUsername || "Not set"}
              value={change.deathByCaptchaUsername ?? ""}
              onChange={(event) => setChange({ ...change, deathByCaptchaUsername: event.target.value })}
            />
            <SecretField label="DeathByCaptcha password" name="deathByCaptchaPassword" view={secrets.data} change={change} onChange={setChange} />
          </>
        ) : null}
        {Object.keys(change).length > 0 ? (
          <div>
            <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(change)}>
              Save the keys
            </Button>
          </div>
        ) : null}
      </Group>
      <Group title="AniDB" help="Lets providers of anime subtitles find episodes by their AniDB numbers.">
        <Switch label="Use AniDB" checked={draft.anidb.enabled} onChange={(v) => edit((d) => void (d.anidb.enabled = v))} />
        {draft.anidb.enabled ? (
          <>
            <TextField label="Client" value={draft.anidb.client} onChange={(event) => edit((d) => void (d.anidb.client = event.target.value))} />
            <TextField label="Client version" value={draft.anidb.clientVersion} onChange={(event) => edit((d) => void (d.anidb.clientVersion = event.target.value))} />
          </>
        ) : null}
      </Group>
      <Group title="Whisper fallback" help="When no provider has a subtitle, have the Whisper provider make one from the audio.">
        <Switch label="For films" checked={draft.whisperFallback.movies} onChange={(v) => edit((d) => void (d.whisperFallback.movies = v))} />
        <Switch label="For episodes" checked={draft.whisperFallback.episodes} onChange={(v) => edit((d) => void (d.whisperFallback.episodes = v))} />
        <Switch label="Also right after import" checked={draft.whisperFallback.onImport} onChange={(v) => edit((d) => void (d.whisperFallback.onImport = v))} />
      </Group>
    </>
  );
}

// ----- languages and profiles ----------------------------------------------------------------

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
            <IconButton icon="trash" label={`Remove ${names.get(item.language) ?? item.language}`} onClick={() => onChange(items.filter((i) => i.id !== item.id))} />
          </div>
          <div className="grid gap-2 sm:grid-cols-2">
            <SelectField label="Hearing impaired" value={item.hi} onChange={(event) => update(item.id, { hi: event.target.value as Item["hi"] })}>
              <option value="normal">Either</option>
              <option value="required">Only hearing impaired</option>
              <option value="excluded">Never hearing impaired</option>
            </SelectField>
            <Switch label="Forced" checked={item.forced} onChange={(v) => update(item.id, { forced: v })} />
            <Switch label="Not when the audio is in this language" checked={item.audioExclude} onChange={(v) => update(item.id, { audioExclude: v, audioOnlyInclude: v ? false : item.audioOnlyInclude })} />
            <Switch label="Only when the audio is in this language" checked={item.audioOnlyInclude} onChange={(v) => update(item.id, { audioOnlyInclude: v, audioExclude: v ? false : item.audioExclude })} />
          </div>
        </div>
      ))}
      <div className="flex items-end gap-2">
        <div className="flex-1">
          <LanguageSelect label="Add a language" empty="Choose" value={code} onChange={setCode} />
        </div>
        <Button
          disabled={!code}
          onClick={() => {
            onChange([...items, { id: Math.max(firstId, nextId(items)), language: code, forced: false, hi: "normal", audioExclude: false, audioOnlyInclude: false }]);
            setCode("");
          }}
        >
          Add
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
    { refresh: ["subtitleProfile", "subtitle", "subtitleWanted"], done: (saved) => `${saved.name} was saved`, failed: "The profile was not saved.", onDone: onClose },
  );
  const allItems = draft.profileType === "enhanced" ? draft.groups.flatMap((g) => g.items) : draft.items;
  const setGroup = (id: number, change: Partial<Group>) => setDraft((d) => ({ ...d, groups: d.groups.map((g) => (g.id === id ? { ...g, ...change } : g)) }));
  return (
    <Dialog
      open
      title={profile ? `Edit ${profile.name}` : "New language profile"}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={!draft.name.trim()} onClick={() => save.mutate(draft)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <TextField label="Name" value={draft.name} onChange={(event) => setDraft({ ...draft, name: event.target.value })} />
        <SelectField
          label="Kind"
          help="An enhanced profile groups languages; a group joined with OR is met by any one of its languages."
          value={draft.profileType}
          onChange={(event) => setDraft({ ...draft, profileType: event.target.value as ProfileDraft["profileType"] })}
        >
          <option value="basic">Basic: a list of languages</option>
          <option value="enhanced">Enhanced: groups of languages</option>
        </SelectField>
        {draft.profileType === "basic" ? (
          <ItemsEditor items={draft.items} onChange={(items) => setDraft({ ...draft, items })} firstId={1} />
        ) : (
          <>
            {draft.groups.map((group) => (
              <div key={group.id} className="flex flex-col gap-2 rounded-lg border border-line p-3">
                <div className="flex items-end gap-2">
                  <div className="flex-1">
                    <TextField label="Group name" value={group.name} onChange={(event) => setGroup(group.id, { name: event.target.value })} />
                  </div>
                  <div className="w-32">
                    <SelectField label="Joined with" value={group.operator} onChange={(event) => setGroup(group.id, { operator: event.target.value as Group["operator"] })}>
                      <option value="and">AND</option>
                      <option value="or">OR</option>
                    </SelectField>
                  </div>
                  <IconButton icon="trash" label={`Remove ${group.name}`} onClick={() => setDraft((d) => ({ ...d, groups: d.groups.filter((g) => g.id !== group.id) }))} />
                </div>
                <ItemsEditor items={group.items} onChange={(items) => setGroup(group.id, { items })} firstId={nextId(allItems)} />
              </div>
            ))}
            <div>
              <Button icon="plus" onClick={() => setDraft((d) => ({ ...d, groups: [...d.groups, { id: nextId(d.groups), name: `Group ${d.groups.length + 1}`, operator: "and", items: [] }] }))}>
                Add a group
              </Button>
            </div>
          </>
        )}
        <SelectField
          label="Cutoff"
          help="Once a media file has this, no more of the profile's languages are searched for."
          value={draft.cutoff === null ? "" : String(draft.cutoff)}
          onChange={(event) => setDraft({ ...draft, cutoff: event.target.value === "" ? null : Number(event.target.value) })}
        >
          <option value="">None</option>
          <option value="65535">Any language of the profile</option>
          {allItems.map((item) => (
            <option key={item.id} value={item.id}>
              {names.get(item.language) ?? item.language}
              {item.forced ? " (forced)" : item.hi === "required" ? " (HI)" : ""}
            </option>
          ))}
        </SelectField>
        <Switch label="Keep the original format" help="Otherwise every subtitle is turned into SubRip." checked={draft.originalFormat} onChange={(v) => setDraft({ ...draft, originalFormat: v })} />
        <Chips label="Release must contain" values={draft.mustContain} onChange={(v) => setDraft({ ...draft, mustContain: v })} />
        <Chips label="Release must not contain" values={draft.mustNotContain} onChange={(v) => setDraft({ ...draft, mustNotContain: v })} />
        <TextField label="Tag" help="Titles with this tag get the profile when their media type's default goes by tags." value={draft.tag ?? ""} onChange={(event) => setDraft({ ...draft, tag: event.target.value || null })} />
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
    done: (_, profile) => `${profile.name} was removed`,
    failed: "The profile was not removed.",
    onDone: () => setRemoving(null),
  });
  const subtitled = (types.data ?? []).filter((t) => t.kind === "movie" || t.kind === "episode");
  return (
    <>
      <Group title="Language profiles">
        <QueryView query={profiles} loading="Loading the profiles" failure="The profiles could not be loaded." compact>
          {(list) =>
            list.length === 0 ? (
              <EmptyState icon="tasks" title="No language profile yet">
                A profile says which subtitles a title wants.
              </EmptyState>
            ) : (
              <ul className="divide-y divide-line rounded-lg border border-line">
                {list.map((profile) => (
                  <li key={profile.id} className="flex flex-wrap items-center gap-2 px-3 py-2">
                    <span className="min-w-0 flex-1">
                      <span className="font-medium">{profile.name}</span>
                      <span className="ml-2 inline-flex flex-wrap gap-1">
                        {(profile.profileType === "enhanced" ? profile.groups.flatMap((g) => g.items) : profile.items).map((item) => (
                          <Badge key={item.id}>
                            {names.get(item.language) ?? item.language}
                            {item.forced ? " forced" : item.hi === "required" ? " HI" : ""}
                          </Badge>
                        ))}
                      </span>
                      <span className="block text-xs text-ink-muted">{profile.titles} title(s)</span>
                    </span>
                    <IconButton icon="edit" label={`Edit ${profile.name}`} onClick={() => setEditing(profile)} />
                    <IconButton icon="trash" label={`Remove ${profile.name}`} onClick={() => setRemoving(profile)} />
                  </li>
                ))}
              </ul>
            )
          }
        </QueryView>
        <div>
          <Button icon="plus" onClick={() => setEditing("new")}>
            New profile
          </Button>
        </div>
      </Group>
      <Group title="Default profiles" help="The profile a title gets unless one is chosen for it.">
        {subtitled.length === 0 ? <p className="text-sm text-ink-muted">No media type has subtitles.</p> : null}
        {subtitled.map((type) => {
          const current = draft.defaultProfiles[type.mediaType] ?? { enabled: false, profileId: null, byTag: false };
          const setDefault = (change: Partial<typeof current>) => edit((d) => void (d.defaultProfiles[type.mediaType] = { ...current, ...change }));
          return (
            <div key={type.mediaType} className="flex flex-col gap-2 rounded-lg border border-line p-3">
              <Switch label={type.label} checked={current.enabled} onChange={(v) => setDefault({ enabled: v })} />
              {current.enabled ? (
                <>
                  <SelectField label="Profile" value={current.profileId === null ? "" : String(current.profileId)} onChange={(event) => setDefault({ profileId: event.target.value ? Number(event.target.value) : null })}>
                    <option value="">None</option>
                    {(profiles.data ?? []).map((p) => (
                      <option key={p.id} value={p.id}>
                        {p.name}
                      </option>
                    ))}
                  </SelectField>
                  <Switch label="By tag first" help="A title tagged with a profile's tag gets that profile." checked={current.byTag} onChange={(v) => setDefault({ byTag: v })} />
                </>
              ) : null}
            </div>
          );
        })}
        <Chips label="Tags removed once they set a profile" values={draft.removeProfileTags} onChange={(v) => edit((d) => void (d.removeProfileTags = v))} />
        <Chips label="Titles with these tags get no automatic searches" values={draft.excludedTags} onChange={(v) => edit((d) => void (d.excludedTags = v))} />
        <fieldset className="flex flex-col gap-2">
          <legend className="text-sm font-medium">Series types that get no automatic searches</legend>
          {(
            [
              ["standard", "Standard"],
              ["daily", "Daily"],
              ["anime", "Anime"],
            ] as const
          ).map(([type, name]) => (
            <Switch
              key={type}
              label={name}
              checked={draft.excludedSeriesTypes.includes(type)}
              onChange={(on) => edit((d) => void (d.excludedSeriesTypes = on ? [...d.excludedSeriesTypes.filter((t) => t !== type), type] : d.excludedSeriesTypes.filter((t) => t !== type)))}
            />
          ))}
        </fieldset>
        <Switch label="Only monitored titles" help="Leave unmonitored titles and episodes out of the wanted searches." checked={draft.onlyMonitored} onChange={(v) => edit((d) => void (d.onlyMonitored = v))} />
        <Switch label="No automatic searches for specials" help="Season 0 of a series is left out of the wanted list." checked={draft.excludeSpecials} onChange={(v) => edit((d) => void (d.excludeSpecials = v))} />
      </Group>
      <Group title="Equal languages" help="Subtitles in the first language count as the second: pt:pb, en@hi:en, fr:fr@forced.">
        <Chips label="Pairs" values={draft.languageEquals} placeholder="pt:pb" onChange={(v) => edit((d) => void (d.languageEquals = v))} />
      </Group>
      {editing ? <ProfileEditor profile={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog open={removing !== null} title="Remove this profile?" confirmLabel="Remove" destructive busy={remove.isPending} onConfirm={() => removing && remove.mutate(removing)} onClose={() => setRemoving(null)}>
        Titles that have it are left without a profile and want no subtitles.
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
    done: () => `${provider.name} was saved`,
    failed: "The provider was not saved.",
    onDone: onClose,
  });
  const test = useAction(() => apiPost<SubtitleTestResult>(`/subtitle/provider/${provider.key}/test`, body()), {
    refresh: [],
    failed: "The provider was not tried.",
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
          <Button onClick={onClose}>Cancel</Button>
          <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
            Test
          </Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined)}>
            Save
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
        {provider.message ? <Banner tone="warn" title="Note">{provider.message}</Banner> : null}
        {provider.retired ? <Banner tone="danger" title="Retired">The site is gone; the provider is never asked.</Banner> : null}
        <Switch label="On" checked={enabled} onChange={setEnabled} />
        <NumberField label="Priority" help="When two subtitles score the same, the provider with the lower number wins." value={priority} onChange={setPriority} />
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
                <TextField
                  key={field.key}
                  label={field.label}
                  help={field.help || undefined}
                  type="password"
                  autoComplete="new-password"
                  placeholder={savedSecret ? "Saved; type to replace" : ""}
                  value={String(value ?? "")}
                  onChange={(event) => set(field.key, event.target.value)}
                />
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
    { refresh: ["subtitleProvider"], done: (saved) => `${saved.name} is ${saved.enabled ? "on" : "off"}`, failed: "The provider was not changed." },
  );
  return (
    <>
      <div className="mb-3 max-w-sm">
        <TextField label="Find a provider" value={filter} onChange={(event) => setFilter(event.target.value)} />
      </div>
      <QueryView query={providers} loading="Loading the providers" failure="The providers could not be loaded.">
        {(list) => (
          <ul className="grid gap-2 md:grid-cols-2">
            {list
              .filter((p) => !filter.trim() || p.name.toLowerCase().includes(filter.trim().toLowerCase()))
              .map((provider) => (
                <li key={provider.key} className={cn(card, "flex flex-col gap-2")}>
                  <div className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 font-medium">{provider.name}</span>
                    {provider.retired ? <Badge tone="danger">Retired</Badge> : null}
                    {provider.enabled ? <Badge tone="ok">On</Badge> : null}
                  </div>
                  <p className="text-sm text-ink-muted">{provider.description}</p>
                  <p className="text-xs text-ink-muted">
                    {[provider.movies ? "Films" : "", provider.episodes ? "Episodes" : ""].filter(Boolean).join(" and ")}
                    {provider.languages.length > 0 ? ` · ${provider.languages.length} language(s)` : ""}
                    {provider.hashes.length > 0 ? ` · hashes: ${provider.hashes.join(", ")}` : ""}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    <Button busy={toggle.isPending && toggle.variables?.key === provider.key} disabled={provider.retired} onClick={() => toggle.mutate(provider)}>
                      {provider.enabled ? "Turn off" : "Turn on"}
                    </Button>
                    <Button icon="edit" onClick={() => setEditing(provider)}>
                      Settings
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
    <Group title={title} help={`Without the hash a subtitle can score ${total} points.`}>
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
      <Group title="Minimum scores" help="The lowest score, in percent, a subtitle needs to be downloaded without being chosen by hand.">
        <NumberField label="Episodes" value={draft.minimumScoreEpisode} onChange={(v) => edit((d) => void (d.minimumScoreEpisode = v))} />
        <NumberField label="Films" value={draft.minimumScoreMovie} onChange={(v) => edit((d) => void (d.minimumScoreMovie = v))} />
      </Group>
      <ScoreTable title="Points for episodes" table={draft.scores.episode} onChange={(key, v) => edit((d) => void (d.scores.episode[key] = v))} />
      <ScoreTable title="Points for films" table={draft.scores.movie} onChange={(key, v) => edit((d) => void (d.scores.movie[key] = v))} />
    </>
  );
}

// ----- sync ----------------------------------------------------------------------------------

function Sync({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const providers = useQuery(subtitleProvidersQuery());
  const [result, setResult] = useState<SubtitleTestResult | null>(null);
  const test = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-lapse", { settings: draft }), {
    refresh: [],
    failed: "lapse was not asked.",
    onDone: setResult,
  });
  const sync = draft.sync;
  return (
    <>
      <Group title="Syncing downloaded subtitles to the audio">
        <Switch label="Sync automatically" checked={sync.enabled} onChange={(v) => edit((d) => void (d.sync.enabled = v))} />
        <SelectField label="Aligner" value={sync.engine} onChange={(event) => edit((d) => void (d.sync.engine = event.target.value as SubtitleSettings["sync"]["engine"]))}>
          <option value="builtin">Built in</option>
          <option value="ffsubsync">ffsubsync</option>
          <option value="alass">alass</option>
          <option value="lapse">lapse</option>
        </SelectField>
        {sync.engine === "ffsubsync" ? <TextField label="ffsubsync program" value={sync.ffsubsyncPath} onChange={(event) => edit((d) => void (d.sync.ffsubsyncPath = event.target.value))} /> : null}
        {sync.engine === "alass" ? <TextField label="alass program" value={sync.alassPath} onChange={(event) => edit((d) => void (d.sync.alassPath = event.target.value))} /> : null}
        {sync.engine === "lapse" ? (
          <>
            <TextField label="lapse program" value={sync.lapsePath} onChange={(event) => edit((d) => void (d.sync.lapsePath = event.target.value))} />
            <TextField label="or lapse service address" value={sync.lapseUrl} onChange={(event) => edit((d) => void (d.sync.lapseUrl = event.target.value))} />
            <div>
              <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
                Check lapse
              </Button>
            </div>
            <TestOutcome result={result} />
          </>
        ) : null}
        <Switch label="Only episodes scoring below" checked={sync.useThresholdEpisode} onChange={(v) => edit((d) => void (d.sync.useThresholdEpisode = v))} />
        {sync.useThresholdEpisode ? <NumberField label="Episode threshold (%)" value={sync.thresholdEpisode} onChange={(v) => edit((d) => void (d.sync.thresholdEpisode = v))} /> : null}
        <Switch label="Only films scoring below" checked={sync.useThresholdMovie} onChange={(v) => edit((d) => void (d.sync.useThresholdMovie = v))} />
        {sync.useThresholdMovie ? <NumberField label="Film threshold (%)" value={sync.thresholdMovie} onChange={(v) => edit((d) => void (d.sync.thresholdMovie = v))} /> : null}
      </Group>
      <Group title="How">
        <Switch label="Align to the audio, never to an embedded subtitle" checked={sync.forceAudio} onChange={(v) => edit((d) => void (d.sync.forceAudio = v))} />
        <Switch label="Use the audio track in the original language" checked={sync.useOriginalLanguage} onChange={(v) => edit((d) => void (d.sync.useOriginalLanguage = v))} />
        <Switch label="Pick that track by itself" checked={sync.autoUseOriginalLanguage} onChange={(v) => edit((d) => void (d.sync.autoUseOriginalLanguage = v))} />
        <Switch label="Do not fix the frame rate" checked={sync.noFixFramerate} onChange={(v) => edit((d) => void (d.sync.noFixFramerate = v))} />
        <Switch label="Golden-section search" checked={sync.gss} onChange={(v) => edit((d) => void (d.sync.gss = v))} />
        <NumberField label="Largest offset (seconds)" value={sync.maxOffsetSeconds} onChange={(v) => edit((d) => void (d.sync.maxOffsetSeconds = v))} />
        <NumberField label="Syncs at once" value={sync.concurrentSyncs} onChange={(v) => edit((d) => void (d.sync.concurrentSyncs = v))} />
        <Switch label="Keep the aligner's working files" checked={sync.debug} onChange={(v) => edit((d) => void (d.sync.debug = v))} />
      </Group>
      <Group title="Quality checks" help="A sync that does not pass these is not kept.">
        <NumberField label="Lowest score" step={0.01} value={sync.qualityMinScore} onChange={(v) => edit((d) => void (d.sync.qualityMinScore = v))} />
        <NumberField label="Largest offset kept (seconds)" value={sync.qualityMaxOffsetSeconds} onChange={(v) => edit((d) => void (d.sync.qualityMaxOffsetSeconds = v))} />
        <NumberField label="Largest frame-rate change" step={0.001} value={sync.qualityMaxFramerateDeviation} onChange={(v) => edit((d) => void (d.sync.qualityMaxFramerateDeviation = v))} />
      </Group>
      <Group title="Never synced">
        <SelectField label="Add a provider" value="" onChange={(event) => event.target.value && edit((d) => void (d.sync.blacklistedProviders = [...new Set([...d.sync.blacklistedProviders, event.target.value])]))}>
          <option value="">Choose</option>
          {(providers.data ?? []).map((p) => (
            <option key={p.key} value={p.key}>
              {p.name}
            </option>
          ))}
        </SelectField>
        <Chips label="Providers" values={sync.blacklistedProviders} onChange={(v) => edit((d) => void (d.sync.blacklistedProviders = v))} />
        <Chips label="Languages (two-letter codes)" values={sync.blacklistedLanguages} onChange={(v) => edit((d) => void (d.sync.blacklistedLanguages = v))} />
      </Group>
    </>
  );
}

// ----- translation ---------------------------------------------------------------------------

function Translation({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const { secrets, change, setChange, save } = useSecrets();
  const [result, setResult] = useState<SubtitleTestResult | null>(null);
  const [keys, setKeys] = useState<string[]>([]);
  const test = useAction(() => apiPost<SubtitleTestResult>("/subtitle/settings/test-translation", { settings: draft }), {
    refresh: [],
    failed: "The translator was not tried.",
    onDone: setResult,
  });
  const t = draft.translation;
  return (
    <>
      <Group title="Translator">
        <SelectField label="Service" value={t.translator} onChange={(event) => edit((d) => void (d.translation.translator = event.target.value as SubtitleSettings["translation"]["translator"]))}>
          <option value="googleTranslate">Google Translate</option>
          <option value="gemini">Gemini</option>
          <option value="openaiCompatible">OpenAI-compatible</option>
          <option value="lingarr">Lingarr</option>
        </SelectField>
        {t.translator === "gemini" ? (
          <>
            <TextField label="Model" value={t.geminiModel} onChange={(event) => edit((d) => void (d.translation.geminiModel = event.target.value))} />
            <NumberField label="Lines per request" value={t.geminiBatchSize} onChange={(v) => edit((d) => void (d.translation.geminiBatchSize = v))} />
            <Chips label={`API keys (${secrets.data?.geminiKeys ?? 0} saved; the list given replaces them)`} values={keys} onChange={setKeys} />
          </>
        ) : null}
        {t.translator === "openaiCompatible" ? (
          <>
            <TextField label="Address" value={t.openaiBaseUrl} onChange={(event) => edit((d) => void (d.translation.openaiBaseUrl = event.target.value))} />
            <TextField label="Model" value={t.openaiModel} onChange={(event) => edit((d) => void (d.translation.openaiModel = event.target.value))} />
            <NumberField label="Lines per request" value={t.openaiBatchSize} onChange={(v) => edit((d) => void (d.translation.openaiBatchSize = v))} />
            <NumberField label="Time limit (seconds)" value={t.openaiTimeout} onChange={(v) => edit((d) => void (d.translation.openaiTimeout = v))} />
            {secrets.data ? <SecretField label="API key" name="openaiApiKey" view={secrets.data} change={change} onChange={setChange} /> : null}
          </>
        ) : null}
        {t.translator === "lingarr" ? (
          <>
            <TextField label="Address" value={t.lingarrUrl} onChange={(event) => edit((d) => void (d.translation.lingarrUrl = event.target.value))} />
            <NumberField label="Time limit (seconds)" value={t.lingarrTimeout} onChange={(v) => edit((d) => void (d.translation.lingarrTimeout = v))} />
            {secrets.data ? <SecretField label="Token" name="lingarrToken" view={secrets.data} change={change} onChange={setChange} /> : null}
          </>
        ) : null}
        {Object.keys(change).length > 0 || keys.length > 0 ? (
          <div>
            <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(keys.length > 0 ? { ...change, geminiKeys: keys } : change)}>
              Save the keys
            </Button>
          </div>
        ) : null}
        <NumberField label="Score of a translated subtitle (%)" value={t.defaultScore} onChange={(v) => edit((d) => void (d.translation.defaultScore = v))} />
        <Switch label="Say in the subtitle that it was translated" checked={t.translatorInfo} onChange={(v) => edit((d) => void (d.translation.translatorInfo = v))} />
        <div>
          <Button busy={test.isPending} onClick={() => test.mutate(undefined)}>
            Test
          </Button>
        </div>
        <TestOutcome result={result} />
      </Group>
      <Group title="Translating when nothing is found" help="When no provider has a language, translate a subtitle the media file has.">
        <Switch label="Translate as a last resort" checked={t.fallbackEnabled} onChange={(v) => edit((d) => void (d.translation.fallbackEnabled = v))} />
        {t.fallbackEnabled ? <LanguageSelect label="From" empty="Choose" value={t.fallbackSourceLanguage} onChange={(v) => edit((d) => void (d.translation.fallbackSourceLanguage = v))} /> : null}
      </Group>
    </>
  );
}

// ----- post-processing -----------------------------------------------------------------------

const VARIABLES: [string, string][] = [
  ["{{directory}}", "The media file's folder"],
  ["{{episode}}", "The media file's path"],
  ["{{episode_name}}", "The media file's name without extension"],
  ["{{subtitles}}", "The subtitle's path"],
  ["{{subtitles_language}}", "The subtitle's language"],
  ["{{subtitles_language_code2}}", "Its two-letter code"],
  ["{{subtitles_language_code3}}", "Its three-letter code"],
  ["{{subtitles_language_code2_dot}}", "Its two-letter code with a dot: en.forced"],
  ["{{subtitles_language_code3_dot}}", "Its three-letter code with a dot"],
  ["{{episode_language}}", "The audio language"],
  ["{{episode_language_code2}}", "Its two-letter code"],
  ["{{episode_language_code3}}", "Its three-letter code"],
  ["{{score}}", "The score in percent"],
  ["{{subtitle_id}}", "The subtitle's id at its provider"],
  ["{{provider}}", "The provider"],
  ["{{uploader}}", "Who uploaded it"],
  ["{{release_info}}", "The releases it is for"],
  ["{{series_id}}", "The title's id"],
  ["{{episode_id}}", "The media file's id"],
];

function PostProcessing({ draft, edit }: { draft: SubtitleSettings; edit: Edit }) {
  const pp = draft.postProcessing;
  return (
    <Group title="A command run after each subtitle is written">
      <Switch label="Run a command" checked={pp.enabled} onChange={(v) => edit((d) => void (d.postProcessing.enabled = v))} />
      <TextField label="Command" value={pp.command} onChange={(event) => edit((d) => void (d.postProcessing.command = event.target.value))} />
      <NumberField label="Time limit (seconds)" value={pp.timeout} onChange={(v) => edit((d) => void (d.postProcessing.timeout = v))} />
      <Switch label="Only episodes scoring below" checked={pp.useThresholdEpisode} onChange={(v) => edit((d) => void (d.postProcessing.useThresholdEpisode = v))} />
      {pp.useThresholdEpisode ? <NumberField label="Episode threshold (%)" value={pp.thresholdEpisode} onChange={(v) => edit((d) => void (d.postProcessing.thresholdEpisode = v))} /> : null}
      <Switch label="Only films scoring below" checked={pp.useThresholdMovie} onChange={(v) => edit((d) => void (d.postProcessing.useThresholdMovie = v))} />
      {pp.useThresholdMovie ? <NumberField label="Film threshold (%)" value={pp.thresholdMovie} onChange={(v) => edit((d) => void (d.postProcessing.thresholdMovie = v))} /> : null}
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

function SettingsForm({ saved, tab }: { saved: SubtitleSettings; tab: TabId }) {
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
    done: () => "The subtitle settings were saved",
    failed: "The settings were not saved.",
  });
  return (
    <>
      {tab === "general" ? <General draft={draft} edit={edit} /> : null}
      {tab === "languages" ? <Languages draft={draft} edit={edit} /> : null}
      {tab === "providers" ? <Providers /> : null}
      {tab === "scoring" ? <Scoring draft={draft} edit={edit} /> : null}
      {tab === "sync" ? <Sync draft={draft} edit={edit} /> : null}
      {tab === "translation" ? <Translation draft={draft} edit={edit} /> : null}
      {tab === "postprocessing" ? <PostProcessing draft={draft} edit={edit} /> : null}
      {tab !== "providers" ? (
        <div className="sticky bottom-0 flex justify-end gap-2 border-t border-line bg-canvas py-3">
          <Button disabled={!changed} onClick={() => setDraft(saved)}>
            Undo changes
          </Button>
          <Button variant="primary" disabled={!changed} busy={save.isPending} onClick={() => save.mutate(draft)}>
            Save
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
      <nav aria-label="Subtitle settings" className="mb-4 flex flex-wrap gap-1">
        {TABS.map((t) => (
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
      <QueryView query={settings} loading="Loading the subtitle settings" failure="The subtitle settings could not be loaded.">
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
    done: () => "The webhook was added to the Plex account.",
    failed: "The webhook could not be added:",
  });
  const remove = useAction(() => apiDelete<PlexWebhookState>("/subtitle/plex/webhook"), {
    refresh: ["subtitlePlexWebhook"],
    done: () => "The webhook was removed from the Plex account.",
    failed: "The webhook could not be removed:",
  });
  if (!asked) {
    return (
      <div>
        <Button variant="secondary" onClick={() => setAsked(true)}>
          Look at the Plex account's webhooks
        </Button>
      </div>
    );
  }
  if (state.isPending) return <p className="text-sm text-ink-muted">Asking plex.tv…</p>;
  if (state.isError) return <Banner tone="danger" title="plex.tv could not be asked">{state.error.message}</Banner>;
  const hook = state.data;
  return (
    <div className="grid gap-2 text-sm">
      <p>
        The Plex account of {hook.server} {hook.registered ? "has" : "does not have"} the webhook.
        {hook.others.length > 0 ? ` It has ${hook.others.length} other webhook${hook.others.length === 1 ? "" : "s"}.` : ""}
      </p>
      {hook.address ? null : <p className="text-ink-muted">Set the application URL under Settings › General first: Plex calls Mediarr at that address.</p>}
      <div className="flex gap-2">
        {hook.registered ? (
          <Button variant="secondary" busy={remove.isPending} onClick={() => remove.mutate(undefined)}>
            Remove the webhook
          </Button>
        ) : (
          <Button variant="secondary" busy={create.isPending} disabled={!hook.address} onClick={() => create.mutate(undefined)}>
            Add the webhook
          </Button>
        )}
      </div>
    </div>
  );
}

/** The autopulse configuration for the first Plex server, written from autopulse's template. */
function AutopulseConfigPanel() {
  const [config, setConfig] = useState<AutopulseConfig | null>(null);
  const make = useAction(() => apiGet<AutopulseConfig>("/subtitle/plex/autopulse"), {
    refresh: [],
    failed: "The autopulse configuration could not be written:",
    onDone: (result) => setConfig(result),
  });
  return (
    <div className="grid gap-2 text-sm">
      <div>
        <Button busy={make.isPending} onClick={() => make.mutate(undefined)}>
          Write an autopulse configuration for Plex
        </Button>
      </div>
      {config ? (
        <>
          <p className="text-ink-muted">
            {config.templateInfo}, for {config.serverName}. Saved settings are used.
          </p>
          {config.rewriteSuggestion ? <Banner tone="warn" title="Folders are rewritten">{config.rewriteSuggestion}</Banner> : null}
          <textarea readOnly aria-label="Autopulse configuration" className="h-64 w-full rounded-lg border border-line bg-canvas px-3 py-2 font-mono text-xs text-ink" value={config.config} />
          <div>
            <Button onClick={() => void navigator.clipboard.writeText(config.config)}>Copy</Button>
          </div>
        </>
      ) : null}
    </div>
  );
}
