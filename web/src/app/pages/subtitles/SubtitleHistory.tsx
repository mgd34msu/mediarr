import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost } from "@/lib/api";
import type { SubtitleActionResult, SubtitleBlacklistItem, SubtitleCount, SubtitleHistoryItem } from "@/lib/api-types";
import { formatDateTime, formatRelative } from "@/lib/format";
import { mediaTypesQuery } from "@/lib/queries";
import { SUBTITLE_ACTIONS, subtitleBlacklistQuery, subtitlePageSize, subtitleProvidersQuery, subtitleStatsQuery } from "@/lib/subtitles";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, type Tone } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { Pagination } from "@/ui/Pagination";
import { t, tn } from "@/lib/i18n";
import { VirtualDataList } from "@/ui/VirtualDataList";
import { serverList, usePagedRows } from "@/lib/paged";

const card = "rounded-xl border border-line bg-surface";

function actionTone(action: string): Tone {
  switch (action) {
    case "downloaded":
    case "manual":
    case "upgraded":
    case "uploaded":
    case "translated":
    case "extracted":
      return "ok";
    case "deleted":
    case "blacklisted":
      return "danger";
    default:
      return "neutral";
  }
}

function TitleLink({ mediaType, titleId, label }: { mediaType: string; titleId: number; label: string }) {
  const types = useQuery(mediaTypesQuery());
  const area = types.data?.find((type) => type.id === mediaType)?.area;
  return area ? (
    <Link to="/$area/$titleId" params={{ area, titleId: String(titleId) }} className="text-accent underline-offset-4 hover:underline">
      {label}
    </Link>
  ) : (
    <>{label}</>
  );
}

function Details({ item, onClose }: { item: SubtitleHistoryItem; onClose: () => void }) {
  const [deleteAndSearch, setDeleteAndSearch] = useState(true);
  const blacklist = useAction(() => apiPost<SubtitleActionResult>("/subtitle/history/blacklist", { historyId: item.id, deleteAndSearch }), {
    refresh: ["subtitleHistory", "subtitleBlacklist", "subtitle", "subtitleWanted"],
    done: (result) => result.message,
    failed: t("The subtitle was not blacklisted."),
    onDone: onClose,
  });
  const rows: [string, string][] = [
    [t("What happened"), item.description],
    [t("When"), formatDateTime(item.createdAt)],
    [t("Language"), item.languageName ?? ""],
    [t("Provider"), item.provider ?? ""],
    [t("Score"), item.scorePercent !== null ? t("{percent}% ({score} points)", { percent: item.scorePercent.toFixed(2), score: item.score ?? 0 }) : ""],
    [t("Matched"), item.matched.join(", ")],
    [t("Not matched"), item.notMatched.join(", ")],
    [t("Subtitle file"), item.subtitlesPath ?? ""],
    [t("Media file"), item.videoPath ?? ""],
  ];
  const canBlacklist = item.provider !== null && item.subtitleId !== null && !item.blacklisted;
  return (
    <Dialog
      open
      title={SUBTITLE_ACTIONS[item.action] ?? item.action}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Close")}</Button>
          {canBlacklist ? (
            <Button variant="danger" busy={blacklist.isPending} onClick={() => blacklist.mutate(undefined)}>
              {t("Blacklist")}
            </Button>
          ) : null}
        </>
      }
    >
      <dl className="grid gap-3 text-sm">
        {rows
          .filter(([, value]) => value)
          .map(([label, value]) => (
            <div key={label} className="min-w-0">
              <dt className="text-ink-muted">{label}</dt>
              <dd className="wrap-anywhere">{value}</dd>
            </div>
          ))}
      </dl>
      {canBlacklist ? (
        <div className="mt-4">
          <Switch label={t("Delete it and search for another")} checked={deleteAndSearch} onChange={setDeleteAndSearch} />
        </div>
      ) : null}
    </Dialog>
  );
}

function Counts({ title, counts }: { title: string; counts: SubtitleCount[] }) {
  const top = counts.slice(0, 8);
  const most = Math.max(1, ...top.map((c) => c.count));
  return (
    <div className={`${card} p-4`}>
      <h3 className="mb-2 text-sm font-semibold">{title}</h3>
      {top.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("Nothing yet.")}</p>
      ) : (
        <ul className="flex flex-col gap-1.5">
          {top.map((c) => (
            <li key={c.name} className="grid grid-cols-[8rem_1fr_3rem] items-center gap-2 text-sm">
              <span className="truncate">{c.name}</span>
              <span className="h-2 rounded bg-accent/70" style={{ width: `${(c.count * 100) / most}%` }} aria-hidden="true" />
              <span className="text-end tabular-nums">{c.count}</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

function Statistics() {
  const [days, setDays] = useState(30);
  const stats = useQuery(subtitleStatsQuery(days));
  return (
    <section aria-labelledby="subtitle-stats" className="mb-8">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="subtitle-stats" className="text-lg font-semibold">
          {t("Statistics")}
        </h2>
        <div className="w-48">
          <SelectField label={t("Period")} value={String(days)} onChange={(event) => setDays(Number(event.target.value))}>
            <option value="7">{t("The last week")}</option>
            <option value="30">{t("The last month")}</option>
            <option value="90">{t("The last three months")}</option>
            <option value="365">{t("The last year")}</option>
          </SelectField>
        </div>
      </div>
      <QueryView query={stats} loading={t("Loading the statistics")} failure={t("The statistics could not be loaded.")} compact>
        {(data) => {
          const total = data.days.reduce((sum, d) => sum + d.movies + d.episodes, 0);
          const most = Math.max(1, ...data.days.map((d) => d.movies + d.episodes));
          return (
            <div className="grid gap-3 md:grid-cols-3">
              <div className={`${card} p-4`}>
                <h3 className="mb-2 text-sm font-semibold">{t("Downloads by day: {total}", { total })}</h3>
                <div className="flex h-24 items-end gap-px" role="img" aria-label={tn("{count} subtitle downloaded in {days} days", "{total} subtitles downloaded in {days} days", total, { total, days })}>
                  {[...data.days].reverse().map((d) => (
                    <span
                      key={d.date}
                      title={t("{date}: {movies} for films, {episodes} for episodes", { date: d.date, movies: d.movies, episodes: d.episodes })}
                      className="flex-1 rounded-t bg-accent/70"
                      style={{ height: `${((d.movies + d.episodes) * 100) / most}%` }}
                    />
                  ))}
                </div>
              </div>
              <Counts title={t("By provider")} counts={data.providers} />
              <Counts title={t("By language")} counts={data.languages} />
            </div>
          );
        }}
      </QueryView>
    </section>
  );
}

function Blacklist() {
  const [page, setPage] = useState(1);
  const list = useQuery(subtitleBlacklistQuery(page));
  // Taking the last entry off a later page leaves that page empty: the last one there is, then.
  const lastPage = list.data ? Math.max(1, Math.ceil(list.data.total / subtitlePageSize())) : undefined;
  if (lastPage !== undefined && list.data?.records.length === 0 && page > lastPage) setPage(lastPage);
  const [clearing, setClearing] = useState(false);
  const remove = useAction((item: SubtitleBlacklistItem) => apiDelete(`/subtitle/blacklist/${item.id}`), {
    refresh: ["subtitleBlacklist", "subtitleHistory"],
    done: () => t("Taken off the blacklist"),
    failed: t("It was not taken off the blacklist."),
  });
  const clear = useAction(() => apiDelete("/subtitle/blacklist"), {
    refresh: ["subtitleBlacklist", "subtitleHistory"],
    done: () => t("The blacklist is empty"),
    failed: t("The blacklist was not emptied."),
    onDone: () => setClearing(false),
  });
  const columns: Column<SubtitleBlacklistItem>[] = [
    { id: "label", header: t("Media file"), primary: true, cell: (item) => <TitleLink mediaType={item.mediaType} titleId={item.titleId} label={item.label} /> },
    { id: "language", header: t("Language"), cell: (item) => item.languageName },
    { id: "provider", header: t("Provider"), cell: (item) => item.provider },
    { id: "id", header: t("Subtitle"), wideOnly: true, cell: (item) => <span className="wrap-anywhere">{item.subtitleId}</span> },
    { id: "date", header: t("Since"), cell: (item) => <span title={formatDateTime(item.createdAt)}>{formatRelative(item.createdAt)}</span> },
  ];
  return (
    <section aria-labelledby="subtitle-blacklist" className="mb-8">
      <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
        <h2 id="subtitle-blacklist" className="text-lg font-semibold">
          {t("Blacklist")}
        </h2>
        <Button icon="trash" disabled={(list.data?.total ?? 0) === 0} onClick={() => setClearing(true)}>
          {t("Empty the blacklist")}
        </Button>
      </div>
      <QueryView query={list} loading={t("Loading the blacklist")} failure={t("The blacklist could not be loaded.")} compact>
        {(data) =>
          data.records.length === 0 ? (
            <p className={`${card} p-4 text-sm text-ink-muted`}>{t("No subtitle is blacklisted. Blacklist one from its history record.")}</p>
          ) : (
            <>
              <DataList
                label={t("Blacklisted subtitles")}
                columns={columns}
                rows={data.records}
                rowKey={(item) => item.id}
                actions={(item) => <IconButton icon="close" label={t("Take {label} off the blacklist", { label: item.label })} onClick={() => remove.mutate(item)} />}
              />
              <Pagination page={data.page} pageSize={subtitlePageSize()} total={data.total} onPage={setPage} />
            </>
          )
        }
      </QueryView>
      <ConfirmDialog open={clearing} title={t("Empty the blacklist?")} confirmLabel={t("Empty it")} destructive busy={clear.isPending} onConfirm={() => clear.mutate(undefined)} onClose={() => setClearing(false)}>
        {t("Every blacklisted subtitle can be downloaded again.")}
      </ConfirmDialog>
    </section>
  );
}

/** What was done with subtitles, how much, and what is not downloaded again. */
export function SubtitleHistoryPage() {
  const view = useSearch({ from: "/activity/subtitles" });
  const navigate = useNavigate({ from: "/activity/subtitles" });
  const list = usePagedRows(serverList<SubtitleHistoryItem>(["subtitleHistory", "list"], "/subtitle/history", { kind: view.kind, action: view.action, provider: view.provider }));
  const providers = useQuery(subtitleProvidersQuery());
  const [shown, setShown] = useState<SubtitleHistoryItem | null>(null);
  const columns: Column<SubtitleHistoryItem>[] = [
    { id: "label", header: t("Media file"), primary: true, cell: (item) => <TitleLink mediaType={item.mediaType} titleId={item.titleId} label={item.label} /> },
    {
      id: "action",
      header: t("Action"),
      cell: (item) => (
        <span className="flex flex-wrap gap-1">
          <Badge tone={actionTone(item.action)}>{SUBTITLE_ACTIONS[item.action] ?? item.action}</Badge>
          {item.blacklisted ? <Badge tone="danger">{t("Blacklisted")}</Badge> : null}
        </span>
      ),
    },
    { id: "language", header: t("Language"), cell: (item) => item.languageName ?? "" },
    { id: "provider", header: t("Provider"), wideOnly: true, cell: (item) => item.provider ?? "" },
    { id: "score", header: t("Score"), wideOnly: true, align: "end", cell: (item) => (item.scorePercent !== null ? `${item.scorePercent.toFixed(1)}%` : "") },
    { id: "date", header: t("When"), cell: (item) => <span title={formatDateTime(item.createdAt)}>{formatRelative(item.createdAt)}</span> },
  ];
  const set = (change: Partial<typeof view>) => void navigate({ search: (old) => ({ ...old, ...change }) });
  return (
    <>
      <Statistics />
      <section aria-labelledby="subtitle-history" className="mb-8">
        <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
          <h2 id="subtitle-history" className="text-lg font-semibold">
            {t("History")}
          </h2>
          <div className="flex flex-wrap items-end gap-3">
            <div className="w-40">
              <SelectField label={t("Kind")} value={view.kind} onChange={(event) => set({ kind: event.target.value })}>
                <option value="">{t("All")}</option>
                <option value="movie">{t("Films")}</option>
                <option value="episode">{t("Episodes")}</option>
              </SelectField>
            </div>
            <div className="w-48">
              <SelectField label={t("Action")} value={view.action} onChange={(event) => set({ action: event.target.value })}>
                <option value="">{t("All actions")}</option>
                {Object.entries(SUBTITLE_ACTIONS).map(([value, label]) => (
                  <option key={value} value={value}>
                    {label}
                  </option>
                ))}
              </SelectField>
            </div>
            <div className="w-48">
              <SelectField label={t("Provider")} value={view.provider} onChange={(event) => set({ provider: event.target.value })}>
                <option value="">{t("All providers")}</option>
                {(providers.data ?? []).map((p) => (
                  <option key={p.key} value={p.key}>
                    {p.name}
                  </option>
                ))}
              </SelectField>
            </div>
          </div>
        </div>
        <QueryView query={list.first} loading={t("Loading the history")} failure={t("The history could not be loaded.")}>
          {() =>
            list.total === 0 ? (
              <EmptyState icon="history" title={t("Nothing has been done with subtitles yet")}>
                {t("Downloads, uploads, syncs, translations and deletions of subtitles are listed here.")}
              </EmptyState>
            ) : (
              <VirtualDataList
                label={t("Subtitle history")}
                columns={columns}
                count={list.total ?? 0}
                rowAt={list.rowAt}
                onRange={list.setRange}
                resetKey={`${view.kind}|${view.action}|${view.provider}`}
                rowKey={(item) => item.id}
                actionsWidth="4rem"
                actions={(item) => <IconButton icon="info" label={t("Details of {label}", { label: item.label })} onClick={() => setShown(item)} />}
              />
            )
          }
        </QueryView>
      </section>
      <Blacklist />
      {shown ? <Details item={shown} onClose={() => setShown(null)} /> : null}
    </>
  );
}
