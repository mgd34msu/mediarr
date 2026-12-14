import { IconButton } from "./Button";
import { locale, t } from "@/lib/i18n";

export interface PaginationProps {
  page: number;
  pageSize: number;
  total: number;
  onPage: (page: number) => void;
}

/** Moves through pages of a list. Nothing is shown when everything fits on one page. */
export function Pagination({ page, pageSize, total, onPage }: PaginationProps) {
  const pages = Math.max(1, Math.ceil(total / pageSize));
  if (pages <= 1) return null;
  const first = (page - 1) * pageSize + 1;
  const last = Math.min(total, page * pageSize);
  return (
    <nav aria-label={t("Pages")} className="flex items-center justify-between gap-3 pt-3">
      <p className="text-sm text-ink-muted" aria-live="polite">
        {t("{first} to {last} of {total}", { first: first.toLocaleString(locale()), last: last.toLocaleString(locale()), total: total.toLocaleString(locale()) })}
      </p>
      <div className="flex items-center gap-1">
        <IconButton icon="chevronLeft" label={t("Previous page")} variant="secondary" disabled={page <= 1} onClick={() => onPage(page - 1)} />
        <span className="px-2 text-sm tabular-nums">
          {page} / {pages}
        </span>
        <IconButton icon="chevronRight" label={t("Next page")} variant="secondary" disabled={page >= pages} onClick={() => onPage(page + 1)} />
      </div>
    </nav>
  );
}
