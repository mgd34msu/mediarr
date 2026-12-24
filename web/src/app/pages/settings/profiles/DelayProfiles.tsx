import { formatAmount } from "@/lib/format";
import { useQuery } from "@tanstack/react-query";
import { type FormEvent, useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagLabels, TagPicker } from "@/app/TagPicker";
import { apiDelete, apiPost, apiPut } from "@/lib/api";
import type { DelayProfile, DelayProfileInput, Protocol, ReleaseMediaType } from "@/lib/api-types";
import { tagListQuery } from "@/lib/queries";
import { useAction } from "@/lib/useAction";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge } from "@/ui/feedback";
import { SelectField, Switch } from "@/ui/form";
import { IntegerField, SectionHeading, delayProfilesQuery, withMediaType } from "./common";
import { t } from "@/lib/i18n";

const REFRESH = ["delayProfile"];
/** The order of the default profile: always last. */
const DEFAULT_ORDER = 2147483647;

const isDefault = (profile: DelayProfile) => profile.order === DEFAULT_ORDER;

function minutes(value: number): string {
  if (value === 0) return t("No delay");
  if (value % 1440 === 0) return formatAmount(value / 1440, "day");
  if (value % 60 === 0) return formatAmount(value / 60, "hour");
  return formatAmount(value, "minute");
}

/** Which protocols the profile takes, and which it prefers. */
type Choice = "preferUsenet" | "preferTorrent" | "onlyUsenet" | "onlyTorrent";

function choiceOf(profile: DelayProfile | null): Choice {
  if (!profile) return "preferUsenet";
  if (profile.enableUsenet && !profile.enableTorrent) return "onlyUsenet";
  if (profile.enableTorrent && !profile.enableUsenet) return "onlyTorrent";
  return profile.preferredProtocol === "torrent" ? "preferTorrent" : "preferUsenet";
}

const CHOICES: { value: Choice; label: string }[] = [
  { value: "preferUsenet", label: t("Prefer usenet") },
  { value: "preferTorrent", label: t("Prefer torrents") },
  { value: "onlyUsenet", label: t("Only usenet") },
  { value: "onlyTorrent", label: t("Only torrents") },
];

function DelayProfileForm({ media, profile, onClose }: { media: ReleaseMediaType; profile: DelayProfile | null; onClose: () => void }) {
  const fixed = profile !== null && isDefault(profile);
  const [choice, setChoice] = useState<Choice>(choiceOf(profile));
  const [usenetDelay, setUsenetDelay] = useState(profile?.usenetDelay ?? 0);
  const [torrentDelay, setTorrentDelay] = useState(profile?.torrentDelay ?? 0);
  const [bypassHighest, setBypassHighest] = useState(profile?.bypassIfHighestQuality ?? false);
  const [bypassScore, setBypassScore] = useState(profile?.bypassIfAboveCustomFormatScore ?? false);
  const [minimumScore, setMinimumScore] = useState(profile?.minimumCustomFormatScore ?? 0);
  const [tags, setTags] = useState<number[]>(profile?.tags ?? []);
  const preferredProtocol: Protocol = choice === "preferTorrent" || choice === "onlyTorrent" ? "torrent" : "usenet";
  const input: DelayProfileInput = {
    enableUsenet: choice !== "onlyTorrent",
    enableTorrent: choice !== "onlyUsenet",
    preferredProtocol,
    usenetDelay,
    torrentDelay,
    bypassIfHighestQuality: bypassHighest,
    bypassIfAboveCustomFormatScore: bypassScore,
    minimumCustomFormatScore: minimumScore,
    tags: fixed ? [] : tags,
  };
  const save = useAction(
    () => (profile ? apiPut<DelayProfile>(`/delayprofile/${profile.id}`, input) : apiPost<DelayProfile>(withMediaType("/delayprofile", media.mediaType), input)),
    {
      refresh: REFRESH,
      done: () => t("The delay profile was saved"),
      failed: t("The delay profile was not saved."),
      onDone: onClose,
    },
  );
  const problem = usenetDelay < 0 || torrentDelay < 0 ? t("Delays cannot be negative.") : !fixed && tags.length === 0 ? t("A delay profile other than the default needs a tag.") : null;
  const formId = "delay-profile-form";
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem === null) save.mutate(undefined);
  };
  return (
    <Dialog
      open
      title={fixed ? t("Edit the default delay profile") : profile ? t("Edit delay profile") : t("Add a delay profile")}
      onClose={onClose}
      footer={
        <>
          {problem ? <span className="me-auto text-sm text-ink-muted">{problem}</span> : null}
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" type="submit" form={formId} busy={save.isPending} disabled={problem !== null}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <form id={formId} onSubmit={submit} className="flex flex-col gap-5">
        <SelectField label={t("Protocol")} help={t("Which kinds of release are taken, and which is taken when both are found.")} value={choice} onChange={(event) => setChoice(event.target.value as Choice)}>
          {CHOICES.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </SelectField>
        <div className="grid gap-4 sm:grid-cols-2">
          {choice !== "onlyTorrent" ? (
            <IntegerField label={t("Usenet delay")} help={t("Minutes to wait after a usenet release appears.")} min={0} suffix={t("minutes")} value={usenetDelay} onChange={setUsenetDelay} />
          ) : null}
          {choice !== "onlyUsenet" ? (
            <IntegerField label={t("Torrent delay")} help={t("Minutes to wait after a torrent release appears.")} min={0} suffix={t("minutes")} value={torrentDelay} onChange={setTorrentDelay} />
          ) : null}
        </div>
        <Switch
          label={t("Bypass if highest quality")}
          help={t("No wait for a release of the best quality the quality profile allows.")}
          checked={bypassHighest}
          onChange={setBypassHighest}
        />
        <Switch
          label={t("Bypass if above custom format score")}
          help={t("No wait for a release whose custom format score reaches the score below.")}
          checked={bypassScore}
          onChange={setBypassScore}
        />
        {bypassScore ? <IntegerField label={t("Minimum custom format score")} value={minimumScore} onChange={setMinimumScore} /> : null}
        {fixed ? (
          <p className="text-sm text-ink-muted">{t("The default profile applies to every title no other profile applies to, so it has no tags.")}</p>
        ) : (
          <TagPicker help={t("The profile applies to titles with one of these tags.")} value={tags} onChange={setTags} />
        )}
      </form>
    </Dialog>
  );
}

export function DelayProfiles({ media }: { media: ReleaseMediaType }) {
  const profiles = useQuery(delayProfilesQuery(media.mediaType));
  const tags = useQuery(tagListQuery());
  const [editing, setEditing] = useState<DelayProfile | "new" | null>(null);
  const [removing, setRemoving] = useState<DelayProfile | null>(null);
  const remove = useAction((profile: DelayProfile) => apiDelete(`/delayprofile/${profile.id}`), {
    refresh: REFRESH,
    done: () => t("The delay profile was removed"),
    failed: t("The delay profile was not removed."),
    onDone: () => setRemoving(null),
  });
  const reorder = useAction(
    ({ id, after }: { id: number; after: number | null }) =>
      apiPut<DelayProfile[]>(after === null ? `/delayprofile/${id}/reorder` : `/delayprofile/${id}/reorder?after=${after}`, undefined),
    { refresh: REFRESH, failed: t("The delay profiles were not reordered.") },
  );
  return (
    <section aria-labelledby="delay-profiles-heading" className="flex flex-col gap-3">
      <SectionHeading
        id="delay-profiles-heading"
        title={t("Delay profiles")}
        action={
          <Button icon="plus" onClick={() => setEditing("new")}>
            {t("Add profile")}
          </Button>
        }
      >
        {t("How long to wait for a better release before grabbing one, by protocol. The first profile that has a tag of a title applies to it; the default applies to the rest.")}
      </SectionHeading>
      <QueryView query={profiles} loading={t("Loading delay profiles")} failure={t("The delay profiles could not be loaded.")} compact>
        {(all) => {
          const list = [...all].sort((a, b) => a.order - b.order);
          const ordered = list.filter((profile) => !isDefault(profile));
          return (
            <ol className="divide-y divide-line rounded-xl border border-line bg-surface">
              {list.map((profile) => {
                const index = ordered.indexOf(profile);
                const fixed = isDefault(profile);
                const choice = CHOICES.find((option) => option.value === choiceOf(profile))?.label ?? "";
                return (
                  // The buttons go below the text where the two do not fit side by side.
                  <li key={profile.id} className="flex flex-wrap items-start justify-end gap-3 px-4 py-3">
                    <div className="flex min-w-0 grow basis-48 flex-col gap-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium">{choice}</span>
                        {fixed ? <Badge>{t("Default")}</Badge> : null}
                        {profile.bypassIfHighestQuality ? <Badge tone="accent">{t("Bypass at highest quality")}</Badge> : null}
                        {profile.bypassIfAboveCustomFormatScore ? <Badge tone="accent">{t("Bypass from score {minimumCustomFormatScore}", { minimumCustomFormatScore: profile.minimumCustomFormatScore })}</Badge> : null}
                      </div>
                      <dl className="grid grid-cols-[fit-content(50%)_minmax(0,1fr)] gap-x-3 gap-y-1 text-sm">
                        {profile.enableUsenet ? (
                          <>
                            <dt className="text-ink-muted">{t("Usenet")}</dt>
                            <dd>{minutes(profile.usenetDelay)}</dd>
                          </>
                        ) : null}
                        {profile.enableTorrent ? (
                          <>
                            <dt className="text-ink-muted">{t("Torrents")}</dt>
                            <dd>{minutes(profile.torrentDelay)}</dd>
                          </>
                        ) : null}
                        <dt className="text-ink-muted">{t("Tags")}</dt>
                        <dd>{fixed ? <span className="text-ink-muted">{t("Every other title")}</span> : <TagLabels ids={profile.tags} tags={tags.data} />}</dd>
                      </dl>
                    </div>
                    <div className="flex flex-wrap justify-end gap-1">
                      {fixed ? null : (
                        <>
                          <IconButton
                            icon="chevronDown"
                            className="rotate-180"
                            label={t("Move up")}
                            disabled={index <= 0 || reorder.isPending}
                            onClick={() => reorder.mutate({ id: profile.id, after: index >= 2 ? (ordered[index - 2]?.id ?? null) : null })}
                          />
                          <IconButton
                            icon="chevronDown"
                            label={t("Move down")}
                            disabled={index >= ordered.length - 1 || reorder.isPending}
                            onClick={() => reorder.mutate({ id: profile.id, after: ordered[index + 1]?.id ?? null })}
                          />
                        </>
                      )}
                      <IconButton icon="edit" label={t("Edit the delay profile")} onClick={() => setEditing(profile)} />
                      {fixed ? null : <IconButton icon="trash" label={t("Remove the delay profile")} onClick={() => setRemoving(profile)} />}
                    </div>
                  </li>
                );
              })}
            </ol>
          );
        }}
      </QueryView>
      {editing !== null ? <DelayProfileForm media={media} profile={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove this delay profile?")}
        confirmLabel={t("Remove profile")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing)}
        onClose={() => setRemoving(null)}
      >
        {t("Titles with its tags then follow the next profile that applies to them, or the default.")}
      </ConfirmDialog>
    </section>
  );
}
