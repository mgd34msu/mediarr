import { useQuery } from "@tanstack/react-query";
import { TagPicker } from "@/app/TagPicker";
import { mediaTypesQuery, rootFoldersQuery } from "@/lib/queries";
import { NOTIFICATION_LABEL } from "@/lib/requests";
import type { NotificationType, UserMediaDefaults, UserPreferences, UserQuotaLimit, UserQuotaStatus } from "@/lib/shapes";
import { SelectField, Switch, TextField } from "@/ui/form";
import { languageOptions, t } from "@/lib/i18n";

const TYPES = Object.keys(NOTIFICATION_LABEL) as NotificationType[];

const EMPTY_DEFAULTS: UserMediaDefaults = { profileId: null, rootFolderId: null, fourKProfileId: null, fourKRootFolderId: null, tags: [] };

function numberOrNull(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const number = Number(trimmed);
  return Number.isSafeInteger(number) ? number : null;
}

function Card({ title, about, children }: { title: string; about?: string; children: React.ReactNode }) {
  return (
    <section className="rounded-xl border border-line bg-surface p-4">
      <h2 className="text-lg font-semibold">{title}</h2>
      {about ? <p className="mt-1 text-sm text-ink-muted">{about}</p> : null}
      <div className="mt-4 flex flex-col gap-4">{children}</div>
    </section>
  );
}

/** The language of the interface and of Discover, the region of Discover, and the Plex watchlist. */
export function DisplayPreferences({ value, onChange }: { value: UserPreferences; onChange: (value: UserPreferences) => void }) {
  return (
    <Card title={t("Language and Discover")}>
      <div className="grid gap-4 sm:grid-cols-3">
        <SelectField
          label={t("Language")}
          help={t("Of the interface and of what Discover lists. Saving it shows the page again in the language chosen.")}
          value={value.locale}
          onChange={(event) => onChange({ ...value, locale: event.target.value })}
        >
          <option value="">{t("The installation's language")}</option>
          {languageOptions(value.locale).map(([tag, name]) => (
            <option key={tag} value={tag} lang={tag}>
              {name}
            </option>
          ))}
        </SelectField>
        <TextField label={t("Region")} help={t("ISO 3166-1, as US. Empty: the server's.")} value={value.discoverRegion} onChange={(event) => onChange({ ...value, discoverRegion: event.target.value.trim().toUpperCase() })} />
        <TextField
          label={t("Original language")}
          help={t("Only titles first made in this language. Empty: all.")}
          value={value.originalLanguage}
          onChange={(event) => onChange({ ...value, originalLanguage: event.target.value.trim() })}
        />
      </div>
      <Switch
        label={t("Request films on my Plex watchlist")}
        help={t("Needs the permission to request automatically.")}
        checked={value.watchlistSyncMovies}
        onChange={(watchlistSyncMovies) => onChange({ ...value, watchlistSyncMovies })}
      />
      <Switch label={t("Request series on my Plex watchlist")} checked={value.watchlistSyncSeries} onChange={(watchlistSyncSeries) => onChange({ ...value, watchlistSyncSeries })} />
    </Card>
  );
}

/** What the user is told about, and where. */
export function NotificationPreferences({ value, onChange }: { value: UserPreferences; onChange: (value: UserPreferences) => void }) {
  const notifications = value.notifications;
  const set = (change: Partial<UserPreferences["notifications"]>) => onChange({ ...value, notifications: { ...notifications, ...change } });
  return (
    <Card title={t("Notifications")} about={t("Which events to be told about. What reaches you also depends on the notification services this installation has.")}>
      <fieldset className="grid gap-1 sm:grid-cols-2">
        <legend className="sr-only">{t("Events")}</legend>
        {TYPES.map((type) => (
          <label key={type} className="flex min-h-11 items-center gap-3 text-sm">
            <input
              type="checkbox"
              className="size-5 accent-(--color-accent)"
              checked={notifications.types.includes(type)}
              onChange={(event) => set({ types: event.target.checked ? [...notifications.types, type] : notifications.types.filter((one) => one !== type) })}
            />
            {NOTIFICATION_LABEL[type]}
          </label>
        ))}
      </fieldset>
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField label={t("Email for notifications")} type="email" value={notifications.email ?? ""} onChange={(event) => set({ email: event.target.value || null })} />
        <TextField label={t("Discord user id")} value={notifications.discordId ?? ""} onChange={(event) => set({ discordId: event.target.value || null })} />
        <TextField label={t("Telegram chat id")} value={notifications.telegramChatId ?? ""} onChange={(event) => set({ telegramChatId: event.target.value || null })} />
        <TextField label={t("Pushover user key")} value={notifications.pushoverUserKey ?? ""} onChange={(event) => set({ pushoverUserKey: event.target.value || null })} />
      </div>
      <Switch label={t("Telegram without sound")} checked={notifications.telegramSilent} onChange={(telegramSilent) => set({ telegramSilent })} />
      <Switch label={t("Browser notifications")} checked={notifications.webPush} onChange={(webPush) => set({ webPush })} />
    </Card>
  );
}

/** Request limits per media type, and where this user's requests go. For those who manage users. */
export function RequestPreferences({
  value,
  onChange,
  quotas,
}: {
  value: UserPreferences;
  onChange: (value: UserPreferences) => void;
  quotas: UserQuotaStatus[];
}) {
  const mediaTypes = useQuery(mediaTypesQuery());
  const folders = useQuery(rootFoldersQuery());
  return (
    <Card title={t("Requests")} about={t("Limits leave the request settings' limit in place when empty. Where requests go: empty is the request settings' choice.")}>
      {(mediaTypes.data ?? []).map((type) => {
        const quota: UserQuotaLimit | undefined = value.quotas[type.id];
        const defaults = value.defaults[type.id] ?? EMPTY_DEFAULTS;
        const status = quotas.find((one) => one.mediaType === type.id);
        const setQuota = (next: UserQuotaLimit | null) => {
          const others = Object.fromEntries(Object.entries(value.quotas).filter(([key]) => key !== type.id));
          onChange({ ...value, quotas: next === null ? others : { ...others, [type.id]: next } });
        };
        const setDefaults = (next: Partial<UserMediaDefaults>) => onChange({ ...value, defaults: { ...value.defaults, [type.id]: { ...defaults, ...next } } });
        const usable = (folders.data ?? []).filter((folder) => folder.mediaType === type.id);
        return (
          <fieldset key={type.id} className="rounded-lg border border-line p-3">
            <legend className="px-1 text-sm font-semibold">{type.plural}</legend>
            {status ? (
              <p className="mb-3 text-sm text-ink-muted">
                {status.limit === 0 ? t("No limit.") : t("{used} of {limit} in {days} days used.", { used: status.used, limit: status.limit, days: status.days })}
              </p>
            ) : null}
            <div className="grid gap-4 sm:grid-cols-2">
              <TextField
                label={t("Requests allowed")}
                inputMode="numeric"
                help={t("0 is no limit.")}
                value={quota ? String(quota.limit) : ""}
                onChange={(event) => {
                  const limit = numberOrNull(event.target.value);
                  setQuota(limit === null ? null : { limit, days: quota?.days ?? 7 });
                }}
              />
              <TextField
                label={t("In this many days")}
                inputMode="numeric"
                disabled={!quota}
                value={quota ? String(quota.days) : ""}
                onChange={(event) => quota && setQuota({ ...quota, days: numberOrNull(event.target.value) ?? 1 })}
              />
              <SelectField
                label={t("Root folder")}
                value={defaults.rootFolderId === null ? "" : String(defaults.rootFolderId)}
                onChange={(event) => setDefaults({ rootFolderId: numberOrNull(event.target.value) })}
              >
                <option value="">{t("Default")}</option>
                {usable.map((folder) => (
                  <option key={folder.id} value={folder.id}>
                    {folder.name || folder.path}
                  </option>
                ))}
              </SelectField>
              <TextField label={t("Quality profile id")} inputMode="numeric" value={defaults.profileId === null ? "" : String(defaults.profileId)} onChange={(event) => setDefaults({ profileId: numberOrNull(event.target.value) })} />
              <SelectField
                label={t("4K root folder")}
                value={defaults.fourKRootFolderId === null ? "" : String(defaults.fourKRootFolderId)}
                onChange={(event) => setDefaults({ fourKRootFolderId: numberOrNull(event.target.value) })}
              >
                <option value="">{t("Default")}</option>
                {usable.map((folder) => (
                  <option key={folder.id} value={folder.id}>
                    {folder.name || folder.path}
                  </option>
                ))}
              </SelectField>
              <TextField
                label={t("4K quality profile id")}
                inputMode="numeric"
                value={defaults.fourKProfileId === null ? "" : String(defaults.fourKProfileId)}
                onChange={(event) => setDefaults({ fourKProfileId: numberOrNull(event.target.value) })}
              />
            </div>
            <div className="mt-4">
              <TagPicker value={defaults.tags} onChange={(tags) => setDefaults({ tags })} />
            </div>
          </fieldset>
        );
      })}
    </Card>
  );
}

/** The request limits as the user sees them. */
export function QuotaSummary({ quotas }: { quotas: UserQuotaStatus[] }) {
  const mediaTypes = useQuery(mediaTypesQuery());
  if (quotas.length === 0) return null;
  return (
    <Card title={t("Request limits")}>
      <ul className="grid gap-3 sm:grid-cols-3">
        {quotas.map((quota) => {
          const name = mediaTypes.data?.find((type) => type.id === quota.mediaType)?.plural ?? quota.mediaType;
          const share = quota.limit > 0 ? Math.min(1, quota.used / quota.limit) : 0;
          return (
            <li key={quota.mediaType} className="rounded-lg border border-line p-3">
              <p className="text-sm font-medium">{name}</p>
              <p className="text-sm text-ink-muted">{quota.limit === 0 ? t("No limit") : t("{used} of {limit} in {days} days", { used: quota.used, limit: quota.limit, days: quota.days })}</p>
              {quota.limit > 0 ? (
                <div className="mt-2 h-2 overflow-hidden rounded-full bg-surface-raised" role="meter" aria-valuemin={0} aria-valuemax={quota.limit} aria-valuenow={quota.used} aria-label={t("{name} requests used", { name })}>
                  <div className={quota.restricted ? "h-full bg-danger" : "h-full bg-accent"} style={{ width: `${share * 100}%` }} />
                </div>
              ) : null}
            </li>
          );
        })}
      </ul>
    </Card>
  );
}
