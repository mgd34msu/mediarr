import { isCancelledError, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useParams } from "@tanstack/react-router";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { ApiError, apiPost } from "@/lib/api";
import type { MediaTypeDescriptor, TitleDetail } from "@/lib/api-types";
import { type ImportCandidate, importFoldersQuery, importMatchQuery } from "@/lib/library";
import { rootFoldersQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button, IconButton } from "@/ui/Button";
import type { Column } from "@/ui/DataList";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { VirtualDataList } from "@/ui/VirtualDataList";
import { defaultsOf, VersionFieldInput } from "../AddToLibrary";
import { AreaUnknown, useArea } from "../Library";
import { NotFound } from "../NotFound";
import { qualityProfilesQuery } from "../settings/profiles/common";
import { t, tn } from "@/lib/i18n";

/** The provider and id a match is added by: the first of the media type's providers it has. */
function idOf(type: MediaTypeDescriptor, ids: Record<string, string>): [string, string] | undefined {
  for (const scheme of type.idSchemes) {
    const id = ids[scheme];
    if (id) return [scheme, id];
  }
  return undefined;
}

/** What came of looking a folder up: what it fits, or why that is not known. */
type Answer = { found: ImportCandidate } | { error: string };

/** How many folders are looked up at a time. Some providers take one question a second. */
const AT_ONCE = 3;
/** After this many failures in a row nobody answers, and the other folders are not tried any more. */
const GIVE_UP_AFTER = 3;

/**
 * Looks folders up a few at a time, those in sight first, for as long as the page is open. An
 * answer stays when the list of folders is read again, as it is after an import.
 */
function useLookups(api: string, rootFolderId: number, folders: ImportCandidate[] | undefined) {
  const queryClient = useQueryClient();
  const [answers, setAnswers] = useState<ReadonlyMap<string, Answer>>(() => new Map());
  // Why the rest is not being looked up; null while it is.
  const [stopped, setStopped] = useState<string | null>(null);
  const [round, setRound] = useState(0);
  // Folders asked about already, whether the answer is there or not.
  const asked = useRef(new Set<string>());
  const failures = useRef(0);
  const inSight = useRef<[number, number]>([0, 0]);
  const open = useRef(true);
  const all = useRef<string[]>([]);
  // How many go through the folders now. They go on with those of a list that was read again,
  // so that never more than so many are asked about at a time.
  const workers = useRef(0);
  // As text, so that the same folders read again are the same. No name has a slash in it.
  const names = (folders ?? []).map((folder) => folder.name).join("/");

  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
    };
  }, []);

  useEffect(() => {
    all.current = names === "" ? [] : names.split("/");
    const free = (name: string) => !asked.current.has(name);
    const work = async () => {
      workers.current += 1;
      while (open.current && failures.current < GIVE_UP_AFTER) {
        const name = all.current.slice(...inSight.current).find(free) ?? all.current.find(free);
        if (name === undefined) break;
        asked.current.add(name);
        let answer: Answer;
        try {
          const found = await queryClient.fetchQuery(importMatchQuery(api, rootFolderId, name));
          answer = found ? { found } : { error: t("No answer came.") };
          // An answer that was still on its way when the others were given up does not go on alone.
          if (failures.current < GIVE_UP_AFTER) failures.current = 0;
        } catch (error) {
          // What is on its way is given up when the connection for live changes is made anew.
          // Nothing was answered then, so the folder is asked about once more.
          if (isCancelledError(error)) {
            asked.current.delete(name);
            continue;
          }
          answer = { error: error instanceof Error ? error.message : String(error) };
          failures.current += 1;
          if (failures.current >= GIVE_UP_AFTER) setStopped(answer.error);
        }
        setAnswers((current) => new Map(current).set(name, answer));
      }
      workers.current -= 1;
    };
    for (let missing = AT_ONCE - workers.current; missing > 0; missing--) void work();
  }, [api, names, queryClient, rootFolderId, round]);

  /** Looks folders up anew, and goes on with those not looked up yet. */
  const again = useCallback(
    (folders: string[]) => {
      for (const folder of folders) {
        queryClient.removeQueries({ queryKey: importMatchQuery(api, rootFolderId, folder).queryKey });
        asked.current.delete(folder);
      }
      failures.current = 0;
      setStopped(null);
      setAnswers((current) => new Map([...current].filter(([name]) => !folders.includes(name))));
      setRound((count) => count + 1);
    },
    [api, queryClient, rootFolderId],
  );
  const setInSight = useCallback((range: [number, number]) => {
    inSight.current = range;
  }, []);
  return { answers, stopped, again, setInSight };
}

function Candidates({ type, rootFolderId }: { type: MediaTypeDescriptor; rootFolderId: number }) {
  const folders = useQuery(importFoldersQuery(type.api, rootFolderId));
  const { answers, stopped, again, setInSight } = useLookups(type.api, rootFolderId, folders.data);
  const candidates = useMemo(
    () =>
      (folders.data ?? []).map((folder) => {
        const answer = answers.get(folder.name);
        return answer && "found" in answer ? answer.found : folder;
      }),
    [folders.data, answers],
  );
  const profiles = useQuery(qualityProfilesQuery(type.id));
  const [selected, setSelected] = useState<Set<string | number>>(() => new Set());
  const [picked, setPicked] = useState<Record<string, string>>({});
  const [profile, setProfile] = useState("");
  const [search, setSearch] = useState(false);
  const [data, setData] = useState<Record<string, unknown>>(() => defaultsOf(type.versionFields));
  const [options, setOptions] = useState<Record<string, unknown>>(() => defaultsOf([...type.addOptions, ...type.titleSettings]));
  const profileId = Number(profile || profiles.data?.[0]?.id || 0);
  // A match is chosen by its key, "<provider>:<id>".
  const keyOf = (candidate: ImportCandidate): string | undefined => {
    if (picked[candidate.name]) return picked[candidate.name];
    const first = candidate.matches.map((hit) => idOf(type, hit.ids)).find((id) => id !== undefined);
    return first ? first.join(":") : undefined;
  };
  const ready = candidates.filter((candidate) => keyOf(candidate) !== undefined && candidate.existingTitleId === null);
  const chosen = ready.filter((candidate) => selected.has(candidate.name));
  const failed = candidates.flatMap((candidate) => {
    const answer = answers.get(candidate.name);
    return answer && "error" in answer ? [candidate.name] : [];
  });
  const lookedUp = candidates.filter((candidate) => answers.has(candidate.name)).length - failed.length;
  const monitor = typeof options.monitor === "string" ? options.monitor : "";
  // How many folders of an import are done, and what became of those that were not taken in.
  const [done, setDone] = useState(0);
  const [refused, setRefused] = useState<{ folder: string; reason: string }[]>([]);
  // One request for each folder: a title takes seconds to add, and hundreds of them in one
  // request would be cut off on the way.
  const run = useAction(
    async (list: ImportCandidate[]) => {
      const added: ImportCandidate[] = [];
      const reasons: { folder: string; reason: string }[] = [];
      setRefused([]);
      setDone(0);
      for (const candidate of list) {
        const [source, ...rest] = (keyOf(candidate) ?? "").split(":");
        try {
          await apiPost<TitleDetail[]>(`/${type.api}/import`, [
            {
              rootFolderId,
              folder: candidate.name,
              source,
              id: rest.join(":"),
              profileId: profileId || null,
              monitored: monitor !== "none",
              tags: [],
              search,
              ...data,
              ...options,
            },
          ]);
          added.push(candidate);
        } catch (error) {
          reasons.push({ folder: candidate.name, reason: error instanceof Error ? error.message : String(error) });
          // The next one would fail the same way when nobody answers or nothing may be changed.
          if (error instanceof ApiError && (error.status === 0 || error.status === 401 || error.status === 403 || error.code === "safe_mode")) break;
        }
        setDone(added.length + reasons.length);
      }
      return { added, reasons, left: list.length - added.length - reasons.length };
    },
    {
      refresh: ["title", "rootFolder", "collection"],
      done: ({ added }) =>
        added.length === 0 ? undefined : tn("One {kind} was added", "{count} {kinds} were added", added.length, { kind: type.titleLabel.toLowerCase(), kinds: type.titlePlural.toLowerCase() }),
      failed: t("Not all of the folders were imported."),
      // The page lists every one with its reason. Those of an import left alone are named here.
      away: ({ reasons, left }) => {
        const [first] = reasons;
        if (!first) return undefined;
        return `${tn("One folder was not imported.", "{count} folders were not imported.", reasons.length + left)} ${first.folder}: ${first.reason}`;
      },
      onDone: ({ added, reasons, left }) => {
        const gone = new Set(added.map((candidate) => candidate.name));
        setSelected((current) => new Set([...current].filter((name) => !gone.has(String(name)))));
        setRefused(left > 0 ? [...reasons, { folder: t("{count} more", { count: left }), reason: t("Not tried.") }] : reasons);
        // Another folder of a title that was added now is one of the library's.
        const keys = new Set(added.map(keyOf));
        const same = candidates.filter((candidate) => !gone.has(candidate.name) && candidate.existingTitleId === null && candidate.matches[0] !== undefined && keys.has(idOf(type, candidate.matches[0].ids)?.join(":")));
        if (same.length > 0) again(same.map((candidate) => candidate.name));
      },
    },
  );
  const columns: Column<ImportCandidate>[] = [
    { id: "folder", header: t("Folder"), primary: true, cell: (candidate) => <span className="wrap-anywhere">{candidate.name}</span> },
    {
      id: "match",
      header: type.titleLabel,
      width: "26rem",
      cell: (candidate) =>
        !answers.has(candidate.name) ? (
          <span className="text-ink-muted">{stopped === null ? t("Looking it up") : t("Not looked up")}</span>
        ) : failed.includes(candidate.name) ? (
          <span className="text-danger">{t("Not looked up")}</span>
        ) : candidate.existingTitleId !== null ? (
          <Link to="/$area/$titleId" params={{ area: type.area, titleId: String(candidate.existingTitleId) }} className="text-accent underline-offset-4 hover:underline">
            {t("Already in the library")}
          </Link>
        ) : candidate.matches.length === 0 ? (
          <span className="flex items-center gap-1">
            <Badge tone="warn">{t("No match found")}</Badge>
            <IconButton icon="refresh" label={t("Look up {name} again", { name: candidate.name })} onClick={() => again([candidate.name])} />
          </span>
        ) : (
          <select
            aria-label={t("{titleLabel} for {name}", { titleLabel: type.titleLabel, name: candidate.name })}
            className="min-h-11 w-full rounded-lg border border-line bg-surface px-2"
            value={keyOf(candidate) ?? ""}
            onChange={(event) => setPicked({ ...picked, [candidate.name]: event.target.value })}
          >
            {candidate.matches
              .map((hit) => ({ hit, id: idOf(type, hit.ids) }))
              .filter((entry) => entry.id !== undefined)
              .map(({ hit, id }) => (
                <option key={id?.join(":")} value={id?.join(":")}>
                  {hit.title}
                  {hit.year ? ` (${hit.year})` : ""}
                </option>
              ))}
          </select>
        ),
    },
  ];
  return (
    <>
      <div className="mb-4 grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
        <SelectField label={t("Quality profile")} value={String(profileId)} onChange={(event) => setProfile(event.target.value)}>
          {(profiles.data ?? []).map((candidate) => (
            <option key={candidate.id} value={candidate.id}>
              {candidate.name}
            </option>
          ))}
        </SelectField>
        {[...type.addOptions, ...type.titleSettings].map((field) => (
          <VersionFieldInput key={field.key} field={field} value={options[field.key]} onChange={(value) => setOptions({ ...options, [field.key]: value })} />
        ))}
        {type.versionFields.map((field) => (
          <VersionFieldInput key={field.key} field={field} value={data[field.key]} onChange={(value) => setData({ ...data, [field.key]: value })} />
        ))}
        <Switch label={t("Search for missing files")} checked={search} onChange={setSearch} />
      </div>
      <QueryView query={folders} loading={t("Reading the folder")} failure={t("The folder could not be read.")}>
        {(list) =>
          list.length === 0 && refused.length === 0 ? (
            <EmptyState icon="folder" title={t("Every folder is in the library")}>
              {t("No folder of this root folder is without a {titleLabel}.", { titleLabel: type.titleLabel.toLowerCase() })}
            </EmptyState>
          ) : (
            <>
              {refused.length > 0 ? (
                <div className="mb-3">
                  <Banner tone="danger" title={t("Not all of the folders were imported.")}>
                    <ul className="max-h-60 overflow-y-auto">
                      {refused.map(({ folder, reason }) => (
                        <li key={folder} className="wrap-anywhere">
                          {folder}: {reason}
                        </li>
                      ))}
                    </ul>
                  </Banner>
                </div>
              ) : null}
              {failed.length > 0 && (stopped !== null || lookedUp + failed.length === list.length) ? (
                <div className="mb-3">
                  <Banner
                    tone="warn"
                    title={stopped === null ? tn("{count} folder could not be looked up.", "{count} folders could not be looked up.", failed.length) : t("The folders cannot be looked up at the moment.")}
                    action={
                      <Button icon="refresh" className="self-center" onClick={() => again(failed)}>
                        {t("Try again")}
                      </Button>
                    }
                  >
                    {stopped}
                  </Banner>
                </div>
              ) : null}
              <div className="mb-3 flex flex-wrap items-center justify-end gap-3">
                <p className="me-auto text-sm text-ink-muted">
                  {run.isPending
                    ? t("{done} of {total} folders imported", { done, total: run.variables.length })
                    : lookedUp + failed.length < list.length
                      ? t("{done} of {total} folders looked up", { done: lookedUp, total: list.length })
                      : null}
                </p>
                {ready.length > chosen.length ? (
                  <Button onClick={() => setSelected(new Set(ready.map((candidate) => candidate.name)))}>{t("Choose all with a match")}</Button>
                ) : selected.size > 0 ? (
                  <Button onClick={() => setSelected(new Set())}>{t("Choose none")}</Button>
                ) : null}
                <Button variant="primary" icon="plus" busy={run.isPending} disabled={chosen.length === 0} onClick={() => run.mutate(chosen)}>
                  {chosen.length > 0 ? t("Import {count}", { count: chosen.length }) : t("Import")}
                </Button>
              </div>
              <VirtualDataList
                label={t("Folders")}
                columns={columns}
                count={candidates.length}
                rowAt={(index) => candidates[index]}
                onRange={setInSight}
                rowKey={(candidate) => candidate.name}
                selection={{ selected, onChange: setSelected, label: (candidate) => t("Import {name}", { name: candidate.name }) }}
              />
            </>
          )
        }
      </QueryView>
    </>
  );
}

/** Folders already on disk, taken in as titles of the library, for media types that can. */
export function ImportExistingPage() {
  const { area } = useParams({ from: "/$area/import" });
  const { type, known, types } = useArea(area);
  const folders = useQuery(rootFoldersQuery());
  const [root, setRoot] = useState("");
  const unable = known && (!type || type.api === "");
  usePageTitle(unable ? t("Not found") : t("Import existing"), type?.plural);
  if (unable) return <NotFound />;
  if (!type) return <AreaUnknown types={types} />;
  const mine = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
  const rootFolderId = Number(root || mine[0]?.id || 0);
  return (
    <>
      <PageHeader title={t("Import existing {titlePlural}", { titlePlural: type.titlePlural.toLowerCase() })} />
      <QueryView query={folders} loading={t("Loading root folders")} failure={t("The root folders could not be loaded.")}>
        {() =>
          mine.length === 0 ? (
            <EmptyState icon="folder" title={t("No root folder yet")}>
              {t("Add one under")}{" "}
              <Link to="/settings/root-folders" className="text-accent underline-offset-4 hover:underline">
                {t("Settings, Root folders")}
              </Link>
              .
            </EmptyState>
          ) : (
            <>
              <div className="mb-4 sm:max-w-md">
                <SelectField label={t("Root folder")} value={String(rootFolderId)} onChange={(event) => setRoot(event.target.value)}>
                  {mine.map((folder) => (
                    <option key={folder.id} value={folder.id}>
                      {folder.path}
                    </option>
                  ))}
                </SelectField>
              </div>
              <Candidates key={rootFolderId} type={type} rootFolderId={rootFolderId} />
            </>
          )
        }
      </QueryView>
    </>
  );
}
