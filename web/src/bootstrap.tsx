import { MutationCache, QueryCache, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { RouterProvider } from "@tanstack/react-router";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { makeRouter } from "./app/router";
import { ApiError } from "./lib/api";
import { askAgainForPictures } from "./lib/pictures";
import { ToastProvider } from "./ui/toast";

/**
 * A session that ended (signed out elsewhere, expired, the user disabled) shows as 401 on
 * whatever was asked next: then who is signed in is asked again, and the sign-in page follows.
 */
function onFailure(error: Error, key?: readonly unknown[]) {
  // Only a session that was there can have ended: before signing in, a 401 is expected.
  if (error instanceof ApiError && error.status === 401 && key?.[0] !== "authMe" && queryClient.getQueryData(["authMe"]) !== undefined) {
    void queryClient.invalidateQueries({ queryKey: ["authMe"] });
  }
}

const queryClient: QueryClient = new QueryClient({
  queryCache: new QueryCache({ onError: (error, query) => onFailure(error, query.queryKey) }),
  mutationCache: new MutationCache({ onError: (error) => onFailure(error) }),
  defaultOptions: {
    queries: {
      staleTime: 10_000,
      refetchOnWindowFocus: true,
      // Asking again does not change an answer the server gave on purpose.
      retry: (failures, error) => failures < 2 && !(error instanceof ApiError && error.status >= 400 && error.status < 500),
    },
  },
});

askAgainForPictures();

const root = document.getElementById("root");
if (!root) throw new Error("missing #root element");

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <ToastProvider>
        <RouterProvider router={makeRouter()} />
      </ToastProvider>
    </QueryClientProvider>
  </StrictMode>,
);
