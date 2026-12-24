import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { type AppProfile, type AppProfileInput, appProfileSchemaQuery, appProfilesQuery } from "@/lib/indexers";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState } from "@/ui/feedback";
import { Switch, TextField } from "@/ui/form";
import { locale, t } from "@/lib/i18n";

const REFRESH = ["appProfile", "indexer"];

interface Draft {
  name: string;
  enableRss: boolean;
  enableAutomaticSearch: boolean;
  enableInteractiveSearch: boolean;
  /** As typed. */
  minimumSeeders: string;
}

function draftOf(source: AppProfile | AppProfileInput): Draft {
  return {
    name: source.name,
    enableRss: source.enableRss ?? true,
    enableAutomaticSearch: source.enableAutomaticSearch ?? true,
    enableInteractiveSearch: source.enableInteractiveSearch ?? true,
    minimumSeeders: String(source.minimumSeeders ?? 1),
  };
}

function ProfileForm({ profile, start, others, onClose }: { profile: AppProfile | undefined; start: AppProfileInput; others: AppProfile[]; onClose: () => void }) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(profile ?? start));
  const name = draft.name.trim();
  const taken = others.some((other) => other.id !== profile?.id && other.name.toLowerCase() === name.toLowerCase());
  const seedersText = draft.minimumSeeders.trim();
  const seeders = Number(seedersText);
  const seedersError = seedersText === "" || !Number.isInteger(seeders) || seeders < 0 || seeders > 10_000 ? t("A whole number from 0 to 10000.") : undefined;
  const input: AppProfileInput = {
    name,
    enableRss: draft.enableRss,
    enableAutomaticSearch: draft.enableAutomaticSearch,
    enableInteractiveSearch: draft.enableInteractiveSearch,
    minimumSeeders: seeders,
  };
  const save = useAction(() => (profile ? apiPut<AppProfile>(`/appprofile/${profile.id}`, input) : apiPost<AppProfile>("/appprofile", input)), {
    refresh: REFRESH,
    done: (saved) => (profile ? t("{name} was saved", { name: saved.name }) : t("{name} was added", { name: saved.name })),
    failed: profile ? t("The app profile was not saved.") : t("The app profile was not added."),
    onDone: onClose,
  });
  const formId = "app-profile-form";
  const ready = name !== "" && !taken && seedersError === undefined;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={profile ? t("Edit {name}", { name: profile.name }) : t("Add an app profile")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {profile ? t("Save") : t("Add profile")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-4" noValidate>
        <TextField
          label={t("Name")}
          value={draft.name}
          required
          error={taken ? t("There is already an app profile with this name.") : undefined}
          onChange={(event) => setDraft({ ...draft, name: event.target.value })}
          autoComplete="off"
        />
        <Switch label={t("RSS")} help={t("Indexers with this profile are checked for new releases regularly.")} checked={draft.enableRss} onChange={(enableRss) => setDraft({ ...draft, enableRss })} />
        <Switch
          label={t("Automatic search")}
          help={t("Indexers with this profile take part in searches Mediarr makes by itself.")}
          checked={draft.enableAutomaticSearch}
          onChange={(enableAutomaticSearch) => setDraft({ ...draft, enableAutomaticSearch })}
        />
        <Switch
          label={t("Interactive search")}
          help={t("Indexers with this profile take part in searches a person makes.")}
          checked={draft.enableInteractiveSearch}
          onChange={(enableInteractiveSearch) => setDraft({ ...draft, enableInteractiveSearch })}
        />
        <TextField
          label={t("Minimum seeders")}
          type="number"
          inputMode="numeric"
          min={0}
          max={10_000}
          help={t("The fewest seeders a torrent found through these indexers should have.")}
          error={seedersError}
          value={draft.minimumSeeders}
          onChange={(event) => setDraft({ ...draft, minimumSeeders: event.target.value })}
        />
      </form>
    </Dialog>
  );
}

function Uses({ profile }: { profile: AppProfile }) {
  const uses: [boolean, string][] = [
    [profile.enableRss, "RSS"],
    [profile.enableAutomaticSearch, t("Automatic search")],
    [profile.enableInteractiveSearch, t("Interactive search")],
  ];
  const on = uses.filter(([enabled]) => enabled);
  if (on.length === 0) return <Badge tone="warn">{t("Not used for anything")}</Badge>;
  return (
    <span className="inline-flex max-w-full flex-wrap gap-1 max-md:justify-end">
      {on.map(([, label]) => (
        <Badge key={label} tone="ok">
          {label}
        </Badge>
      ))}
    </span>
  );
}

export function AppProfilesPage() {
  const profiles = useQuery(appProfilesQuery());
  const schema = useQuery(appProfileSchemaQuery());
  const [editing, setEditing] = useState<AppProfile | "new" | null>(null);
  const [removing, setRemoving] = useState<AppProfile | null>(null);
  const remove = useAction((profile: AppProfile) => apiDelete(`/appprofile/${profile.id}`), {
    refresh: REFRESH,
    done: (_, profile) => t("{name} was deleted", { name: profile.name }),
    failed: t("The app profile was not deleted."),
    onDone: () => setRemoving(null),
  });

  const columns: Column<AppProfile>[] = [
    { id: "name", header: t("App profile"), primary: true, cell: (profile) => profile.name },
    { id: "uses", header: t("Used for"), cell: (profile) => <Uses profile={profile} /> },
    { id: "seeders", header: t("Minimum seeders"), align: "end", cell: (profile) => profile.minimumSeeders.toLocaleString(locale()) },
  ];

  return (
    <>
      <p className="mb-4 max-w-2xl text-sm text-ink-muted">{t("An app profile says which kinds of search the indexers that carry it take part in.")}</p>
      <div className="mb-4 flex justify-end">
        <Button variant="primary" icon="plus" busy={schema.isPending} disabled={schema.isError} onClick={() => setEditing("new")}>
          {t("Add app profile")}
        </Button>
      </div>
      {schema.isError ? (
        <p role="alert" className="mb-4 text-sm text-danger">
          {t("What a new app profile starts as could not be loaded: {message}", { message: schema.error.message })}
        </p>
      ) : null}
      <QueryView query={profiles} loading={t("Loading app profiles")} failure={t("The app profiles could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="settings" title={t("No app profiles yet")}>
              {t("Indexers use the default profile until one is added.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("App profiles")}
              columns={columns}
              rows={list}
              rowKey={(profile) => profile.id}
              actions={(profile) => (
                <>
                  <IconButton icon="edit" label={t("Edit {name}", { name: profile.name })} onClick={() => setEditing(profile)} />
                  <IconButton icon="trash" label={t("Delete {name}", { name: profile.name })} onClick={() => setRemoving(profile)} />
                </>
              )}
            />
          )
        }
      </QueryView>
      {editing && (editing !== "new" || schema.data) ? (
        <ProfileForm
          profile={editing === "new" ? undefined : editing}
          start={schema.data ?? { name: "" }}
          others={profiles.data ?? []}
          onClose={() => setEditing(null)}
        />
      ) : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Delete {value}?", { value: removing?.name ?? t("this app profile") })}
        confirmLabel={t("Delete app profile")}
        destructive
        busy={remove.isPending}
        onConfirm={() => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        {t("A profile indexers still use cannot be deleted, nor the last one there is; move the indexers to another profile first.")}
      </ConfirmDialog>
    </>
  );
}
