import { useCallback, useId } from "react";
import { useArrowKeys } from "./keys";

export interface TabListProps<Value extends string> {
  label: string;
  tabs: readonly (readonly [Value, string])[];
  value: Value;
  onChange: (value: Value) => void;
  className?: string;
  tabClassName: (selected: boolean) => string;
  /** The id of the panel the tabs show, which `tabPanelProps` gives. */
  panelId: string;
}

/**
 * Tabs that show one panel at a time. The chosen tab is the one Tab reaches; the arrow keys
 * move between tabs and choose as they go, Home and End go to the first and the last.
 */
export function TabList<Value extends string>({ label, tabs, value, onChange, className, tabClassName, panelId }: TabListProps<Value>) {
  const id = useId();
  const choose = useCallback(
    (target: HTMLElement) => {
      const chosen = target.dataset.value as Value | undefined;
      if (chosen !== undefined) onChange(chosen);
    },
    [onChange],
  );
  const arrows = useArrowKeys("horizontal", '[role="tab"]', choose);
  return (
    <div ref={arrows} role="tablist" aria-label={label} className={className}>
      {tabs.map(([tab, name]) => (
        <button
          key={tab}
          id={`${id}-${tab}`}
          type="button"
          role="tab"
          data-value={tab}
          aria-selected={tab === value}
          aria-controls={panelId}
          tabIndex={tab === value ? 0 : -1}
          onClick={() => onChange(tab)}
          className={tabClassName(tab === value)}
        >
          {name}
        </button>
      ))}
    </div>
  );
}
