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

const REFRESH = ["tag"];

// What uses a tag is counted by the kind of thing that carries it.
const USERS: Record<string, [string, string]> = { title: ["title", "titles"] };

/** "3 titles, 1 indexer"; things not known by name here are still counted, under the name the server gives. */
export function usedBy(tag: TagDetail): string {
  const parts = Object.entries(tag.usage)
    .filter(([, ids]) => ids.length > 0)
    .map(([kind, ids]) => {
      const [one, many] = USERS[kind] ?? [kind, kind];
      return `${ids.length.toLocaleString()} ${ids.length === 1 ? one : many}`;
    });
  return parts.length > 0 ? parts.join(", ") : "Not used";
}

function TagForm({ tag, others, onClose }: { tag: Tag | undefined; others: Tag[]; onClose: () => void }) {
  const [label, setLabel] = useState(tag?.label ?? "");
  const clean = label.trim();
  const taken = others.some((other) => other.id !== tag?.id && other.label.toLowerCase() === clean.toLowerCase());
  const save = useAction(() => (tag ? apiPut<Tag>(`/tag/${tag.id}`, { label: clean }) : apiPost<Tag>("/tag", { label: clean })), {
    refresh: REFRESH,
    failed: tag ? "The tag was not renamed." : "The tag was not added.",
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
      title={tag ? `Rename ${tag.label}` : "Add a tag"}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>Cancel</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={!ready}>
            {tag ? "Rename" : "Add tag"}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit}>
        <TextField
          label="Label"
          value={label}
          onChange={(event) => setLabel(event.target.value)}
          error={taken ? "There is already a tag with this label." : undefined}
          help="Tags tie things together: a title to the indexers, download clients and rules that carry the same tag."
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
    done: (_, tag) => `${tag.label} was deleted`,
    failed: "The tag was not deleted.",
    onDone: () => setRemoving(null),
  });

  const columns: Column<TagDetail>[] = [
    { id: "label", header: "Tag", primary: true, cell: (tag) => tag.label },
    { id: "usage", header: "Used by", cell: (tag) => usedBy(tag) },
  ];

  return (
    <>
      <div className="mb-4 flex justify-end">
        <Button variant="primary" icon="plus" onClick={() => setEditing("new")}>
          Add tag
        </Button>
      </div>
      <QueryView query={tags} loading="Loading tags" failure="The tags could not be loaded.">
        {(list) =>
          list.length === 0 ? (
            <EmptyState icon="tag" title="No tags yet">
              A tag ties titles in the library to the settings that should apply to them.
            </EmptyState>
          ) : (
            <DataList
              label="Tags"
              columns={columns}
              rows={list}
              rowKey={(tag) => tag.id}
              actions={(tag) => (
                <>
                  <IconButton icon="edit" label={`Rename ${tag.label}`} onClick={() => setEditing(tag)} />
                  <IconButton icon="trash" label={`Delete ${tag.label}`} onClick={() => setRemoving(tag)} />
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
        title={removing && removing.usageCount > 0 ? `${removing.label} is in use` : `Delete ${removing?.label ?? "this tag"}?`}
        confirmLabel="Delete tag"
        destructive
        busy={remove.isPending}
        onConfirm={removing && removing.usageCount > 0 ? undefined : () => void (removing && remove.mutate(removing))}
        onClose={() => setRemoving(null)}
      >
        {removing && removing.usageCount > 0
          ? `It cannot be deleted while something carries it (${usedBy(removing)}). Take it off those first.`
          : "Nothing carries it."}
      </ConfirmDialog>
    </>
  );
}
