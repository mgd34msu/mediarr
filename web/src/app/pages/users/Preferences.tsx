import { useQuery } from "@tanstack/react-query";
import { type SyntheticEvent, useState } from "react";
import { apiDelete, apiGet, apiPost, urlBase } from "@/lib/api";
import { TagPicker } from "@/app/TagPicker";
import { SECRET_MASK } from "@/lib/indexers";
import { mediaTypesQuery, rootFoldersQuery } from "@/lib/queries";
import { NOTIFICATION_LABEL } from "@/lib/requests";
import type { NotificationType, PushSubscriptionView, UserMediaDefaults, UserPreferences, UserQuotaLimit, UserQuotaStatus, WebPushInfo } from "@/lib/shapes";
import { Button } from "@/ui/Button";
import { SelectField, Switch, TextAreaField, TextField, type TextFieldProps } from "@/ui/form";
import { languageOptions, t } from "@/lib/i18n";
import { ProfileField } from "../requests/ProfileField";

const TYPES = (Object.keys(NOTIFICATION_LABEL) as NotificationType[]).filter((type) => type !== "testNotification");

const EMPTY_DEFAULTS: UserMediaDefaults = { profileId: null, rootFolderId: null, fourKProfileId: null, fourKRootFolderId: null, tags: [] };

function numberOrNull(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return null;
  const number = Number(trimmed);
  return Number.isSafeInteger(number) ? number : null;
}

/**
 * A whole number that is always set, typed freely: the box can be emptied and filled anew. What
 * is in it takes effect as soon as it is a number, and leaving the box shows the value again.
 */
function NumberField({ value, onChange, ...rest }: Omit<TextFieldProps, "value" | "onChange"> & { value: number | undefined; onChange: (value: number) => void }) {
  const [typed, setTyped] = useState<string | null>(null);
  return (
    <TextField
      {...rest}
      inputMode="numeric"
      value={typed ?? (value === undefined ? "" : String(value))}
      onChange={(event) => {
        setTyped(event.target.value);
        const number = numberOrNull(event.target.value);
        if (number !== null && number >= 0) onChange(number);
      }}
      onBlur={() => setTyped(null)}
    />
  );
}

function selectMask(event: SyntheticEvent<HTMLInputElement>): void {
  const box = event.currentTarget;
  if (box.value === SECRET_MASK && (box.selectionStart !== 0 || box.selectionEnd !== box.value.length)) box.select();
}

/**
 * A token, which once saved is shown as a mask. The mask stands for all of it, so it is only ever
 * selected as a whole: what is typed takes its place, and a box only passed through keeps it.
 */
function TokenField({ value, onChange, ...rest }: Omit<TextFieldProps, "value" | "onChange"> & { value: string | null; onChange: (value: string | null) => void }) {
  return (
    <TextField
      {...rest}
      type="password"
      autoComplete="new-password"
      value={value ?? ""}
      onFocus={selectMask}
      onSelect={selectMask}
      onChange={(event) => onChange(event.target.value || null)}
    />
  );
}

const commaSeparated = (text: string): string[] =>
  text
    .split(",")
    .map((one) => one.trim())
    .filter(Boolean);

/**
 * A list typed as text with commas between. What is typed stays as typed, so that a comma or a
 * space is not taken away before the next entry follows it.
 */
function ListField({ value, onChange, ...rest }: Omit<TextFieldProps, "value" | "onChange"> & { value: string[]; onChange: (value: string[]) => void }) {
  const [typed, setTyped] = useState("");
  const joined = value.join(", ");
  // Another list than the text stands for, such as after Discard: show that list.
  const current = commaSeparated(typed).join(", ") === joined ? typed : joined;
  return (
    <TextField
      {...rest}
      value={current}
      onChange={(event) => {
        setTyped(event.target.value);
        onChange(commaSeparated(event.target.value));
      }}
    />
  );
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
          help={t("Only titles first made in it: ISO 639-1 codes separated by |, or “all” for every language. Empty: the server's.")}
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

/** The ways of delivery a user chooses events for, with what each is called. */
const AGENTS: { id: string; label: string }[] = [
  { id: "email", label: t("Email") },
  { id: "webpush", label: t("Browser") },
  { id: "discord", label: t("Discord") },
  { id: "telegram", label: t("Telegram") },
  { id: "pushover", label: t("Pushover") },
  { id: "pushbullet", label: t("Pushbullet") },
];

function base64ToBytes(text: string): Uint8Array<ArrayBuffer> {
  const padded = (text + "=".repeat((4 - (text.length % 4)) % 4)).replace(/-/g, "+").replace(/_/g, "/");
  const raw = atob(padded);
  const bytes = new Uint8Array(new ArrayBuffer(raw.length));
  for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
  return bytes;
}

function bytesToBase64Url(buffer: ArrayBuffer | null): string {
  if (!buffer) return "";
  let raw = "";
  for (const byte of new Uint8Array(buffer)) raw += String.fromCharCode(byte);
  return btoa(raw).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

/** This browser's push subscription for the signed-in user: allowing it and taking it back. */
function BrowserPush() {
  const info = useQuery({ queryKey: ["webPush"], queryFn: ({ signal }) => apiGet<WebPushInfo>("/me/push", signal) });
  const mine = useQuery({ queryKey: ["pushSubscription", "me"], queryFn: ({ signal }) => apiGet<PushSubscriptionView[]>("/me/push-subscription", signal) });
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const supported = typeof window !== "undefined" && "serviceWorker" in navigator && "PushManager" in window;
  const subscribe = async () => {
    if (!info.data) return;
    setBusy(true);
    setSaid(null);
    try {
      const permission = await Notification.requestPermission();
      if (permission !== "granted") {
        setSaid(t("The browser did not allow notifications."));
        return;
      }
      const registration = await navigator.serviceWorker.register(`${urlBase()}/sw.js`, { scope: `${urlBase()}/` });
      await navigator.serviceWorker.ready;
      const subscription = await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: base64ToBytes(info.data.vapidPublic) });
      await apiPost<PushSubscriptionView>("/me/push-subscription", {
        endpoint: subscription.endpoint,
        p256dh: bytesToBase64Url(subscription.getKey("p256dh")),
        auth: bytesToBase64Url(subscription.getKey("auth")),
        userAgent: navigator.userAgent,
      });
      setSaid(t("This browser now shows your notifications."));
      await mine.refetch();
    } catch (caught) {
      setSaid(caught instanceof Error ? caught.message : t("This browser could not be subscribed."));
    } finally {
      setBusy(false);
    }
  };
  const forget = async (endpoint: string) => {
    setBusy(true);
    try {
      const registration = await navigator.serviceWorker.getRegistration(`${urlBase()}/`);
      const current = await registration?.pushManager.getSubscription();
      if (current?.endpoint === endpoint) await current.unsubscribe();
      await apiDelete(`/me/push-subscription?endpoint=${encodeURIComponent(endpoint)}`);
      await mine.refetch();
    } finally {
      setBusy(false);
    }
  };
  if (!supported) return <p className="text-sm text-ink-muted">{t("This browser cannot show push notifications.")}</p>;
  return (
    <div className="flex flex-col gap-2">
      {info.data && !info.data.enabled ? <p className="text-sm text-ink-muted">{t("Browser notifications are not set up on this installation yet.")}</p> : null}
      <div>
        <Button icon="plus" busy={busy} disabled={!info.data} onClick={() => void subscribe()}>
          {t("Allow notifications in this browser")}
        </Button>
      </div>
      {said ? <p className="text-sm text-ink-muted">{said}</p> : null}
      {(mine.data ?? []).map((subscription) => (
        <div key={subscription.id} className="flex items-center justify-between gap-2 text-sm">
          <span className="truncate text-ink-muted">{subscription.userAgent ?? subscription.endpoint}</span>
          <Button busy={busy} onClick={() => void forget(subscription.endpoint)}>
            {t("Remove")}
          </Button>
        </div>
      ))}
    </div>
  );
}

/** What the user is told about, and where. `own` is for one's own profile, where this browser can be subscribed. */
export function NotificationPreferences({ value, onChange, own = false }: { value: UserPreferences; onChange: (value: UserPreferences) => void; own?: boolean }) {
  const notifications = value.notifications;
  const set = (change: Partial<UserPreferences["notifications"]>) => onChange({ ...value, notifications: { ...notifications, ...change } });
  const agentTypes = notifications.agentTypes ?? {};
  const typesOf = (agent: string): NotificationType[] | undefined => agentTypes[agent];
  const setAgent = (agent: string, types: NotificationType[] | undefined) => {
    const next = Object.fromEntries(Object.entries(agentTypes).filter(([key]) => key !== agent));
    set({ agentTypes: types === undefined ? next : { ...next, [agent]: types } });
  };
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
      <details className="rounded-lg border border-line p-3">
        <summary className="cursor-pointer text-sm font-medium">{t("Events by way of delivery")}</summary>
        <p className="mt-2 text-sm text-ink-muted">{t("A way left on the events above takes them; choose its own events to tell it apart.")}</p>
        <div className="mt-2 flex flex-col gap-3">
          {AGENTS.map((agent) => {
            const chosen = typesOf(agent.id);
            return (
              <fieldset key={agent.id} className="flex flex-col gap-1">
                <legend className="text-sm font-medium">{agent.label}</legend>
                <Switch label={t("Its own events")} checked={chosen !== undefined} onChange={(on) => setAgent(agent.id, on ? [...notifications.types] : undefined)} />
                {chosen !== undefined ? (
                  <div className="grid gap-1 sm:grid-cols-2">
                    {TYPES.map((type) => (
                      <Switch key={type} label={NOTIFICATION_LABEL[type]} checked={chosen.includes(type)} onChange={(on) => setAgent(agent.id, on ? [...chosen, type] : chosen.filter((one) => one !== type))} />
                    ))}
                  </div>
                ) : null}
              </fieldset>
            );
          })}
        </div>
      </details>
      <div className="grid gap-4 sm:grid-cols-2">
        <TextField label={t("Email for notifications")} type="email" value={notifications.email ?? ""} onChange={(event) => set({ email: event.target.value || null })} />
        <TextField label={t("Discord user id")} value={notifications.discordId ?? ""} onChange={(event) => set({ discordId: event.target.value || null })} />
        <ListField label={t("More Discord user ids")} help={t("Separate with commas.")} value={notifications.discordIds ?? []} onChange={(discordIds) => set({ discordIds })} />
        <TextField label={t("Telegram chat id")} value={notifications.telegramChatId ?? ""} onChange={(event) => set({ telegramChatId: event.target.value || null })} />
        <TextField label={t("Telegram topic id")} value={notifications.telegramThreadId ?? ""} onChange={(event) => set({ telegramThreadId: event.target.value || null })} />
        <TextField label={t("Pushover user key")} value={notifications.pushoverUserKey ?? ""} onChange={(event) => set({ pushoverUserKey: event.target.value || null })} />
        <TokenField label={t("Pushover application token")} value={notifications.pushoverApplicationToken} onChange={(pushoverApplicationToken) => set({ pushoverApplicationToken })} />
        <TextField label={t("Pushover sound")} value={notifications.pushoverSound ?? ""} onChange={(event) => set({ pushoverSound: event.target.value || null })} />
        <TokenField label={t("Pushbullet access token")} value={notifications.pushbulletAccessToken} onChange={(pushbulletAccessToken) => set({ pushbulletAccessToken })} />
      </div>
      <TextAreaField
        label={t("PGP public key")}
        help={t("Email to you is encrypted with this key.")}
        value={notifications.pgpKey ?? ""}
        onChange={(event) => set({ pgpKey: event.target.value || null })}
      />
      <Switch label={t("Telegram without sound")} checked={notifications.telegramSilent} onChange={(telegramSilent) => set({ telegramSilent })} />
      <Switch label={t("Browser notifications")} checked={notifications.webPush} onChange={(webPush) => set({ webPush })} />
      {own && notifications.webPush ? <BrowserPush /> : null}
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
              <NumberField label={t("In this many days")} disabled={!quota} value={quota?.days} onChange={(days) => quota && setQuota({ ...quota, days })} />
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
              <ProfileField label={t("Quality profile")} mediaType={type.id} value={defaults.profileId} onChange={(profileId) => setDefaults({ profileId })} />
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
              <ProfileField label={t("4K quality profile")} mediaType={type.id} value={defaults.fourKProfileId} onChange={(fourKProfileId) => setDefaults({ fourKProfileId })} />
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
