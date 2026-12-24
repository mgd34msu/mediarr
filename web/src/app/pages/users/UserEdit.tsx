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
import { LinkedAccounts, WatchData } from "./Linked";
import { Avatar } from "./Users";
import { WatchlistOf } from "./Watchlist";
import { t } from "@/lib/i18n";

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
        // Only what was changed: a manager may not send some of the values that are there, such
        // as a permission they do not hold themselves.
        username: draft.username.trim() !== user.username ? draft.username.trim() : null,
        displayName: draft.displayName.trim(),
        email: draft.email.trim() !== (user.email ?? "") ? draft.email.trim() : null,
        disabled: user.isOwner || self ? null : draft.disabled,
        permissions: user.isOwner || draft.permissions === user.permissions ? null : draft.permissions,
        password: draft.password === "" ? null : draft.password,
        preferences: draft.preferences,
      }),
    {
      refresh: ["user"],
      done: (saved) => t("{displayName} was saved", { displayName: saved.displayName }),
      failed: t("{displayName} was not saved.", { displayName: user.displayName }),
      onDone: (saved) => setDraft(draftOf(saved)),
    },
  );
  const revoke = useAction(() => apiDelete<number>(`/user/${user.id}/session`), {
    refresh: ["authSession"],
    done: (count) => (count === 1 ? t("1 session was ended") : t("{count} sessions were ended", { count })),
    failed: t("The sessions were not ended."),
  });
  const remove = useAction(() => apiDelete(`/user/${user.id}`), {
    refresh: ["user"],
    done: () => t("{displayName} was removed", { displayName: user.displayName }),
    failed: t("{displayName} was not removed.", { displayName: user.displayName }),
    leave: () => void navigate({ to: "/users", search: { page: 1, q: "", sort: "created" } }),
  });
  const short = draft.password !== "" && draft.password.length < 8;

  return (
    <>
      <PageHeader
        title={user.displayName}
        description={
          <span className="flex flex-wrap items-center gap-2">
            <Badge>{USER_TYPE_LABEL[user.userType] ?? user.userType}</Badge>
            {user.isOwner ? <Badge tone="accent">{t("Owner")}</Badge> : null}
            {user.plexUsername ? <span>{t("Plex: {plexUsername}", { plexUsername: user.plexUsername })}</span> : null}
            {user.mediaServerUsername ? <span>{t("Media server: {mediaServerUsername}", { mediaServerUsername: user.mediaServerUsername })}</span> : null}
            <span>{t("Added {dateTime}", { dateTime: formatDateTime(user.createdAt) })}</span>
          </span>
        }
        actions={
          <>
            <Button icon="logout" busy={revoke.isPending} onClick={() => revoke.mutate(undefined)}>
              {t("End sessions")}
            </Button>
            {!user.isOwner && !self ? (
              <Button variant="quiet" icon="trash" onClick={() => setDeleting(true)}>
                {t("Remove")}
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
            <h2 className="text-lg font-semibold">{t("Account")}</h2>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <TextField label={t("User name")} value={draft.username} onChange={(event) => setDraft({ ...draft, username: event.target.value })} autoComplete="off" />
            <TextField label={t("Display name")} value={draft.displayName} onChange={(event) => setDraft({ ...draft, displayName: event.target.value })} />
            <TextField label={t("Email")} type="email" value={draft.email} onChange={(event) => setDraft({ ...draft, email: event.target.value })} autoComplete="off" />
            <TextField
              label={user.hasPassword ? t("New password") : t("Password")}
              type="password"
              help={user.hasPassword ? t("Left empty, the password stays as it is.") : t("The user has no password yet; with one, they can sign in with it.")}
              error={short ? t("At least 8 characters.") : undefined}
              value={draft.password}
              onChange={(event) => setDraft({ ...draft, password: event.target.value })}
              autoComplete="new-password"
            />
          </div>
          {!user.isOwner && !self ? (
            <div className="mt-4">
              <Switch label={t("Disabled")} help={t("A disabled user cannot sign in, and their sessions and keys stop working.")} checked={draft.disabled} onChange={(disabled) => setDraft({ ...draft, disabled })} />
            </div>
          ) : null}
        </section>
        <section>
          <h2 className="mb-3 text-lg font-semibold">{t("Permissions")}</h2>
          {user.isOwner ? (
            <p className="text-sm text-ink-muted">{t("The owner may do everything.")}</p>
          ) : (
            <PermissionEditor value={draft.permissions} onChange={(permissions) => setDraft({ ...draft, permissions })} grantable={me.user.isOwner ? null : me.user.permissions} />
          )}
        </section>
        <RequestPreferences value={draft.preferences} onChange={(preferences) => setDraft({ ...draft, preferences })} quotas={user.quotas} />
        <NotificationPreferences value={draft.preferences} onChange={(preferences) => setDraft({ ...draft, preferences })} />
        <div
          data-save-bar=""
          className="sticky bottom-[calc(4.5rem+env(safe-area-inset-bottom))] z-10 flex flex-wrap justify-end gap-2 rounded-xl border border-line bg-surface/95 p-3 backdrop-blur md:bottom-4"
        >
          <Button onClick={() => setDraft(draftOf(user))}>{t("Discard")}</Button>
          <Button variant="primary" type="submit" busy={save.isPending} disabled={short}>
            {t("Save")}
          </Button>
        </div>
      </form>
      <div className="mt-6 flex flex-col gap-6">
        <LinkedAccounts user={user} own={false} />
        <WatchData user={user} own={false} />
        <WatchlistOf userId={user.id} />
      </div>
      <ConfirmDialog
        open={deleting}
        title={t("Remove {displayName}?", { displayName: user.displayName })}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => remove.mutate(undefined)}
        onClose={() => setDeleting(false)}
      >
        {t("Their sessions, API keys and watchlist go with them. Their requests and issues are kept.")}
      </ConfirmDialog>
    </>
  );
}

/** One user, for those who manage users. */
export function UserEditPage() {
  const { id } = useParams({ from: "/users/$id" });
  const user = useQuery(userQuery(Number(id)));
  usePageTitle(user.data?.displayName, t("Users"));
  return (
    <QueryView query={user} loading={t("Loading the user")} failure={t("The user could not be loaded.")}>
      {(data) => <Editor key={`${data.id}:${data.permissions}`} user={data} />}
    </QueryView>
  );
}
