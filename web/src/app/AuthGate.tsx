import { useQuery } from "@tanstack/react-query";
import { ApiError } from "@/lib/api";
import { authMeQuery, authStatusQuery, MeContext } from "@/lib/auth";
import { ErrorState, Loading } from "@/ui/feedback";
import { LoginPage } from "./pages/auth/Login";
import { Shell } from "./Shell";

/**
 * Everything is behind signing in. Until the server knows who this is, the sign-in page (or,
 * on first run, the setup of the owner) is all there is; once it does, the application.
 */
export function AuthGate() {
  const me = useQuery(authMeQuery());
  const status = useQuery(authStatusQuery());
  if (me.data) {
    return (
      <MeContext.Provider value={me.data}>
        <Shell />
      </MeContext.Provider>
    );
  }
  const signedOut = me.error instanceof ApiError && me.error.status === 401;
  if (signedOut || (me.isError && status.data && !status.data.signedIn)) {
    if (status.data) return <LoginPage status={status.data} />;
    if (status.error) {
      return (
        <div className="mx-auto max-w-lg p-6">
          <ErrorState title="Mediarr could not be reached." error={status.error} onRetry={() => void status.refetch()} />
        </div>
      );
    }
    return <Loading label="Loading the sign-in" />;
  }
  if (me.error) {
    return (
      <div className="mx-auto max-w-lg p-6">
        <ErrorState title="Who you are could not be read." error={me.error} onRetry={() => void me.refetch()} />
      </div>
    );
  }
  return <Loading label="Loading" />;
}
