import { useQuery } from "@tanstack/react-query";
import { type KeyboardEvent, type ReactNode, useId, useState } from "react";
import { apiPost } from "@/lib/api";
import { tagListQuery } from "@/lib/queries";
import type { Tag } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Badge, Loading } from "@/ui/feedback";
import { t } from "@/lib/i18n";

const control =
  "min-h-11 w-full min-w-0 flex-1 rounded-lg border border-line bg-canvas px-3 text-base text-ink placeholder:text-ink-muted aria-invalid:border-danger sm:text-sm";

/**
 * Chooses tags: every tag there is, each with a box to tick, and a way to make a new one,
 * which is chosen as soon as it is made. It sits inside other forms, so Enter in the new
 * tag's box makes the tag and does not send the form around it.
 */
export function TagPicker({ label = t("Tags"), help, value, onChange }: { label?: string; help?: ReactNode; value: number[]; onChange: (tags: number[]) => void }) {
  const tags = useQuery(tagListQuery());
  const [text, setText] = useState("");
  const id = useId();
  const clean = text.trim();
  const all = tags.data ?? [];
  const taken = all.some((tag) => tag.label.toLowerCase() === clean.toLowerCase());
  const create = useAction((labelText: string) => apiPost<Tag>("/tag", { label: labelText }), {
    refresh: ["tag"],
    failed: t("The tag was not added."),
    onDone: (tag) => {
      setText("");
      if (!value.includes(tag.id)) onChange([...value, tag.id]);
    },
  });
  const add = () => {
    if (clean === "" || create.isPending) return;
    const existing = all.find((tag) => tag.label.toLowerCase() === clean.toLowerCase());
    if (existing) {
      if (!value.includes(existing.id)) onChange([...value, existing.id]);
      setText("");
    } else {
      create.mutate(clean);
    }
  };
  const onKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      add();
    }
  };
  const chosen = new Set(value);

  return (
    <fieldset className="flex min-w-0 flex-col gap-2" aria-describedby={help ? `${id}-help` : undefined}>
      <legend className="mb-1.5 text-sm font-medium">{label}</legend>
      {tags.isPending ? (
        <Loading label={t("Loading tags")} compact />
      ) : tags.isError ? (
        <p role="alert" className="text-sm text-danger">
          {t("The tags could not be loaded: {message}", { message: tags.error.message })}
        </p>
      ) : all.length === 0 ? (
        <p className="text-sm text-ink-muted">{t("There are no tags yet; make one below.")}</p>
      ) : (
        <ul className="flex flex-wrap gap-2">
          {all.map((tag) => (
            <li key={tag.id}>
              <label className="flex min-h-11 cursor-pointer items-center gap-2 rounded-lg border border-line px-3 has-checked:border-accent has-checked:bg-accent/10">
                <input
                  type="checkbox"
                  className="size-5 shrink-0 accent-(--color-accent)"
                  checked={chosen.has(tag.id)}
                  onChange={(event) => onChange(event.target.checked ? [...value, tag.id] : value.filter((other) => other !== tag.id))}
                />
                <span className="min-w-0 text-sm wrap-anywhere">{tag.label}</span>
              </label>
            </li>
          ))}
        </ul>
      )}
      <div className="flex gap-2">
        <label htmlFor={`${id}-new`} className="sr-only">
          {t("New tag")}
        </label>
        <input
          id={`${id}-new`}
          className={control}
          value={text}
          placeholder={t("New tag")}
          autoComplete="off"
          autoCapitalize="none"
          onChange={(event) => setText(event.target.value)}
          onKeyDown={onKey}
        />
        <Button icon="plus" onClick={add} busy={create.isPending} disabled={clean === ""}>
          {taken ? t("Choose") : t("Add")}
        </Button>
      </div>
      {help ? (
        <p id={`${id}-help`} className="text-sm text-ink-muted">
          {help}
        </p>
      ) : null}
    </fieldset>
  );
}

/** The labels of tags, as pills; a tag no longer known is shown by its number. */
export function TagLabels({ ids, tags }: { ids: number[]; tags: Tag[] | undefined }) {
  if (ids.length === 0) return <span className="text-ink-muted">{t("None")}</span>;
  const labels = new Map((tags ?? []).map((tag) => [tag.id, tag.label]));
  return (
    <span className="inline-flex max-w-full flex-wrap gap-1">
      {ids.map((tagId) => (
        <Badge key={tagId}>{labels.get(tagId) ?? t("Tag {tagId}", { tagId })}</Badge>
      ))}
    </span>
  );
}
