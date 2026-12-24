import { apiDelete, urlBase } from "@/lib/api";

/**
 * Ends the push subscription this browser holds, so that someone who has signed out is not
 * told of anything here any longer. A failure is left unsaid: signing out goes on.
 */
export async function forgetBrowserPush(): Promise<void> {
  if (!("serviceWorker" in navigator) || !("PushManager" in window)) return;
  try {
    const registration = await navigator.serviceWorker.getRegistration(`${urlBase()}/`);
    const current = await registration?.pushManager.getSubscription();
    if (!current) return;
    // The browser first: with that done nothing arrives, whatever becomes of the next step.
    await current.unsubscribe();
    await apiDelete(`/me/push-subscription?endpoint=${encodeURIComponent(current.endpoint)}`);
  } catch {
    // Nothing to do about it here.
  }
}
