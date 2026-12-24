import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useId, useMemo, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { releaseMediaTypesQuery } from "@/app/pages/releaseMediaTypes";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import type {
  Command,
  SubtitleActionResult,
  SubtitleContent,
  SubtitleFileOverview,
  SubtitleNameInfo,
  SubtitleSearchAnswer,
  SubtitleSearchResult,
  SubtitleTitleOverview,
  SubtitleTrack,
} from "@/lib/api-types";
import { formatRelative } from "@/lib/format";
import { titleFilesQuery } from "@/lib/library";
import { languageLabel, subtitleLanguagesQuery, subtitleModsQuery, subtitleProfilesQuery, titleSubtitlesQuery } from "@/lib/subtitles";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, Banner } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { t, tn } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface";
const REFRESH = ["subtitle", "subtitleWanted", "subtitleHistory"];

function useLanguageNames(): Map<string, string> {
  const languages = useQuery(subtitleLanguagesQuery());
  return useMemo(() => new Map((languages.data ?? []).map((l) => [l.code, l.name])), [languages.data]);
}

/** The language picker of the dialogs: every language, with forced and HI marks. */
function LanguagePicker({ value, onChange, label }: { value: string; onChange: (key: string) => void; label: string }) {
  const languages = useQuery(subtitleLanguagesQuery());
  const [code = "", mark = ""] = value.split(":");
  const set = (nextCode: string, nextMark: string) => onChange(nextCode ? (nextMark ? `${nextCode}:${nextMark}` : nextCode) : "");
  return (
    <div className="grid gap-3 sm:grid-cols-2">
      <SelectField label={label} value={code} onChange={(event) => set(event.target.value, mark)}>
        <option value="">{t("Choose a language")}</option>
        {(languages.data ?? []).map((l) => (
          <option key={l.code} value={l.code}>
            {l.name}
          </option>
        ))}
      </SelectField>
      <SelectField label={t("Kind")} value={mark} onChange={(event) => set(code, event.target.value)}>
        <option value="">{t("Normal")}</option>
        <option value="forced">{t("Forced")}</option>
        <option value="hi">{t("Hearing impaired")}</option>
      </SelectField>
    </div>
  );
}

function ProfilePicker({ overview }: { overview: SubtitleTitleOverview }) {
  const profiles = useQuery(subtitleProfilesQuery());
  const choose = useAction(
    (value: string) =>
      apiPut<SubtitleTitleOverview>(`/subtitle/title/${overview.titleId}/profile`, {
        useDefault: value === "default",
        profileId: value === "default" || value === "none" ? null : Number(value),
      }),
    { refresh: REFRESH, done: () => t("The language profile was changed"), failed: t("The language profile was not changed.") },
  );
  const value = overview.usesDefault ? "default" : overview.profileId === null ? "none" : String(overview.profileId);
  return (
    <div className="max-w-sm">
      <SelectField
        label={t("Language profile")}
        value={value}
        disabled={choose.isPending}
        onChange={(event) => choose.mutate(event.target.value)}
        help={overview.usesDefault ? t("The media type's default: {value}", { value: overview.profileName ?? t("none") }) : undefined}
      >
        <option value="default">{t("The media type's default")}</option>
        <option value="none">{t("None: no subtitles are wanted")}</option>
        {(profiles.data ?? []).map((profile) => (
          <option key={profile.id} value={profile.id}>
            {profile.name}
          </option>
        ))}
      </SelectField>
    </div>
  );
}

function ManualSearch({ file, onClose }: { file: SubtitleFileOverview; onClose: () => void }) {
  const [language, setLanguage] = useState("");
  const [answer, setAnswer] = useState<SubtitleSearchAnswer | null>(null);
  const [showFiltered, setShowFiltered] = useState(false);
  const search = useAction((languages: string[]) => apiPost<SubtitleSearchAnswer>(`/subtitle/file/${file.mediaFileId}/search`, { languages }), {
    refresh: ["subtitleProvider"],
    failed: t("The providers could not be searched."),
    onDone: (result) => setAnswer(result),
  });
  const download = useAction(
    (result: SubtitleSearchResult) => apiPost<SubtitleActionResult>(`/subtitle/file/${file.mediaFileId}/download`, { token: result.token }),
    { refresh: REFRESH, done: (result) => result.message, failed: t("The subtitle was not downloaded.") },
  );
  const results = (answer?.results ?? []).filter((r) => showFiltered || !r.filtered);
  return (
    <Dialog open title={t("Search subtitles for {label}", { label: file.label })} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <form
        className="mb-4 flex flex-col gap-3"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          search.mutate(language ? [language] : []);
        }}
      >
        <LanguagePicker label={t("Language (the profile's when none is chosen)")} value={language} onChange={setLanguage} />
        <div>
          <Button type="submit" variant="primary" icon="search" busy={search.isPending}>
            {t("Search")}
          </Button>
        </div>
      </form>
      {answer ? (
        <div className="flex flex-col gap-3">
          {answer.failures.length > 0 ? (
            <Banner tone="warn" title={t("Some providers failed")}>
              {answer.failures.join("; ")}
            </Banner>
          ) : null}
          {answer.throttled.length > 0 ? <p className="text-sm text-ink-muted">{t("Left alone after errors: {throttled}", { throttled: answer.throttled.join(", ") })}</p> : null}
          <Switch label={t("Show results the profile's release words filter out")} checked={showFiltered} onChange={setShowFiltered} />
          {results.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("No provider has a subtitle for this.")}</p>
          ) : (
            <ul className="flex flex-col gap-2" aria-label={t("Results")}>
              {results.map((result) => (
                <li key={result.token} className={`${card} flex flex-col gap-2 p-3`}>
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={result.scorePercent >= 90 ? "ok" : result.scorePercent >= 70 ? "accent" : "warn"}>{result.scorePercent.toFixed(0)}%</Badge>
                    <span className="font-medium">{result.languageName}</span>
                    <span className="text-sm text-ink-muted">{result.providerName}</span>
                    {result.hearingImpaired ? <Badge>{t("HI")}</Badge> : null}
                    {result.forced ? <Badge>{t("Forced")}</Badge> : null}
                    {result.machine ? <Badge tone="warn">{t("Machine")}</Badge> : null}
                    {result.filtered ? <Badge tone="danger">{t("Filtered")}</Badge> : null}
                    <span className="ms-auto">
                      <Button icon="download" busy={download.isPending && download.variables?.token === result.token} onClick={() => download.mutate(result)}>
                        {t("Download")}
                      </Button>
                    </span>
                  </div>
                  {result.releases.length > 0 ? <p className="text-sm wrap-anywhere">{result.releases.join(" · ")}</p> : null}
                  <p className="text-xs text-ink-muted">
                    {t("Matches: {matches}", { matches: result.matches.join(", ") || t("none") })}
                    {result.dontMatch.length > 0 ? " " + t("· Not: {dontMatch}", { dontMatch: result.dontMatch.join(", ") }) : ""}
                    {result.uploader ? " " + t("· By {uploader}", { uploader: result.uploader }) : ""}
                  </p>
                  {result.pageLink ? (
                    <a href={result.pageLink} target="_blank" rel="noreferrer noopener" className="text-sm text-accent underline-offset-4 hover:underline">
                      {t("The subtitle's page")}
                    </a>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </div>
      ) : null}
    </Dialog>
  );
}

function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const text = String(reader.result ?? "");
      resolve(text.slice(text.indexOf(",") + 1));
    };
    reader.onerror = () => reject(new Error(t("The file could not be read.")));
    reader.readAsDataURL(file);
  });
}

function Upload({ file, onClose }: { file: SubtitleFileOverview; onClose: () => void }) {
  const [language, setLanguage] = useState("");
  const [chosen, setChosen] = useState<File | null>(null);
  const inputId = useId();
  const upload = useAction(
    async () => {
      if (!chosen) throw new Error(t("Choose a file first."));
      const content = await readBase64(chosen);
      return apiPost<SubtitleActionResult>(`/subtitle/file/${file.mediaFileId}/upload`, { language, fileName: chosen.name, content });
    },
    { refresh: REFRESH, done: (result) => result.message, failed: t("The subtitle was not uploaded."), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={t("Upload a subtitle for {label}", { label: file.label })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={upload.isPending} disabled={!chosen || !language} onClick={() => upload.mutate(undefined)}>
            {t("Upload")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={inputId} className="text-sm font-medium">
            {t("Subtitle file (SRT, ASS, SSA, VTT, SUB, or a ZIP, RAR or 7z holding one)")}
          </label>
          <input id={inputId} type="file" accept=".srt,.ass,.ssa,.vtt,.sub,.txt,.smi,.zip,.rar,.7z,.gz" onChange={(event) => setChosen(event.target.files?.[0] ?? null)} />
        </div>
        <LanguagePicker label={t("Language")} value={language} onChange={setLanguage} />
      </div>
    </Dialog>
  );
}

interface Planned {
  file: File;
  mediaFileId: string;
  language: string;
}

/** Several subtitle files at once, each put with the episode its name says (Bazarr's series upload). */
function UploadSeveral({ files, onClose }: { files: SubtitleFileOverview[]; onClose: () => void }) {
  const [planned, setPlanned] = useState<Planned[]>([]);
  const [progress, setProgress] = useState<string | null>(null);
  const inputId = useId();
  const read = useAction(
    async (chosen: File[]) => {
      const infos = await apiPost<SubtitleNameInfo[]>("/subtitle/info", { fileNames: chosen.map((file) => file.name) });
      return chosen.map((file, index): Planned => {
        const info = infos[index];
        const match = info?.episode != null ? files.find((media) => media.episode === info.episode && (info.season == null || media.season === info.season)) : undefined;
        return { file, mediaFileId: match ? String(match.mediaFileId) : "", language: info?.language ?? "" };
      });
    },
    { refresh: [], failed: t("The names of the files could not be read."), onDone: setPlanned },
  );
  const ready = planned.length > 0 && planned.every((plan) => plan.mediaFileId !== "" && plan.language !== "");
  const upload = useAction(
    async () => {
      let done = 0;
      for (const plan of planned) {
        setProgress(t("Uploading {name} ({number} of {total})", { name: plan.file.name, number: done + 1, total: planned.length }));
        const content = await readBase64(plan.file);
        await apiPost<SubtitleActionResult>(`/subtitle/file/${plan.mediaFileId}/upload`, { language: plan.language, fileName: plan.file.name, content });
        done += 1;
      }
      return done;
    },
    {
      refresh: REFRESH,
      done: (count) => tn("{count} subtitle was uploaded", "{count} subtitles were uploaded", count),
      failed: t("Not every subtitle was uploaded."),
      onDone: onClose,
    },
  );
  const change = (index: number, next: Partial<Planned>) => setPlanned(planned.map((plan, at) => (at === index ? { ...plan, ...next } : plan)));
  return (
    <Dialog
      open
      title={t("Upload several subtitles")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={upload.isPending} disabled={!ready} onClick={() => upload.mutate(undefined)}>
            {planned.length > 0 ? tn("Upload {count} subtitle", "Upload {count} subtitles", planned.length) : t("Upload")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <div className="flex flex-col gap-1.5">
          <label htmlFor={inputId} className="text-sm font-medium">
            {t("Subtitle files; each is put with the episode and language its name says, which you can change")}
          </label>
          <input
            id={inputId}
            type="file"
            multiple
            accept=".srt,.ass,.ssa,.vtt,.sub,.txt,.smi,.zip,.rar,.7z,.gz"
            onChange={(event) => {
              const chosen = Array.from(event.target.files ?? []);
              if (chosen.length > 0) read.mutate(chosen);
            }}
          />
        </div>
        {planned.length > 0 ? (
          <ul className="flex flex-col gap-3">
            {planned.map((plan, index) => (
              <li key={`${plan.file.name}-${index}`} className="flex flex-col gap-2 rounded-lg border border-line p-3">
                <p className="text-sm font-medium wrap-anywhere">{plan.file.name}</p>
                <SelectField label={t("Episode")} value={plan.mediaFileId} onChange={(event) => change(index, { mediaFileId: event.target.value })}>
                  <option value="">{t("Choose the episode")}</option>
                  {files.map((media) => (
                    <option key={media.mediaFileId} value={String(media.mediaFileId)}>
                      {media.episodeTitle ? `${media.label} · ${media.episodeTitle}` : media.label}
                    </option>
                  ))}
                </SelectField>
                <LanguagePicker label={t("Language")} value={plan.language} onChange={(language) => change(index, { language })} />
              </li>
            ))}
          </ul>
        ) : null}
        {progress && upload.isPending ? <p className="text-sm text-ink-muted">{progress}</p> : null}
      </div>
    </Dialog>
  );
}

function ContentDialog({ track, onClose }: { track: SubtitleTrack; onClose: () => void }) {
  const content = useQuery({ queryKey: ["subtitle", "content", track.id], queryFn: ({ signal }) => apiGet<SubtitleContent>(`/subtitle/track/${track.id}/content`, signal) });
  return (
    <Dialog open title={track.languageName} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <QueryView query={content} loading={t("Reading the subtitle")} failure={t("The subtitle could not be read.")} compact>
        {(data) => (
          <>
            <p className="mb-2 text-sm text-ink-muted wrap-anywhere">
              {data.path} · {data.format.toUpperCase()} · {data.encoding}
            </p>
            <pre className="max-h-[60vh] overflow-auto rounded-lg border border-line bg-canvas p-3 text-xs whitespace-pre-wrap">{data.text}</pre>
          </>
        )}
      </QueryView>
    </Dialog>
  );
}

function ModsDialog({ track, onClose }: { track: SubtitleTrack; onClose: () => void }) {
  const mods = useQuery(subtitleModsQuery());
  const [chosen, setChosen] = useState<Record<string, boolean>>({});
  const [args, setArgs] = useState<Record<string, string>>({});
  const apply = useAction(
    () =>
      apiPost<SubtitleActionResult>(`/subtitle/track/${track.id}/mods`, {
        mods: Object.entries(chosen)
          .filter(([, on]) => on)
          .map(([id]) => (args[id]?.trim() ? `${id}(${args[id]?.trim()})` : id)),
      }),
    { refresh: REFRESH, done: (result) => result.message, failed: t("The subtitle was not changed."), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={t("Modify {languageName}", { languageName: track.languageName })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={apply.isPending} disabled={!Object.values(chosen).some(Boolean)} onClick={() => apply.mutate(undefined)}>
            {t("Apply")}
          </Button>
        </>
      }
    >
      <QueryView query={mods} loading={t("Loading the modifications")} failure={t("The modifications could not be loaded.")} compact>
        {(list) => (
          <div className="flex flex-col gap-3">
            {list.map((mod) => (
              <div key={mod.id} className="flex flex-col gap-2">
                <Switch label={mod.name} help={mod.description} checked={chosen[mod.id] ?? false} onChange={(on) => setChosen((old) => ({ ...old, [mod.id]: on }))} />
                {chosen[mod.id] && mod.args.length > 0 ? (
                  <TextField
                    label={t("Settings: {args}", { args: mod.args.join(", ") })}
                    placeholder={mod.args.map((a) => `${a}=`).join(",")}
                    value={args[mod.id] ?? ""}
                    onChange={(event) => setArgs((old) => ({ ...old, [mod.id]: event.target.value }))}
                  />
                ) : null}
              </div>
            ))}
          </div>
        )}
      </QueryView>
    </Dialog>
  );
}

function SyncDialog({ titleId, track, file, onClose }: { titleId: number; track: SubtitleTrack; file: SubtitleFileOverview; onClose: () => void }) {
  const [reference, setReference] = useState("");
  const [maxOffset, setMaxOffset] = useState("60");
  const [noFixFramerate, setNoFixFramerate] = useState(false);
  const [gss, setGss] = useState(false);
  const sync = useAction(
    () =>
      apiPost<SubtitleActionResult>(`/subtitle/track/${track.id}/sync`, {
        reference: reference || null,
        maxOffsetSeconds: Number(maxOffset) || null,
        noFixFramerate,
        gss,
      }),
    { refresh: REFRESH, done: (result) => result.message, failed: t("The subtitle was not synced."), onDone: onClose },
  );
  const embedded = file.subtitles.filter((t) => t.embeddedTrack !== null);
  // The aligner counts every audio stream of the file, and the languages name only those that
  // have one: they say which stream is which only when none is without.
  const files = useQuery(titleFilesQuery(titleId));
  const info = files.data?.find((candidate) => candidate.id === file.mediaFileId)?.mediaInfo;
  const languages = info?.audioLanguages ?? [];
  const audioTracks = Math.max(info?.audioStreamCount ?? 0, languages.length);
  return (
    <Dialog
      open
      title={t("Sync {languageName}", { languageName: track.languageName })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={sync.isPending} onClick={() => sync.mutate(undefined)}>
            {t("Sync")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <SelectField label={t("Align to")} value={reference} onChange={(event) => setReference(event.target.value)}>
          <option value="">{t("The audio (the original language's track when known)")}</option>
          {Array.from({ length: audioTracks }, (_, index) => (
            <option key={`a${index}`} value={`a:${index}`}>
              {languages.length === audioTracks
                ? t("Audio track {number}: {language}", { number: index + 1, language: languages[index] })
                : t("Audio track {number}", { number: index + 1 })}
            </option>
          ))}
          {embedded.map((track) => (
            <option key={`s${track.id}`} value={`s:${track.embeddedTrack}`}>
              {t("Subtitle track {embeddedTrack}: {languageName}", { embeddedTrack: track.embeddedTrack, languageName: track.languageName })}
            </option>
          ))}
        </SelectField>
        <TextField label={t("Largest offset, in seconds")} inputMode="numeric" value={maxOffset} onChange={(event) => setMaxOffset(event.target.value)} />
        <Switch label={t("Do not fix the frame rate")} checked={noFixFramerate} onChange={setNoFixFramerate} />
        <Switch label={t("Golden-section search")} help={t("Finds the frame-rate ratio more finely; slower.")} checked={gss} onChange={setGss} />
      </div>
    </Dialog>
  );
}

function TranslateDialog({ track, onClose }: { track: SubtitleTrack; onClose: () => void }) {
  const [language, setLanguage] = useState("");
  const translate = useAction(() => apiPost<SubtitleActionResult>(`/subtitle/track/${track.id}/translate`, { language }), {
    refresh: REFRESH,
    done: (result) => result.message,
    failed: t("The subtitle was not translated."),
    onDone: onClose,
  });
  return (
    <Dialog
      open
      title={t("Translate {languageName}", { languageName: track.languageName })}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={translate.isPending} disabled={!language} onClick={() => translate.mutate(undefined)}>
            {t("Translate")}
          </Button>
        </>
      }
    >
      <LanguagePicker label={t("Into")} value={language} onChange={setLanguage} />
    </Dialog>
  );
}

type Open =
  | { kind: "search" | "upload"; file: SubtitleFileOverview }
  | { kind: "content" | "mods" | "sync" | "translate" | "delete"; file: SubtitleFileOverview; track: SubtitleTrack };

function FileSubtitles({ file, onOpen }: { file: SubtitleFileOverview; onOpen: (open: Open) => void }) {
  const names = useLanguageNames();
  const searchNow = useAction(() => apiPost<Command>("/command", { name: "SubtitleSearchFile", body: { mediaFileId: file.mediaFileId } }), {
    refresh: ["command"],
    done: () => t("Searching subtitles for {label}", { label: file.label }),
    failed: t("The search was not started."),
  });
  const extract = useAction((track: SubtitleTrack) => apiPost<SubtitleActionResult>(`/subtitle/track/${track.id}/extract`), {
    refresh: REFRESH,
    done: (result) => result.message,
    failed: t("The track was not extracted."),
  });
  const textCodecs = ["subrip", "ass", "ssa", "webvtt", "mov_text", "text"];
  return (
    <li className={`${card} flex flex-col gap-3 p-4`}>
      <div className="flex flex-wrap items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="font-medium wrap-anywhere">{file.episodeTitle ? `${file.label} · ${file.episodeTitle}` : file.label}</p>
          <p className="text-xs text-ink-muted wrap-anywhere">{file.path}</p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button icon="search" busy={searchNow.isPending} onClick={() => searchNow.mutate(undefined)}>
            {t("Search")}
          </Button>
          <Button icon="more" onClick={() => onOpen({ kind: "search", file })}>
            {t("Manual search")}
          </Button>
          <Button icon="plus" onClick={() => onOpen({ kind: "upload", file })}>
            {t("Upload")}
          </Button>
        </div>
      </div>
      {file.missing.length > 0 ? (
        <p className="flex flex-wrap items-center gap-1.5 text-sm">
          <span className="text-ink-muted">{t("Missing:")}</span>
          {file.missing.map((key) => (
            <Badge key={key} tone="warn">
              {languageLabel(key, names)}
            </Badge>
          ))}
        </p>
      ) : null}
      {file.subtitles.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("No subtitle is known for this file.")}</p>
      ) : (
        <ul className="divide-y divide-line rounded-lg border border-line" aria-label={t("Subtitles of {label}", { label: file.label })}>
          {file.subtitles.map((track) => (
            <li key={track.id} className="flex flex-wrap items-center gap-2 px-3 py-2">
              <span className="min-w-0 flex-1">
                <span className="font-medium">{track.languageName}</span>{" "}
                <span className="text-sm text-ink-muted">
                  {track.embeddedTrack !== null ? t("embedded track {embeddedTrack} ({value})", { embeddedTrack: track.embeddedTrack, value: track.codec ?? "?" }) : (track.format ?? "").toUpperCase()}
                  {track.provider ? ` · ${track.provider}` : ""}
                  {track.path ? " " + t("· added {relative}", { relative: formatRelative(track.addedAt) }) : ""}
                </span>
              </span>
              {track.path ? (
                <span className="flex flex-wrap gap-1">
                  <IconButton icon="info" label={t("Show {languageName}", { languageName: track.languageName })} onClick={() => onOpen({ kind: "content", file, track })} />
                  <IconButton icon="edit" label={t("Modify {languageName}", { languageName: track.languageName })} onClick={() => onOpen({ kind: "mods", file, track })} />
                  <IconButton icon="refresh" label={t("Sync {languageName}", { languageName: track.languageName })} onClick={() => onOpen({ kind: "sync", file, track })} />
                  <IconButton icon="compass" label={t("Translate {languageName}", { languageName: track.languageName })} onClick={() => onOpen({ kind: "translate", file, track })} />
                  <IconButton icon="trash" label={t("Delete {languageName}", { languageName: track.languageName })} onClick={() => onOpen({ kind: "delete", file, track })} />
                </span>
              ) : textCodecs.includes(track.codec ?? "") ? (
                <Button icon="download" busy={extract.isPending && extract.variables?.id === track.id} onClick={() => extract.mutate(track)}>
                  {t("Extract")}
                </Button>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

/** The subtitles of a title's media files, for media types whose releases are films or episodes. */
export function TitleSubtitles({ titleId, mediaType }: { titleId: number; mediaType: string }) {
  const types = useQuery(releaseMediaTypesQuery());
  const kind = types.data?.find((type) => type.mediaType === mediaType)?.kind;
  if (kind !== "movie" && kind !== "episode") return null;
  return <SubtitlesPanel titleId={titleId} />;
}

function SubtitlesPanel({ titleId }: { titleId: number }) {
  const overview = useQuery(titleSubtitlesQuery(titleId));
  const [open, setOpen] = useState<Open | null>(null);
  const [several, setSeveral] = useState(false);
  const searchAll = useAction(() => apiPost<Command>("/command", { name: "SubtitleSearchTitle", body: { titleId } }), {
    refresh: ["command"],
    done: () => t("Searching for the missing subtitles"),
    failed: t("The search was not started."),
  });
  const index = useAction(() => apiPost<Command>("/command", { name: "SubtitleIndexTitle", body: { titleId } }), {
    refresh: ["command", "subtitle"],
    done: () => t("Looking at the subtitles on disk again"),
    failed: t("The subtitles were not looked at again."),
  });
  const remove = useAction((track: SubtitleTrack) => apiDelete<SubtitleActionResult>(`/subtitle/track/${track.id}`), {
    refresh: REFRESH,
    done: (result) => result.message,
    failed: t("The subtitle was not deleted."),
    onDone: () => setOpen(null),
  });
  const close = () => setOpen(null);
  return (
    <section aria-labelledby="title-subtitles" className="mb-8">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="title-subtitles" className="text-lg font-semibold">
          {t("Subtitles")}
        </h2>
        <div className="flex flex-wrap gap-2">
          <Button icon="search" busy={searchAll.isPending} onClick={() => searchAll.mutate(undefined)}>
            {t("Search all missing")}
          </Button>
          <Button icon="refresh" busy={index.isPending} onClick={() => index.mutate(undefined)}>
            {t("Look at disk again")}
          </Button>
          {overview.data && overview.data.files.some((file) => file.episode !== null) ? (
            <Button icon="plus" onClick={() => setSeveral(true)}>
              {t("Upload several")}
            </Button>
          ) : null}
        </div>
      </div>
      <QueryView query={overview} loading={t("Loading the subtitles")} failure={t("The subtitles could not be loaded.")} compact>
        {(data) => (
          <div className="flex flex-col gap-3">
            <ProfilePicker overview={data} />
            {data.files.length === 0 ? (
              <p className={`${card} p-4 text-sm text-ink-muted`}>{t("There is no media file to have subtitles yet.")}</p>
            ) : (
              <ul className="flex flex-col gap-3">
                {data.files.map((file) => (
                  <FileSubtitles key={file.mediaFileId} file={file} onOpen={setOpen} />
                ))}
              </ul>
            )}
          </div>
        )}
      </QueryView>
      {open?.kind === "search" ? <ManualSearch file={open.file} onClose={close} /> : null}
      {open?.kind === "upload" ? <Upload file={open.file} onClose={close} /> : null}
      {several && overview.data ? <UploadSeveral files={overview.data.files} onClose={() => setSeveral(false)} /> : null}
      {open?.kind === "content" ? <ContentDialog track={open.track} onClose={close} /> : null}
      {open?.kind === "mods" ? <ModsDialog track={open.track} onClose={close} /> : null}
      {open?.kind === "sync" ? <SyncDialog titleId={titleId} track={open.track} file={open.file} onClose={close} /> : null}
      {open?.kind === "translate" ? <TranslateDialog track={open.track} onClose={close} /> : null}
      <ConfirmDialog
        open={open?.kind === "delete"}
        title={t("Delete this subtitle?")}
        confirmLabel={t("Delete subtitle")}
        destructive
        busy={remove.isPending}
        onConfirm={() => open?.kind === "delete" && remove.mutate(open.track)}
        onClose={close}
      >
        {open?.kind === "delete" ? t("{value} is deleted from disk.", { value: open.track.path ?? "" }) : ""}
      </ConfirmDialog>
    </section>
  );
}
