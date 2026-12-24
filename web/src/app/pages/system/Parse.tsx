import { queryOptions, useQuery } from "@tanstack/react-query";
import { type FormEvent, type ReactNode, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { releaseMediaTypesQuery, ReleaseMediaTypeSelect } from "@/app/pages/releaseMediaTypes";
import { apiGet } from "@/lib/api";
import type { ParsedAlbum, ParsedEpisode, ParsedMovie, ParseResult, QualityProfile, ReleaseDetails } from "@/lib/api-types";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface p-4";

const profilesQuery = (mediaType: string) =>
  queryOptions({ queryKey: ["qualityProfile", "list", mediaType], queryFn: ({ signal }) => apiGet<QualityProfile[]>(`/qualityprofile?mediaType=${encodeURIComponent(mediaType)}`, signal) });

interface Asked {
  mediaType: string;
  title: string;
  profileId: string;
}

const parseQuery = (asked: Asked) =>
  queryOptions({
    queryKey: ["parse", asked],
    queryFn: ({ signal }) => {
      const query = new URLSearchParams({ mediaType: asked.mediaType, title: asked.title });
      if (asked.profileId) query.set("profileId", asked.profileId);
      return apiGet<ParseResult>(`/release/parse?${query.toString()}`, signal);
    },
    staleTime: Number.POSITIVE_INFINITY,
  });

function Facts({ title, rows }: { title: string; rows: [string, ReactNode][] }) {
  return (
    <section aria-label={title} className={card}>
      <h3 className="mb-3 font-semibold">{title}</h3>
      <dl className="grid grid-cols-[minmax(8rem,auto)_1fr] gap-x-4 gap-y-2 text-sm">
        {rows.map(([label, value]) => (
          <div key={label} className="contents">
            <dt className="text-ink-muted">{label}</dt>
            <dd className="wrap-anywhere">{value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

const none = <span className="text-ink-muted">{t("none")}</span>;
const text = (value: string | null | undefined) => (value === null || value === undefined || value === "" ? none : value);
const num = (value: number | null | undefined) => (value === null || value === undefined ? none : String(value));
const yes = (value: boolean) => (value ? t("Yes") : t("No"));
const list = (values: (string | number)[]) => (values.length === 0 ? none : values.join(", "));

function Pills({ values }: { values: string[] }) {
  if (values.length === 0) return none;
  return (
    <span className="flex flex-wrap gap-1">
      {values.map((value) => (
        <Badge key={value}>{value}</Badge>
      ))}
    </span>
  );
}

function MovieFacts({ movie }: { movie: ParsedMovie }) {
  return (
    <Facts
      title={t("Movie")}
      rows={[
        [t("Titles"), list(movie.titles)],
        [t("Original title"), text(movie.originalTitle)],
        [t("Year"), num(movie.year)],
        [t("Edition"), text(movie.edition)],
        [t("IMDb id"), text(movie.imdbId)],
        [t("TMDb id"), num(movie.tmdbId)],
        [t("Simple title"), movie.simpleReleaseTitle],
      ]}
    />
  );
}

function EpisodeFacts({ episode }: { episode: ParsedEpisode }) {
  const kinds = [
    episode.fullSeason && t("Full season"),
    episode.isPartialSeason && t("Partial season"),
    episode.isMultiSeason && t("Several seasons"),
    episode.isSeasonExtra && t("Season extra"),
    episode.isSplitEpisode && t("Split episode"),
    episode.isMiniSeries && t("Mini-series"),
    episode.special && t("Special"),
  ].filter((value): value is string => typeof value === "string");
  return (
    <Facts
      title={t("Episodes")}
      rows={[
        [t("Series"), episode.seriesTitle],
        [t("Series year"), num(episode.seriesTitleInfo.year)],
        [t("Season"), String(episode.seasonNumber)],
        [t("Episodes"), list(episode.episodeNumbers)],
        [t("Absolute numbers"), list(episode.absoluteEpisodeNumbers)],
        [t("Special absolute numbers"), list(episode.specialAbsoluteEpisodeNumbers)],
        [t("Air date"), text(episode.airDate)],
        [t("Daily part"), num(episode.dailyPart)],
        [t("Season part"), episode.seasonPart === 0 ? none : String(episode.seasonPart)],
        [t("Release is"), <Pills key="kinds" values={kinds} />],
      ]}
    />
  );
}

function AlbumFacts({ album }: { album: ParsedAlbum }) {
  return (
    <Facts
      title={t("Album")}
      rows={[
        [t("Artist"), album.artistName],
        [t("Album"), album.discography ? none : album.albumTitle],
        [t("Discography"), album.discography ? (album.discographyStart || album.discographyEnd ? t("Yes, {start} to {end}", { start: album.discographyStart ?? "…", end: album.discographyEnd ?? "…" }) : t("Yes")) : t("No")],
        [t("Release date"), text(album.releaseDate)],
        [t("Release year"), num(album.releaseYear)],
        [t("Version"), text(album.releaseVersion)],
      ]}
    />
  );
}

function DetailFacts({ details }: { details: ReleaseDetails }) {
  return (
    <Facts
      title={t("Details")}
      rows={[
        [t("Video codec"), text(details.videoCodec)],
        [t("Bit depth"), num(details.videoBitDepth)],
        [t("HDR"), <Pills key="hdr" values={details.hdr} />],
        [t("Audio codec"), text(details.audioCodec)],
        [t("Audio channels"), text(details.audioChannels)],
        [t("Audio features"), <Pills key="audio" values={details.audioFeatures} />],
        [t("Streaming service"), text(details.streamingService)],
        [t("Flags"), <Pills key="flags" values={details.flags} />],
        [t("Hardcoded subtitles"), text(details.hardcodedSubs)],
        [t("Sample"), yes(details.sample)],
        [t("Full disc"), yes(details.rawDisk)],
        [t("Scene naming"), yes(details.scene)],
      ]}
    />
  );
}

function Result({ result }: { result: ParseResult }) {
  const { parsed } = result;
  const quality = parsed.quality;
  const revision = quality.revision;
  const understood = parsed.movie || parsed.episode || parsed.album;
  return (
    <div className="flex flex-col gap-4">
      {understood ? null : (
        <p role="note" className="rounded-xl border border-warn/40 bg-warn/10 p-4 text-sm">
          {t("The title was not understood as a release of this media type. What could be read from it is below.")}
        </p>
      )}
      <div className="grid gap-4 lg:grid-cols-2">
        <Facts
          title={t("Quality")}
          rows={[
            [t("Quality"), <strong key="q">{quality.quality.name}</strong>],
            [t("Source"), quality.quality.source],
            [t("Resolution"), quality.quality.resolution === 0 ? none : `${quality.quality.resolution}p`],
            [t("Modifier"), quality.quality.modifier === "none" ? none : quality.quality.modifier],
            [t("Version"), String(revision.version)],
            [t("Real"), String(revision.real)],
            [t("Repack"), yes(revision.isRepack)],
            [t("Read from"), t("source {source}, resolution {resolution}", { source: quality.sourceDetection, resolution: quality.resolutionDetection })],
          ]}
        />
        <Facts
          title={t("Release")}
          rows={[
            [t("Languages"), <Pills key="languages" values={parsed.languages.map((language) => language.name)} />],
            [t("Release group"), text(parsed.releaseGroup)],
            [t("Release hash"), text(parsed.releaseHash)],
            [
              t("Custom formats"),
              <span key="formats" className="flex flex-col gap-1">
                <Pills values={result.customFormats.map((format) => format.name)} />
                <span className={cn("text-ink-muted", result.customFormatScore > 0 && "text-ok", result.customFormatScore < 0 && "text-danger")}>
                  {t("Score {customFormatScore}", { customFormatScore: result.customFormatScore })}
                  {result.profileId === null ? " " + t("(there is no quality profile to score with)") : ""}
                </span>
              </span>,
            ],
          ]}
        />
        {parsed.movie ? <MovieFacts movie={parsed.movie} /> : null}
        {parsed.episode ? <EpisodeFacts episode={parsed.episode} /> : null}
        {parsed.album ? <AlbumFacts album={parsed.album} /> : null}
        <DetailFacts details={parsed.details} />
      </div>
    </div>
  );
}

function ParseForm({ mediaType, onMediaType, types }: { mediaType: string; onMediaType: (mediaType: string) => void; types: Parameters<typeof ReleaseMediaTypeSelect>[0]["types"] }) {
  const [title, setTitle] = useState("");
  const [profileId, setProfileId] = useState("");
  const [asked, setAsked] = useState<Asked | null>(null);
  const profiles = useQuery(profilesQuery(mediaType));
  const result = useQuery({ ...parseQuery(asked ?? { mediaType, title: "", profileId: "" }), enabled: asked !== null });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    const trimmed = title.trim();
    if (trimmed === "") return;
    // The same question again is asked anew: the profile or the custom formats it is scored
    // with may have changed since.
    if (asked && asked.mediaType === mediaType && asked.title === trimmed && asked.profileId === profileId) void result.refetch();
    else setAsked({ mediaType, title: trimmed, profileId });
  };

  return (
    <div className="flex flex-col gap-6">
      <form onSubmit={submit} className={cn(card, "flex max-w-3xl flex-col gap-4")} noValidate>
        <div className="grid gap-4 sm:grid-cols-2">
          <ReleaseMediaTypeSelect
            types={types}
            value={mediaType}
            onChange={(next) => {
              setProfileId("");
              onMediaType(next);
            }}
          />
          <SelectField label={t("Score with")} value={profileId} onChange={(event) => setProfileId(event.target.value)}>
            <option value="">{t("The first quality profile")}</option>
            {(profiles.data ?? []).map((profile) => (
              <option key={profile.id} value={String(profile.id)}>
                {profile.name}
              </option>
            ))}
          </SelectField>
        </div>
        <TextField
          label={t("Release title")}
          help={t("As an indexer or a download client names it.")}
          value={title}
          onChange={(event) => setTitle(event.target.value)}
          autoComplete="off"
          spellCheck={false}
          maxLength={1000}
        />
        <div className="flex justify-end">
          <Button variant="primary" type="submit" icon="search" busy={result.isFetching} disabled={title.trim() === ""}>
            {t("Parse")}
          </Button>
        </div>
      </form>
      {asked === null ? (
        <EmptyState icon="search" title={t("Nothing parsed yet")}>
          {t("Enter a release title to see what Mediarr reads from it: quality, languages, group, what it is of and the custom formats it matches.")}
        </EmptyState>
      ) : (
        <QueryView query={result} loading={t("Reading the title")} failure={t("The title could not be read.")}>
          {(data) => <Result result={data} />}
        </QueryView>
      )}
    </div>
  );
}

/** Reads a release title the way the release pipeline does, to see why a release is taken or not. */
export function ParsePage() {
  const types = useQuery(releaseMediaTypesQuery());
  const [chosen, setChosen] = useState<string | undefined>(undefined);
  return (
    <QueryView query={types} loading={t("Loading the media types")} failure={t("The media types could not be loaded.")}>
      {(list) => {
        const type = list.find((candidate) => candidate.mediaType === chosen) ?? list[0];
        if (!type) return <EmptyState icon="library" title={t("No media type has releases")} />;
        return <ParseForm mediaType={type.mediaType} onMediaType={setChosen} types={list} />;
      }}
    </QueryView>
  );
}
