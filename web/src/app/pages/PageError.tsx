import { useQueryClient } from "@tanstack/react-query";
import { type ErrorComponentProps, useRouter } from "@tanstack/react-router";
import { t } from "@/lib/i18n";
import { usePageTitle } from "@/lib/usePageTitle";
import { ErrorState } from "@/ui/feedback";

/** Shown in place of a page that failed while it was being drawn. The frame around it stays. */
export function PageError({ error, reset }: ErrorComponentProps) {
  const router = useRouter();
  const queryClient = useQueryClient();
  usePageTitle(t("Page not shown"));
  return (
    <ErrorState
      title={t("This page could not be shown.")}
      error={error instanceof Error ? error : new Error(String(error))}
      onRetry={() => {
        // Drawn from the same answers it would fail the same way: what no part of the window uses now is read anew.
        queryClient.removeQueries({ type: "inactive" });
        reset();
        void router.invalidate();
      }}
    />
  );
}
