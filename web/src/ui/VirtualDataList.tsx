import { type CSSProperties, type ReactNode, useEffect, useId } from "react";
import { t } from "@/lib/i18n";
import { cn } from "./cn";
import type { Column, Selection } from "./DataList";
import { useMediaQuery, useWindowVirtual } from "./virtual";

export interface VirtualDataListProps<Row> {
  /** What the list holds, for screen readers. */
  label: string;
  columns: Column<Row>[];
  /** How many rows there are, loaded or not. */
  count: number;
  /** The row at an index; undefined while it is on its way, and a placeholder is drawn. */
  rowAt: (index: number) => Row | undefined;
  rowKey: (row: Row) => string | number;
  /** Told which rows are drawn, so that what they need is fetched. */
  onRange?: (range: [number, number]) => void;
  actions?: (row: Row) => ReactNode;
  /** How wide the column of actions is in the table. */
  actionsWidth?: string;
  selection?: Selection<Row>;
  /** Rows a filter leaves out: they take no room. */
  hidden?: (row: Row) => boolean;
  /** When it changes the rows are other rows (another search, another order). */
  resetKey?: string;
}

const box = "size-5 shrink-0 cursor-pointer accent-(--color-accent)";

function Placeholder({ className }: { className?: string }) {
  return <span aria-hidden="true" className={cn("block h-4 animate-pulse rounded bg-surface-raised motion-reduce:animate-none", className)} />;
}

/**
 * Rows of records of any number: a table on a wide screen, a list of cards on a narrow one,
 * either drawn a window at a time (see `useWindowVirtual`). Only the one that fits the screen
 * is on the page. The table keeps its columns where they are while it scrolls.
 */
export function VirtualDataList<Row>({ label, columns, count, rowAt, rowKey, onRange, actions, actionsWidth = "7rem", selection, hidden, resetKey }: VirtualDataListProps<Row>) {
  const wide = useMediaQuery("(min-width: 48rem)");
  const allId = useId();
  const primary = columns.find((column) => column.primary) ?? columns[0];
  const details = columns.filter((column) => column !== primary && column.wideOnly !== true);
  // A row is left out by what it holds, so one not loaded yet keeps its room until it is.
  const hiddenAt = hidden
    ? (index: number) => {
        const row = rowAt(index);
        return row === undefined ? undefined : hidden(row);
      }
    : undefined;
  const { attach, items, before, after, measure, range } = useWindowVirtual({ count, estimate: wide ? 49 : 56 + details.length * 26, overscan: 8, resetKey: `${resetKey ?? ""}|${wide ? "table" : "cards"}|${hidden ? "filtered" : "all"}`, hiddenAt });
  const [start, end] = range;
  useEffect(() => {
    onRange?.([start, end]);
  }, [onRange, start, end]);

  const drawn = items.map((item) => rowAt(item.index)).filter((row): row is Row => row !== undefined);
  // Every row is here and left out: an empty table would not say why.
  const noneShown = count > 0 && items.length === 0 && before === 0 && after === 0 && hidden !== undefined;
  const selectAll = selection ? (
    <SelectShown id={wide ? undefined : `${allId}-cards`} rows={drawn} rowKey={rowKey} selection={selection} />
  ) : null;

  if (wide) {
    const fixed = columns.filter((column) => column !== primary).map((column) => column.width ?? "9rem");
    const minWidth = `calc(14rem + ${[...fixed, selection ? "2.75rem" : "0rem", actions ? actionsWidth : "0rem"].join(" + ")})`;
    const span = columns.length + (selection ? 1 : 0) + (actions ? 1 : 0);
    return (
      <div className="relative overflow-x-auto rounded-xl border border-line bg-surface">
        <table className="w-full table-fixed text-start text-sm wrap-break-word" style={{ minWidth } as CSSProperties} aria-label={label} aria-rowcount={count + 1}>
          <colgroup>
            {selection ? <col style={{ width: "2.75rem" }} /> : null}
            {columns.map((column) => (
              <col key={column.id} style={column === primary ? undefined : { width: column.width ?? "9rem" }} />
            ))}
            {actions ? <col style={{ width: actionsWidth }} /> : null}
          </colgroup>
          <thead className="border-b border-line text-ink-muted">
            <tr aria-rowindex={1}>
              {selection ? (
                <th scope="col" className="py-3 ps-4 pe-0">
                  {selectAll}
                </th>
              ) : null}
              {columns.map((column) => (
                <th key={column.id} scope="col" className={cn("px-4 py-3 font-medium", column.align === "end" && "text-end")}>
                  {column.header}
                </th>
              ))}
              {actions ? (
                <th scope="col" className="px-4 py-3">
                  <span className="sr-only">{t("Actions")}</span>
                </th>
              ) : null}
            </tr>
          </thead>
          <tbody ref={attach}>
            {before > 0 ? (
              <tr aria-hidden="true" style={{ height: before }}>
                <td colSpan={span} />
              </tr>
            ) : null}
            {noneShown ? (
              <tr>
                <td colSpan={span} className="px-4 py-4 text-ink-muted">
                  {t("The filter leaves nothing to show.")}
                </td>
              </tr>
            ) : null}
            {items.map(({ index }) => {
              const row = rowAt(index);
              return (
                <tr key={row === undefined ? `p${index}` : rowKey(row)} data-index={index} ref={measure} aria-rowindex={index + 2} className="border-b border-line last:border-b-0">
                  {row === undefined ? (
                    <td colSpan={span} className="px-4 py-4">
                      <Placeholder className="w-2/3" />
                      <span className="sr-only">{t("Loading")}</span>
                    </td>
                  ) : (
                    <>
                      {selection ? (
                        <td className="py-2.5 ps-4 pe-0 align-middle">
                          <SelectRow row={row} rowKey={rowKey} selection={selection} />
                        </td>
                      ) : null}
                      {columns.map((column) => (
                        <td key={column.id} className={cn("px-4 py-2.5 align-middle", column.align === "end" && "text-end", column === primary && "font-medium wrap-anywhere")}>
                          {column.cell(row)}
                        </td>
                      ))}
                      {actions ? (
                        <td className="py-1 ps-4 pe-2">
                          <div className="flex justify-end gap-1">{actions(row)}</div>
                        </td>
                      ) : null}
                    </>
                  )}
                </tr>
              );
            })}
            {after > 0 ? (
              <tr aria-hidden="true" style={{ height: after }}>
                <td colSpan={span} />
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>
    );
  }

  return (
    <>
      {selection && count > 0 ? (
        <div className="mb-2 flex min-h-11 items-center gap-3 px-4 text-sm">
          {selectAll}
          <label htmlFor={`${allId}-cards`} aria-hidden="true" className="cursor-pointer">
            {t("Select the rows shown")}
          </label>
        </div>
      ) : null}
      <ul ref={attach} aria-label={label} style={{ paddingTop: before, paddingBottom: after }}>
        {noneShown ? <li className="rounded-xl border border-line bg-surface p-4 text-sm text-ink-muted">{t("The filter leaves nothing to show.")}</li> : null}
        {items.map(({ index }) => {
          const row = rowAt(index);
          return (
            // The gap between cards is inside each row, so that it is measured with it.
            <li key={row === undefined ? `p${index}` : rowKey(row)} data-index={index} ref={measure} aria-setsize={count} aria-posinset={index + 1} className="pb-2">
              <div className="rounded-xl border border-line bg-surface p-4">
                {row === undefined ? (
                  <>
                    <Placeholder className="w-2/3" />
                    <Placeholder className="mt-3 w-1/3" />
                    <span className="sr-only">{t("Loading")}</span>
                  </>
                ) : (
                  <>
                    <div className="flex items-start justify-between gap-2">
                      {selection ? (
                        <span className="-my-2.5 -ms-1 flex size-11 shrink-0 items-center justify-center">
                          <SelectRow row={row} rowKey={rowKey} selection={selection} />
                        </span>
                      ) : null}
                      <div className="min-w-0 flex-1 font-medium">{primary ? primary.cell(row) : null}</div>
                      {actions ? <div className="-my-2 -me-2 flex shrink-0 gap-1">{actions(row)}</div> : null}
                    </div>
                    {details.length > 0 ? (
                      <dl className="mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
                        {details.map((column) => (
                          <div key={column.id} className="contents">
                            <dt className="text-ink-muted">{column.header}</dt>
                            <dd className="min-w-0 text-end">{column.cell(row)}</dd>
                          </div>
                        ))}
                      </dl>
                    ) : null}
                  </>
                )}
              </div>
            </li>
          );
        })}
      </ul>
    </>
  );
}

/** Chooses every row drawn, or none; a dash while some are chosen. */
function SelectShown<Row>({ id, rows, rowKey, selection }: { id?: string | undefined; rows: Row[]; rowKey: (row: Row) => string | number; selection: Selection<Row> }) {
  const keys = rows.map(rowKey);
  const chosen = keys.filter((key) => selection.selected.has(key)).length;
  return (
    <input
      id={id}
      type="checkbox"
      className={box}
      aria-label={t("Select the rows shown")}
      checked={keys.length > 0 && chosen === keys.length}
      ref={(element) => {
        if (element) element.indeterminate = chosen > 0 && chosen < keys.length;
      }}
      onChange={(event) => {
        const next = new Set(selection.selected);
        for (const key of keys) {
          if (event.target.checked) next.add(key);
          else next.delete(key);
        }
        selection.onChange(next);
      }}
    />
  );
}

function SelectRow<Row>({ row, rowKey, selection }: { row: Row; rowKey: (row: Row) => string | number; selection: Selection<Row> }) {
  const key = rowKey(row);
  return (
    <input
      type="checkbox"
      className={box}
      aria-label={selection.label(row)}
      checked={selection.selected.has(key)}
      onChange={(event) => {
        const next = new Set(selection.selected);
        if (event.target.checked) next.add(key);
        else next.delete(key);
        selection.onChange(next);
      }}
    />
  );
}
