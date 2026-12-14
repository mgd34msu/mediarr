import { type ReactNode, useEffect } from "react";
import { t } from "@/lib/i18n";
import { cn } from "./cn";
import { useWindowVirtual } from "./virtual";

export interface VirtualListProps<Row> {
  /** What the list holds, for screen readers. */
  label: string;
  /** How many rows there are, loaded or not. */
  count: number;
  rowAt: (index: number) => Row | undefined;
  rowKey: (row: Row) => string | number;
  /** What one row shows; it is put inside an item of the list. */
  render: (row: Row, index: number) => ReactNode;
  onRange?: (range: [number, number]) => void;
  /** The height of a row not yet measured. */
  estimate?: number;
  /** When it changes the rows are other rows. */
  resetKey?: string;
  /** The frame around the rows; by default one card with a line between rows. */
  className?: string;
  /** Each item's own classes. */
  itemClassName?: string;
}

/** A list of any length whose rows are free in shape, drawn a window at a time. */
export function VirtualList<Row>({
  label,
  count,
  rowAt,
  rowKey,
  render,
  onRange,
  estimate = 72,
  resetKey,
  className = "rounded-xl border border-line bg-surface",
  itemClassName = "border-b border-line last:border-b-0",
}: VirtualListProps<Row>) {
  const { attach, items, before, after, measure, range } = useWindowVirtual({ count, estimate, overscan: 6, resetKey: resetKey ?? "" });
  const [start, end] = range;
  useEffect(() => {
    onRange?.([start, end]);
  }, [onRange, start, end]);
  return (
    <ul ref={attach} aria-label={label} className={className} style={{ paddingTop: before, paddingBottom: after }}>
      {items.map(({ index }) => {
        const row = rowAt(index);
        return (
          <li key={row === undefined ? `p${index}` : rowKey(row)} data-index={index} ref={measure} aria-setsize={count} aria-posinset={index + 1} className={itemClassName}>
            {row === undefined ? (
              <div className="flex flex-col gap-2 px-4 py-4">
                <span aria-hidden="true" className={cn("block h-4 w-2/3 animate-pulse rounded bg-surface-raised motion-reduce:animate-none")} />
                <span aria-hidden="true" className="block h-3 w-1/3 animate-pulse rounded bg-surface-raised motion-reduce:animate-none" />
                <span className="sr-only">{t("Loading")}</span>
              </div>
            ) : (
              render(row, index)
            )}
          </li>
        );
      })}
    </ul>
  );
}
