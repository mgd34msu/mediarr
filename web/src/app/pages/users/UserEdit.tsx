import { useQuery } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPut } from "@/lib/api";
import { useMe } from "@/lib/auth";
import { formatDateTime } from "@/lib/format";
import { USER_TYPE_LABEL, userQuery } from "@/lib/requests";
import type { UserDetail, UserPreferences } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { Switch, TextField } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { PermissionEditor } from "./Permissions";
import { NotificationPreferences, RequestPreferences } from "./Preferences";
import { Avatar } from "./Users";

interface Draft {
  username: string;
  displayName: string;
  email: string;
  disabled: boolean;
  password: string;
  permissions: number;
  preferences: UserPreferences;
}

function draftOf(user: UserDetail): Draft {
  return {
    username: user.username,
    displayName: user.displayName,
    email: user.email ?? "",
    disabled: user.disabled,
    password: "",
    permissions: user.permissions,
    preferences: user.preferences,
  };
}

function Editor({ user }: { user: UserDetail }) {
  const me = useMe();
  const navigate = useNavigate();
  const [draft, setDraft] = useState<Draft>(() => draftOf(user));
  const [deleting, setDeleting] = useState(false);
  const self = user.id === me.user.id;
  const save = useAction(
    () =>
      apiPut<UserDetail>(`/user/${user.id}`, {
        username: draft.username.trim() !== user.username ? draft.username.trim() : null,
        displayName: draft.displayName.trim(),
        email: draft.email.trim(),
        disabled: user.isOwner || self ? null : draft.disabled,
        permissions: user.isOwner ? null : draft.permissions,
        password: draft.password === "" ? null : draft.password,
        preferences: draft.preferences,
      }),
    {
      refresh: ["user"],
      done: (saved) => `${saved.displayName} was saved`,
      failed: `${user.displayName} was not saved.`,
      onDone: (saved) => setDraft(draftOf(saved)),
    },
  );
  const revoke = useAction(() => apiDelete<number>(`/user/${user.id}/session`), {
    refresh: ["authSession"],
    done: (count) => (count === 1 ? "1 session was ended" : `${count} sessions were ended`),
    failed: "The sessions were not ended.",
  });
  const remove = useAction(() => apiDelete(`/user/${user.id}`), {
    refresh: ["user"],
    done: () => `${user.displayName} was removed`,
    failed: `${user.displayName} was not removed.`,
    onDone: () => void navigate({ to: "/users", search: { page: 1, q: "", sort: "created" } }),
  });
  const short = draft.password !== "" && draft.password.length < 8;

  return (
    <>
      <PageHeader
        title={user.displayName}
        description={
          <span className="flex flex-wrap items-center gap-2">
            <Badge>{USER_TYPE_LABEL[user.userType] ?? user.userType}</Badge>
            {user.isOwner ? <Badge tone="accent">Owner</Badge> : null}
            {user.plexUsername ? <span>Plex: {user.plexUsername}</span> : null}
            {user.mediaServerUsername ? <span>Media server: {user.mediaServerUsername}</span> : null}
            <span>Added {formatDateTime(user.createdAt)}</span>
          </span>
        }
        actions={
          <>
            <Button icon="logout" busy={revoke.isPending} onClick={() => revoke.mutate(undefined)}>
              End sessions
            </Button>
            {!user.isOwner && !self ? (
              <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
                Remove
              </Button>
            ) : null}
          </>
        }
      />
      <form
        className="flex flex-col gap-6"
        onSubmit={(event) => {
          event.preventDefault();
          if (!short) save.mutate(undefined);
        }}
        noValidate
      >
        <section className="rounded-xl border border-line bg-surface p-4">
          <div className="mb-4 flex items-center gap-3">
            <Avatar src={user.avatar} className="size-14" />
            <h2 className="text-lg font-semibold">Account</h2>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <TextField label="User name" value={draft.username} onChange={(event) => setDraft({ ...draft, username: event.target.value })} autoComplete="off" />
            <TextField label="Display name" value={draft.displayName} onChange={(event) => setDraft({ ...draft, displayName: event.target.value })} />
            <TextField label="Email" type="email" value={draft.email} onChange={(event) => setDraft({ ...draft, email: event.target.value })} autoComplete="off" />
            <TextField
              label={user.hasPassword ? "New password" : "Password"}
              type="password"
              help={user.hasPassword ? "Left empty, the password stays as it is." : "The user has no password yet; with one, they can sign in with it."}
              error={short ? "At least 8 characters." : undefined}
              value={draft.password}
              onChange={(event) => setDraft({ ...draft, password: event.target.value })}
              autoComplete="new-password"
            />
          </div>
          {!user.isOwner && !self ? (
            <div className="mt-4">
              <Switch label="Disabled" help="A disabled user cannot sign in, and their sessions and keys stop working." checked={draft.disabled} onChange={(disabled) => setDraft({ ...draft, disabled })} />
            </div>
          ) : null}
        </section>
        <section>
          <h2 className="mb-3 text-lg font-semibold">Permissions</h2>
          {user.isOwner ? (
            <p className="text-sm text-ink-muted">The owner may do everything.</p>
          ) : (
            <PermissionEditor value={draft.permissions} onChange={(permissions) => setDraft({ ...draft, permissions })} grantable={me.user.isOwner ? null : me.user.permissions} />
          )}
        </section>
        <RequestPreferences value={draft.preferences} onChange={(preferences) => setDraft({ ...draft, preferences })} quotas={user.quotas} />
        <NotificationPreferences value={draft.preferences} onChange={(preferences) => setDraft({ ...draft, preferences })} />
        <div className="sticky bottom-20 z-10 flex justify-end gap-2 rounded-xl border border-line bg-surface/95 p-3 backdrop-blur md:bottom-4">
          <Button onClick={() => setDraft(draftOf(user))}>Discard</Button>
          <Button variant="primary" type="submit" busy={save.isPending} disabled={short}>
            Save
          </Button>
        </div>
      </form>
      <ConfirmDialog
        open={deleting}
        title={`Remove ${user.displayName}?`}
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        Their requests, issues and sessions go with them.
      </ConfirmDialog>
    </>
  );
}

/** One user, for those who manage users. */
export function UserEditPage() {
  const { id } = useParams({ from: "/users/$id" });
  const user = useQuery(userQuery(Number(id)));
  usePageTitle(user.data?.displayName, "Users");
  return (
    <QueryView query={user} loading="Loading the user" failure="The user could not be loaded.">
      {(data) => <Editor key={`${data.id}:${data.permissions}`} user={data} />}
    </QueryView>
  );
}
