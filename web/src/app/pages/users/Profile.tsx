import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut, urlBase } from "@/lib/api";
import { authStatusQuery, useMe } from "@/lib/auth";
import { formatDateTime, formatRelative } from "@/lib/format";
import { apiKeysQuery, myWatchlistQuery, sessionsQuery, USER_TYPE_LABEL } from "@/lib/requests";
import type { UserApiKeyCreated, UserDetail, UserPreferences } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { ConfirmDialog } from "@/ui/Dialog";
import { Badge, Banner, EmptyState } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { PageHeader } from "@/ui/PageHeader";
import { DisplayPreferences, NotificationPreferences, QuotaSummary } from "./Preferences";
import { Avatar } from "./Users";
import { forgetBrowserPush } from "./forgetBrowserPush";
import { LinkedAccounts, WatchData } from "./Linked";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface p-4";

function ProfileForm({ profile }: { profile: UserDetail }) {
  const [displayName, setDisplayName] = useState(profile.displayName);
  const [email, setEmail] = useState(profile.email ?? "");
  const [preferences, setPreferences] = useState<UserPreferences>(profile.preferences);
  const save = useAction(() => apiPut<UserDetail>("/me/profile", { displayName: displayName.trim(), email: email.trim(), preferences }), {
    refresh: ["authMe", "myProfile", "user", "discover"],
    done: () => t("Your profile was saved"),
    failed: t("Your profile was not saved."),
  });
  return (
    <form
      className="flex flex-col gap-6"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(undefined);
      }}
      noValidate
    >
      <section className={card}>
        <div className="mb-4 flex items-center gap-3">
          <Avatar src={profile.avatar} className="size-14" />
          <div>
            <h2 className="text-lg font-semibold">{profile.username}</h2>
            <p className="text-sm text-ink-muted">
              {profile.isOwner ? t("{kind} account · owner", { kind: USER_TYPE_LABEL[profile.userType] ?? profile.userType }) : t("{kind} account", { kind: USER_TYPE_LABEL[profile.userType] ?? profile.userType })}
            </p>
          </div>
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField label={t("Display name")} value={displayName} onChange={(event) => setDisplayName(event.target.value)} />
          <TextField label={t("Email")} type="email" value={email} onChange={(event) => setEmail(event.target.value)} />
        </div>
      </section>
      <QuotaSummary quotas={profile.quotas} />
      <DisplayPreferences value={preferences} onChange={setPreferences} />
      <NotificationPreferences value={preferences} onChange={setPreferences} own />
      <div className="flex justify-end">
        <Button variant="primary" type="submit" busy={save.isPending}>
          {t("Save")}
        </Button>
      </div>
    </form>
  );
}

function PasswordCard({ hasPassword }: { hasPassword: boolean }) {
  const [current, setCurrent] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const change = useAction(() => apiPut("/me/password", { current: hasPassword ? current : null, password }), {
    // Who is signed in says whether there is a password, which the next change must give.
    refresh: ["authSession", "authMe", "myProfile"],
    done: () => t("Your password was changed. Your other sessions were ended."),
    failed: t("Your password was not changed."),
    onDone: () => {
      setCurrent("");
      setPassword("");
      setAgain("");
    },
  });
  const short = password !== "" && password.length < 8;
  const mismatch = again !== "" && again !== password;
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{hasPassword ? t("Change the password") : t("Set a password")}</h2>
      <form
        className="mt-4 grid gap-4 sm:grid-cols-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!short && password !== "" && again === password) change.mutate(undefined);
        }}
        noValidate
      >
        {hasPassword ? (
          <TextField label={t("Current password")} type="password" autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} />
        ) : null}
        <TextField
          label={t("New password")}
          type="password"
          autoComplete="new-password"
          error={short ? t("At least 8 characters.") : undefined}
          value={password}
          onChange={(event) => setPassword(event.target.value)}
        />
        <TextField
          label={t("New password again")}
          type="password"
          autoComplete="new-password"
          error={mismatch ? t("Not the same.") : undefined}
          value={again}
          onChange={(event) => setAgain(event.target.value)}
        />
        <div className="sm:col-span-3 flex justify-end">
          <Button type="submit" busy={change.isPending} disabled={password === "" || short || again !== password || (hasPassword && current === "")}>
            {hasPassword ? t("Change") : t("Set")}
          </Button>
        </div>
      </form>
    </section>
  );
}

function SessionsCard() {
  const sessions = useQuery(sessionsQuery());
  const revoke = useAction((id: string) => apiDelete(`/me/session/${encodeURIComponent(id)}`), { refresh: ["authSession"], done: () => t("The session was ended"), failed: t("The session was not ended.") });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{t("Where you are signed in")}</h2>
      <QueryView query={sessions} loading={t("Loading sessions")} failure={t("The sessions could not be loaded.")} compact>
        {(list) => (
          <ul className="mt-3 divide-y divide-line">
            {list.map((session) => (
              <li key={session.id} className="flex flex-wrap items-center gap-3 py-3">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">{session.userAgent ?? t("Unknown browser")}</p>
                  <p className="text-xs text-ink-muted">
                    {[session.method, session.address, t("last seen {when}", { when: formatRelative(session.lastSeenAt) }), t("until {date}", { date: formatDateTime(session.expiresAt) })].filter(Boolean).join(" · ")}
                  </p>
                </div>
                {session.current ? (
                  <Badge tone="ok">{t("This one")}</Badge>
                ) : (
                  <Button variant="quiet" icon="logout" onClick={() => revoke.mutate(session.id)}>
                    {t("End")}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </QueryView>
    </section>
  );
}

function ApiKeysCard() {
  const keys = useQuery(apiKeysQuery());
  const [name, setName] = useState("");
  const [created, setCreated] = useState<UserApiKeyCreated | null>(null);
  const [deleting, setDeleting] = useState<number | null>(null);
  const create = useAction(() => apiPost<UserApiKeyCreated>("/me/apikey", { name: name.trim() }), {
    refresh: ["userApiKey"],
    failed: t("The key was not made."),
    onDone: (key) => {
      setCreated(key);
      setName("");
    },
  });
  const remove = useAction((id: number) => apiDelete(`/me/apikey/${id}`), { refresh: ["userApiKey"], done: () => t("The key was removed"), failed: t("The key was not removed."), onDone: () => setDeleting(null) });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{t("API keys")}</h2>
      <p className="mt-1 text-sm text-ink-muted">{t("For programs that act as you: sent as the X-Api-Key header. A key may do what you may.")}</p>
      {created ? (
        <div className="mt-3">
          <Banner tone="ok" title={t("The key “{name}” was made. Copy it now: it is not shown again.", { name: created.name })}>
            <code className="block rounded bg-canvas p-2 font-mono text-sm break-all text-ink select-all">{created.secret}</code>
          </Banner>
        </div>
      ) : null}
      <form
        className="mt-3 flex flex-wrap items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (name.trim()) create.mutate(undefined);
        }}
      >
        <div className="min-w-0 flex-1 basis-60">
          <TextField label={t("Name of a new key")} value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        <Button type="submit" icon="key" busy={create.isPending} disabled={name.trim() === ""}>
          {t("Make a key")}
        </Button>
      </form>
      <QueryView query={keys} loading={t("Loading keys")} failure={t("The keys could not be loaded.")} compact>
        {(list) =>
          list.length === 0 ? null : (
            <ul className="mt-3 divide-y divide-line">
              {list.map((key) => (
                <li key={key.id} className="flex flex-wrap items-center gap-3 py-3">
                  <div className="min-w-0 flex-1">
                    <p className="text-sm font-medium">{key.name}</p>
                    <p className="text-xs text-ink-muted">
                      <code>{key.prefix}…</code>{" "}{key.lastUsedAt ? t("· made {made} · last used {used}", { made: formatRelative(key.createdAt), used: formatRelative(key.lastUsedAt) }) : t("· made {made} · never used", { made: formatRelative(key.createdAt) })}
                    </p>
                  </div>
                  <Button variant="quiet" icon="trash" onClick={() => setDeleting(key.id)}>
                    {t("Remove")}
                  </Button>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={deleting !== null}
        title={t("Remove this key?")}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => deleting !== null && remove.mutate(deleting)}
        onClose={() => setDeleting(null)}
      >
        {t("Programs that use it stop working.")}
      </ConfirmDialog>
    </section>
  );
}

function WatchlistCard() {
  const watchlist = useQuery(myWatchlistQuery());
  const remove = useAction((id: number) => apiDelete(`/me/watchlist/${id}`), { refresh: ["userWatchlist"], failed: t("It was not taken off your watchlist.") });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{t("Watchlist")}</h2>
      <QueryView query={watchlist} loading={t("Loading the watchlist")} failure={t("The watchlist could not be loaded.")} compact>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="star" title={t("Nothing on your watchlist")}>
              {t("Add titles from their pages, or from your Plex watchlist.")}
            </EmptyState>
          ) : (
            <ul className="mt-3 divide-y divide-line">
              {list.map((entry) => (
                <li key={entry.id} className="flex items-center gap-3 py-2">
                  <Link
                    to="/discover/title/$mediaType/$id"
                    params={{ mediaType: entry.mediaType, id: entry.foreignId }}
                    search={{ source: entry.source }}
                    className="min-w-0 flex-1 truncate text-sm hover:underline"
                  >
                    {entry.title}
                  </Link>
                  <Button variant="quiet" icon="close" onClick={() => remove.mutate(entry.id)}>
                    {t("Take off")}
                  </Button>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </section>
  );
}

/** One's own account: profile, password, sessions, keys and watchlist. */
export function ProfilePage() {
  usePageTitle(t("Your account"));
  const me = useMe();
  const queryClient = useQueryClient();
  const status = useQuery(authStatusQuery());
  const profile = useQuery({ queryKey: ["myProfile"], queryFn: ({ signal }) => apiGet<UserDetail>("/me/profile", signal) });
  const signOut = useAction(async () => {
    await forgetBrowserPush();
    return apiPost("/auth/logout");
  }, {
    refresh: [],
    failed: t("You were not signed out."),
    onDone: () => {
      queryClient.clear();
      // With single sign-on as the method, the sign-in page goes on to the provider by itself,
      // which still knows the person and would sign them in again. `local` keeps it from that.
      if (status.data?.oidcLogin && status.data.method === "oidc") window.history.replaceState(null, "", `${urlBase()}/?local`);
      window.location.reload();
    },
  });
  return (
    <>
      <PageHeader
        title={t("Your account")}
        description={t("Signed in as {displayName}.", { displayName: me.user.displayName })}
        actions={
          <Button icon="logout" busy={signOut.isPending} onClick={() => signOut.mutate(undefined)}>
            {t("Sign out")}
          </Button>
        }
      />
      <div className="flex flex-col gap-6">
        <QueryView query={profile} loading={t("Loading your profile")} failure={t("Your profile could not be loaded.")}>
          {(data) => <ProfileForm key={data.id} profile={data} />}
        </QueryView>
        {profile.data ? <LinkedAccounts user={profile.data} own /> : null}
        {profile.data ? <WatchData user={profile.data} own /> : null}
        {/* Also for someone who signs in elsewhere: without a password of their own they cannot unlink that account. The owner may always sign in with one. */}
        {me.user.userType === "local" || me.user.hasPassword || me.user.isOwner || status.data?.localLogin ? <PasswordCard hasPassword={me.user.hasPassword} /> : null}
        <SessionsCard />
        <ApiKeysCard />
        <WatchlistCard />
      </div>
    </>
  );
}
