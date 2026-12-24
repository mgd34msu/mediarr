import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate, useSearch } from "@tanstack/react-router";
import { useState } from "react";
import { UserPicture } from "@/app/components/UserPicture";
import { QueryView } from "@/app/QueryView";
import { apiPost, apiPut } from "@/lib/api";
import { useMe } from "@/lib/auth";
import { formatRelative } from "@/lib/format";
import { importCandidatesQuery, mediaServersQuery, PAGE, SERVER_KIND_LABEL, USER_TYPE_LABEL, usersQuery } from "@/lib/requests";
import type { UserDetail, UserView } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, Loading } from "@/ui/feedback";
import { SelectField, TextField } from "@/ui/form";
import { Icon } from "@/ui/Icon";
import { PageHeader } from "@/ui/PageHeader";
import { Pagination } from "@/ui/Pagination";
import { SearchBox } from "@/ui/SearchBox";
import { PermissionEditor } from "./Permissions";
import { t, tn } from "@/lib/i18n";
import { useLastPage } from "../useLastPage";

/** A user's picture, or the sign for a person where there is none or it cannot be shown. */
export function Avatar({ src, className = "size-9" }: { src: string | null | undefined; className?: string }) {
  return (
    <UserPicture src={src} className={className}>
      <span className={`${className} flex shrink-0 items-center justify-center rounded-full bg-surface-raised`}>
        <Icon name="user" className="size-5 text-ink-muted" />
      </span>
    </UserPicture>
  );
}

function CreateDialog({ onClose }: { onClose: () => void }) {
  const navigate = useNavigate();
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const create = useAction(
    () => apiPost<UserDetail>("/user", { username: username.trim(), email: email.trim() || null, password: password || null }),
    {
      refresh: ["user"],
      done: (user) => t("{displayName} was added", { displayName: user.displayName }),
      failed: t("The user was not added."),
      onDone: (user) => {
        onClose();
        void navigate({ to: "/users/$id", params: { id: String(user.id) } });
      },
    },
  );
  return (
    <Dialog
      open
      title={t("Add a user")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={create.isPending} disabled={username.trim() === "" || (password !== "" && password.length < 8)} onClick={() => create.mutate(undefined)}>
            {t("Add")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <TextField label={t("User name")} value={username} onChange={(event) => setUsername(event.target.value)} autoComplete="off" />
        <TextField label={t("Email")} type="email" value={email} onChange={(event) => setEmail(event.target.value)} autoComplete="off" />
        <TextField
          label={t("Password")}
          type="password"
          help={t("At least 8 characters. Left empty, the user cannot sign in with a password until one is set.")}
          error={password !== "" && password.length < 8 ? t("At least 8 characters.") : undefined}
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          autoComplete="new-password"
        />
        <p className="text-sm text-ink-muted">{t("New users get the default permissions of Settings › Users.")}</p>
      </div>
    </Dialog>
  );
}

function ImportDialog({ onClose }: { onClose: () => void }) {
  const servers = useQuery(mediaServersQuery());
  const [serverId, setServerId] = useState<number | null>(null);
  const chosen = serverId ?? servers.data?.[0]?.id ?? null;
  const candidates = useQuery({ ...importCandidatesQuery(chosen ?? 0), enabled: chosen !== null });
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const run = useAction(() => apiPost<number[]>("/user/import", { serverId: chosen, externalIds: [...picked] }), {
    refresh: ["user"],
    done: (ids) => (ids.length === 1 ? t("1 user was imported") : t("{length} users were imported", { length: ids.length })),
    failed: t("The users were not imported."),
    onDone: onClose,
  });
  const free = (candidates.data ?? []).filter((candidate) => candidate.userId === null);
  return (
    <Dialog
      open
      title={t("Import users")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={run.isPending} disabled={picked.size === 0 || chosen === null} onClick={() => run.mutate(undefined)}>
            {picked.size > 0 ? t("Import {count}", { count: picked.size }) : t("Import")}
          </Button>
        </>
      }
    >
      {servers.data && servers.data.length === 0 ? (
        <p className="text-sm">{t("Add a media server under Settings › Media servers first: its accounts are what is imported.")}</p>
      ) : (
        <div className="flex flex-col gap-4">
          <SelectField
            label={t("From")}
            value={chosen === null ? "" : String(chosen)}
            onChange={(event) => {
              setServerId(Number(event.target.value));
              setPicked(new Set());
            }}
          >
            {(servers.data ?? []).map((server) => (
              <option key={server.id} value={server.id}>
                {server.name} ({SERVER_KIND_LABEL[server.kind]})
              </option>
            ))}
          </SelectField>
          {servers.isLoading ? <Loading label={t("Loading the media servers")} compact /> : null}
          {servers.error ? <p className="text-sm text-danger">{servers.error.message}</p> : null}
          {candidates.isLoading ? <Loading label={t("Asking the server for its accounts")} compact /> : null}
          {candidates.error ? <p className="text-sm text-danger">{candidates.error.message}</p> : null}
          {candidates.data ? (
            free.length === 0 ? (
              <p className="text-sm text-ink-muted">{t("Every account of this server is a user already.")}</p>
            ) : (
              <>
                <Button variant="quiet" onClick={() => setPicked(picked.size === free.length ? new Set() : new Set(free.map((one) => one.externalId)))}>
                  {picked.size === free.length ? t("Choose none") : t("Choose all")}
                </Button>
                <ul className="max-h-80 divide-y divide-line overflow-y-auto rounded-lg border border-line">
                  {(candidates.data ?? []).map((candidate) => (
                    <li key={candidate.externalId}>
                      <label className="flex min-h-12 items-center gap-3 px-3 text-sm">
                        <input
                          type="checkbox"
                          className="size-5 accent-(--color-accent)"
                          disabled={candidate.userId !== null}
                          checked={candidate.userId !== null || picked.has(candidate.externalId)}
                          onChange={(event) => {
                            const next = new Set(picked);
                            if (event.target.checked) next.add(candidate.externalId);
                            else next.delete(candidate.externalId);
                            setPicked(next);
                          }}
                        />
                        <Avatar src={candidate.avatar} className="size-8" />
                        <span className="min-w-0 flex-1">
                          <span className="block truncate">{candidate.name}</span>
                          {candidate.email ? <span className="block truncate text-xs text-ink-muted">{candidate.email}</span> : null}
                        </span>
                        {candidate.isAdmin ? <Badge>{t("Admin")}</Badge> : null}
                        {candidate.userId !== null ? <Badge tone="ok">{t("Imported")}</Badge> : null}
                      </label>
                    </li>
                  ))}
                </ul>
              </>
            )
          ) : null}
        </div>
      )}
    </Dialog>
  );
}

function BulkDialog({ ids, onClose }: { ids: number[]; onClose: () => void }) {
  const me = useMe();
  const [permissions, setPermissions] = useState(0);
  const save = useAction(() => apiPut("/user/bulk", { ids, permissions }), {
    refresh: ["user"],
    done: () => (ids.length === 1 ? t("The permissions of 1 user were set") : t("The permissions of {length} users were set", { length: ids.length })),
    failed: t("The permissions were not set."),
    onDone: onClose,
  });
  return (
    <Dialog
      open
      title={tn("Permissions of one user", "Permissions of {count} users", ids.length)}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} onClick={() => save.mutate(undefined)}>
            {t("Set")}
          </Button>
        </>
      }
    >
      <p className="mb-3 text-sm text-ink-muted">{t("These replace what each of them may do now.")}</p>
      <PermissionEditor value={permissions} onChange={setPermissions} grantable={me.user.isOwner ? null : me.user.permissions} />
    </Dialog>
  );
}

export interface UsersSearch {
  page: number;
  q: string;
  sort: string;
}

/** Everyone who may sign in. */
export function UsersPage() {
  usePageTitle(t("Users"));
  const me = useMe();
  const search = useSearch({ from: "/users" });
  const navigate = useNavigate({ from: "/users" });
  const users = useQuery(usersQuery({ page: search.page, search: search.q, sort: search.sort }));
  useLastPage(users, PAGE, (page) => void navigate({ search: (previous) => ({ ...previous, page }), replace: true }));
  const [dialog, setDialog] = useState<"create" | "import" | "bulk" | null>(null);
  const [selected, setSelected] = useState<Set<string | number>>(new Set());

  const columns: Column<UserView>[] = [
    {
      id: "name",
      header: t("User"),
      primary: true,
      cell: (user) => (
        <Link to="/users/$id" params={{ id: String(user.id) }} className="flex min-w-0 items-center gap-3 hover:underline">
          <Avatar src={user.avatar} />
          <span className="min-w-0">
            <span className="block truncate font-medium">{user.displayName}</span>
            <span className="block truncate text-xs text-ink-muted">{user.email ?? user.username}</span>
          </span>
        </Link>
      ),
    },
    {
      id: "type",
      header: t("Kind"),
      cell: (user) => (
        <span className="flex flex-wrap gap-1">
          <Badge>{USER_TYPE_LABEL[user.userType] ?? user.userType}</Badge>
          {user.isOwner ? <Badge tone="accent">{t("Owner")}</Badge> : null}
          {user.disabled ? <Badge tone="danger">{t("Disabled")}</Badge> : null}
        </span>
      ),
    },
    { id: "requests", header: t("Requests"), align: "end", cell: (user) => user.requestCount },
    { id: "seen", header: t("Last signed in"), wideOnly: true, cell: (user) => (user.lastLoginAt ? formatRelative(user.lastLoginAt) : t("Never")) },
  ];

  return (
    <>
      <PageHeader
        title={t("Users")}
        icon="users"
        actions={
          <>
            {selected.size > 0 ? (
              <Button icon="shield" onClick={() => setDialog("bulk")}>
                {t("Permissions of {size}", { size: selected.size })}
              </Button>
            ) : null}
            <Button icon="download" onClick={() => setDialog("import")}>
              {t("Import")}
            </Button>
            <Button variant="primary" icon="plus" onClick={() => setDialog("create")}>
              {t("Add")}
            </Button>
          </>
        }
      />
      <div className="mb-4 flex flex-wrap items-end gap-3">
        <SearchBox label={t("Search users")} value={search.q} onSearch={(q) => void navigate({ search: (previous) => ({ ...previous, q, page: 1 }) })} className="min-w-0 flex-1 basis-60" />
        <div className="w-48">
          <SelectField label={t("Order")} value={search.sort} onChange={(event) => void navigate({ search: (previous) => ({ ...previous, sort: event.target.value, page: 1 }) })}>
            <option value="created">{t("First added first")}</option>
            <option value="name">{t("By name")}</option>
            <option value="requests">{t("Most requests first")}</option>
            <option value="lastLogin">{t("Last signed in first")}</option>
            <option value="updated">{t("Last changed first")}</option>
          </SelectField>
        </div>
      </div>
      <QueryView query={users} loading={t("Loading users")} failure={t("The users could not be loaded.")}>
        {(page) =>
          page.records.length === 0 ? (
            <EmptyState icon="users" title={t("No users found")} />
          ) : (
            <>
              <DataList
                label={t("Users")}
                columns={columns}
                rows={page.records}
                rowKey={(user) => user.id}
                selection={{
                  selected,
                  onChange: (next) => setSelected(new Set([...next].filter((id) => id !== me.user.id))),
                  label: (user) => t("Select {displayName}", { displayName: user.displayName }),
                }}
              />
              <Pagination page={page.page} pageSize={PAGE} total={page.total} onPage={(next) => void navigate({ search: (previous) => ({ ...previous, page: next }) })} />
            </>
          )
        }
      </QueryView>
      {dialog === "create" ? <CreateDialog onClose={() => setDialog(null)} /> : null}
      {dialog === "import" ? <ImportDialog onClose={() => setDialog(null)} /> : null}
      {dialog === "bulk" ? (
        <BulkDialog
          ids={[...selected].map(Number)}
          onClose={() => {
            setDialog(null);
            setSelected(new Set());
          }}
        />
      ) : null}
    </>
  );
}
