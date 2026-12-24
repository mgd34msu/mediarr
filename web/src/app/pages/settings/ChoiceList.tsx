export interface Option {
  value: number | string;
  label: string;
}

/** Picks any number of options; none picked usually means "any". */
export function ChoiceList({
  legend,
  help,
  options,
  selected,
  onChange,
  removed,
}: {
  legend: string;
  help?: string;
  options: Option[];
  selected: (number | string)[];
  onChange: (selected: (number | string)[]) => void;
  /**
   * Names a chosen value that is no longer among the options, so that it is listed and can be
   * taken out. Left out while the options are not all known yet.
   */
  removed?: ((value: number | string) => string) | undefined;
}) {
  const gone = removed ? selected.filter((value) => !options.some((option) => option.value === value)) : [];
  const listed = [...gone.map((value) => ({ value, label: removed?.(value) ?? String(value) })), ...options];
  if (listed.length === 0) return null;
  return (
    <fieldset className="flex flex-col gap-2">
      <legend className="text-sm font-medium">{legend}</legend>
      {help ? <p className="text-sm text-ink-muted">{help}</p> : null}
      <div className="-m-1 flex max-h-60 flex-wrap gap-x-4 gap-y-2 overflow-y-auto p-1">
        {listed.map((option) => (
          <label key={option.value} className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              className="size-4 shrink-0 accent-(--color-accent)"
              checked={selected.includes(option.value)}
              onChange={(event) => onChange(event.target.checked ? [...selected, option.value] : selected.filter((item) => item !== option.value))}
            />
            {option.label}
          </label>
        ))}
      </div>
    </fieldset>
  );
}
