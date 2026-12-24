import { type FormEvent, useId, useState } from "react";
import { cn } from "./cn";
import { Icon } from "./Icon";

/**
 * A search field that searches when it is submitted. What is being typed is its own; give it
 * `key={value}` where the value can change from outside (the back button), so that it starts
 * again from the new value.
 *
 * `shortcut` makes it the field the `/` key goes to: the page's own search.
 */
export function SearchBox({
  label,
  value,
  onSearch,
  className,
  describedBy,
  shortcut = false,
  large = false,
}: {
  label: string;
  value: string;
  onSearch: (text: string) => void;
  className?: string;
  /** The id of text on the page that says what the search covers. */
  describedBy?: string;
  shortcut?: boolean;
  /** The size of a search that leads a page. */
  large?: boolean;
}) {
  const id = useId();
  const [typed, setTyped] = useState(value);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSearch(typed.trim());
  };
  return (
    <form role="search" onSubmit={submit} className={cn("relative", className)}>
      <label htmlFor={id} className="sr-only">
        {label}
      </label>
      <input
        id={id}
        type="search"
        value={typed}
        onChange={(event) => setTyped(event.target.value)}
        placeholder={label}
        enterKeyHint="search"
        aria-describedby={describedBy}
        aria-keyshortcuts={shortcut ? "/" : undefined}
        data-search-shortcut={shortcut ? "" : undefined}
        className={cn(
          "w-full rounded-lg border border-edge bg-canvas/80 ps-10 text-base text-ink backdrop-blur placeholder:text-ink-muted",
          large ? "min-h-12 pe-12 sm:text-base" : "min-h-11 pe-3 sm:text-sm",
        )}
      />
      {/* After the field: its blurred backdrop paints over what comes before it. */}
      <Icon name="search" className="pointer-events-none absolute start-3 top-1/2 size-5 -translate-y-1/2 text-ink-muted" />
      {shortcut && large ? (
        <kbd aria-hidden="true" className="pointer-events-none absolute end-3 top-1/2 hidden -translate-y-1/2 rounded border border-line px-1.5 text-xs text-ink-muted sm:block">
          /
        </kbd>
      ) : null}
    </form>
  );
}
