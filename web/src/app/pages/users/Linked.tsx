import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { apiDelete, apiGet, apiPost } from "@/lib/api";
import { authStatusQuery } from "@/lib/auth";
import { formatRelative } from "@/lib/format";
import type { AuthPlexPin, AuthQuickConnect, AuthQuickConnectState, UserDetail, UserLinkPlexResult, UserWatchData } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Banner, EmptyState } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { t } from "@/lib/i18n";

const card = "rounded-xl border border-line bg-surface p-4";
const POLL_MS = 2000;

/** Asks again every moment until `check` says it is done; stops when unmounted or reset. */
function usePoll(active: boolean, check: () => Promise<boolean>, onFail: (error: string) => void) {
  const saved = useRef(check);
  const failed = useRef(onFail);
  useEffect(() => {
    saved.current = check;
    failed.current = onFail;
  });
  useEffect(() => {
    if (!active) return;
    let stopped = false;
    let timer: number | undefined;
    const ask = async () => {
      try {
        if (stopped || (await saved.current())) return;
      } catch (cause) {
        if (!stopped) failed.current(cause instanceof Error ? cause.message : String(cause));
        return;
      }
      if (!stopped) timer = window.setTimeout(() => void ask(), POLL_MS);
    };
    timer = window.setTimeout(() => void ask(), POLL_MS);
    return () => {
      stopped = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [active]);
}

/**
 * The Plex, Jellyfin and Emby accounts linked to a user. `own` is one's own profile, where
 * accounts are linked by signing in to them; those who manage users link with the account's
 * password and unlink anyone's.
 */
export function LinkedAccounts({ user, own }: { user: UserDetail; own: boolean }) {
  const status = useQuery(authStatusQuery());
  const base = own ? "/me/linked" : `/user/${user.id}/linked`;
  const refresh = own ? ["myProfile", "authMe"] : ["user"];
  const [server, setServer] = useState<"jellyfin" | "emby">("jellyfin");
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [pin, setPin] = useState<AuthPlexPin | null>(null);
  const [quick, setQuick] = useState<AuthQuickConnect | null>(null);
  const [error, setError] = useState<string | null>(null);
  const popup = useRef<Window | null>(null);

  const link = useAction(() => apiPost<UserDetail>(`${base}/${server}`, { username: username.trim(), password }), {
    refresh,
    done: () => t("The account was linked"),
    failed: t("The account was not linked."),
    onDone: () => {
      setUsername("");
      setPassword("");
    },
  });
  const unlink = useAction((kind: string) => apiDelete<UserDetail>(`${base}/${kind}`), {
    refresh,
    done: () => t("The account was unlinked"),
    failed: t("The account was not unlinked."),
  });

  usePoll(
    pin !== null,
    async () => {
      if (!pin) return true;
      const result = await apiPost<UserLinkPlexResult>("/me/plex/link", { pinId: pin.id });
      if (!result.linked) return false;
      popup.current?.close();
      setPin(null);
      window.location.reload();
      return true;
    },
    (message) => {
      setPin(null);
      setError(message);
    },
  );
  usePoll(
    quick !== null,
    async () => {
      if (!quick) return true;
      const state = await apiGet<AuthQuickConnectState>(`/me/linked/jellyfin/quickconnect/check?secret=${encodeURIComponent(quick.secret)}`);
      if (!state.authenticated) return false;
      await apiPost<UserDetail>("/me/linked/jellyfin/quickconnect", { secret: quick.secret });
      setQuick(null);
      window.location.reload();
      return true;
    },
    (message) => {
      setQuick(null);
      setError(message);
    },
  );

  const startPlex = async () => {
    setError(null);
    const opened = window.open("", "mediarr-plex", "width=600,height=760");
    try {
      const fresh = await apiPost<AuthPlexPin>("/auth/plex/pin");
      if (opened) {
        opened.location.href = fresh.authUrl;
        popup.current = opened;
      }
      setPin(fresh);
    } catch (cause) {
      opened?.close();
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  };
  const startQuick = async () => {
    setError(null);
    try {
      setQuick(await apiPost<AuthQuickConnect>("/me/linked/jellyfin/quickconnect/initiate"));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    }
  };

  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{t("Linked accounts")}</h2>
      <p className="mt-1 text-sm text-ink-muted">{t("Accounts of media servers that sign in as this user, and whose watchlists and watch history are theirs.")}</p>
      <ul className="mt-4 flex flex-col gap-3">
        <li className="flex flex-wrap items-center gap-3">
          <span className="flex-1">
            <strong>{t("Plex")}</strong> <span className="text-ink-muted">{user.plexUsername ?? t("Not linked")}</span>
          </span>
          {user.plexUsername ? (
            <Button busy={unlink.isPending} onClick={() => unlink.mutate("plex")}>
              {t("Unlink")}
            </Button>
          ) : own ? (
            <Button onClick={() => void startPlex()}>{t("Link with Plex")}</Button>
          ) : null}
        </li>
        <li className="flex flex-wrap items-center gap-3">
          <span className="flex-1">
            <strong>{t("Jellyfin or Emby")}</strong> <span className="text-ink-muted">{user.mediaServerUsername ?? t("Not linked")}</span>
          </span>
          {user.mediaServerUsername ? (
            <Button busy={unlink.isPending} onClick={() => unlink.mutate(user.userType === "emby" ? "emby" : "jellyfin")}>
              {t("Unlink")}
            </Button>
          ) : null}
        </li>
      </ul>
      {pin ? (
        <p role="status" className="mt-3 text-sm">
          {t("Finish signing in at plex.tv in the window that opened, with the code {code}. This page goes on by itself once you have.", { code: pin.code })}
        </p>
      ) : null}
      {quick ? (
        <div role="status" className="mt-3 flex flex-col gap-2 text-sm">
          <p>{t("In a Jellyfin app that is signed in, open Quick Connect and enter this code. This page goes on by itself once you have.")}</p>
          <strong className="font-mono text-2xl tracking-widest">{quick.code}</strong>
        </div>
      ) : null}
      {!user.mediaServerUsername ? (
        <form
          className="mt-4 grid gap-3 sm:grid-cols-3"
          onSubmit={(event) => {
            event.preventDefault();
            link.mutate(undefined);
          }}
          noValidate
        >
          <label className="flex flex-col gap-1.5 text-sm font-medium">
            {t("Server")}
            <select className="min-h-11 rounded-lg border border-edge bg-canvas px-3" value={server} onChange={(event) => setServer(event.target.value as "jellyfin" | "emby")}>
              <option value="jellyfin">{t("Jellyfin")}</option>
              <option value="emby">{t("Emby")}</option>
            </select>
          </label>
          <TextField label={t("User name")} value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" />
          <TextField label={t("Password")} type="password" value={password} onChange={(event) => setPassword(event.target.value)} autoComplete="new-password" />
          <div className="flex flex-wrap justify-end gap-2 sm:col-span-3">
            {own && server === "jellyfin" && status.data?.quickConnect ? (
              <Button onClick={() => void startQuick()}>{t("Use Quick Connect")}</Button>
            ) : null}
            <Button type="submit" variant="primary" busy={link.isPending} disabled={username.trim() === ""}>
              {t("Link the account")}
            </Button>
          </div>
        </form>
      ) : null}
      {error ? (
        <div className="mt-3">
          <Banner tone="danger" title={t("The account was not linked.")}>
            {error}
          </Banner>
        </div>
      ) : null}
    </section>
  );
}

/** What a user watched, from Tautulli, when Tautulli is set up and they have a Plex account. */
export function WatchData({ user, own }: { user: UserDetail; own: boolean }) {
  const data = useQuery({
    queryKey: ["watchData", own ? "me" : user.id],
    queryFn: ({ signal }) => apiGet<UserWatchData>(own ? "/me/watch-data" : `/user/${user.id}/watch-data`, signal),
    enabled: user.plexUsername !== null,
    retry: false,
  });
  if (user.plexUsername === null || data.isError || !data.data) return null;
  const watched = data.data;
  return (
    <section className={card}>
      <h2 className="text-lg font-semibold">{t("Watch history")}</h2>
      <p className="mt-1 text-sm text-ink-muted">{t("{count} plays in all, from Tautulli.", { count: watched.playCount })}</p>
      {watched.recentlyWatched.length === 0 ? (
        <EmptyState icon="play" title={t("Nothing was watched yet.")} />
      ) : (
        <ul className="mt-3 divide-y divide-line">
          {watched.recentlyWatched.map((title) => (
            <li key={`${title.mediaType}:${title.title}:${title.year ?? ""}`} className="flex min-h-11 items-center gap-3 py-2 text-sm">
              <span className="flex-1">
                {title.title}
                {title.year ? <span className="text-ink-muted"> ({title.year})</span> : null}
              </span>
              <span className="text-ink-muted">{title.mediaType === "series" ? t("Series") : t("Film")}</span>
              {title.watchedAt ? <span className="text-ink-muted">{formatRelative(title.watchedAt)}</span> : null}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
