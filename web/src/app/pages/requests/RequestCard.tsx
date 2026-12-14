import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { useCan, useMe } from "@/lib/auth";
import { formatDateTime, formatRelative } from "@/lib/format";
import { rootFoldersQuery } from "@/lib/queries";
import { localSrc, REQUEST_STATUS_LABEL, REQUEST_STATUS_TONE, usersQuery } from "@/lib/requests";
import type { MediaRequestView, RootFolder } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";

const REFRESH = ["mediaRequest", "discover"];

/** Where a request goes: root folder, quality profile and tags, for those who may choose them. */
export interface Placement {
  rootFolderId: number | null;
  profileId: number | null;
  tags: number[];
}

/** The fields of a placement. The profile is given by its id, as the release settings number them. */
export function PlacementFields({ mediaType, value, onChange }: { mediaType: string; value: Placement; onChange: (value: Placement) => void }) {
  const folders = useQuery(rootFoldersQuery());
  const usable = (folders.data ?? []).filter((folder: RootFolder) => folder.mediaType === mediaType);
  return (
    <div className="flex flex-col gap-4">
      <SelectField
        label="Root folder"
        help="Left at the default, the request rules, the requester's defaults and the request settings choose."
        value={value.rootFolderId === null ? "" : String(value.rootFolderId)}
        onChange={(event) => onChange({ ...value, rootFolderId: event.target.value === "" ? null : Number(event.target.value) })}
      >
        <option value="">Default</option>
        {usable.map((folder) => (
          <option key={folder.id} value={folder.id}>
            {folder.name || folder.path}
          </option>
        ))}
      </SelectField>
      <TextField
        label="Quality profile id"
        help="Left empty, the default profile is used."
        inputMode="numeric"
        value={value.profileId === null ? "" : String(value.profileId)}
        onChange={(event) => {
          const textValue = event.target.value.trim();
          const number = Number(textValue);
          onChange({ ...value, profileId: textValue === "" || !Number.isSafeInteger(number) ? null : number });
        }}
      />
      <TagPicker value={value.tags} onChange={(tags) => onChange({ ...value, tags })} />
    </div>
  );
}

function ApproveDialog({ request, open, onClose }: { request: MediaRequestView; open: boolean; onClose: () => void }) {
  const [placement, setPlacement] = useState<Placement>({ rootFolderId: request.rootFolderId, profileId: request.profileId, tags: request.tags });
  const approve = useAction(() => apiPost<MediaRequestView>(`/request/${request.id}/approve`, { rootFolderId: placement.rootFolderId, profileId: placement.profileId, tags: placement.tags }), {
    refresh: REFRESH,
    done: (result) => (result.status === "failed" ? undefined : `${request.title} was approved`),
    failed: `${request.title} was not approved.`,
    onDone: onClose,
  });
  return (
    <Dialog
      open={open}
      title={`Approve ${request.title}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" icon="check" busy={approve.isPending} onClick={() => approve.mutate(undefined)}>
            Approve
          </Button>
        </>
      }
    >
      <p className="mb-4 text-sm text-ink-muted">Approving adds it to the library where chosen here, and starts a search for it when the request settings say so.</p>
      <PlacementFields mediaType={request.mediaType} value={placement} onChange={setPlacement} />
    </Dialog>
  );
}

function DeclineDialog({ request, open, onClose }: { request: MediaRequestView; open: boolean; onClose: () => void }) {
  const [reason, setReason] = useState("");
  const decline = useAction(() => apiPost<MediaRequestView>(`/request/${request.id}/decline`, { reason: reason.trim() || null }), {
    refresh: REFRESH,
    done: () => `${request.title} was declined`,
    failed: `${request.title} was not declined.`,
    onDone: onClose,
  });
  return (
    <Dialog
      open={open}
      title={`Decline ${request.title}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="danger" busy={decline.isPending} onClick={() => decline.mutate(undefined)}>
            Decline
          </Button>
        </>
      }
    >
      <TextField label="Reason" help="Optional. The requester is told." value={reason} onChange={(event) => setReason(event.target.value)} />
    </Dialog>
  );
}

function EditDialog({ request, open, onClose }: { request: MediaRequestView; open: boolean; onClose: () => void }) {
  const can = useCan();
  const advanced = can("REQUEST_ADVANCED", "MANAGE_REQUESTS");
  const manage = can("MANAGE_REQUESTS");
  const [fourK, setFourK] = useState(request.is4k);
  const [kept, setKept] = useState<Set<number>>(() => new Set(request.items.map((item) => item.id)));
  const [placement, setPlacement] = useState<Placement>({ rootFolderId: request.rootFolderId, profileId: request.profileId, tags: request.tags });
  const [userId, setUserId] = useState(request.requestedBy.id);
  const users = useQuery({ ...usersQuery({ page: 1, search: "", sort: "name" }), enabled: open && manage });
  const items = request.items;
  const seasons = items.filter((item) => item.kind === "season" && kept.has(item.id)).map((item) => item.number ?? 0);
  const albums = items.filter((item) => item.kind === "album" && kept.has(item.id)).map((item) => item.foreignId ?? "");
  const save = useAction(
    () =>
      apiPut<MediaRequestView>(`/request/${request.id}`, {
        is4k: fourK,
        ...(items.some((item) => item.kind === "season") ? { seasons } : {}),
        ...(items.some((item) => item.kind === "album") ? { albums } : {}),
        ...(advanced ? { rootFolderId: placement.rootFolderId, profileId: placement.profileId, tags: placement.tags } : {}),
        ...(manage && userId !== request.requestedBy.id ? { userId } : {}),
      }),
    { refresh: REFRESH, done: () => `${request.title} was changed`, failed: `${request.title} was not changed.`, onDone: onClose },
  );
  return (
    <Dialog
      open={open}
      title={`Change the request for ${request.title}`}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" busy={save.isPending} disabled={items.length > 0 && !request.whole && kept.size === 0} onClick={() => save.mutate(undefined)}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Switch label="4K" help="The 4K version rather than the standard one." checked={fourK} onChange={setFourK} />
        {items.length > 0 && !request.whole ? (
          <fieldset className="flex flex-col gap-1">
            <legend className="mb-1 text-sm font-medium">{items[0]?.kind === "album" ? "Albums" : "Seasons"}</legend>
            {items.map((item) => (
              <label key={item.id} className="flex min-h-11 items-center gap-3 text-sm">
                <input
                  type="checkbox"
                  className="size-5 accent-(--color-accent)"
                  checked={kept.has(item.id)}
                  onChange={(event) => {
                    const next = new Set(kept);
                    if (event.target.checked) next.add(item.id);
                    else next.delete(item.id);
                    setKept(next);
                  }}
                />
                {item.name}
              </label>
            ))}
          </fieldset>
        ) : null}
        {manage ? (
          <SelectField label="Requested by" value={String(userId)} onChange={(event) => setUserId(Number(event.target.value))}>
            <option value={request.requestedBy.id}>{request.requestedBy.displayName}</option>
            {(users.data?.records ?? [])
              .filter((user) => user.id !== request.requestedBy.id)
              .map((user) => (
                <option key={user.id} value={user.id}>
                  {user.displayName}
                </option>
              ))}
          </SelectField>
        ) : null}
        {advanced ? <PlacementFields mediaType={request.mediaType} value={placement} onChange={setPlacement} /> : null}
      </div>
    </Dialog>
  );
}

/** One request: what, by whom, where it stands, and what may be done with it. */
export function RequestCard({ request, showTitle = true }: { request: MediaRequestView; showTitle?: boolean }) {
  const me = useMe();
  const can = useCan();
  const manage = can("MANAGE_REQUESTS");
  const own = request.requestedBy.id === me.user.id;
  const [open, setOpen] = useState<"approve" | "decline" | "edit" | "delete" | null>(null);
  const close = () => setOpen(null);
  const retry = useAction(() => apiPost<MediaRequestView>(`/request/${request.id}/retry`), {
    refresh: REFRESH,
    done: (result) => (result.status === "failed" ? undefined : `${request.title} was tried again`),
    failed: `${request.title} was not tried again.`,
  });
  const remove = useAction(() => apiDelete(`/request/${request.id}`), { refresh: REFRESH, done: () => `The request for ${request.title} was removed`, failed: "The request was not removed.", onDone: close });
  const poster = localSrc(request.poster, 250);
  const backdrop = localSrc(request.backdrop, 360);
  const pending = request.status === "pending";
  const parts = request.items.map((item) => item.name);

  return (
    <article className="relative overflow-hidden rounded-xl border border-line bg-surface" data-testid="request-card">
      {showTitle && backdrop ? (
        <>
          <img src={backdrop} alt="" loading="lazy" className="absolute inset-0 size-full object-cover opacity-15" />
          <div className="absolute inset-0 bg-gradient-to-r from-surface via-surface/90 to-surface/60" />
        </>
      ) : null}
      <div className="relative flex flex-col gap-4 p-4 sm:flex-row sm:items-center">
        <div className="flex min-w-0 flex-1 gap-4">
          {showTitle ? (
            <Link
              to="/discover/title/$mediaType/$id"
              params={{ mediaType: request.mediaType, id: request.foreignId }}
              search={{ source: request.source }}
              className="shrink-0"
              aria-hidden="true"
              tabIndex={-1}
            >
              {poster ? (
                <img src={poster} alt="" loading="lazy" className="aspect-[2/3] w-16 rounded-md object-cover sm:w-20" />
              ) : (
                <div className="flex aspect-[2/3] w-16 items-center justify-center rounded-md bg-surface-raised sm:w-20">
                  <Icon name="film" />
                </div>
              )}
            </Link>
          ) : null}
          <div className="min-w-0 flex-1">
            {showTitle ? (
              <Link
                to="/discover/title/$mediaType/$id"
                params={{ mediaType: request.mediaType, id: request.foreignId }}
                search={{ source: request.source }}
                className="line-clamp-2 font-semibold hover:underline"
              >
                {request.title}
                {request.year ? <span className="font-normal text-ink-muted"> ({request.year})</span> : null}
              </Link>
            ) : null}
            <div className="mt-1 flex flex-wrap items-center gap-2">
              <Badge tone={REQUEST_STATUS_TONE[request.status]}>{REQUEST_STATUS_LABEL[request.status]}</Badge>
              {request.is4k ? <Badge tone="accent">4K</Badge> : null}
              {request.autoRequested ? <Badge>From the watchlist</Badge> : null}
              <span className="text-xs text-ink-muted">{request.versionName}</span>
            </div>
            <p className="mt-1 text-sm text-ink-muted">
              {request.whole ? "Everything" : parts.length > 0 ? parts.join(", ") : null}
            </p>
            <p className="mt-1 text-xs text-ink-muted">
              Requested by {request.requestedBy.displayName} <time title={formatDateTime(request.createdAt)}>{formatRelative(request.createdAt)}</time>
              {request.modifiedBy && !pending ? ` · ${request.status === "declined" ? "declined" : "handled"} by ${request.modifiedBy.displayName}` : null}
            </p>
            {request.declineReason ? <p className="mt-1 text-sm">Reason: {request.declineReason}</p> : null}
            {request.note ? <p className="mt-1 text-sm text-warn">{request.note}</p> : null}
          </div>
        </div>
        <div className="flex flex-wrap gap-2 sm:justify-end">
          {manage && pending ? (
            <>
              <Button variant="primary" icon="check" onClick={() => setOpen("approve")}>
                Approve
              </Button>
              <Button variant="danger" icon="close" onClick={() => setOpen("decline")}>
                Decline
              </Button>
            </>
          ) : null}
          {manage && request.status === "failed" ? (
            <Button icon="refresh" busy={retry.isPending} onClick={() => retry.mutate(undefined)}>
              Try again
            </Button>
          ) : null}
          {(manage || (own && pending)) && request.status !== "available" ? (
            <Button icon="edit" onClick={() => setOpen("edit")}>
              Change
            </Button>
          ) : null}
          {manage || (own && pending) ? (
            <Button variant="quiet" icon="trash" onClick={() => setOpen("delete")}>
              {own && pending && !manage ? "Cancel request" : "Remove"}
            </Button>
          ) : null}
        </div>
      </div>
      {open === "approve" ? <ApproveDialog request={request} open onClose={close} /> : null}
      {open === "decline" ? <DeclineDialog request={request} open onClose={close} /> : null}
      {open === "edit" ? <EditDialog request={request} open onClose={close} /> : null}
      <ConfirmDialog
        open={open === "delete"}
        title={`Remove the request for ${request.title}?`}
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={close}
      >
        What it added to the library stays there.
      </ConfirmDialog>
    </article>
  );
}
