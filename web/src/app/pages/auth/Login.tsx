import { useQuery, useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useCallback, useEffect, useRef, useState } from "react";
import { ApiError, apiGet, apiPost, urlBase } from "@/lib/api";
import { localSrc } from "@/lib/requests";
import type { AuthMe, AuthPlexPin, AuthQuickConnect, AuthQuickConnectState, AuthStatus } from "@/lib/shapes";
import { usePageTitle } from "@/lib/usePageTitle";
import { ThemeButton } from "@/app/Shell";
import { Button } from "@/ui/Button";
import { cn } from "@/ui/cn";
import { Banner } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { t } from "@/lib/i18n";
import { TabList } from "@/ui/Tabs";

type Method = "local" | "plex" | "jellyfin" | "emby";

const METHOD_LABEL: Record<Method, string> = { local: t("Mediarr account"), plex: t("Plex"), jellyfin: t("Jellyfin"), emby: t("Emby") };

/** How often the page asks whether the Plex sign-in in the other window is done. */
const PLEX_POLL_MS = 1500;
/** How long a Plex PIN lasts at plex.tv. */
const PLEX_PIN_MS = 15 * 60_000;

/** What the server answers when the name and the password do not match. */
const WRONG_PASSWORD = "the user name or password is wrong";

/** How long each backdrop of the sign-in page is shown. */
const BACKDROP_MS = 8000;
/** How often Quick Connect asks whether the code was entered. */
const QUICK_CONNECT_POLL_MS = 2000;

/** Pictures of what is popular, changing behind the sign-in form. */
function Backdrops() {
  const pictures = useQuery({ queryKey: ["authBackdrops"], queryFn: ({ signal }) => apiGet<string[]>("/auth/backdrops", signal), staleTime: 60 * 60_000, retry: false });
  const [index, setIndex] = useState(0);
  const count = pictures.data?.length ?? 0;
  useEffect(() => {
    if (count < 2) return;
    const timer = window.setInterval(() => setIndex((one) => (one + 1) % count), BACKDROP_MS);
    return () => window.clearInterval(timer);
  }, [count]);
  if (count === 0) return null;
  return (
    <div aria-hidden="true" className="absolute inset-0 overflow-hidden">
      {(pictures.data ?? []).map((url, at) => (
        <img
          key={url}
          src={localSrc(url)}
          alt=""
          className={cn("absolute inset-0 size-full object-cover transition-opacity duration-1000", at === index ? "opacity-40" : "opacity-0")}
        />
      ))}
      <div className="absolute inset-0 bg-gradient-to-b from-canvas/40 to-canvas" />
    </div>
  );
}

function Frame({ title, appTitle, children }: { title: string; appTitle?: string | undefined; children: React.ReactNode }) {
  usePageTitle(title);
  return (
    <div className="relative flex min-h-dvh items-center justify-center bg-canvas px-4 py-10">
      <Backdrops />
      <div className="absolute top-3 end-3">
        <ThemeButton />
      </div>
      <main className="relative w-full max-w-md">
        <div className="mb-6 flex items-center justify-center gap-2">
          <Icon name="library" className="size-8 text-accent" />
          <span className="text-2xl font-semibold">{appTitle || t("Mediarr")}</span>
        </div>
        <div className="rounded-2xl border border-line bg-surface p-6 shadow-lg">
          <h1 className="text-xl font-semibold">{title}</h1>
          {children}
        </div>
      </main>
    </div>
  );
}

/** After signing in, what is shown is read again as this user. */
function useSignedIn() {
  const queryClient = useQueryClient();
  // The same function for as long as the page lasts: the waits for Plex and Quick Connect
  // start anew when it changes, and an answer under way would be lost.
  return useCallback(
    (me: AuthMe) => {
      queryClient.setQueryData(["authMe"], me);
      void queryClient.invalidateQueries();
    },
    [queryClient],
  );
}

/** Whether a request got no answer, rather than a refusal. */
function unanswered(cause: unknown): boolean {
  return cause instanceof ApiError && cause.code === "network";
}

/** The first start: the owner's account is made here. Until it is, nothing else answers. */
function Setup() {
  const signedIn = useSignedIn();
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mismatch = again !== "" && again !== password;
  const short = password !== "" && password.length < 8;
  const ready = username.trim() !== "" && password !== "" && !short && again === password;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setBusy(true);
    setError(null);
    try {
      signedIn(await apiPost<AuthMe>("/auth/setup", { username: username.trim(), password, email: email.trim() || null }));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Frame title={t("Welcome to Mediarr")}>
      <p className="mt-2 text-sm text-ink-muted">{t("Make the owner's account. The owner may do everything, and can let others in afterwards.")}</p>
      <form className="mt-5 flex flex-col gap-4" onSubmit={(event) => void submit(event)} noValidate>
        <TextField label={t("User name")} autoComplete="username" value={username} onChange={(event) => setUsername(event.target.value)} required />
        <TextField label={t("Email")} type="email" autoComplete="email" help={t("Optional.")} value={email} onChange={(event) => setEmail(event.target.value)} />
        <TextField
          label={t("Password")}
          type="password"
          autoComplete="new-password"
          value={password}
          error={short ? t("At least 8 characters.") : undefined}
          onChange={(event) => setPassword(event.target.value)}
          required
        />
        <TextField
          label={t("Password again")}
          type="password"
          autoComplete="new-password"
          value={again}
          error={mismatch ? t("The two passwords are not the same.") : undefined}
          onChange={(event) => setAgain(event.target.value)}
          required
        />
        {error ? <Banner tone="danger" title={t("The owner was not made.")}>{error}</Banner> : null}
        <Button variant="primary" type="submit" busy={busy} disabled={!ready}>
          {t("Make the owner and sign in")}
        </Button>
      </form>
    </Frame>
  );
}

function PasswordForm({ method, status, onForgot }: { method: "local" | "jellyfin" | "emby"; status: AuthStatus; onForgot?: () => void }) {
  const signedIn = useSignedIn();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [remember, setRemember] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const server = method === "jellyfin" ? status.jellyfinServer : method === "emby" ? status.embyServer : null;

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      signedIn(await apiPost<AuthMe>(`/auth/login/${method}`, { username: username.trim(), password, remember }));
    } catch (cause) {
      // The server refuses with the same code an account that is disabled or unknown here and a
      // way of signing in that is off. Those reasons are its own words.
      setError(cause instanceof ApiError && cause.message === WRONG_PASSWORD ? t("The user name or the password is not right.") : cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <form className="flex flex-col gap-4" onSubmit={(event) => void submit(event)} noValidate>
      {server ? <p className="text-sm text-ink-muted">{t("With your account on {server}.", { server })}</p> : null}
      <TextField label={t("User name")} autoComplete="username" value={username} onChange={(event) => setUsername(event.target.value)} required />
      <TextField label={t("Password")} type="password" autoComplete="current-password" value={password} onChange={(event) => setPassword(event.target.value)} />
      <label className="flex min-h-11 items-center gap-3 text-sm">
        <input type="checkbox" className="size-5 accent-(--color-accent)" checked={remember} onChange={(event) => setRemember(event.target.checked)} />
        {t("Stay signed in on this device")}
      </label>
      {error ? <Banner tone="danger" title={t("Not signed in.")}>{error}</Banner> : null}
      <Button variant="primary" type="submit" busy={busy} disabled={username.trim() === ""}>
        {t("Sign in")}
      </Button>
      {method === "jellyfin" && status.quickConnect ? <QuickConnectForm /> : null}
      {method === "local" && status.passwordReset && onForgot ? (
        <button type="button" className="self-center text-sm text-accent underline" onClick={onForgot}>
          {t("Forgot your password?")}
        </button>
      ) : null}
      {method === "jellyfin" && jellyfinForgot(status) ? (
        <a className="self-center text-sm text-accent underline" href={jellyfinForgot(status) ?? undefined} target="_blank" rel="noreferrer noopener">
          {t("Forgot your password?")}
        </a>
      ) : null}
    </form>
  );
}

/** Where someone who forgot their Jellyfin password goes: the page the settings name, else the server's own. */
function jellyfinForgot(status: AuthStatus): string | null {
  if (status.jellyfinForgotPasswordUrl) return status.jellyfinForgotPasswordUrl;
  if (status.jellyfinExternalHost) return `${status.jellyfinExternalHost.replace(/\/$/, "")}/web/index.html#!/forgotpassword.html`;
  return null;
}

/** Signing in with a code entered in a Jellyfin app that is already signed in. */
function QuickConnectForm() {
  const signedIn = useSignedIn();
  const [started, setStarted] = useState<AuthQuickConnect | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!started) return;
    let stopped = false;
    let timer: number | undefined;
    const ask = async () => {
      try {
        const state = await apiGet<AuthQuickConnectState>(`/auth/login/quickconnect/check?secret=${encodeURIComponent(started.secret)}`);
        if (stopped) return;
        if (state.authenticated) {
          signedIn(await apiPost<AuthMe>("/auth/login/quickconnect", { secret: started.secret, remember: true }));
          return;
        }
      } catch (cause) {
        if (stopped) return;
        // With no answer at all, as on a phone that has just come back to the page, the
        // question is put again.
        if (!unanswered(cause)) {
          setStarted(null);
          setError(cause instanceof Error ? cause.message : String(cause));
          return;
        }
      }
      timer = window.setTimeout(() => void ask(), QUICK_CONNECT_POLL_MS);
    };
    timer = window.setTimeout(() => void ask(), QUICK_CONNECT_POLL_MS);
    return () => {
      stopped = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [started, signedIn]);

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      setStarted(await apiPost<AuthQuickConnect>("/auth/login/quickconnect/initiate"));
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      {started ? (
        <div role="status" className="flex flex-col gap-2 rounded-xl border border-line bg-surface-raised p-4 text-sm">
          <p>{t("In a Jellyfin app that is signed in, open Quick Connect and enter this code. This page goes on by itself once you have.")}</p>
          <strong className="text-center font-mono text-2xl tracking-widest">{started.code}</strong>
          <Button onClick={() => setStarted(null)}>{t("Cancel")}</Button>
        </div>
      ) : (
        <Button busy={busy} onClick={() => void start()}>
          {t("Use Quick Connect")}
        </Button>
      )}
      {error ? <Banner tone="danger" title={t("Quick Connect did not sign you in.")}>{error}</Banner> : null}
    </div>
  );
}

/** Asking for a mail with a link that sets a new password. */
function ForgotForm({ onBack }: { onBack: () => void }) {
  const [email, setEmail] = useState("");
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await apiPost("/auth/password/reset", { email: email.trim() });
      setSent(true);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form className="mt-4 flex flex-col gap-4" onSubmit={(event) => void submit(event)} noValidate>
      {sent ? (
        <Banner tone="ok" title={t("Check your mail.")}>{t("If the address belongs to an account, a link to choose a new password is on its way. It works for 24 hours.")}</Banner>
      ) : (
        <>
          <p className="text-sm text-ink-muted">{t("Give the email address of your account, and a link to choose a new password is mailed to it.")}</p>
          <TextField label={t("Email")} type="email" autoComplete="email" value={email} onChange={(event) => setEmail(event.target.value)} required />
          {error ? <Banner tone="danger" title={t("No mail was sent.")}>{error}</Banner> : null}
          <Button variant="primary" type="submit" busy={busy} disabled={!email.includes("@")}>
            {t("Send the link")}
          </Button>
        </>
      )}
      <button type="button" className="self-center text-sm text-accent underline" onClick={onBack}>
        {t("Back to signing in")}
      </button>
    </form>
  );
}

/** The page a reset link opens: a new password is chosen. */
function ResetForm({ token, appTitle }: { token: string; appTitle: string }) {
  const [password, setPassword] = useState("");
  const [again, setAgain] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const mismatch = again !== "" && again !== password;
  const short = password !== "" && password.length < 8;
  const ready = password !== "" && !short && again === password;
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (!ready) return;
    setBusy(true);
    setError(null);
    try {
      await apiPost(`/auth/password/reset/${encodeURIComponent(token)}`, { password });
      setDone(true);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };
  const signIn = () => window.location.assign(`${urlBase()}/`);
  return (
    <Frame title={t("Choose a new password")} appTitle={appTitle}>
      {done ? (
        <div className="mt-4 flex flex-col gap-4">
          <Banner tone="ok" title={t("Your password is set.")}>{t("Sign in with it now.")}</Banner>
          <Button variant="primary" onClick={signIn}>
            {t("Sign in")}
          </Button>
        </div>
      ) : (
        <form className="mt-4 flex flex-col gap-4" onSubmit={(event) => void submit(event)} noValidate>
          <TextField label={t("Password")} type="password" autoComplete="new-password" value={password} error={short ? t("At least 8 characters.") : undefined} onChange={(event) => setPassword(event.target.value)} required />
          <TextField label={t("Password again")} type="password" autoComplete="new-password" value={again} error={mismatch ? t("The two passwords are not the same.") : undefined} onChange={(event) => setAgain(event.target.value)} required />
          {error ? <Banner tone="danger" title={t("The password was not set.")}>{error}</Banner> : null}
          <Button variant="primary" type="submit" busy={busy} disabled={!ready}>
            {t("Set the password")}
          </Button>
        </form>
      )}
    </Frame>
  );
}

/** The secret of a reset link when the page is one, from `/reset-password/<secret>`. */
function resetToken(): string | null {
  const base = urlBase();
  const path = window.location.pathname.startsWith(base) ? window.location.pathname.slice(base.length) : window.location.pathname;
  const found = /^\/reset-password\/([A-Za-z0-9_-]+)\/?$/.exec(path);
  return found?.[1] ?? null;
}

/**
 * Plex signs in at plex.tv: a PIN is asked for, plex.tv opens in a window of its own, and
 * this page asks Mediarr every moment whether that PIN has been claimed yet.
 */
function PlexForm() {
  const signedIn = useSignedIn();
  const [pin, setPin] = useState<AuthPlexPin | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const popup = useRef<Window | null>(null);
  const started = useRef(0);

  useEffect(() => {
    if (!pin) return;
    let stopped = false;
    let timer: number | undefined;
    const ask = async () => {
      if (stopped) return;
      if (Date.now() - started.current > PLEX_PIN_MS) {
        setPin(null);
        setError(t("The Plex sign-in took too long. Start it again."));
        return;
      }
      try {
        const me = await apiPost<AuthMe | undefined>("/auth/login/plex", { pinId: pin.id, remember: true });
        if (stopped) return;
        if (me) {
          popup.current?.close();
          signedIn(me);
          return;
        }
      } catch (cause) {
        if (stopped) return;
        if (!unanswered(cause)) {
          popup.current?.close();
          setPin(null);
          setError(cause instanceof Error ? cause.message : String(cause));
          return;
        }
      }
      timer = window.setTimeout(() => void ask(), PLEX_POLL_MS);
    };
    timer = window.setTimeout(() => void ask(), PLEX_POLL_MS);
    return () => {
      stopped = true;
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [pin, signedIn]);

  const start = async () => {
    setError(null);
    setBusy(true);
    // Opened at once, while the click still counts, so that the browser does not block it.
    const opened = window.open("", "mediarr-plex", "width=600,height=760");
    try {
      const fresh = await apiPost<AuthPlexPin>("/auth/plex/pin");
      started.current = Date.now();
      if (opened) {
        opened.location.href = fresh.authUrl;
        popup.current = opened;
      }
      setPin(fresh);
    } catch (cause) {
      opened?.close();
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex flex-col gap-4">
      {pin ? (
        <div role="status" className="flex flex-col gap-3 rounded-xl border border-line bg-surface-raised p-4 text-sm">
          <p>{t("Finish signing in at plex.tv in the window that opened. This page goes on by itself once you have.")}</p>
          <p>
            {t("No window? Open")}{" "}
            <a className="text-accent underline" href={pin.authUrl} target="_blank" rel="noreferrer noopener">
              {t("plex.tv")}
            </a>{" "}
            {t("and enter the code")}{" "}<strong className="font-mono text-base">{pin.code}</strong>.
          </p>
          <Button
            onClick={() => {
              popup.current?.close();
              setPin(null);
            }}
          >
            {t("Cancel")}
          </Button>
        </div>
      ) : (
        <Button variant="primary" icon="play" busy={busy} onClick={() => void start()} className="bg-[#e5a00d] text-black hover:bg-[#cc8f0c]">
          {t("Sign in with Plex")}
        </Button>
      )}
      {error ? <Banner tone="danger" title={t("Not signed in with Plex.")}>{error}</Banner> : null}
    </div>
  );
}

/** The address that starts single sign-on, coming back to the page the visitor is on. */
function ssoStart(): string {
  const base = urlBase();
  const path = window.location.pathname.startsWith(base) ? window.location.pathname.slice(base.length) || "/" : "/";
  const query = new URLSearchParams(window.location.search);
  query.delete("ssoError");
  query.delete("local");
  const rest = query.toString();
  const back = rest ? `${path}?${rest}` : path;
  return `${base}/api/v1/auth/oidc/start?${new URLSearchParams({ returnUrl: back, remember: "true" }).toString()}`;
}

/** Signing in at the OpenID Connect provider: the browser goes there and comes back signed in. */
function SsoForm() {
  return (
    <Button variant="primary" icon="key" className="w-full" onClick={() => window.location.assign(ssoStart())}>
      {t("Sign in with single sign-on")}
    </Button>
  );
}

/** Signing in, by each way the settings allow; on first start, making the owner. */
export function LoginPage({ status }: { status: AuthStatus }) {
  const methods: Method[] = [];
  if (status.localLogin) methods.push("local");
  if (status.plexLogin) methods.push("plex");
  if (status.jellyfinServer) methods.push("jellyfin");
  if (status.embyServer) methods.push("emby");
  const [chosen, setChosen] = useState<Method | null>(null);
  const [forgot, setForgot] = useState(false);
  const token = resetToken();
  const params = new URLSearchParams(window.location.search);
  const ssoError = params.get("ssoError");
  // With single sign-on as the method, the page goes on to the provider by itself, unless it
  // just came back from there with a problem, the visitor asked for the other ways, or the
  // address is a link to set a new password.
  const straightToSso = status.oidcLogin && status.method === "oidc" && !status.setupRequired && ssoError === null && !params.has("local") && token === null;
  useEffect(() => {
    if (straightToSso) window.location.replace(ssoStart());
  }, [straightToSso]);
  if (status.setupRequired) return <Setup />;
  if (token) return <ResetForm token={token} appTitle={status.applicationTitle} />;
  const method = chosen !== null && methods.includes(chosen) ? chosen : (methods[0] ?? "local");
  const others = methods.length > 0 || !status.oidcLogin;
  if (forgot) {
    return (
      <Frame title={t("Forgot your password?")} appTitle={status.applicationTitle}>
        <ForgotForm onBack={() => setForgot(false)} />
      </Frame>
    );
  }

  return (
    <Frame title={t("Sign in")} appTitle={status.applicationTitle}>
      {ssoError !== null ? (
        <div className="mt-4">
          <Banner tone="danger" title={t("Single sign-on did not sign you in.")}>
            {ssoError}
          </Banner>
        </div>
      ) : null}
      {status.oidcLogin ? (
        <div className="mt-4 flex flex-col gap-3">
          {straightToSso ? <p className="text-sm text-ink-muted">{t("Going on to single sign-on…")}</p> : null}
          <SsoForm />
          {others ? <p className="text-center text-xs text-ink-muted">{t("or")}</p> : null}
        </div>
      ) : null}
      {others ? (
        <>
          {methods.length > 1 ? (
            <TabList
              label={t("How to sign in")}
              className="mt-4 mb-5 grid grid-cols-2 gap-1 rounded-xl bg-surface-raised p-1 sm:flex"
              panelId="sign-in-method"
              tabs={methods.map((one) => [one, METHOD_LABEL[one]] as const)}
              value={method}
              onChange={setChosen}
              tabClassName={(selected) => cn("min-h-11 flex-1 rounded-lg px-3 text-sm font-medium", selected ? "bg-surface text-ink shadow" : "text-ink-muted hover:text-ink")}
            />
          ) : (
            <div className="mt-4" />
          )}
          <div id="sign-in-method" role="tabpanel">
            {method === "plex" ? <PlexForm /> : <PasswordForm key={method} method={method} status={status} onForgot={() => setForgot(true)} />}
          </div>
        </>
      ) : null}
      {status.method === "basic" ? (
        <p className="mt-4 text-xs text-ink-muted">{t("This installation also accepts the browser's own sign-in (Basic authentication) with a Mediarr account.")}</p>
      ) : null}
    </Frame>
  );
}
