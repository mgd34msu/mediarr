import { useQueryClient } from "@tanstack/react-query";
import { type FormEvent, useEffect, useRef, useState } from "react";
import { ApiError, apiPost, urlBase } from "@/lib/api";
import type { AuthMe, AuthPlexPin, AuthStatus } from "@/lib/shapes";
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

function Frame({ title, children }: { title: string; children: React.ReactNode }) {
  usePageTitle(title);
  return (
    <div className="relative flex min-h-dvh items-center justify-center bg-canvas px-4 py-10">
      <div className="absolute top-3 end-3">
        <ThemeButton />
      </div>
      <main className="w-full max-w-md">
        <div className="mb-6 flex items-center justify-center gap-2">
          <Icon name="library" className="size-8 text-accent" />
          <span className="text-2xl font-semibold">{t("Mediarr")}</span>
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
  return (me: AuthMe) => {
    queryClient.setQueryData(["authMe"], me);
    void queryClient.invalidateQueries();
  };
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

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (mismatch || short || username.trim() === "") return;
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
        <Button variant="primary" type="submit" busy={busy} disabled={username.trim() === "" || password === "" || mismatch || short}>
          {t("Make the owner and sign in")}
        </Button>
      </form>
    </Frame>
  );
}

function PasswordForm({ method, status }: { method: "local" | "jellyfin" | "emby"; status: AuthStatus }) {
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
      setError(cause instanceof ApiError && cause.status === 401 ? t("The user name or the password is not right.") : cause instanceof Error ? cause.message : String(cause));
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
    </form>
  );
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
        setError("The Plex sign-in took too long. Start it again.");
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
        popup.current?.close();
        setPin(null);
        setError(cause instanceof Error ? cause.message : String(cause));
        return;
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
  const params = new URLSearchParams(window.location.search);
  const ssoError = params.get("ssoError");
  // With single sign-on as the method, the page goes on to the provider by itself, unless it
  // just came back from there with a problem or the visitor asked for the other ways.
  const straightToSso = status.oidcLogin && status.method === "oidc" && !status.setupRequired && ssoError === null && !params.has("local");
  useEffect(() => {
    if (straightToSso) window.location.replace(ssoStart());
  }, [straightToSso]);
  if (status.setupRequired) return <Setup />;
  const method = chosen !== null && methods.includes(chosen) ? chosen : (methods[0] ?? "local");
  const others = methods.length > 0 || !status.oidcLogin;

  return (
    <Frame title={t("Sign in")}>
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
            {method === "plex" ? <PlexForm /> : <PasswordForm key={method} method={method} status={status} />}
          </div>
        </>
      ) : null}
      {status.method === "basic" ? (
        <p className="mt-4 text-xs text-ink-muted">{t("This installation also accepts the browser's own sign-in (Basic authentication) with a Mediarr account.")}</p>
      ) : null}
    </Frame>
  );
}
