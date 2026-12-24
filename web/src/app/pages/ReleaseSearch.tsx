import { useMutation, useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { releaseMediaTypesQuery } from "@/app/pages/releaseMediaTypes";
import { apiPost } from "@/lib/api";
import type {
  AutomaticSearchResult,
  MediaReleaseKind,
  ReleaseSearchRequest,
  SearchedRelease,
} from "@/lib/api-types";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import type { GrabResult, Item, TitleDetail } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Badge, Banner, EmptyState, ErrorState } from "@/ui/feedback";
import { SelectField } from "@/ui/form";
import { t, tn } from "@/lib/i18n";
import { VirtualDataList } from "@/ui/VirtualDataList";

const two = (value: number | null) => String(value ?? 0).padStart(2, "0");

/** What can be searched for apart from the whole title: seasons and episodes, or albums. */
function targets(
  kind: MediaReleaseKind,
  items: Item[],
): { id: number; label: string; group: string }[] {
  if (kind === "episode") {
    const seasons = new Map(
      items
        .filter((item) => item.kind === "season")
        .map((season) => [season.id, season]),
    );
    const out: { id: number; label: string; group: string }[] = [];
    for (const season of [...seasons.values()].sort(
      (a, b) => (a.number ?? 0) - (b.number ?? 0),
    )) {
      const group =
        season.number === 0
          ? t("Specials")
          : t("Season {number}", { number: season.number ?? "?" });
      out.push({
        id: season.id,
        label: t("The whole of {group}", { group: group.toLowerCase() }),
        group,
      });
      const episodes = items
        .filter(
          (item) => item.kind === "episode" && item.parentId === season.id,
        )
        .sort((a, b) => (a.number ?? 0) - (b.number ?? 0));
      for (const episode of episodes) {
        out.push({
          id: episode.id,
          label: t("S{two}E{two2}{value}", {
            two: two(season.number),
            two2: two(episode.number),
            value: episode.name ? ` ${episode.name}` : "",
          }),
          group,
        });
      }
    }
    return out;
  }
  if (kind === "music") {
    return items
      .filter((item) => item.kind === "album")
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((album) => ({
        id: album.id,
        label: album.name,
        group: t("Albums"),
      }));
  }
  return [];
}

function Status({ release }: { release: SearchedRelease }) {
  if (release.approved) return <Badge tone="ok">{t("Approved")}</Badge>;
  if (release.temporarilyRejected)
    return <Badge tone="warn">{t("Not yet")}</Badge>;
  return <Badge tone="danger">{t("Rejected")}</Badge>;
}

function TitleCell({ release }: { release: SearchedRelease }) {
  const { candidate, rejections } = release.decision;
  const title = candidate.release.title ?? candidate.parsed.releaseTitle;
  return (
    <div className="flex flex-col gap-1">
      {candidate.release.infoUrl ? (
        <a
          href={candidate.release.infoUrl}
          target="_blank"
          rel="noreferrer noopener"
          className="underline-offset-4 hover:underline"
        >
          {title}
        </a>
      ) : (
        <span>{title}</span>
      )}
      {rejections.length > 0 ? (
        <details className="text-xs font-normal text-ink-muted">
          <summary className="cursor-pointer">
            {tn(
              "One reason it is not taken",
              "{count} reasons it is not taken",
              rejections.length,
            )}
          </summary>
          <ul className="mt-1 list-disc ps-5">
            {rejections.map((rejection) => (
              <li
                key={`${rejection.spec}:${rejection.reason}`}
                className={
                  rejection.kind === "temporary" ? "text-warn" : "text-danger"
                }
              >
                {rejection.reason}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </div>
  );
}

function Formats({ release }: { release: SearchedRelease }) {
  const { formats, formatScore } = release.decision.candidate;
  return (
    <span className="flex flex-wrap items-center gap-1">
      {formats.map((format) => (
        <Badge key={format.id}>{format.name}</Badge>
      ))}
      <span
        className={cn(
          "text-xs",
          formatScore > 0
            ? "text-ok"
            : formatScore < 0
              ? "text-danger"
              : "text-ink-muted",
        )}
      >
        {formatScore > 0 ? `+${formatScore}` : formatScore}
      </span>
    </span>
  );
}

function Peers({ release }: { release: SearchedRelease }) {
  const { candidate } = release.decision;
  if (candidate.protocol !== "torrent")
    return <span className="text-ink-muted">{t("Usenet")}</span>;
  const seeders = candidate.release.seeders;
  const peers = candidate.release.peers;
  return (
    <span className={seeders === 0 ? "text-danger" : undefined}>
      {seeders ?? "?"} / {peers ?? "?"}
    </span>
  );
}

function Results({
  releases,
  onGrab,
  grabbing,
}: {
  releases: SearchedRelease[];
  onGrab: (release: SearchedRelease) => void;
  grabbing: string | undefined;
}) {
  const [showRejected, setShowRejected] = useState(false);
  const approved = releases.filter((release) => release.approved).length;
  const shown = showRejected
    ? releases
    : releases.filter(
        (release) => release.approved || release.temporarilyRejected,
      );
  if (releases.length === 0) {
    return (
      <EmptyState icon="search" title={t("No releases found")}>
        {t("The indexers returned nothing for this search.")}
      </EmptyState>
    );
  }
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-sm text-ink-muted">
          {t("{length} found, {approved} approved. Best first.", {
            length: releases.length,
            approved,
          })}
        </p>
        <label className="flex min-h-11 cursor-pointer items-center gap-2 text-sm">
          <input
            type="checkbox"
            checked={showRejected}
            onChange={(event) => setShowRejected(event.target.checked)}
            className="size-5 accent-(--color-accent)"
          />
          {t("Show rejected releases")}
        </label>
      </div>
      {shown.length === 0 ? (
        <p className="text-sm text-ink-muted">
          {t("Every release was rejected. Show them to see why.")}
        </p>
      ) : (
        <VirtualDataList
          label={t("Releases found")}
          count={shown.length}
          rowAt={(index) => shown[index]}
          resetKey={showRejected ? "all" : "approved"}
          actionsWidth="8rem"
          rowKey={(release) => release.key}
          columns={[
            {
              id: "title",
              header: t("Release"),
              primary: true,
              cell: (release) => <TitleCell release={release} />,
            },
            {
              id: "status",
              header: t("Status"),
              width: "8rem",
              cell: (release) => <Status release={release} />,
            },
            {
              id: "indexer",
              header: t("Indexer"),
              width: "8rem",
              cell: (release) => release.decision.candidate.indexer.name,
            },
            {
              id: "age",
              header: t("Age"),
              width: "6rem",
              wideOnly: true,
              cell: (release) => {
                const date = release.decision.candidate.release.publishDate;
                return date ? (
                  <time dateTime={date} title={formatDateTime(date)}>
                    {formatRelative(date)}
                  </time>
                ) : (
                  <span className="text-ink-muted">{t("unknown")}</span>
                );
              },
            },
            {
              id: "size",
              header: t("Size"),
              width: "6rem",
              align: "end",
              cell: (release) => {
                const size = release.decision.candidate.release.size;
                return size === null || size === undefined ? (
                  <span className="text-ink-muted">{t("unknown")}</span>
                ) : (
                  formatBytes(size)
                );
              },
            },
            {
              id: "quality",
              header: t("Quality"),
              width: "8rem",
              cell: (release) =>
                release.decision.candidate.parsed.quality.quality.name,
            },
            {
              id: "languages",
              header: t("Languages"),
              width: "8rem",
              wideOnly: true,
              cell: (release) =>
                release.decision.candidate.languages
                  .map((language) => language.name)
                  .join(", ") || (
                  <span className="text-ink-muted">{t("unknown")}</span>
                ),
            },
            {
              id: "formats",
              header: t("Custom formats"),
              width: "10rem",
              wideOnly: true,
              cell: (release) => <Formats release={release} />,
            },
            {
              id: "peers",
              header: t("Peers"),
              width: "6rem",
              wideOnly: true,
              cell: (release) => <Peers release={release} />,
            },
          ]}
          actions={(release) => (
            <Button
              variant={release.approved ? "primary" : "secondary"}
              icon="download"
              busy={grabbing === release.key}
              onClick={() => onGrab(release)}
              aria-label={t("Grab {value}", {
                value:
                  release.decision.candidate.release.title ??
                  release.decision.candidate.parsed.releaseTitle,
              })}
            >
              {t("Grab")}
            </Button>
          )}
        />
      )}
    </div>
  );
}

function AutomaticOutcome({ result }: { result: AutomaticSearchResult }) {
  const tone =
    result.grabbed.length > 0
      ? "ok"
      : result.failed.length > 0
        ? "danger"
        : "warn";
  const title =
    result.grabbed.length > 0
      ? tn(
          "One release was sent to a download client",
          "{count} releases were sent to a download client",
          result.grabbed.length,
        )
      : result.failed.length > 0
        ? t("Approved releases could not be sent to a download client")
        : result.found === 0
          ? t("The indexers found nothing")
          : t("No release was good enough to grab");
  return (
    <Banner tone={tone} title={title}>
      <p>
        {t("{found} found, {approved} approved.", {
          found: result.found,
          approved: result.approved,
        })}
      </p>
      {result.grabbed.length > 0 ? (
        <ul className="mt-1 list-disc ps-5">
          {result.grabbed.map((name) => (
            <li key={name} className="wrap-anywhere">
              {name}
            </li>
          ))}
        </ul>
      ) : null}
      {result.failed.length > 0 ? (
        <ul className="mt-1 list-disc ps-5 text-danger">
          {result.failed.map((line) => (
            <li key={line} className="wrap-anywhere">
              {line}
            </li>
          ))}
        </ul>
      ) : null}
    </Banner>
  );
}

/** How many episodes of a season are searched for one by one for a list a person waits for. */
const MOST_ONE_BY_ONE = 25;

/** A value of the data of a title or an item, when it is text. */
function textOf(data: unknown, key: string): string {
  const value = (data as Record<string, unknown> | null)?.[key];
  return typeof value === "string" ? value : "";
}

/**
 * Whether a list of releases leaves episodes out. Specials and anime are searched for one by
 * one, so a season of many of them is not covered as a whole.
 */
function isCut(
  title: TitleDetail,
  seasonId: number | undefined,
  versionId: number | undefined,
): boolean {
  const anime = textOf(title.data, "seriesType") === "anime";
  return title.items.some((season) => {
    if (season.kind !== "season" || !(anime || season.number === 0)) return false;
    if (seasonId !== undefined && season.id !== seasonId) return false;
    const covered = title.items.filter((item) => {
      if (item.kind !== "episode" || item.parentId !== season.id) return false;
      const aired = textOf(item.data, "airDateUtc");
      if (aired !== "" && Date.parse(aired) > Date.now()) return false;
      // Without a season chosen, the search is for what the version monitors.
      return (
        seasonId !== undefined ||
        (versionId !== undefined && item.monitoredIn.includes(versionId))
      );
    });
    return covered.length > MOST_ONE_BY_ONE;
  });
}

/** Searching the indexers for releases of a title, or of some of it, and grabbing them. */
/** The search for releases of a title, or of one of its items when `itemId` is given. */
export function ReleaseSearch({
  title,
  itemId,
}: {
  title: TitleDetail;
  itemId?: number;
}) {
  const types = useQuery(releaseMediaTypesQuery());
  const releaseType = types.data?.find(
    (type) => type.mediaType === title.mediaType,
  );
  if (!releaseType) return null;
  return (
    <SearchPanel title={title} kind={releaseType.kind} initialItem={itemId} />
  );
}

function SearchPanel({
  title,
  kind,
  initialItem,
}: {
  title: TitleDetail;
  kind: MediaReleaseKind;
  initialItem: number | undefined;
}) {
  const [versionId, setVersionId] = useState<number | undefined>(
    title.versions[0]?.id,
  );
  const [itemId, setItemId] = useState(
    initialItem === undefined ? "" : String(initialItem),
  );
  const [protocol, setProtocol] = useState<"" | "usenet" | "torrent">("");
  const choices = useMemo(
    () => targets(kind, title.items),
    [kind, title.items],
  );
  const groups = useMemo(
    () => [...new Set(choices.map((choice) => choice.group))],
    [choices],
  );
  const version =
    title.versions.find((candidate) => candidate.id === versionId) ??
    title.versions[0];

  const request: ReleaseSearchRequest = {
    titleId: title.id,
    versionId: version?.id ?? null,
    itemIds: itemId ? [Number(itemId)] : [],
    protocol: protocol === "" ? null : protocol,
  };
  const what = itemId
    ? (choices.find((choice) => String(choice.id) === itemId)?.label ??
      t("the item"))
    : title.name;

  const automatic = useAction(
    (asked: ReleaseSearchRequest) =>
      apiPost<AutomaticSearchResult>("/release/search/automatic", asked),
    {
      refresh: ["queue"],
      failed: t("The search for {what} did not finish.", { what }),
    },
  );
  const interactive = useMutation({
    mutationFn: (asked: ReleaseSearchRequest) =>
      apiPost<SearchedRelease[]>("/release/search", asked),
  });
  const grab = useAction(
    (release: SearchedRelease) =>
      apiPost<GrabResult>("/release/grab", { key: release.key }),
    {
      refresh: ["queue", "grab"],
      done: (result, release) =>
        t("{value} was sent to {downloadClient}", {
          value:
            release.decision.candidate.release.title ??
            release.decision.candidate.parsed.releaseTitle,
          downloadClient: result.downloadClient,
        }),
      failed: t("The release was not grabbed."),
    },
  );

  const run = (which: "automatic" | "interactive") => {
    automatic.reset();
    interactive.reset();
    if (which === "automatic") automatic.mutate(request);
    else interactive.mutate(request);
  };

  return (
    <section aria-labelledby="title-releases" className="mb-8">
      <h2 id="title-releases" className="mb-3 text-lg font-semibold">
        {t("Releases")}
      </h2>
      <div className="mb-4 flex flex-wrap items-end gap-3 rounded-xl border border-line bg-surface p-4">
        {title.versions.length > 1 ? (
          <div className="max-w-full min-w-[min(12rem,100%)]">
            <SelectField
              label={t("Version")}
              value={String(version?.id ?? "")}
              onChange={(event) => setVersionId(Number(event.target.value))}
            >
              {title.versions.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>
                  {candidate.name}
                </option>
              ))}
            </SelectField>
          </div>
        ) : null}
        {choices.length > 0 ? (
          <div className="min-w-0 flex-1 basis-64">
            <SelectField
              label={t("Search for")}
              value={itemId}
              onChange={(event) => setItemId(event.target.value)}
            >
              <option value="">
                {t("Everything of {name}", { name: title.name })}
              </option>
              {groups.map((group) => (
                <optgroup key={group} label={group}>
                  {choices
                    .filter((choice) => choice.group === group)
                    .map((choice) => (
                      <option key={choice.id} value={choice.id}>
                        {choice.label}
                      </option>
                    ))}
                </optgroup>
              ))}
            </SelectField>
          </div>
        ) : null}
        <div className="max-w-full min-w-[min(10rem,100%)]">
          <SelectField
            label={t("Usenet or torrent")}
            value={protocol}
            onChange={(event) =>
              setProtocol(
                event.target.value === "usenet" ||
                  event.target.value === "torrent"
                  ? event.target.value
                  : "",
              )
            }
          >
            <option value="">{t("Both")}</option>
            <option value="usenet">{t("Usenet (NZB)")}</option>
            <option value="torrent">{t("Torrent")}</option>
          </SelectField>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            icon="download"
            busy={automatic.isPending}
            disabled={interactive.isPending}
            onClick={() => run("automatic")}
          >
            {t("Automatic search")}
          </Button>
          <Button
            variant="primary"
            icon="search"
            busy={interactive.isPending}
            disabled={automatic.isPending}
            onClick={() => run("interactive")}
          >
            {t("Interactive search")}
          </Button>
        </div>
      </div>
      {kind === "episode" &&
      isCut(title, itemId ? Number(itemId) : undefined, version?.id) ? (
        <p className="mb-4 text-sm text-ink-muted">
          {t(
            "Specials and anime are searched for one episode at a time. The interactive search covers {count} episodes of a season, those without a file first; choose a single episode for any other. The automatic search covers them all.",
            { count: MOST_ONE_BY_ONE },
          )}
        </p>
      ) : null}
      {automatic.data ? <AutomaticOutcome result={automatic.data} /> : null}
      {interactive.error ? (
        <ErrorState
          title={t("The search for {what} failed.", { what })}
          error={interactive.error}
          onRetry={() => run("interactive")}
        />
      ) : null}
      {interactive.data ? (
        <Results
          releases={interactive.data}
          onGrab={(release) => grab.mutate(release)}
          grabbing={grab.isPending ? grab.variables?.key : undefined}
        />
      ) : null}
    </section>
  );
}
