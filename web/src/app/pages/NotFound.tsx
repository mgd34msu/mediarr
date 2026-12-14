import { Link } from "@tanstack/react-router";
import { usePageTitle } from "@/lib/usePageTitle";
import { EmptyState } from "@/ui/feedback";
import { PageHeader } from "@/ui/PageHeader";
import { t } from "@/lib/i18n";

export function NotFound() {
  usePageTitle(t("Not found"));
  return (
    <>
      <PageHeader title={t("Not found")} />
      <EmptyState
        icon="search"
        title={t("There is nothing at this address")}
        action={
          <Link to="/" className="text-sm font-medium text-accent underline-offset-4 hover:underline">
            {t("Go to the home page")}
          </Link>
        }
      >
        {t("The page may have moved, or the address may be mistyped.")}
      </EmptyState>
    </>
  );
}
