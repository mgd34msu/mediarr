import type { ReactNode } from "react";
import { Icon } from "./Icon";

export interface PageHeaderProps {
  title: string;
  description?: ReactNode;
  actions?: ReactNode;
  /**
   * For the first page of a part of the app (Requests, Activity, Settings): the header becomes a
   * banner across the top with the part's sign, as the library areas have their artwork.
   */
  icon?: string;
}

/** The top of a page: what it is, and what can be done on it. */
export function PageHeader({ title, description, actions, icon }: PageHeaderProps) {
  if (icon) {
    return (
      <header className="relative -mx-4 -mt-6 mb-6 overflow-hidden border-b border-line sm:-mx-6 lg:mt-0 lg:rounded-2xl lg:border">
        <div aria-hidden="true" className="absolute inset-0 bg-linear-to-br from-accent/20 via-surface to-canvas rtl:bg-linear-to-bl" />
        <Icon name={icon} className="pointer-events-none absolute -end-6 -bottom-10 size-48 text-accent/10" />
        <div className="relative flex flex-wrap items-end justify-between gap-x-4 gap-y-3 px-4 pt-10 pb-6 sm:px-6 sm:pt-14">
          <div className="max-w-full min-w-0">
            <Icon name={icon} className="mb-2 size-7 text-accent" />
            <h1 className="text-3xl font-bold tracking-tight sm:text-4xl">{title}</h1>
            {description ? <p className="mt-1 text-sm text-ink-muted">{description}</p> : null}
          </div>
          {actions ? <div className="flex max-w-full flex-wrap items-center gap-2">{actions}</div> : null}
        </div>
      </header>
    );
  }
  return (
    <header className="mb-6 flex flex-wrap items-start justify-between gap-x-4 gap-y-3">
      {/* A name of any length: it takes the room there is and goes onto more lines. */}
      <div className="max-w-full min-w-0">
        <h1 className="text-2xl font-semibold tracking-tight sm:text-3xl">{title}</h1>
        {description ? <p className="mt-1 text-sm text-ink-muted">{description}</p> : null}
      </div>
      {actions ? <div className="flex max-w-full flex-wrap items-center gap-2">{actions}</div> : null}
    </header>
  );
}
