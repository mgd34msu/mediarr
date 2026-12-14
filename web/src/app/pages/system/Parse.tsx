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

const none = <span className="text-ink-muted">none</span>;
const text = (value: string | null | undefined) => (value === null || value === undefined || value === "" ? none : value);
const num = (value: number | null | undefined) => (value === null || value === undefined ? none : String(value));
const yes = (value: boolean) => (value ? "Yes" : "No");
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
      title="Movie"
      rows={[
        ["Titles", list(movie.titles)],
        ["Original title", text(movie.originalTitle)],
        ["Year", num(movie.year)],
        ["Edition", text(movie.edition)],
        ["IMDb id", text(movie.imdbId)],
        ["TMDb id", num(movie.tmdbId)],
        ["Simple title", movie.simpleReleaseTitle],
      ]}
    />
  );
}

function EpisodeFacts({ episode }: { episode: ParsedEpisode }) {
  const kinds = [
    episode.fullSeason && "Full season",
    episode.isPartialSeason && "Partial season",
    episode.isMultiSeason && "Several seasons",
    episode.isSeasonExtra && "Season extra",
    episode.isSplitEpisode && "Split episode",
    episode.isMiniSeries && "Mini-series",
    episode.special && "Special",
  ].filter((value): value is string => typeof value === "string");
  return (
    <Facts
      title="Episodes"
      rows={[
        ["Series", episode.seriesTitle],
        ["Series year", num(episode.seriesTitleInfo.year)],
        ["Season", String(episode.seasonNumber)],
        ["Episodes", list(episode.episodeNumbers)],
        ["Absolute numbers", list(episode.absoluteEpisodeNumbers)],
        ["Special absolute numbers", list(episode.specialAbsoluteEpisodeNumbers)],
        ["Air date", text(episode.airDate)],
        ["Daily part", num(episode.dailyPart)],
        ["Season part", episode.seasonPart === 0 ? none : String(episode.seasonPart)],
        ["Release is", <Pills key="kinds" values={kinds} />],
      ]}
    />
  );
}

function AlbumFacts({ album }: { album: ParsedAlbum }) {
  return (
    <Facts
      title="Album"
      rows={[
        ["Artist", album.artistName],
        ["Album", album.discography ? none : album.albumTitle],
        ["Discography", album.discography ? `Yes${album.discographyStart || album.discographyEnd ? `, ${album.discographyStart ?? "…"} to ${album.discographyEnd ?? "…"}` : ""}` : "No"],
        ["Release date", text(album.releaseDate)],
        ["Release year", num(album.releaseYear)],
        ["Version", text(album.releaseVersion)],
      ]}
    />
  );
}

function DetailFacts({ details }: { details: ReleaseDetails }) {
  return (
    <Facts
      title="Details"
      rows={[
        ["Video codec", text(details.videoCodec)],
        ["Bit depth", num(details.videoBitDepth)],
        ["HDR", <Pills key="hdr" values={details.hdr} />],
        ["Audio codec", text(details.audioCodec)],
        ["Audio channels", text(details.audioChannels)],
        ["Audio features", <Pills key="audio" values={details.audioFeatures} />],
        ["Streaming service", text(details.streamingService)],
        ["Flags", <Pills key="flags" values={details.flags} />],
        ["Hardcoded subtitles", text(details.hardcodedSubs)],
        ["Sample", yes(details.sample)],
        ["Full disc", yes(details.rawDisk)],
        ["Scene naming", yes(details.scene)],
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
          The title was not understood as a release of this media type. What could be read from it is below.
        </p>
      )}
      <div className="grid gap-4 lg:grid-cols-2">
        <Facts
          title="Quality"
          rows={[
            ["Quality", <strong key="q">{quality.quality.name}</strong>],
            ["Source", quality.quality.source],
            ["Resolution", quality.quality.resolution === 0 ? none : `${quality.quality.resolution}p`],
            ["Modifier", quality.quality.modifier === "none" ? none : quality.quality.modifier],
            ["Version", String(revision.version)],
            ["Real", String(revision.real)],
            ["Repack", yes(revision.isRepack)],
            ["Read from", `source ${quality.sourceDetection}, resolution ${quality.resolutionDetection}`],
          ]}
        />
        <Facts
          title="Release"
          rows={[
            ["Languages", <Pills key="languages" values={parsed.languages.map((language) => language.name)} />],
            ["Release group", text(parsed.releaseGroup)],
            ["Release hash", text(parsed.releaseHash)],
            [
              "Custom formats",
              <span key="formats" className="flex flex-col gap-1">
                <Pills values={result.customFormats.map((format) => format.name)} />
                <span className={cn("text-ink-muted", result.customFormatScore > 0 && "text-ok", result.customFormatScore < 0 && "text-danger")}>
                  Score {result.customFormatScore}
                  {result.profileId === null ? " (there is no quality profile to score with)" : ""}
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
    if (trimmed !== "") setAsked({ mediaType, title: trimmed, profileId });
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
          <SelectField label="Score with" value={profileId} onChange={(event) => setProfileId(event.target.value)}>
            <option value="">The first quality profile</option>
            {(profiles.data ?? []).map((profile) => (
              <option key={profile.id} value={String(profile.id)}>
                {profile.name}
              </option>
            ))}
          </SelectField>
        </div>
        <TextField
          label="Release title"
          help="As an indexer or a download client names it."
          value={title}
          onChange={(event) => setTitle(event.target.value)}
          autoComplete="off"
          spellCheck={false}
          maxLength={1000}
        />
        <div className="flex justify-end">
          <Button variant="primary" type="submit" icon="search" busy={result.isFetching} disabled={title.trim() === ""}>
            Parse
          </Button>
        </div>
      </form>
      {asked === null ? (
        <EmptyState icon="search" title="Nothing parsed yet">
          Enter a release title to see what Mediarr reads from it: quality, languages, group, what it is of and the custom formats it matches.
        </EmptyState>
      ) : (
        <QueryView query={result} loading="Reading the title" failure="The title could not be read.">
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
    <QueryView query={types} loading="Loading the media types" failure="The media types could not be loaded.">
      {(list) => {
        const type = list.find((candidate) => candidate.mediaType === chosen) ?? list[0];
        if (!type) return <EmptyState icon="library" title="No media type has releases" />;
        return <ParseForm mediaType={type.mediaType} onMediaType={setChosen} types={list} />;
      }}
    </QueryView>
  );
}
