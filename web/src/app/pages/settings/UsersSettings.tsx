import { queryOptions, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { QueryView } from "@/app/QueryView";
import { TagPicker } from "@/app/TagPicker";
import { apiDelete, apiGet, apiPost, apiPut } from "@/lib/api";
import { useCan } from "@/lib/auth";
import { formatRelative } from "@/lib/format";
import { mediaTypesQuery, rootFoldersQuery, settingsQuery, withQuery } from "@/lib/queries";
import { requestBlocklistQuery, requestRulesQuery, SLIDER_LABEL, slidersQuery } from "@/lib/requests";
import type {
  AuthSettings,
  DiscoverSlider,
  DiscoverSliderKind,
  MediaRequestDefaults,
  MediaRequestRule,
  MediaRequestRuleInput,
  MediaRequestSettings,
  TautulliSettings,
  TautulliTest,
  UserPage,
  UserView,
} from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { usePageTitle } from "@/lib/usePageTitle";
import { Button, IconButton } from "@/ui/Button";
import { ConfirmDialog, Dialog } from "@/ui/Dialog";
import { Badge, EmptyState, Loading } from "@/ui/feedback";
import { SelectField, Switch, TextField } from "@/ui/form";
import { PermissionEditor } from "../users/Permissions";
import { t, tn } from "@/lib/i18n";
import { ChoiceList, type Option } from "./ChoiceList";
import { maskedBox } from "./inputs";
import { NumberField } from "./NumberField";
import { useUnsaved } from "./unsaved";
import { qualityProfilesQuery } from "./profiles/common";

const card = "rounded-xl border border-line bg-surface p-4";

function numberOrNull(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const number = Number(trimmed);
  return Number.isSafeInteger(number) ? number : null;
}

function list(text: string): string[] {
  return text
    .split(",")
    .map((one) => one.trim())
    .filter(Boolean);
}

/** A quality profile of one media type, chosen by name. A stored one that is not there is listed as that, so that it is seen. */
function ProfileSelect({ mediaType, label, unset, value, onChange }: { mediaType: string; label: string; unset: string; value: number | null; onChange: (value: number | null) => void }) {
  const profiles = useQuery(qualityProfilesQuery(mediaType));
  const known = profiles.data ?? [];
  const other = value !== null && !known.some((profile) => profile.id === value);
  return (
    <SelectField
      label={label}
      value={value === null ? "" : String(value)}
      onChange={(event) => onChange(numberOrNull(event.target.value))}
      error={profiles.isError ? t("The quality profiles could not be loaded: {message}", { message: profiles.error.message }) : undefined}
    >
      <option value="">{unset}</option>
      {other ? <option value={value}>{profiles.data ? t("Profile {id}, which does not exist", { id: String(value) }) : t("Profile {id}", { id: String(value) })}</option> : null}
      {known.map((profile) => (
        <option key={profile.id} value={profile.id}>
          {profile.name}
        </option>
      ))}
    </SelectField>
  );
}

function Section({ title, about, children }: { title: string; about?: string; children: React.ReactNode }) {
  return (
    <section className="flex flex-col gap-3">
      <div>
        <h2 className="text-lg font-semibold">{title}</h2>
        {about ? <p className="mt-1 max-w-3xl text-sm text-ink-muted">{about}</p> : null}
      </div>
      {children}
    </section>
  );
}

function AuthForm({ stored }: { stored: AuthSettings }) {
  const [draft, setDraft] = useState<AuthSettings>(stored);
  const [proxies, setProxies] = useState(stored.trustedProxies.join(", "));
  const [networks, setNetworks] = useState(stored.trustedNetworks.join(", "));
  const [allowed, setAllowed] = useState(stored.oidcAllowed.join(", "));
  const set = (change: Partial<AuthSettings>) => setDraft({ ...draft, ...change });
  const discard = () => {
    setDraft(stored);
    setProxies(stored.trustedProxies.join(", "));
    setNetworks(stored.trustedNetworks.join(", "));
    setAllowed(stored.oidcAllowed.join(", "));
  };
  const input = { ...draft, trustedProxies: list(proxies), trustedNetworks: list(networks), oidcAllowed: list(allowed) };
  const leaving = useUnsaved(JSON.stringify(input) !== JSON.stringify(stored));
  const save = useAction(() => apiPut<AuthSettings>("/settings/auth", input), {
    refresh: ["settings/auth", "authStatus"],
    done: () => t("The sign-in settings were saved"),
    failed: t("The sign-in settings were not saved."),
  });
  return (
    <form
      className={`${card} flex flex-col gap-4`}
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(undefined);
      }}
      noValidate
    >
      <div className="grid gap-4 sm:grid-cols-2">
        <SelectField label={t("How people sign in")} value={draft.method} onChange={(event) => set({ method: event.target.value as AuthSettings["method"] })}>
          <option value="forms">{t("The sign-in page")}</option>
          <option value="basic">{t("The sign-in page, and the browser's own (Basic)")}</option>
          <option value="external">{t("A proxy in front signs them in (header)")}</option>
          <option value="oidc">{t("Single sign-on with an OpenID Connect provider")}</option>
          <option value="none">{t("Nobody signs in: everyone is the owner")}</option>
        </SelectField>
        <SelectField label={t("Signing in is needed")} value={draft.required} onChange={(event) => set({ required: event.target.value as AuthSettings["required"] })}>
          <option value="enabled">{t("From everywhere")}</option>
          <option value="disabledForLocalAddresses">{t("Except from this network (as the owner)")}</option>
          <option value="disabledForLocalhost">{t("Except from this machine (as the owner)")}</option>
        </SelectField>
      </div>
      {draft.required === "disabledForLocalAddresses" ? (
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField
            label={t("Further trusted networks")}
            help={t("Addresses or networks, separated by commas, that count as this network too, such as a VPN's 10.8.0.0/24.")}
            value={networks}
            onChange={(event) => setNetworks(event.target.value)}
          />
          <Switch
            label={t("Trust carrier-grade NAT addresses")}
            help={t("100.64.0.0/10, the addresses Tailscale and some providers give out.")}
            checked={draft.trustCgnatAddresses}
            onChange={(trustCgnatAddresses) => set({ trustCgnatAddresses })}
          />
        </div>
      ) : null}
      <TextField
        label={t("Trusted proxies")}
        help={t("Addresses or networks, separated by commas, whose X-Forwarded-For, X-Forwarded-Proto and sign-in header are believed. Empty: none.")}
        value={proxies}
        onChange={(event) => setProxies(event.target.value)}
      />
      {draft.method === "external" ? (
        <div className="grid gap-4 sm:grid-cols-2">
          <TextField label={t("Header with the user name")} value={draft.externalUserHeader} onChange={(event) => set({ externalUserHeader: event.target.value })} />
          <Switch label={t("Make users the proxy names")} help={t("Off, only existing users get in.")} checked={draft.externalCreateUsers} onChange={(externalCreateUsers) => set({ externalCreateUsers })} />
        </div>
      ) : null}
      <fieldset className="grid gap-2 sm:grid-cols-2">
        <legend className="mb-2 text-sm font-medium">{t("Ways to sign in on the sign-in page")}</legend>
        <Switch label={t("Mediarr accounts")} help={t("The owner can always sign in with a password.")} checked={draft.localLogin} onChange={(localLogin) => set({ localLogin })} />
        <Switch label={t("Plex")} checked={draft.plexLogin} onChange={(plexLogin) => set({ plexLogin })} />
        <Switch label={t("Jellyfin")} help={t("With the first Jellyfin media server.")} checked={draft.jellyfinLogin} onChange={(jellyfinLogin) => set({ jellyfinLogin })} />
        <Switch label={t("Emby")} help={t("With the first Emby media server.")} checked={draft.embyLogin} onChange={(embyLogin) => set({ embyLogin })} />
        <Switch label={t("Single sign-on (OpenID Connect)")} help={t("With the provider set up below.")} checked={draft.oidcLogin} onChange={(oidcLogin) => set({ oidcLogin })} />
      </fieldset>
      {draft.method === "oidc" || draft.oidcLogin ? (
        <fieldset className="grid gap-4 sm:grid-cols-2">
          <legend className="mb-2 text-sm font-medium">{t("Single sign-on")}</legend>
          <TextField
            label={t("Issuer")}
            help={t("The provider's address, starting with https://, whose /.well-known/openid-configuration describes it.")}
            value={draft.oidcIssuer}
            onChange={(event) => set({ oidcIssuer: event.target.value })}
            autoComplete="off"
          />
          <TextField label={t("Client ID")} value={draft.oidcClientId} onChange={(event) => set({ oidcClientId: event.target.value })} autoComplete="off" />
          <TextField
            label={t("Scopes")}
            help={t("Separated by spaces; openid among them.")}
            value={draft.oidcScopes}
            onChange={(event) => set({ oidcScopes: event.target.value })}
            autoComplete="off"
          />
          <TextField
            label={t("Redirect address")}
            help={t("Where the provider sends people back to; register it with the provider. Empty: the application URL followed by /api/v1/auth/oidc/callback.")}
            value={draft.oidcRedirectUrl}
            onChange={(event) => set({ oidcRedirectUrl: event.target.value })}
            autoComplete="off"
          />
          <TextField
            label={t("Client secret file")}
            help={t("A file on the server to read the client secret from, instead of the one kept below.")}
            value={draft.oidcClientSecretFile}
            onChange={(event) => set({ oidcClientSecretFile: event.target.value })}
            autoComplete="off"
          />
          <TextField
            label={t("Who may sign in")}
            help={t("Verified email addresses or subjects at the provider, separated by commas. Empty: anyone whose verified email is that of a user here.")}
            value={allowed}
            onChange={(event) => setAllowed(event.target.value)}
            autoComplete="off"
          />
          <Switch
            label={t("Make users of those allowed")}
            help={t("Someone allowed who is not a user yet becomes one, with the permissions below. Off, only existing users get in.")}
            checked={draft.oidcCreateUsers}
            onChange={(oidcCreateUsers) => set({ oidcCreateUsers })}
          />
        </fieldset>
      ) : null}
      <Switch
        label={t("Let in new media server users")}
        help={t("Someone with access to a media server signs in and becomes a user. Off, only imported users can.")}
        checked={draft.newMediaServerUsers}
        onChange={(newMediaServerUsers) => set({ newMediaServerUsers })}
      />
      <Switch
        label={t("Offer to reset a forgotten password by email")}
        help={t("The mail is sent by the first email notification; without one, the sign-in page does not offer it.")}
        checked={draft.passwordReset}
        onChange={(passwordReset) => set({ passwordReset })}
      />
      <Switch
        label={t("Users must give an email address")}
        help={t("Users without one are asked for it in their profile.")}
        checked={draft.userEmailRequired}
        onChange={(userEmailRequired) => set({ userEmailRequired })}
      />
      <TextField
        label={t("Jellyfin address users see")}
        help={t("When users reach Jellyfin at another address than Mediarr does, such as https://jellyfin.example.org.")}
        value={draft.jellyfinExternalHost}
        onChange={(event) => set({ jellyfinExternalHost: event.target.value.trim() })}
        autoComplete="off"
      />
      <TextField
        label={t("Jellyfin forgotten password page")}
        help={t("Where the sign-in page sends someone who forgot their Jellyfin password. Empty: Jellyfin's own page.")}
        value={draft.jellyfinForgotPasswordUrl}
        onChange={(event) => set({ jellyfinForgotPasswordUrl: event.target.value.trim() })}
        autoComplete="off"
      />
      <TextField
        label={t("Days a session lasts")}
        inputMode="numeric"
        value={String(draft.sessionDays)}
        onChange={(event) => set({ sessionDays: numberOrNull(event.target.value) ?? 0 })}
      />
      <div>
        <h3 className="mb-2 text-sm font-medium">{t("What new users may do")}</h3>
        <PermissionEditor value={draft.defaultPermissions} onChange={(defaultPermissions) => set({ defaultPermissions })} />
      </div>
      <div className="flex justify-end gap-2">
        <Button onClick={discard}>{t("Discard")}</Button>
        <Button variant="primary" type="submit" busy={save.isPending}>
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

interface SecretState {
  set: boolean;
}

/** The OpenID Connect client secret: kept apart from the sign-in settings, never shown. */
function OidcSecret() {
  // The key is one longer than that of the section of settings itself, whose document is
  // another: a page that showed that one would be given this answer, and could save it.
  const state = useQuery({ queryKey: ["settings/authSecrets", "state"], queryFn: ({ signal }) => apiGet<SecretState>("/system/oidc/secret", signal) });
  const [secret, setSecret] = useState("");
  const [removing, setRemoving] = useState(false);
  const save = useAction((value: string) => apiPut<SecretState>("/system/oidc/secret", { password: value }), {
    refresh: ["settings/authSecrets", "authStatus"],
    done: (_, value) => (value === "" ? t("The client secret was removed") : t("The client secret was saved")),
    failed: t("The client secret was not saved."),
    onDone: () => {
      setSecret("");
      setRemoving(false);
    },
  });
  const leaving = useUnsaved(secret !== "");
  return (
    <form
      className={`${card} mt-4 flex flex-col gap-4`}
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(secret);
      }}
      noValidate
    >
      <TextField
        label={t("OIDC client secret")}
        help={state.data?.set ? t("A secret is kept. Type a new one to replace it.") : t("Empty for a provider that takes none (a public client).")}
        type="password"
        autoComplete="new-password"
        value={secret}
        onChange={(event) => setSecret(event.target.value)}
      />
      <div className="flex flex-wrap justify-end gap-2">
        {state.data?.set ? (
          <Button onClick={() => setRemoving(true)}>{t("Remove secret")}</Button>
        ) : null}
        <Button variant="primary" type="submit" busy={save.isPending && save.variables !== ""} disabled={secret === ""}>
          {t("Save secret")}
        </Button>
      </div>
      <ConfirmDialog
        open={removing}
        title={t("Remove the client secret?")}
        confirmLabel={t("Remove secret")}
        destructive
        busy={save.isPending}
        onConfirm={() => save.mutate("")}
        onClose={() => setRemoving(false)}
      >
        {t("It is never shown again. A provider that asks for one refuses single sign-on until it is entered anew.")}
      </ConfirmDialog>
      {leaving}
    </form>
  );
}

const DEFAULTS: MediaRequestDefaults = {
  enabled: true,
  versionName: "",
  rootFolderId: null,
  profileId: null,
  tags: [],
  fourKEnabled: false,
  fourKVersionName: "4K",
  fourKRootFolderId: null,
  fourKProfileId: null,
  fourKTags: [],
  searchOnApprove: true,
  quota: { limit: 0, days: 7 },
};

function RequestForm({ stored }: { stored: MediaRequestSettings }) {
  const [draft, setDraft] = useState<MediaRequestSettings>(stored);
  const mediaTypes = useQuery(mediaTypesQuery());
  const folders = useQuery(rootFoldersQuery());
  const set = (change: Partial<MediaRequestSettings>) => setDraft({ ...draft, ...change });
  const leaving = useUnsaved(JSON.stringify(draft) !== JSON.stringify(stored));
  const save = useAction(() => apiPut<MediaRequestSettings>("/settings/requests", draft), {
    refresh: ["settings/requests", "discover"],
    done: () => t("The request settings were saved"),
    failed: t("The request settings were not saved."),
  });
  const [keywords, setKeywords] = useState(stored.blocklistedKeywords.join(", "));
  const runKeywords = useAction(() => apiPost("/command", { name: "BlocklistedKeywords" }), {
    refresh: ["mediaRequestBlock"],
    done: () => t("The Blocklisted keywords task was started"),
    failed: t("The task was not started."),
  });
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(undefined);
      }}
      noValidate
    >
      <div className={`${card} grid gap-4 sm:grid-cols-2`}>
        <Switch label={t("Seasons can be requested one by one")} checked={draft.partialRequests} onChange={(partialRequests) => set({ partialRequests })} />
        <Switch label={t("Specials can be requested")} checked={draft.allowSpecials} onChange={(allowSpecials) => set({ allowSpecials })} />
        <Switch label={t("Hide what is available on Discover")} checked={draft.hideAvailable} onChange={(hideAvailable) => set({ hideAvailable })} />
        <Switch label={t("Hide what is blocklisted on Discover")} checked={draft.hideBlocklisted} onChange={(hideBlocklisted) => set({ hideBlocklisted })} />
        <TextField label={t("Region of Discover")} help={t("ISO 3166-1, as US.")} value={draft.discoverRegion} onChange={(event) => set({ discoverRegion: event.target.value.trim().toUpperCase() })} />
        <TextField label={t("Language of Discover")} help={t("ISO 639-1, as en.")} value={draft.discoverLanguage} onChange={(event) => set({ discoverLanguage: event.target.value.trim() })} />
        <TextField label={t("Only titles first made in")} help={t("ISO 639-1 codes separated by |. Empty: all.")} value={draft.originalLanguage} onChange={(event) => set({ originalLanguage: event.target.value.trim() })} />
        <Switch label={t("Hide what is requested on Discover")} help={t("Titles that wait for approval or are on their way.")} checked={draft.hideRequested} onChange={(hideRequested) => set({ hideRequested })} />
        <TextField label={t("Streaming region")} help={t("The region whose streaming services are shown, as US. Empty: the region of Discover.")} value={draft.streamingRegion} onChange={(event) => set({ streamingRegion: event.target.value.trim().toUpperCase() })} />
        <TextField label={t("YouTube address")} help={t("Trailers open at this address followed by the video id, such as https://www.youtube-nocookie.com/embed/. Empty: YouTube.")} value={draft.youtubeUrl} onChange={(event) => set({ youtubeUrl: event.target.value.trim() })} />
        <TextField
          label={t("Days finished requests are kept")}
          help={t("Available or declined requests older than this are removed. 0 keeps them.")}
          inputMode="numeric"
          value={String(draft.cleanupDays)}
          onChange={(event) => set({ cleanupDays: numberOrNull(event.target.value) ?? 0 })}
        />
      </div>
      <fieldset className={`${card} grid gap-4 sm:grid-cols-2`}>
        <legend className="px-1 text-base font-semibold">{t("Blocklisted keywords")}</legend>
        <p className="text-sm text-ink-muted sm:col-span-2">{t("The Blocklisted keywords task puts the films and series that carry these keywords on the blocklist, and takes off what keywords no longer named put there.")}</p>
        <TextField
          label={t("Keyword ids")}
          help={t("Ids at the metadata provider, separated by commas.")}
          value={keywords}
          onChange={(event) => {
            setKeywords(event.target.value);
            set({ blocklistedKeywords: event.target.value.split(",").map((id) => Number(id.trim())).filter((id) => Number.isInteger(id) && id > 0) });
          }}
        />
        <NumberField label={t("Pages read of each keyword")} value={draft.blocklistedKeywordPages} empty={1} onChange={(blocklistedKeywordPages) => set({ blocklistedKeywordPages })} />
        <TextField label={t("Region of the keyword lists")} help={t("ISO 3166-1, as US. Independent of Discover.")} value={draft.blocklistRegion} onChange={(event) => set({ blocklistRegion: event.target.value.trim().toUpperCase() })} />
        <TextField label={t("Original language of the keyword lists")} help={t("ISO 639-1, as en. Empty: any.")} value={draft.blocklistLanguage} onChange={(event) => set({ blocklistLanguage: event.target.value.trim().toLowerCase() })} />
        <div className="sm:col-span-2">
          <Button busy={runKeywords.isPending} onClick={() => runKeywords.mutate(undefined)}>
            {t("Run the task now")}
          </Button>
        </div>
      </fieldset>
      {(mediaTypes.data ?? []).map((type) => {
        const media = draft.media[type.id] ?? { ...DEFAULTS, versionName: type.defaultVersionName };
        const change = (next: Partial<MediaRequestDefaults>) => set({ media: { ...draft.media, [type.id]: { ...media, ...next } } });
        const usable = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
        const folderSelect = (label: string, value: number | null, onChange: (value: number | null) => void) => (
          <SelectField label={label} value={value === null ? "" : String(value)} onChange={(event) => onChange(numberOrNull(event.target.value))}>
            <option value="">{t("The first root folder")}</option>
            {usable.map((folder) => (
              <option key={folder.id} value={folder.id}>
                {folder.name || folder.path}
              </option>
            ))}
          </SelectField>
        );
        return (
          <fieldset key={type.id} className={`${card} flex flex-col gap-4`}>
            <legend className="px-1 text-base font-semibold">{type.plural}</legend>
            <Switch label={t("{plural} can be requested", { plural: type.plural })} checked={media.enabled} onChange={(enabled) => change({ enabled })} />
            <div className="grid gap-4 sm:grid-cols-2">
              <TextField label={t("Version")} help={t("The version requests go to.")} value={media.versionName} onChange={(event) => change({ versionName: event.target.value })} />
              {folderSelect(t("Root folder"), media.rootFolderId, (rootFolderId) => change({ rootFolderId }))}
              <ProfileSelect mediaType={type.id} label={t("Quality profile")} unset={t("The first quality profile")} value={media.profileId} onChange={(profileId) => change({ profileId })} />
              <Switch label={t("Search when approved")} checked={media.searchOnApprove} onChange={(searchOnApprove) => change({ searchOnApprove })} />
              <TextField
                label={t("Requests each user may make")}
                help={t("0 is no limit.")}
                inputMode="numeric"
                value={String(media.quota.limit)}
                onChange={(event) => change({ quota: { ...media.quota, limit: numberOrNull(event.target.value) ?? 0 } })}
              />
              <NumberField label={t("In this many days")} value={media.quota.days} empty={1} onChange={(days) => change({ quota: { ...media.quota, days } })} />
            </div>
            <TagPicker value={media.tags} onChange={(tags) => change({ tags })} />
            {type.id !== "artist" ? (
              <>
                <Switch label={t("A 4K version can be requested")} help={t("While this is off, a 4K copy on a media server also fulfils a normal request.")} checked={media.fourKEnabled} onChange={(fourKEnabled) => change({ fourKEnabled })} />
                {media.fourKEnabled ? (
                  <div className="grid gap-4 sm:grid-cols-2">
                    <TextField label={t("4K version")} value={media.fourKVersionName} onChange={(event) => change({ fourKVersionName: event.target.value })} />
                    {folderSelect(t("4K root folder"), media.fourKRootFolderId, (fourKRootFolderId) => change({ fourKRootFolderId }))}
                    <ProfileSelect mediaType={type.id} label={t("4K quality profile")} unset={t("The first quality profile")} value={media.fourKProfileId} onChange={(fourKProfileId) => change({ fourKProfileId })} />
                    <TagPicker label={t("4K tags")} value={media.fourKTags} onChange={(fourKTags) => change({ fourKTags })} />
                  </div>
                ) : null}
              </>
            ) : null}
          </fieldset>
        );
      })}
      <div className="flex justify-end gap-2">
        <Button
          onClick={() => {
            setDraft(stored);
            setKeywords(stored.blocklistedKeywords.join(", "));
          }}
        >
          {t("Discard")}
        </Button>
        <Button variant="primary" type="submit" busy={save.isPending}>
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

/** A rule as the form holds it: every field given. */
type RuleForm = { [K in keyof MediaRequestRuleInput]-?: Exclude<MediaRequestRuleInput[K], undefined> };

const EMPTY_RULE: RuleForm = {
  name: "",
  mediaType: "movie",
  versionName: null,
  users: [],
  genres: [],
  languages: [],
  keywords: [],
  profileId: null,
  rootFolderId: null,
  tags: [],
  seriesType: null,
  autoApprove: false,
};

const SERIES_TYPES: [NonNullable<RuleForm["seriesType"]>, string][] = [
  ["standard", t("Standard")],
  ["daily", t("Daily")],
  ["anime", t("Anime")],
];

/** A stored rule as the form holds it. Field by field: the server takes no field it does not name, so not the rule's id. */
function formOf(rule: MediaRequestRule): RuleForm {
  return {
    name: rule.name,
    mediaType: rule.mediaType,
    versionName: rule.versionName,
    users: rule.users,
    genres: rule.genres,
    languages: rule.languages,
    keywords: rule.keywords,
    profileId: rule.profileId,
    rootFolderId: rule.rootFolderId,
    tags: rule.tags,
    seriesType: rule.seriesType,
    autoApprove: rule.autoApprove,
  };
}

/** Every user there is, fetched page by page: a choice among them has to show them all. */
const everyUserQuery = () =>
  queryOptions({
    queryKey: ["user", "list", "every"],
    queryFn: async ({ signal }) => {
      const users: UserView[] = [];
      for (let page = 1; ; page += 1) {
        const got = await apiGet<UserPage>(withQuery("/user", { page, pageSize: 1000, sort: "name" }), signal);
        users.push(...got.records);
        if (got.records.length === 0 || users.length >= got.total) return users;
      }
    },
  });

/**
 * The users a rule is for. One the rule names who is no longer among the users is listed too,
 * and stays picked until it is taken out here: a rule that lost its last user unnoticed would
 * become a rule for everybody.
 */
function RuleUsers({ value, onChange }: { value: number[]; onChange: (users: number[]) => void }) {
  const users = useQuery(everyUserQuery());
  const [given] = useState(value);
  if (users.isPending) return <Loading label={t("Loading users")} compact />;
  if (users.isError)
    return (
      <p role="alert" className="text-sm text-danger">
        {value.length === 0
          ? t("The users could not be loaded, so none can be picked and the rule is for every user: {message}", { message: users.error.message })
          : t("The users could not be loaded, so whom the rule is for stays as it is: {message}", { message: users.error.message })}
      </p>
    );
  const known = new Set(users.data.map((user) => user.id));
  const options: Option[] = [
    ...given.filter((id) => !known.has(id)).map((id) => ({ value: id, label: t("User {id}, who was removed", { id: String(id) }) })),
    ...users.data.map((user) => ({ value: user.id, label: user.displayName && user.displayName !== user.username ? `${user.displayName} (${user.username})` : user.username })),
  ];
  return <ChoiceList legend={t("Users")} help={t("None picked: every user.")} options={options} selected={value} onChange={(picked) => onChange(picked.map(Number))} />;
}

function RuleDialog({ rule, onClose }: { rule: MediaRequestRule | null; onClose: () => void }) {
  const mediaTypes = useQuery(mediaTypesQuery());
  const folders = useQuery(rootFoldersQuery());
  const [draft, setDraft] = useState<RuleForm>(rule ? formOf(rule) : EMPTY_RULE);
  const [genres, setGenres] = useState(draft.genres.join(", "));
  const [languages, setLanguages] = useState(draft.languages.join(", "));
  const [keywords, setKeywords] = useState(draft.keywords.join(", "));
  const set = (change: Partial<RuleForm>) => setDraft({ ...draft, ...change });
  const body = (): RuleForm => ({
    ...draft,
    genres: list(genres),
    languages: list(languages),
    keywords: list(keywords),
  });
  const save = useAction(() => (rule ? apiPut(`/request/rule/${rule.id}`, body()) : apiPost("/request/rule", body())), {
    refresh: ["mediaRequestRule"],
    done: () => t("The rule was saved"),
    failed: t("The rule was not saved."),
    onDone: onClose,
  });
  return (
    <Dialog
      open
      title={rule ? t("Change {name}", { name: rule.name }) : t("Add a request rule")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} disabled={draft.name.trim() === ""} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <TextField label={t("Name")} value={draft.name} onChange={(event) => set({ name: event.target.value })} />
        <SelectField label={t("For")} value={draft.mediaType} onChange={(event) => set({ mediaType: event.target.value, rootFolderId: null, profileId: null, seriesType: null })}>
          {(mediaTypes.data ?? []).map((type) => (
            <option key={type.id} value={type.id}>
              {type.plural}
            </option>
          ))}
        </SelectField>
        <p className="text-sm text-ink-muted">{t("The rule applies to requests that match everything given below; empty matches all. The most specific rule wins.")}</p>
        <TextField label={t("Genres")} help={t("Separated by commas, as Animation, Documentary.")} value={genres} onChange={(event) => setGenres(event.target.value)} />
        <TextField label={t("Original languages")} help={t("ISO 639-1 codes, separated by commas, as ja.")} value={languages} onChange={(event) => setLanguages(event.target.value)} />
        <TextField label={t("Keywords")} help={t("Separated by commas, as anime.")} value={keywords} onChange={(event) => setKeywords(event.target.value)} />
        <TextField label={t("Requests for the version")} help={t("The name of a version, such as 4K. Empty: every version.")} value={draft.versionName ?? ""} onChange={(event) => set({ versionName: event.target.value || null })} />
        <RuleUsers value={draft.users} onChange={(users) => set({ users })} />
        <h3 className="text-sm font-semibold">{t("Then")}</h3>
        <SelectField label={t("Root folder")} value={draft.rootFolderId === null ? "" : String(draft.rootFolderId)} onChange={(event) => set({ rootFolderId: numberOrNull(event.target.value) })}>
          <option value="">{t("Unchanged")}</option>
          {(folders.data ?? [])
            .filter((folder) => folder.mediaType === draft.mediaType)
            .map((folder) => (
              <option key={folder.id} value={folder.id}>
                {folder.name || folder.path}
              </option>
            ))}
        </SelectField>
        <ProfileSelect mediaType={draft.mediaType} label={t("Quality profile")} unset={t("Unchanged")} value={draft.profileId} onChange={(profileId) => set({ profileId })} />
        {draft.mediaType === "series" ? (
          <SelectField label={t("Series type")} value={draft.seriesType ?? ""} onChange={(event) => set({ seriesType: SERIES_TYPES.find(([type]) => type === event.target.value)?.[0] ?? null })}>
            <option value="">{t("Unchanged")}</option>
            {SERIES_TYPES.map(([type, label]) => (
              <option key={type} value={type}>
                {label}
              </option>
            ))}
          </SelectField>
        ) : null}
        <TagPicker value={draft.tags} onChange={(tags) => set({ tags })} />
        <Switch label={t("Approve by itself")} checked={draft.autoApprove} onChange={(autoApprove) => set({ autoApprove })} />
      </div>
    </Dialog>
  );
}

function Rules() {
  const rules = useQuery(requestRulesQuery());
  const [editing, setEditing] = useState<MediaRequestRule | "new" | null>(null);
  const [deleting, setDeleting] = useState<MediaRequestRule | null>(null);
  const remove = useAction((id: number) => apiDelete(`/request/rule/${id}`), { refresh: ["mediaRequestRule"], done: () => t("The rule was removed"), failed: t("The rule was not removed."), onDone: () => setDeleting(null) });
  return (
    <Section title={t("Request rules")} about={t("Send requests that match, for example of anime or of one user, to another root folder or profile, or approve them by themselves.")}>
      <div>
        <Button icon="plus" onClick={() => setEditing("new")}>
          {t("Add a rule")}
        </Button>
      </div>
      <QueryView query={rules} loading={t("Loading rules")} failure={t("The rules could not be loaded.")} compact>
        {(all) =>
          all.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("No rules.")}</p>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {all.map((rule) => (
                <li key={rule.id} className="flex flex-wrap items-center gap-3 px-4 py-3">
                  <div className="min-w-0 flex-1">
                    <p className="font-medium">{rule.name}</p>
                    <p className="text-xs text-ink-muted">
                      {[rule.mediaType, rule.versionName ? t("version {versionName}", { versionName: rule.versionName }) : null, ...rule.genres, ...rule.languages, ...rule.keywords, rule.users.length > 0 ? tn("one user", "{count} users", rule.users.length) : t("every user")].filter(Boolean).join(" · ")}
                    </p>
                  </div>
                  {rule.autoApprove ? <Badge tone="ok">{t("Approves")}</Badge> : null}
                  <IconButton icon="edit" label={t("Change {name}", { name: rule.name })} onClick={() => setEditing(rule)} />
                  <IconButton icon="trash" label={t("Remove {name}", { name: rule.name })} onClick={() => setDeleting(rule)} />
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
      {editing ? <RuleDialog rule={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={deleting !== null}
        title={t("Remove {value}?", { value: deleting?.name ?? t("the rule") })}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => deleting && remove.mutate(deleting.id)}
        onClose={() => setDeleting(null)}
      >
        {t("Requests already made are not changed.")}
      </ConfirmDialog>
    </Section>
  );
}

function Blocklist() {
  const can = useCan();
  const blocked = useQuery(requestBlocklistQuery());
  const unblock = useAction((id: number) => apiDelete(`/request/blocklist/${id}`), { refresh: ["mediaRequestBlock"], done: () => t("It can be requested again"), failed: t("It was not taken off the blocklist.") });
  return (
    <Section title={t("Request blocklist")} about={t("Titles nobody can request. Titles are put here from their page on Discover.")}>
      <QueryView query={blocked} loading={t("Loading the blocklist")} failure={t("The blocklist could not be loaded.")} compact>
        {(all) =>
          all.length === 0 ? (
            <p className="text-sm text-ink-muted">{t("Nothing is blocklisted.")}</p>
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {all.map((entry) => (
                <li key={entry.id} className="flex flex-wrap items-center gap-3 px-4 py-3">
                  <div className="min-w-0 flex-1">
                    <p className="font-medium">{entry.title}</p>
                    <p className="text-xs text-ink-muted">
                      {[entry.mediaType, entry.user ? t("by {name}", { name: entry.user.displayName }) : null, formatRelative(entry.createdAt), entry.reason].filter(Boolean).join(" · ")}
                    </p>
                  </div>
                  {can("MANAGE_BLOCKLIST") ? (
                    <Button variant="quiet" onClick={() => unblock.mutate(entry.id)}>
                      {t("Allow again")}
                    </Button>
                  ) : null}
                </li>
              ))}
            </ul>
          )
        }
      </QueryView>
    </Section>
  );
}

const CUSTOM_KINDS: DiscoverSliderKind[] = ["movieKeyword", "seriesKeyword", "movieGenre", "seriesGenre", "studio", "network", "search", "movieStreaming", "seriesStreaming"];

const DATA_HELP: Partial<Record<DiscoverSliderKind, string>> = {
  movieKeyword: t("The TMDB keyword id."),
  seriesKeyword: t("The TMDB keyword id."),
  movieGenre: t("The TMDB genre id."),
  seriesGenre: t("The TMDB genre id."),
  studio: t("The TMDB company id."),
  network: t("The TMDB network id."),
  search: t("The words to search for."),
  movieStreaming: t("Region and TMDB provider id, as US:8."),
  seriesStreaming: t("Region and TMDB provider id, as US:8."),
};

function SliderDialog({ slider, onClose }: { slider: DiscoverSlider | null; onClose: () => void }) {
  const [kind, setKind] = useState<DiscoverSliderKind>(slider?.kind ?? "movieGenre");
  const [title, setTitle] = useState(slider?.title ?? "");
  const [data, setData] = useState(slider?.data ?? "");
  const save = useAction(
    () => (slider ? apiPut(`/discover/slider/${slider.id}`, { kind, title, data, enabled: slider.enabled }) : apiPost("/discover/slider", { kind, title, data, enabled: true })),
    { refresh: ["discoverSlider"], done: () => t("The row was saved"), failed: t("The row was not saved."), onDone: onClose },
  );
  return (
    <Dialog
      open
      title={slider ? t("Change the row") : t("Add a row")}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button variant="primary" busy={save.isPending} disabled={title.trim() === "" || data.trim() === ""} onClick={() => save.mutate(undefined)}>
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <SelectField label={t("What it shows")} value={kind} onChange={(event) => setKind(event.target.value as DiscoverSliderKind)}>
          {CUSTOM_KINDS.map((one) => (
            <option key={one} value={one}>
              {SLIDER_LABEL[one]}
            </option>
          ))}
        </SelectField>
        <TextField label={t("Title")} value={title} onChange={(event) => setTitle(event.target.value)} />
        <TextField label={t("Which")} help={DATA_HELP[kind]} value={data} onChange={(event) => setData(event.target.value)} />
      </div>
    </Dialog>
  );
}

function Sliders() {
  const sliders = useQuery(slidersQuery());
  const [editing, setEditing] = useState<DiscoverSlider | "new" | null>(null);
  const order = useAction((all: DiscoverSlider[]) => apiPut("/discover/slider/order", { sliders: all.map((one) => ({ id: one.id, enabled: one.enabled })) }), {
    refresh: ["discoverSlider"],
    failed: t("The rows were not changed."),
  });
  // Both take rows away that cannot be had back, so each asks first.
  const [removing, setRemoving] = useState<DiscoverSlider | null>(null);
  const [resetting, setResetting] = useState(false);
  const remove = useAction((id: number) => apiDelete(`/discover/slider/${id}`), { refresh: ["discoverSlider"], done: () => t("The row was removed"), failed: t("The row was not removed."), onDone: () => setRemoving(null) });
  const reset = useAction(() => apiPost("/discover/slider/reset"), { refresh: ["discoverSlider"], done: () => t("The rows are as they were at first"), failed: t("The rows were not reset."), onDone: () => setResetting(false) });
  return (
    <Section title={t("Discover rows")} about={t("The rows of Discover, in their order. Turned off rows are not shown.")}>
      <div className="flex flex-wrap gap-2">
        <Button icon="plus" onClick={() => setEditing("new")}>
          {t("Add a row")}
        </Button>
        <Button icon="refresh" busy={reset.isPending} onClick={() => setResetting(true)}>
          {t("Reset")}
        </Button>
      </div>
      <QueryView query={sliders} loading={t("Loading rows")} failure={t("The rows could not be loaded.")} compact>
        {(all) =>
          all.length === 0 ? (
            <EmptyState icon="compass" title={t("No rows")} />
          ) : (
            <ul className="divide-y divide-line rounded-xl border border-line bg-surface">
              {all.map((slider, index) => {
                const move = (by: number) => {
                  const next = [...all];
                  const [taken] = next.splice(index, 1);
                  if (taken) next.splice(index + by, 0, taken);
                  order.mutate(next);
                };
                return (
                  <li key={slider.id} className="flex flex-wrap items-center gap-2 px-4 py-2">
                    <label className="flex min-h-11 min-w-0 flex-1 items-center gap-3 text-sm">
                      <input
                        type="checkbox"
                        className="size-5 accent-(--color-accent)"
                        checked={slider.enabled}
                        onChange={(event) => order.mutate(all.map((one) => (one.id === slider.id ? { ...one, enabled: event.target.checked } : one)))}
                      />
                      <span className="min-w-0">
                        <span className="block font-medium">{slider.title || SLIDER_LABEL[slider.kind]}</span>
                        {!slider.builtin ? (
                          <span className="block text-xs text-ink-muted">
                            {SLIDER_LABEL[slider.kind]} · {slider.data}
                          </span>
                        ) : null}
                      </span>
                    </label>
                    <IconButton icon="back" className="rotate-90" label={t("Move up")} disabled={index === 0} onClick={() => move(-1)} />
                    <IconButton icon="forward" className="rotate-90" label={t("Move down")} disabled={index === all.length - 1} onClick={() => move(1)} />
                    {!slider.builtin ? (
                      <>
                        <IconButton icon="edit" label={t("Change")} onClick={() => setEditing(slider)} />
                        <IconButton icon="trash" label={t("Remove")} onClick={() => setRemoving(slider)} />
                      </>
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )
        }
      </QueryView>
      {editing ? <SliderDialog slider={editing === "new" ? null : editing} onClose={() => setEditing(null)} /> : null}
      <ConfirmDialog
        open={removing !== null}
        title={t("Remove {value}?", { value: removing?.title ?? "" })}
        confirmLabel={t("Remove")}
        destructive
        busy={remove.isPending}
        onConfirm={() => removing && remove.mutate(removing.id)}
        onClose={() => setRemoving(null)}
      >
        {t("The row is deleted. To have it again it has to be added anew.")}
      </ConfirmDialog>
      <ConfirmDialog
        open={resetting}
        title={t("Reset the Discover rows?")}
        confirmLabel={t("Reset")}
        destructive
        busy={reset.isPending}
        onConfirm={() => reset.mutate(undefined)}
        onClose={() => setResetting(false)}
      >
        {t("The rows go back to how they were at first. Rows that were added are deleted, and the order and which rows are turned off are lost.")}
      </ConfirmDialog>
    </Section>
  );
}

/** Where Tautulli is, tried before it is saved. */
function TautulliForm() {
  const stored = useQuery({ queryKey: ["settings/tautulli"], queryFn: ({ signal }) => apiGet<TautulliSettings>("/settings/tautulli", signal) });
  return (
    <QueryView query={stored} loading={t("Loading the Tautulli settings")} failure={t("The Tautulli settings could not be loaded.")}>
      {(value) => <TautulliFields key={JSON.stringify(value)} stored={value} />}
    </QueryView>
  );
}

function TautulliFields({ stored }: { stored: TautulliSettings }) {
  const [draft, setDraft] = useState<TautulliSettings>(stored);
  const set = (change: Partial<TautulliSettings>) => setDraft({ ...draft, ...change });
  const leaving = useUnsaved(JSON.stringify(draft) !== JSON.stringify(stored));
  const save = useAction((sent: TautulliSettings) => apiPut<TautulliSettings>("/settings/tautulli", sent), {
    refresh: ["settings/tautulli"],
    done: () => t("The Tautulli settings were saved"),
    failed: t("The Tautulli settings were not saved."),
    // A new key comes back as the mask the old one had, so nothing else tells the form that it
    // is saved. What was typed since it was sent stays.
    onDone: (saved, sent) => setDraft((current) => (current === sent ? saved : current)),
  });
  const test = useAction(() => apiPost<TautulliTest>("/settings/tautulli/test", draft), {
    refresh: [],
    done: (found) => t("Tautulli {version} answered", { version: found.version }),
    failed: t("Tautulli did not answer."),
  });
  return (
    <form
      className={`${card} grid gap-4 sm:grid-cols-2`}
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate(draft);
      }}
      noValidate
    >
      <TextField label={t("Host")} help={t("Empty turns Tautulli off.")} value={draft.hostname} onChange={(event) => set({ hostname: event.target.value.trim() })} autoComplete="off" />
      <TextField label={t("Port")} inputMode="numeric" value={String(draft.port)} onChange={(event) => set({ port: numberOrNull(event.target.value) ?? 0 })} />
      <TextField label={t("URL base")} help={t("Such as /tautulli, when it is served under a path.")} value={draft.urlBase} onChange={(event) => set({ urlBase: event.target.value.trim() })} autoComplete="off" />
      <TextField label={t("API key")} type="password" value={draft.apiKey} {...maskedBox} onChange={(event) => set({ apiKey: event.target.value.trim() })} autoComplete="new-password" />
      <TextField label={t("Address users open")} help={t("For links to Tautulli.")} value={draft.externalUrl} onChange={(event) => set({ externalUrl: event.target.value.trim() })} autoComplete="off" />
      <Switch label={t("Use SSL")} checked={draft.useSsl} onChange={(useSsl) => set({ useSsl })} />
      <div className="flex justify-end gap-2 sm:col-span-2">
        <Button busy={test.isPending} disabled={draft.hostname === ""} onClick={() => test.mutate(undefined)}>
          {t("Test")}
        </Button>
        <Button variant="primary" type="submit" busy={save.isPending}>
          {t("Save")}
        </Button>
      </div>
      {leaving}
    </form>
  );
}

/** Settings › Users: signing in, what new users may do, requests, rules, blocklist and Discover. */
export function UsersSettingsPage() {
  usePageTitle(t("Users"), t("Settings"));
  const auth = useQuery(settingsQuery<AuthSettings>("auth"));
  const requests = useQuery(settingsQuery<MediaRequestSettings>("requests"));
  const can = useCan();
  return (
    <div className="flex flex-col gap-10">
      <Section title={t("Signing in")}>
        <QueryView query={auth} loading={t("Loading the sign-in settings")} failure={t("The sign-in settings could not be loaded.")}>
          {(stored) => (
            <>
              <AuthForm key={JSON.stringify(stored)} stored={stored} />
              {stored.method === "oidc" || stored.oidcLogin ? <OidcSecret /> : null}
            </>
          )}
        </QueryView>
      </Section>
      <Section title={t("Requests")}>
        <QueryView query={requests} loading={t("Loading the request settings")} failure={t("The request settings could not be loaded.")}>
          {(stored) => <RequestForm key={JSON.stringify(stored)} stored={stored} />}
        </QueryView>
      </Section>
      <Rules />
      {can("MANAGE_BLOCKLIST", "VIEW_BLOCKLIST") ? <Blocklist /> : null}
      <Sliders />
      <Section title={t("Tautulli")} about={t("Tautulli's watch history of Plex users is shown in their profiles.")}>
        <TautulliForm />
      </Section>
    </div>
  );
}
