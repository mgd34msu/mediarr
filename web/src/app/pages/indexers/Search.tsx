import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { apiPost, urlBase } from "@/lib/api";
import { formatBytes } from "@/lib/format";
import {
  categoriesQuery,
  categoryNames,
  DETAILS_OF,
  detailProblem,
  FLAG_LABEL,
  indexersQuery,
  NO_DETAILS,
  NUMERIC_DETAILS,
  PROTOCOL_LABEL,
  type ReleaseResource,
  releaseAge,
  type SearchDetails,
  type SearchType,
  type SearchView,
  searchQuery,
} from "@/lib/indexers";
import type { SearchGrabOutcome } from "@/lib/api-types";
import type { GrabResult } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column } from "@/ui/DataList";
import { Badge, Banner, EmptyState, ErrorState, Loading } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { t, tn } from "@/lib/i18n";
import { VirtualDataList } from "@/ui/VirtualDataList";

const DETAIL_LABEL: Record<
  keyof SearchDetails,
  { label: string; placeholder?: string }
> = {
  imdbId: { label: t("IMDb id"), placeholder: "tt0111161" },
  tmdbId: { label: t("TMDB id") },
  tvdbId: { label: t("TVDB id") },
  year: { label: t("Year") },
  season: { label: t("Season") },
  episode: {
    label: t("Episode"),
    placeholder: t("Number, or a date for daily shows"),
  },
  artist: { label: t("Artist") },
  album: { label: t("Album") },
  author: { label: t("Author") },
  title: { label: t("Book title") },
};

/** Seeders and leechers of a torrent; leechers worked out from the peers when not given. */
function peersOf(release: ReleaseResource): string {
  const seeders = release.seeders ?? null;
  const leechers =
    release.leechers ??
    (release.peers !== null && release.peers !== undefined && seeders !== null
      ? Math.max(0, release.peers - seeders)
      : null);
  return `${seeders ?? "?"} / ${leechers ?? "?"}`;
}

/** Sends a release to a download client, chosen by protocol and priority. */
function GrabButton({ release }: { release: ReleaseResource }) {
  const grab = useAction(
    () => apiPost<GrabResult>("/search/grab", { release }),
    {
      refresh: ["queue"],
      done: (result) =>
        t("{value} was sent to {downloadClient}", {
          value: release.title ?? t("The release"),
          downloadClient: result.downloadClient,
        }),
      failed: t("The release was not sent to a download client."),
    },
  );
  return (
    <IconButton
      icon="plus"
      label={t("Send {value} to a download client", {
        value: release.title ?? t("the release"),
      })}
      busy={grab.isPending}
      onClick={() => grab.mutate(undefined)}
    />
  );
}

function Flags({ release }: { release: ReleaseResource }) {
  const flags = release.indexerFlags;
  if (flags.length === 0) return null;
  return (
    <span className="inline-flex flex-wrap gap-1 max-md:justify-end">
      {flags.map((flag) => (
        <Badge
          key={flag}
          tone={
            flag === "freeleech" || flag === "doubleupload"
              ? "ok"
              : flag === "internal" || flag === "exclusive"
                ? "accent"
                : "neutral"
          }
        >
          {FLAG_LABEL[flag] ?? flag}
        </Badge>
      ))}
    </span>
  );
}

const TYPES: { value: SearchType; label: string }[] = [
  { value: "search", label: t("Anything") },
  { value: "tvsearch", label: t("TV") },
  { value: "movie", label: t("Movies") },
  { value: "music", label: t("Music") },
  { value: "book", label: t("Books") },
];

/**
 * The ways to a release's file. The server's own address of it stands for the file address the
 * indexer gave or, without one, for the magnet link. A magnet link is opened directly: a
 * browser that is asked to download an address does nothing when it leads to one.
 */
function linksOf(release: ReleaseResource): {
  file: string | undefined;
  magnet: string | undefined;
} {
  const isMagnet = (link: string | null | undefined): link is string =>
    /^magnet:/i.test(link ?? "");
  const given = release.downloadUrl ?? release.magnetUrl;
  return {
    file:
      release.proxiedDownloadUrl && !isMagnet(given)
        ? `${urlBase()}/api/v1/${release.proxiedDownloadUrl.replace(/^\/+/, "")}`
        : undefined,
    magnet: [release.magnetUrl, release.downloadUrl].find(isMagnet),
  };
}

function ReleaseLinks({ release }: { release: ReleaseResource }) {
  const { file, magnet } = linksOf(release);
  const look =
    "inline-flex size-11 items-center justify-center rounded-lg text-ink-muted hover:bg-canvas hover:text-ink";
  if (!file && !magnet) return <Badge>{t("No link")}</Badge>;
  return (
    <>
      {file ? (
        // Some sites answer a file's address with a magnet link after all, which only a
        // plain link hands on. It opens beside this page, so that a refusal does not take the
        // place of the results; the browser closes the tab again when it gets a file.
        <a
          href={file}
          target="_blank"
          rel="noreferrer noopener"
          className={look}
          aria-label={t("Download {value}", {
            value: release.title ?? t("the release"),
          })}
          title={t("Download")}
        >
          <Icon name="download" className="size-5" />
        </a>
      ) : null}
      {magnet ? (
        <a
          href={magnet}
          className={look}
          aria-label={t("Open the magnet link of {value}", {
            value: release.title ?? t("the release"),
          })}
          title={t("Magnet link")}
        >
          <svg
            viewBox="0 0 24 24"
            className="size-5"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
          >
            <path d="M5 4h4v8a3 3 0 0 0 6 0V4h4v8a7 7 0 0 1-14 0zM5 8h4M15 8h4" />
          </svg>
        </a>
      ) : null}
    </>
  );
}

type Sort = "seeders" | "age" | "size" | "title";

function sorted(list: ReleaseResource[], sort: Sort): ReleaseResource[] {
  const copy = [...list];
  switch (sort) {
    case "seeders":
      return copy.sort((a, b) => (b.seeders ?? -1) - (a.seeders ?? -1));
    case "age":
      return copy.sort((a, b) => a.ageHours - b.ageHours);
    case "size":
      return copy.sort((a, b) => (b.size ?? 0) - (a.size ?? 0));
    case "title":
      return copy.sort((a, b) => (a.title ?? "").localeCompare(b.title ?? ""));
  }
}

const keyOf = (release: ReleaseResource) =>
  `${release.indexerId}:${release.guid ?? release.title ?? ""}`;

const NONE: ReadonlySet<string | number> = new Set();

function Results({ view }: { view: SearchView }) {
  const results = useQuery(searchQuery(view));
  const [sort, setSort] = useState<Sort>("seeders");
  // What is ticked belongs to the search it was ticked in.
  const [ticked, setTicked] = useState({ view, keys: NONE });
  const selected = ticked.view === view ? ticked.keys : NONE;
  const grabAll = useAction(
    ({ releases }: { view: SearchView; releases: ReleaseResource[] }) =>
      apiPost<SearchGrabOutcome[]>("/search/grab/bulk", { releases }),
    {
      refresh: ["queue"],
      done: (outcomes) => {
        const sent = outcomes.filter((outcome) => outcome.grab).length;
        return sent === 0
          ? undefined
          : tn(
              "One release was sent to a download client",
              "{count} releases were sent to a download client",
              sent,
            );
      },
      failed: t("The releases were not sent to a download client."),
      // Only those that were not sent stay ticked, to be tried again. The server answers in
      // the order it was asked in.
      onDone: (outcomes, asked) =>
        setTicked({
          view: asked.view,
          keys: new Set(
            asked.releases
              .filter((_, index) => !outcomes[index]?.grab)
              .map(keyOf),
          ),
        }),
    },
  );
  const notSent =
    grabAll.variables?.view === view
      ? (grabAll.data ?? []).filter((outcome) => outcome.error)
      : [];
  if (results.isPending) return <Loading label={t("Searching the indexers")} />;
  if (results.isError)
    return (
      <ErrorState
        title={t("The search could not be made.")}
        error={results.error}
        onRetry={() => void results.refetch()}
      />
    );
  const failures = results.data.indexers.filter((outcome) => outcome.error);
  // Not asked at all: turned off, over a limit, resting after failures, or unable to search by
  // what was asked for. Most of a long list can be that, so they are listed by the reason.
  const skipped = results.data.indexers.filter(
    (outcome) => outcome.skipped && !outcome.error,
  );
  const reasons = new Map<string, string[]>();
  for (const { skipped: reason, indexer } of skipped)
    if (reason) reasons.set(reason, [...(reasons.get(reason) ?? []), indexer]);
  const asked = results.data.indexers.length - skipped.length;
  const rows = sorted(results.data.releases, sort);
  const picked = rows.filter((release) => selected.has(keyOf(release)));
  const bothLinks = rows.some((release) => {
    const { file, magnet } = linksOf(release);
    return file !== undefined && magnet !== undefined;
  });
  // The widths leave the buttons at the end of a row in view without scrolling sideways,
  // where the page has its full width.
  const columns: Column<ReleaseResource>[] = [
    {
      id: "title",
      header: t("Release"),
      primary: true,
      cell: (release) =>
        release.infoUrl ? (
          <a
            href={release.infoUrl}
            target="_blank"
            rel="noreferrer noopener"
            className="text-accent underline-offset-2 hover:underline"
          >
            {release.title}
          </a>
        ) : (
          release.title
        ),
    },
    {
      id: "indexer",
      header: t("Indexer"),
      width: "7rem",
      cell: (release) => release.indexer,
    },
    {
      id: "age",
      header: t("Age"),
      width: "5.5rem",
      cell: (release) => releaseAge(release.ageHours),
    },
    {
      id: "size",
      header: t("Size"),
      width: "5.5rem",
      align: "end",
      cell: (release) =>
        release.size ? formatBytes(release.size) : t("unknown"),
    },
    {
      id: "peers",
      header: t("Seeders / leechers"),
      width: "6.5rem",
      align: "end",
      cell: (release) =>
        release.protocol === "torrent"
          ? peersOf(release)
          : PROTOCOL_LABEL.usenet,
    },
    {
      id: "grabs",
      header: t("Grabs"),
      width: "4.5rem",
      align: "end",
      cell: (release) => release.grabs ?? "",
      wideOnly: true,
    },
    {
      id: "flags",
      header: t("Flags"),
      width: "7rem",
      cell: (release) => <Flags release={release} />,
    },
    {
      id: "categories",
      header: t("Categories"),
      width: "6.25rem",
      cell: (release) => categoryNames(release),
      wideOnly: true,
    },
  ];
  return (
    <div className="flex flex-col gap-3">
      {failures.length > 0 ? (
        <Banner
          tone="warn"
          title={
            failures.length === 1
              ? t("One indexer could not be searched")
              : t("{length} indexers could not be searched", {
                  length: failures.length,
                })
          }
        >
          <ul>
            {failures.map((outcome) => (
              <li key={outcome.indexerId}>
                {outcome.indexer}: {outcome.error}
              </li>
            ))}
          </ul>
        </Banner>
      ) : null}
      {notSent.length > 0 ? (
        <Banner
          tone="danger"
          title={tn(
            "One release was not sent to a download client",
            "{count} releases were not sent to a download client",
            notSent.length,
          )}
        >
          <ul>
            {notSent.map((outcome, index) => (
              <li key={index} className="wrap-anywhere">
                {outcome.title}: {outcome.error}
              </li>
            ))}
          </ul>
        </Banner>
      ) : null}
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div className="min-w-0 text-sm text-ink-muted">
          <p aria-live="polite">
            {tn("One release", "{count} releases", results.data.releases.length)}{" "}
            {tn("from one indexer", "from {count} indexers", asked)}
          </p>
          {skipped.length > 0 ? (
            <>
              <p className="mt-1">
                {tn(
                  "One indexer was left out of this search",
                  "{count} indexers were left out of this search",
                  skipped.length,
                )}
              </p>
              <ul className="list-disc ps-5 wrap-anywhere">
                {[...reasons].map(([reason, names]) => (
                  <li key={reason}>
                    {names.join(", ")}: {reason}
                  </li>
                ))}
              </ul>
            </>
          ) : null}
        </div>
        <div className="flex flex-wrap items-end gap-3">
          {picked.length > 0 ? (
            <Button
              variant="primary"
              icon="plus"
              busy={grabAll.isPending}
              onClick={() => grabAll.mutate({ view, releases: picked })}
            >
              {tn(
                "Send the selected release to a download client",
                "Send {count} selected releases to a download client",
                picked.length,
              )}
            </Button>
          ) : null}
          <div className="w-48">
            <SelectField
              label={t("Sort by")}
              value={sort}
              onChange={(event) => setSort(event.target.value as Sort)}
            >
              <option value="seeders">{t("Seeders")}</option>
              <option value="age">{t("Newest")}</option>
              <option value="size">{t("Largest")}</option>
              <option value="title">{t("Title")}</option>
            </SelectField>
          </div>
        </div>
      </div>
      {asked === 0 ? (
        <EmptyState icon="search" title={t("No indexer was searched")}>
          {skipped.length > 0
            ? t(
                "Every indexer of this search was left out, for the reasons above. Releases may exist all the same.",
              )
            : t("No enabled indexer takes part in this search.")}
        </EmptyState>
      ) : results.data.releases.length === 0 ? (
        <EmptyState icon="search" title={t("Nothing found")}>
          {t("No indexer had a release for this search.")}
        </EmptyState>
      ) : (
        <VirtualDataList
          label={t("Releases")}
          columns={columns}
          count={rows.length}
          rowAt={(index) => rows[index]}
          resetKey={sort}
          actionsWidth={bothLinks ? "9.75rem" : "7rem"}
          rowKey={keyOf}
          selection={{
            selected,
            onChange: (keys) => setTicked({ view, keys }),
            label: (release) =>
              t("Select {title}", { title: release.title ?? "" }),
          }}
          actions={(release) => (
            <span className="inline-flex items-center">
              <GrabButton release={release} />
              <ReleaseLinks release={release} />
            </span>
          )}
        />
      )}
    </div>
  );
}

export function SearchPage() {
  const indexers = useQuery(indexersQuery());
  const categories = useQuery(categoriesQuery());
  const [text, setText] = useState("");
  const [type, setType] = useState<SearchType>("search");
  const [details, setDetails] = useState<SearchDetails>(NO_DETAILS);
  const [category, setCategory] = useState("");
  const [indexer, setIndexer] = useState("");
  const [protocol, setProtocol] = useState<"" | "usenet" | "torrent">("");
  const [view, setView] = useState<SearchView | null>(null);
  const queryClient = useQueryClient();
  const keys = DETAILS_OF[type];
  const problems = new Map(
    keys
      .map((key) => [key, detailProblem(key, details[key])] as const)
      .filter(
        (entry): entry is [keyof SearchDetails, string] =>
          entry[1] !== undefined,
      ),
  );
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problems.size > 0) return;
    // Only what the kind of search takes is sent; what was typed for another kind stays in the form.
    const sent: SearchDetails = { ...NO_DETAILS };
    for (const key of keys) sent[key] = details[key].trim();
    const next: SearchView = {
      query: text.trim(),
      type,
      details: sent,
      categories: category ? [Number(category)] : [],
      indexers: indexer ? [Number(indexer)] : [],
      protocol: protocol === "" ? null : protocol,
    };
    // Every press asks the indexers: the answer kept from the last time the same was asked
    // is thrown away, unless it is on its way right now.
    const { queryKey } = searchQuery(next);
    if (queryClient.isFetching({ queryKey, exact: true }) === 0)
      void queryClient.resetQueries({ queryKey, exact: true });
    setView(next);
  };
  const enabled = (indexers.data ?? []).filter((item) => item.enable);
  const offered = enabled.filter(
    (item) => protocol === "" || item.protocol === protocol,
  );
  return (
    <div className="flex flex-col gap-4">
      <form
        role="search"
        aria-label={t("Search the indexers")}
        onSubmit={submit}
        className="flex flex-col gap-3"
        noValidate
      >
        <div className="grid gap-3 sm:grid-cols-2 lg:grid-cols-[2fr_1fr_1fr_1fr_1fr_auto] lg:items-end">
          <TextField
            label={t("Search for")}
            type="search"
            value={text}
            onChange={(event) => setText(event.target.value)}
            enterKeyHint="search"
            autoComplete="off"
          />
          <SelectField
            label={t("Kind")}
            value={type}
            onChange={(event) => setType(event.target.value as SearchType)}
          >
            {TYPES.map((item) => (
              <option key={item.value} value={item.value}>
                {item.label}
              </option>
            ))}
          </SelectField>
          <SelectField
            label={t("Category")}
            value={category}
            onChange={(event) => setCategory(event.target.value)}
          >
            <option value="">{t("All")}</option>
            {(categories.data ?? []).map((parent) => (
              <optgroup key={parent.id} label={parent.name}>
                <option value={parent.id}>
                  {t("{name}, all", { name: parent.name })}
                </option>
                {(parent.subCategories ?? []).map((child) => (
                  <option key={child.id} value={child.id}>
                    {child.name}
                  </option>
                ))}
              </optgroup>
            ))}
          </SelectField>
          <SelectField
            label={t("Usenet or torrent")}
            value={protocol}
            onChange={(event) => {
              const next =
                event.target.value === "usenet" ||
                event.target.value === "torrent"
                  ? event.target.value
                  : "";
              setProtocol(next);
              // An indexer of the other kind is no longer one to pick.
              if (
                next !== "" &&
                enabled.find((item) => String(item.id) === indexer)
                  ?.protocol !== next
              )
                setIndexer("");
            }}
          >
            <option value="">{t("Both")}</option>
            <option value="usenet">{t("Usenet (NZB)")}</option>
            <option value="torrent">{t("Torrent")}</option>
          </SelectField>
          <SelectField
            label={t("Indexer")}
            value={indexer}
            onChange={(event) => setIndexer(event.target.value)}
          >
            <option value="">{t("Every enabled indexer")}</option>
            {offered.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </SelectField>
          <Button
            variant="primary"
            icon="search"
            type="submit"
            disabled={problems.size > 0}
          >
            {t("Search")}
          </Button>
        </div>
        {keys.length > 0 ? (
          <fieldset className="grid gap-3 sm:grid-cols-2 lg:grid-cols-5">
            <legend className="mb-2 text-sm text-ink-muted">
              {t(
                "Narrow the search; indexers that cannot search by a detail given here are asked by the text alone.",
              )}
            </legend>
            {keys.map((key) => (
              <TextField
                key={key}
                label={DETAIL_LABEL[key].label}
                placeholder={DETAIL_LABEL[key].placeholder}
                inputMode={NUMERIC_DETAILS.has(key) ? "numeric" : undefined}
                value={details[key]}
                error={problems.get(key)}
                onChange={(event) =>
                  setDetails({ ...details, [key]: event.target.value })
                }
                autoComplete="off"
                autoCapitalize="none"
                enterKeyHint="search"
              />
            ))}
          </fieldset>
        ) : null}
      </form>
      {view ? (
        <Results view={view} />
      ) : indexers.data && enabled.length === 0 ? (
        <EmptyState icon="indexer" title={t("No indexer to search")}>
          {t("Add an indexer, or enable one, on the Indexers page first.")}
        </EmptyState>
      ) : (
        <EmptyState icon="search" title={t("Search every indexer at once")}>
          {t(
            "Leave the search empty to see what the indexers added most recently.",
          )}
        </EmptyState>
      )}
    </div>
  );
}
