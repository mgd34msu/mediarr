import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { useMe } from "@/lib/auth";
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

const card = "rounded-xl border border-line bg-surface p-4";

function ProfileForm({ profile }: { profile: UserDetail }) {
  const [displayName, setDisplayName] = useState(profile.displayName);
  const [email, setEmail] = useState(profile.email ?? "");
  const [preferences, setPreferences] = useState<UserPreferences>(profile.preferences);
  const save = useAction(() => apiPut<UserDetail>("/me/profile", { displayName: displayName.trim(), email: email.trim(), preferences }), {
    refresh: ["authMe", "myProfile", "user", "discover"],
    done: () => "Your profile was saved",
    failed: "Your profile was not saved.",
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
              {USER_TYPE_LABEL[profile.userType] ?? profile.userType} account{profile.isOwner ? " · owner" : ""}
            </p>
          </div>
        </div>
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField label="Display name" value={displayName} onChange={(event) => setDisplayName(event.target.value)} />
          <TextField label="Email" type="email" value={email} onChange={(event) => setEmail(event.target.value)} />
        </div>
      </section>
      <QuotaSummary quotas={profile.quotas} />
      <DisplayPreferences value={preferences} onChange={setPreferences} />
      <NotificationPreferences value={preferences} onChange={setPreferences} />
      <div className="flex justify-end">
        <Button variant="primary" type="submit" busy={save.isPending}>
          Save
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
    refresh: ["authSession", "myProfile"],
    done: () => "Your password was changed. Your other sessions were ended.",
    failed: "Your password was not changed.",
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
      <h2 className="text-lg font-semibold">{hasPassword ? "Change the password" : "Set a password"}</h2>
      <form
        className="mt-4 grid gap-4 sm:grid-cols-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!short && !mismatch && password !== "") change.mutate(undefined);
        }}
        noValidate
      >
        {hasPassword ? (
          <TextField label="Current password" type="password" autoComplete="current-password" value={current} onChange={(event) => setCurrent(event.target.value)} />
        ) : null}
        <TextField
          label="New password"
          type="password"
          autoComplete="new-password"
          error={short ? "At least 8 characters." : undefined}
          value={password}
          onChange={(event) => setPassword(event.target.value)}
        />
        <TextField
          label="New password again"
          type="password"
          autoComplete="new-password"
          error={mismatch ? "Not the same." : undefined}
          value={again}
          onChange={(event) => setAgain(event.target.value)}
        />
        <div className="sm:col-span-3 flex justify-end">
          <Button type="submit" busy={change.isPending} disabled={password === "" || short || mismatch || (hasPassword && current === "")}>
            {hasPassword ? "Change" : "Set"}
          </Button>
        </div>
      </form>
    </section>
  );
}

function SessionsCard() {
  const sessions = useQuery(sessionsQuery());
  const revoke = useAction((id: string) => apiDelete(`/me/session/${encodeURIComponent(id)}`), { refresh: ["authSession"], done: () => "The session was ended", failed: "The session was not ended." });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">Where you are signed in</h2>
      <QueryView query={sessions} loading="Loading sessions" failure="The sessions could not be loaded." compact>
        {(list) => (
          <ul className="mt-3 divide-y divide-line">
            {list.map((session) => (
              <li key={session.id} className="flex flex-wrap items-center gap-3 py-3">
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">{session.userAgent ?? "Unknown browser"}</p>
                  <p className="text-xs text-ink-muted">
                    {[session.method, session.address, `last seen ${formatRelative(session.lastSeenAt)}`, `until ${formatDateTime(session.expiresAt)}`].filter(Boolean).join(" · ")}
                  </p>
                </div>
                {session.current ? (
                  <Badge tone="ok">This one</Badge>
                ) : (
                  <Button variant="quiet" icon="logout" onClick={() => revoke.mutate(session.id)}>
                    End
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
    failed: "The key was not made.",
    onDone: (key) => {
      setCreated(key);
      setName("");
    },
  });
  const remove = useAction((id: number) => apiDelete(`/me/apikey/${id}`), { refresh: ["userApiKey"], done: () => "The key was removed", failed: "The key was not removed.", onDone: () => setDeleting(null) });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">API keys</h2>
      <p className="mt-1 text-sm text-ink-muted">For programs that act as you: sent as the X-Api-Key header. A key may do what you may.</p>
      {created ? (
        <div className="mt-3">
          <Banner tone="ok" title={`The key “${created.name}” was made. Copy it now: it is not shown again.`}>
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
          <TextField label="Name of a new key" value={name} onChange={(event) => setName(event.target.value)} />
        </div>
        <Button type="submit" icon="key" busy={create.isPending} disabled={name.trim() === ""}>
          Make a key
        </Button>
      </form>
      <QueryView query={keys} loading="Loading keys" failure="The keys could not be loaded." compact>
        {(list) =>
          list.length === 0 ? null : (
            <ul className="mt-3 divide-y divide-line">
              {list.map((key) => (
                <li key={key.id} className="flex flex-wrap items-center gap-3 py-3">
                  <div className="min-w-0 flex-1">
                    <p className="text-sm font-medium">{key.name}</p>
                    <p className="text-xs text-ink-muted">
                      <code>{key.prefix}…</code> · made {formatRelative(key.createdAt)} · {key.lastUsedAt ? `last used ${formatRelative(key.lastUsedAt)}` : "never used"}
                    </p>
                  </div>
                  <Button variant="quiet" icon="trash" onClick={() => setDeleting(key.id)}>
                    Remove
                  </Button>
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
      <ConfirmDialog
        open={deleting !== null}
        title="Remove this key?"
        confirmLabel="Remove"
        destructive
        busy={remove.isPending}
        onConfirm={() => deleting !== null && remove.mutate(deleting)}
        onClose={() => setDeleting(null)}
      >
        Programs that use it stop working.
      </ConfirmDialog>
    </section>
  );
}

function WatchlistCard() {
  const watchlist = useQuery(myWatchlistQuery());
  const remove = useAction((id: number) => apiDelete(`/me/watchlist/${id}`), { refresh: ["userWatchlist"], failed: "It was not taken off your watchlist." });
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">Watchlist</h2>
      <QueryView query={watchlist} loading="Loading the watchlist" failure="The watchlist could not be loaded." compact>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="star" title="Nothing on your watchlist">
              Add titles from their pages, or from your Plex watchlist.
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
                    Take off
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
  usePageTitle("Your account");
  const me = useMe();
  const queryClient = useQueryClient();
  const profile = useQuery({ queryKey: ["myProfile"], queryFn: ({ signal }) => apiGet<UserDetail>("/me/profile", signal) });
  const signOut = useAction(() => apiPost("/auth/logout"), {
    refresh: [],
    failed: "You were not signed out.",
    onDone: () => {
      queryClient.clear();
      window.location.reload();
    },
  });
  return (
    <>
      <PageHeader
        title="Your account"
        description={`Signed in as ${me.user.displayName}.`}
        actions={
          <Button icon="logout" busy={signOut.isPending} onClick={() => signOut.mutate(undefined)}>
            Sign out
          </Button>
        }
      />
      <div className="flex flex-col gap-6">
        <QueryView query={profile} loading="Loading your profile" failure="Your profile could not be loaded.">
          {(data) => <ProfileForm key={data.id} profile={data} />}
        </QueryView>
        {me.user.userType === "local" || me.user.hasPassword ? <PasswordCard hasPassword={me.user.hasPassword} /> : null}
        <SessionsCard />
        <ApiKeysCard />
        <WatchlistCard />
      </div>
    </>
  );
}
