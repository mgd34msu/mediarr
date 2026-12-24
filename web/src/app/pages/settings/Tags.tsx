import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { AutoTagging } from "./AutoTagging";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import { tagsQuery } from "@/lib/queries";
import type { Tag, TagDetail } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { type Column, DataList } from "@/ui/DataList";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { EmptyState } from "@/ui/feedback";
import { TextField } from "@/ui/form";
import { locale, t, tn } from "@/lib/i18n";

const REFRESH = ["tag"];

// What uses a tag is counted by the kind of thing that carries it.
const USERS: Record<string, (count: number) => string> = {
  title: (count) => tn("One title", "{count} titles", count),
  version: (count) => tn("One version", "{count} versions", count),
  movieCollection: (count) => tn("One collection", "{count} collections", count),
  indexer: (count) => tn("One indexer", "{count} indexers", count),
  indexerProxy: (count) => tn("One indexer proxy", "{count} indexer proxies", count),
  downloadClient: (count) => tn("One download client", "{count} download clients", count),
  delayProfile: (count) => tn("One delay profile", "{count} delay profiles", count),
  releaseProfile: (count) => tn("One release profile", "{count} release profiles", count),
  customFormat: (count) => tn("One custom format", "{count} custom formats", count),
  autoTag: (count) => tn("One auto tagging rule", "{count} auto tagging rules", count),
  importList: (count) => tn("One import list", "{count} import lists", count),
  notification: (count) => tn("One connection", "{count} connections", count),
  metadataConsumer: (count) => tn("One metadata writer", "{count} metadata writers", count),
  maintenanceRule: (count) => tn("One maintenance rule", "{count} maintenance rules", count),
  mediaRequest: (count) => tn("One request", "{count} requests", count),
  requestRule: (count) => tn("One request rule", "{count} request rules", count),
  appUser: (count) => tn("One user", "{count} users", count),
  // All sections together are one thing to the server.
  settings: () => t("Settings"),
};

/** Such as "3 titles, One indexer"; things not known by name here are still counted, under the name the server gives. */
export function usedBy(tag: TagDetail): string {
  const parts = Object.entries(tag.usage)
    .filter(([, ids]) => ids.length > 0)
    .map(([kind, ids]) => {
      const named = USERS[kind];
      return named ? named(ids.length) : `${ids.length.toLocaleString(locale())} ${kind}`;
    });
  return parts.length > 0 ? parts.join(", ") : t("Not used");
}

function TagForm({ tag, others, onClose }: { tag: Tag | undefined; others: Tag[]; onClose: () => void }) {
  const [label, setLabel] = useState(tag?.label ?? "");
  const clean = label.trim();
  const taken = others.some((other) => other.id !== tag?.id && other.label.toLowerCase() === clean.toLowerCase());
  const save = useAction(() => (tag ? apiPut<Tag>(`/tag/${tag.id}`, { label: clean }) : apiPost<Tag>("/tag", { label: clean })), {
    refresh: REFRESH,
    failed: tag ? t("The tag was not renamed.") : t("The tag was not added."),
    onDone: onClose,
  });
  const formId = "tag-form";
  const ready = clean !== "" && !taken;
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (ready) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={tag ? t("Rename {label}", { label: tag.label }) : t("Add a tag")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {tag ? t("Rename") : t("Add tag")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit}>
        <TextField
          label={t("Label")}
          value={label}
          onChange={(event) => setLabel(event.target.value)}
          error={taken ? t("There is already a tag with this label.") : undefined}
          help={t("Tags tie things together: a title to the indexers, download clients and rules that carry the same tag.")}
          autoComplete="off"
          autoCapitalize="none"
          required
        />
      </form>
    </Dialog>
  );
}

export function TagsPage() {
  const tags = useQuery(tagsQuery());
  const [editing, setEditing] = useState<Tag | "new" | null>(null);
  const [removing, setRemoving] = useState<TagDetail | null>(null);
  const remove = useAction((tag: TagDetail) => apiDelete(`/tag/${tag.id}`), {
    refresh: REFRESH,
    done: (_, tag) => t("{label} was deleted", { label: tag.label }),
    failed: t("The tag was not deleted."),
    onDone: () => setRemoving(null),
  });

  const columns: Column<TagDetail>[] = [
    { id: "label", header: t("Tag"), primary: true, cell: (tag) => tag.label },
    { id: "usage", header: t("Used by"), cell: (tag) => usedBy(tag) },
  ];

  return (
    <>
      <div className="mb-4 flex justify-end">
        <Button variant="primary" icon="plus" onClick={() => setEditing("new")}>
          {t("Add tag")}
        </Button>
      </div>
      <QueryView query={tags} loading={t("Loading tags")} failure={t("The tags could not be loaded.")}>
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="tag" title={t("No tags yet")}>
              {t("A tag ties titles in the library to the settings that should apply to them.")}
            </EmptyState>
          ) : (
            <DataList
              label={t("Tags")}
              columns={columns}
              rows={list}
              rowKey={(tag) => tag.id}
              actions={(tag) => (
                <>
                  <IconButton icon="edit" label={t("Rename {label}", { label: tag.label })} onClick={() => setEditing(tag)} />
                  <IconButton icon="trash" label={t("Delete {label}", { label: tag.label })} onClick={() => setRemoving(tag)} />
                </>
              )}
            />
          )
        }
      </QueryView>
      <AutoTagging />
      {editing ? <TagForm tag={editing === "new" ? undefined : editing} others={tags.data ?? []} onClose={() => setEditing(null)} /> : null}
      {/* A tag something carries is not deleted: the server refuses it, as the upstream applications do,
          so the dialog says what carries it instead of offering to delete it. */}
      <ConfirmDialog
        open={removing !== null}
        title={removing && removing.usageCount > 0 ? t("{label} is in use", { label: removing.label }) : t("Delete {value}?", { value: removing?.label ?? t("this tag") })}
        confirmLabel={t("Delete tag")}
        destructive
        busy={remove.isPending}
        onConfirm={removing && removing.usageCount > 0 ? undefined : () => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        {removing && removing.usageCount > 0
          ? t("It cannot be deleted while something carries it ({usedBy}). Take it off those first.", { usedBy: usedBy(removing) })
          : t("Nothing carries it.")}
      </ConfirmDialog>
    </>
  );
}
