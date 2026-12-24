import { useQuery } from "@tanstack/react-query";
import { holds, PERMISSION, withBit } from "@/lib/auth";
import { permissionsQuery, rolesQuery } from "@/lib/requests";
import type { PermissionInfo } from "@/lib/shapes";
import { Button } from "@/ui/Button";
import { Loading } from "@/ui/feedback";
import { t } from "@/lib/i18n";

function Entry({
  info,
  all,
  value,
  grantable,
  onChange,
  depth,
  implied,
}: {
  info: PermissionInfo;
  all: PermissionInfo[];
  value: number;
  grantable: number | null;
  onChange: (value: number) => void;
  depth: number;
  implied: boolean;
}) {
  const children = all.filter((other) => other.parent === info.value);
  const on = holds(value, info.value);
  const admin = holds(value, PERMISSION.ADMIN) && info.value !== PERMISSION.ADMIN;
  const allowed = grantable === null || holds(grantable, PERMISSION.ADMIN) || holds(grantable, info.value);
  const id = `permission-${info.value}`;
  return (
    <li>
      <div className="flex gap-3 py-2" style={{ paddingInlineStart: `${depth * 1.75}rem` }}>
        <input
          id={id}
          type="checkbox"
          className="mt-0.5 size-5 shrink-0 accent-(--color-accent)"
          checked={on || implied || admin}
          disabled={implied || admin || !allowed}
          onChange={(event) => onChange(withBit(value, info.value, event.target.checked))}
          aria-describedby={`${id}-about`}
        />
        <label htmlFor={id} className="min-w-0">
          <span className="block text-sm font-medium">{info.label}</span>
          <span id={`${id}-about`} className="block text-sm text-ink-muted">
            {info.description}
          </span>
        </label>
      </div>
      {children.length > 0 ? (
        <ul>
          {children.map((child) => (
            <Entry key={child.value} info={child} all={all} value={value} grantable={grantable} onChange={onChange} depth={depth + 1} implied={implied || on || admin} />
          ))}
        </ul>
      ) : null}
    </li>
  );
}

/**
 * The permissions of a user as boxes to tick, nested as the server nests them: a permission
 * ticked holds the ones under it. `grantable` is what the person editing may give; the rest
 * cannot be changed by them.
 */
export function PermissionEditor({ value, onChange, grantable = null }: { value: number; onChange: (value: number) => void; grantable?: number | null }) {
  const permissions = useQuery(permissionsQuery());
  const roles = useQuery(rolesQuery());
  if (!permissions.data) return <Loading label={t("Loading the permissions")} compact />;
  const all = permissions.data;
  const top = all.filter((info) => info.parent === null);
  const mayGive = (bit: number) => grantable === null || holds(grantable, PERMISSION.ADMIN) || holds(grantable, bit);
  // A role with a permission the person may not give would be refused as a whole; one they may
  // not take away either stays.
  const offered = (roles.data ?? []).filter((role) => all.every((info) => !holds(role.permissions, info.value) || mayGive(info.value)));
  const startFrom = (role: number) => all.reduce((next, info) => (mayGive(info.value) ? next : withBit(next, info.value, holds(value, info.value))), role);
  return (
    <div className="flex flex-col gap-3">
      {offered.length > 0 ? (
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm text-ink-muted">{t("Start from a role:")}</span>
          {offered.map((role) => (
            <Button key={role.id} variant="quiet" title={role.description} onClick={() => onChange(startFrom(role.permissions))}>
              {role.name}
            </Button>
          ))}
        </div>
      ) : null}
      <ul className="divide-y divide-line rounded-xl border border-line bg-surface px-3">
        {top.map((info) => (
          <Entry key={info.value} info={info} all={all} value={value} grantable={grantable} onChange={onChange} depth={0} implied={false} />
        ))}
      </ul>
    </div>
  );
}
