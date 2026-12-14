import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useParams, useSearch } from "@tanstack/react-router";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { useCan, useMe } from "@/lib/auth";
import { formatDateTime, formatRelative } from "@/lib/format";
import { ISSUE_KIND_LABEL, ISSUE_STATUS_LABEL, issueCountsQuery, issueQuery, issuesQuery, localSrc, PAGE } from "@/lib/requests";
import type { IssueCommentView, IssueKind, IssueView } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { Pagination } from "@/ui/Pagination";

const KINDS: IssueKind[] = ["video", "audio", "subtitles", "other"];

const textArea = "min-h-28 w-full rounded-lg border border-line bg-canvas px-3 py-2 text-base text-ink placeholder:text-ink-muted sm:text-sm";

/** Telling the managers that something is wrong with what is available. */
export function ReportIssueDialog({
  mediaType,
  source,
  foreignId,
  name,
  seasons,
  fourK,
  onClose,
}: {
  mediaType: string;
  source: string;
  foreignId: string;
  name: string;
  seasons: number[];
  fourK: boolean;
  onClose: () => void;
}) {
  const navigate = useNavigate();
  const [kind, setKind] = useState<IssueKind>("video");
  const [season, setSeason] = useState<number | null>(null);
  const [episode, setEpisode] = useState("");
  const [is4k, setIs4k] = useState(false);
  const [message, setMessage] = useState("");
  const episodeNumber = episode.trim() === "" ? null : Number(episode);
  const report = useAction(
    () =>
      apiPost<IssueView>("/issue", {
        mediaType,
        source,
        foreignId,
        kind,
        season,
        episode: season !== null && episodeNumber !== null && Number.isSafeInteger(episodeNumber) ? episodeNumber : null,
        is4k,
        message: message.trim(),
      }),
    {
      refresh: ["issue", "discover"],
      done: () => "The issue was reported",
      failed: "The issue was not reported.",
      onDone: (issue) => {
        onClose();
        void navigate({ to: "/issues/$id", params: { id: String(issue.id) } });
      },
    },
  );
  return (
    <Dialog
      open
      title={`Report an issue with ${name}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" icon="flag" busy={report.isPending} disabled={message.trim() === ""} onClick={() => report.mutate(undefined)}>
            Report
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <fieldset>
          <legend className="mb-2 text-sm font-medium">What is wrong</legend>
          <div className="grid grid-cols-2 gap-2">
            {KINDS.map((one) => (
              <button
                key={one}
                type="button"
                aria-pressed={kind === one}
                onClick={() => setKind(one)}
                className={cn("min-h-11 rounded-lg border px-3 text-sm", kind === one ? "border-accent bg-accent/10" : "border-line")}
              >
                {ISSUE_KIND_LABEL[one]}
              </button>
            ))}
          </div>
        </fieldset>
        {seasons.length > 0 ? (
          <div className="grid grid-cols-2 gap-3">
            <SelectField label="Season" value={season === null ? "" : String(season)} onChange={(event) => setSeason(event.target.value === "" ? null : Number(event.target.value))}>
              <option value="">All seasons</option>
              {seasons.map((number) => (
                <option key={number} value={number}>
                  {number === 0 ? "Specials" : `Season ${number}`}
                </option>
              ))}
            </SelectField>
            <div className="flex flex-col gap-1.5">
              <label htmlFor="issue-episode" className="text-sm font-medium">
                Episode
              </label>
              <input
                id="issue-episode"
                inputMode="numeric"
                disabled={season === null}
                placeholder="All"
                value={episode}
                onChange={(event) => setEpisode(event.target.value)}
                className="min-h-11 w-full rounded-lg border border-line bg-canvas px-3 text-base disabled:opacity-50 sm:text-sm"
              />
            </div>
          </div>
        ) : null}
        {fourK ? <Switch label="In the 4K version" checked={is4k} onChange={setIs4k} /> : null}
        <div className="flex flex-col gap-1.5">
          <label htmlFor="issue-message" className="text-sm font-medium">
            What happens
          </label>
          <textarea id="issue-message" className={textArea} value={message} onChange={(event) => setMessage(event.target.value)} />
        </div>
      </div>
    </Dialog>
  );
}

function IssueRow({ issue }: { issue: IssueView }) {
  const poster = localSrc(issue.poster, 180);
  const first = issue.comments[0];
  return (
    <Link to="/issues/$id" params={{ id: String(issue.id) }} className="flex gap-4 rounded-xl border border-line bg-surface p-4 hover:border-accent">
      {poster ? <img src={poster} alt="" loading="lazy" className="aspect-[2/3] w-14 shrink-0 rounded-md object-cover" /> : null}
      <div className="min-w-0 flex-1">
        <p className="font-semibold">{issue.title}</p>
        <div className="mt-1 flex flex-wrap items-center gap-2">
          <Badge tone={issue.status === "open" ? "warn" : "ok"}>{ISSUE_STATUS_LABEL[issue.status]}</Badge>
          <Badge>{ISSUE_KIND_LABEL[issue.kind]}</Badge>
          {issue.is4k ? <Badge tone="accent">4K</Badge> : null}
          {issue.season !== null ? <span className="text-xs text-ink-muted">Season {issue.season}{issue.episode !== null ? `, episode ${issue.episode}` : ""}</span> : null}
        </div>
        {first ? <p className="mt-1 line-clamp-2 text-sm text-ink-muted">{first.message}</p> : null}
        <p className="mt-1 text-xs text-ink-muted">
          By {issue.createdBy.displayName} {formatRelative(issue.createdAt)} · {issue.comments.length} {issue.comments.length === 1 ? "comment" : "comments"}
        </p>
      </div>
    </Link>
  );
}

export interface IssuesSearch {
  page: number;
  filter: string;
  sort: string;
}

/** Issues reported with what is available. */
export function IssuesPage() {
  usePageTitle("Issues");
  const search = useSearch({ from: "/issues" });
  const navigate = useNavigate({ from: "/issues" });
  const issues = useQuery(issuesQuery(search));
  const counts = useQuery(issueCountsQuery());
  const go = (change: Partial<IssuesSearch>) => void navigate({ search: (previous) => ({ ...previous, page: 1, ...change }) });
  return (
    <>
      <PageHeader title="Issues" />
      {counts.data ? (
        <p className="mb-4 text-sm text-ink-muted">
          {counts.data.open} open · {counts.data.resolved} resolved
        </p>
      ) : null}
      <div className="mb-4 flex flex-wrap gap-3">
        <div className="w-40">
          <SelectField label="Show" value={search.filter} onChange={(event) => go({ filter: event.target.value })}>
            <option value="open">Open</option>
            <option value="resolved">Resolved</option>
            <option value="all">All</option>
          </SelectField>
        </div>
        <div className="w-44">
          <SelectField label="Order" value={search.sort} onChange={(event) => go({ sort: event.target.value })}>
            <option value="added">Newest first</option>
            <option value="modified">Last changed first</option>
          </SelectField>
        </div>
      </div>
      <QueryView query={issues} loading="Loading issues" failure="The issues could not be loaded.">
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="flag" title="No issues" />
          ) : (
            <div className="flex flex-col gap-3">
              {page.records.map((issue) => (
                <IssueRow key={issue.id} issue={issue} />
              ))}
              <Pagination page={page.page} pageSize={PAGE} total={page.total} onPage={(next) => void navigate({ search: (previous) => ({ ...previous, page: next }) })} />
            </div>
          )
        }
      </QueryView>
    </>
  );
}

function Comment({ issue, comment, first }: { issue: IssueView; comment: IssueCommentView; first: boolean }) {
  const me = useMe();
  const can = useCan();
  const mine = comment.user.id === me.user.id;
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState(comment.message);
  const [deleting, setDeleting] = useState(false);
  const save = useAction(() => apiPut(`/issue/comment/${comment.id}`, { message: text.trim() }), {
    refresh: ["issue"],
    failed: "The comment was not changed.",
    onDone: () => setEditing(false),
  });
  const remove = useAction(() => apiDelete(`/issue/comment/${comment.id}`), { refresh: ["issue"], failed: "The comment was not removed.", onDone: () => setDeleting(false) });
  const avatar = localSrc(comment.user.avatar);
  return (
    <li className="flex gap-3">
      {avatar ? (
        <img src={avatar} alt="" className="size-9 shrink-0 rounded-full object-cover" />
      ) : (
        <span className="flex size-9 shrink-0 items-center justify-center rounded-full bg-surface-raised">
          <Icon name="user" className="size-5 text-ink-muted" />
        </span>
      )}
      <div className="min-w-0 flex-1 rounded-xl border border-line bg-surface p-3">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <span className="text-sm font-medium">{comment.user.displayName}</span>
          <time className="text-xs text-ink-muted" title={formatDateTime(comment.createdAt)}>
            {formatRelative(comment.createdAt)}
            {comment.updatedAt !== comment.createdAt ? " · changed" : ""}
          </time>
        </div>
        {editing ? (
          <div className="mt-2 flex flex-col gap-2">
            <label className="sr-only" htmlFor={`comment-${comment.id}`}>
              Comment
            </label>
            <textarea id={`comment-${comment.id}`} className={textArea} value={text} onChange={(event) => setText(event.target.value)} />
            <div className="flex justify-end gap-2">
              <Button onClick={() => setEditing(false)}>Cancel</Button>
              <Button variant="primary" busy={save.isPending} disabled={text.trim() === ""} onClick={() => save.mutate(undefined)}>
                Save
              </Button>
            </div>
          </div>
        ) : (
          <p className="mt-1 text-sm whitespace-pre-line">{comment.message}</p>
        )}
        {mine || can("MANAGE_ISSUES") ? (
          <div className="mt-2 flex gap-1">
            {mine && !editing ? (
              <Button variant="quiet" icon="edit" onClick={() => setEditing(true)}>
                Change
              </Button>
            ) : null}
            {!first ? (
              <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
                Remove
              </Button>
            ) : null}
          </div>
        ) : null}
      </div>
      <ConfirmDialog
        open={deleting}
        title="Remove this comment?"
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        {issue.title}
      </ConfirmDialog>
    </li>
  );
}

/** One issue with its conversation. */
export function IssuePage() {
  const { id } = useParams({ from: "/issues/$id" });
  const issue = useQuery(issueQuery(Number(id)));
  usePageTitle(issue.data ? `Issue: ${issue.data.title}` : "Issue", "Issues");
  return (
    <QueryView query={issue} loading="Loading the issue" failure="The issue could not be loaded.">
      {(data) => <IssueDetail issue={data} />}
    </QueryView>
  );
}

function IssueDetail({ issue }: { issue: IssueView }) {
  const me = useMe();
  const can = useCan();
  const navigate = useNavigate();
  const [message, setMessage] = useState("");
  const [deleting, setDeleting] = useState(false);
  const manage = can("MANAGE_ISSUES");
  const own = issue.createdBy.id === me.user.id;
  const comment = useAction(() => apiPost(`/issue/${issue.id}/comment`, { message: message.trim() }), {
    refresh: ["issue"],
    failed: "The comment was not added.",
    onDone: () => setMessage(""),
  });
  const status = useAction((next: "open" | "resolved") => apiPut(`/issue/${issue.id}/status`, { status: next }), {
    refresh: ["issue", "discover"],
    done: (_, next) => (next === "resolved" ? "The issue was resolved" : "The issue was reopened"),
    failed: "The issue was not changed.",
  });
  const remove = useAction(() => apiDelete(`/issue/${issue.id}`), {
    refresh: ["issue", "discover"],
    done: () => "The issue was removed",
    failed: "The issue was not removed.",
    onDone: () => void navigate({ to: "/issues", search: { page: 1, filter: "open", sort: "added" } }),
  });
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (message.trim()) comment.mutate(undefined);
  };
  return (
    <article>
      <PageHeader
        title={issue.title}
        description={
          <span className="flex flex-wrap items-center gap-2">
            <Badge tone={issue.status === "open" ? "warn" : "ok"}>{ISSUE_STATUS_LABEL[issue.status]}</Badge>
            <Badge>{ISSUE_KIND_LABEL[issue.kind]}</Badge>
            {issue.is4k ? <Badge tone="accent">4K</Badge> : null}
            {issue.season !== null ? <span>Season {issue.season}{issue.episode !== null ? `, episode ${issue.episode}` : ""}</span> : null}
            <Link to="/discover/title/$mediaType/$id" params={{ mediaType: issue.mediaType, id: issue.foreignId }} search={{ source: issue.source }} className="text-accent hover:underline">
              Go to the title
            </Link>
          </span>
        }
        actions={
          <>
            {manage || own ? (
              issue.status === "open" ? (
                <Button icon="check" busy={status.isPending} onClick={() => status.mutate("resolved")}>
                  Resolve
                </Button>
              ) : (
                <Button icon="refresh" busy={status.isPending} onClick={() => status.mutate("open")}>
                  Reopen
                </Button>
              )
            ) : null}
            {manage ? (
              <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
                Remove
              </Button>
            ) : null}
          </>
        }
      />
      <ol className="flex flex-col gap-4">
        {issue.comments.map((one, index) => (
          <Comment key={one.id} issue={issue} comment={one} first={index === 0} />
        ))}
      </ol>
      <form onSubmit={submit} className="mt-6 flex flex-col gap-2">
        <label htmlFor="issue-reply" className="text-sm font-medium">
          Add a comment
        </label>
        <textarea id="issue-reply" className={textArea} value={message} onChange={(event) => setMessage(event.target.value)} />
        <div className="flex justify-end">
          <Button variant="primary" type="submit" busy={comment.isPending} disabled={message.trim() === ""}>
            Comment
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={deleting}
        title="Remove this issue?"
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        Its comments go with it.
      </ConfirmDialog>
    </article>
  );
}
