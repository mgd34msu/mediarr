import { useQuery } from "@tanstack/react-query";
import { memo, useEffect } from "react";
import { ApiError } from "@/lib/api";
import { authMeQuery, authStatusQuery, MeContext } from "@/lib/auth";
import { resolveLocale, switchLocale } from "@/lib/i18n";
import { ErrorState, Loading } from "@/ui/feedback";
import { LoginPage } from "./pages/auth/Login";
import { Shell } from "./Shell";
import { t } from "@/lib/i18n";

/**
 * The sign-in page, drawn again only when the ways to sign in change. Drawing it starts its
 * wait for Plex or Quick Connect anew, and the answer to a question under way would be lost:
 * the server gives the one that signs in only once.
 */
const SignIn = memo(LoginPage);

/**
 * Everything is behind signing in. Until the server knows who this is, the sign-in page (or,
 * on first run, the setup of the owner) is all there is; once it does, the application.
 */
export function AuthGate() {
  const me = useQuery(authMeQuery());
  const status = useQuery(authStatusQuery());
  // Asking again who this is takes away the last refusal until the next one is in. The status
  // keeps its answer meanwhile, so the sign-in page stays, with what was typed there and the
  // Plex or Quick Connect sign-in it waits for: only the page itself holds those.
  const signedOut = (me.error instanceof ApiError && me.error.status === 401) || (!me.data && status.data?.signedIn === false);
  // The language is the person's when they are known, the installation's for the sign-in.
  const wanted = me.data ? resolveLocale(me.data.preferences.locale, status.data?.uiLanguage) : signedOut && status.data ? resolveLocale("", status.data.uiLanguage) : undefined;
  const settled = me.data ? me.data.preferences.locale !== "" || status.data !== undefined : wanted !== undefined;
  useEffect(() => {
    if (wanted !== undefined && settled) switchLocale(wanted);
  }, [wanted, settled]);
  if (me.data) {
    return (
      <MeContext.Provider value={me.data}>
        <Shell />
      </MeContext.Provider>
    );
  }
  if (signedOut) {
    if (status.data) return <SignIn status={status.data} />;
    if (status.error) {
      return (
        <div className="mx-auto max-w-lg p-6">
          <ErrorState title={t("Mediarr could not be reached.")} error={status.error} onRetry={() => void status.refetch()} />
        </div>
      );
    }
    return <Loading label={t("Loading the sign-in")} />;
  }
  if (me.error) {
    return (
      <div className="mx-auto max-w-lg p-6">
        <ErrorState title={t("Who you are could not be read.")} error={me.error} onRetry={() => void me.refetch()} />
      </div>
    );
  }
  return <Loading label={t("Loading")} />;
}
