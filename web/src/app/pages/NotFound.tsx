import { Link } from "@tanstack/react-router";
import { usePageTitle } from "@/lib/usePageTitle";
import { EmptyState } from "@/ui/feedback";
import { PageHeader } from "@/ui/PageHeader";

export function NotFound() {
  usePageTitle("Not found");
  return (
    <>
      <PageHeader title="Not found" />
      <EmptyState
        icon="search"
        title="There is nothing at this address"
        action={
          <Link to="/" className="text-sm font-medium text-accent underline-offset-4 hover:underline">
            Go to the home page
          </Link>
        }
      >
        The page may have moved, or the address may be mistyped.
      </EmptyState>
    </>
  );
}
