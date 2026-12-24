import { useState } from "react";
import { apiPost } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { t } from "@/lib/i18n";
import { calendarFeedUrl } from "@/lib/library";
import type { UserApiKeyCreated } from "@/lib/shapes";
import { useAction } from "@/lib/useAction";
import { Button } from "@/ui/Button";
import { Dialog } from "@/ui/Dialog";
import { TextField } from "@/ui/form";
import { useToast } from "@/ui/toast";

/**
 * The address a calendar program subscribes to. It holds an API key, made here when the person
 * asks for it: a key's secret is only ever told when it is made.
 */
export function CalendarFeedDialog({ unmonitored, onClose }: { unmonitored: boolean; onClose: () => void }) {
  const toast = useToast();
  const [secret, setSecret] = useState<string | null>(null);
  const make = useAction(() => apiPost<UserApiKeyCreated>("/me/apikey", { name: t("Calendar feed") }), {
    refresh: ["userApiKey"],
    failed: t("The key was not made."),
    onDone: (key) => setSecret(key.secret),
  });
  const address = secret === null ? null : calendarFeedUrl(unmonitored, secret);
  const copy = async (text: string) => {
    if (await copyText(text)) toast.show("ok", t("The address of the iCal feed was copied"));
    else toast.show("info", t("The address could not be copied. Select it and copy it by hand."));
  };
  return (
    <Dialog open title={t("iCal feed")} onClose={onClose} footer={<Button onClick={onClose}>{t("Close")}</Button>}>
      <div className="flex flex-col gap-4 text-sm">
        <p>{t("A calendar program cannot sign in. It reads the feed with an API key that is part of the address.")}</p>
        <p className="text-ink-muted">{t("Whoever has the address can use the key, which may do what you may do. You can remove it in your profile.")}</p>
        {address === null ? (
          <Button variant="primary" icon="key" busy={make.isPending} onClick={() => make.mutate(undefined)}>
            {t("Make an address with a new key")}
          </Button>
        ) : (
          <>
            <TextField label={t("Address")} help={t("The key is shown only this once.")} value={address} readOnly onFocus={(event) => event.target.select()} />
            <Button variant="primary" onClick={() => void copy(address)}>
              {t("Copy")}
            </Button>
          </>
        )}
      </div>
    </Dialog>
  );
}
