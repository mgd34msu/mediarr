import { type FormEvent, useId, useState } from "react";

/**
 * A search field that searches when it is submitted. What is being typed is its own; give it
 * `key={value}` where the value can change from outside (the back button), so that it starts
 * again from the new value.
 */
export function SearchBox({ label, value, onSearch, className }: { label: string; value: string; onSearch: (text: string) => void; className?: string }) {
  const id = useId();
  const [typed, setTyped] = useState(value);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    onSearch(typed.trim());
  };
  return (
    <form role="search" onSubmit={submit} className={className}>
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
        className="min-h-11 w-full rounded-lg border border-line bg-canvas px-3 text-base text-ink placeholder:text-ink-muted sm:text-sm"
      />
    </form>
  );
}
