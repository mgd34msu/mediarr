// The service worker of Mediarr: it shows the push messages of request and issue notices, and
// opens the page a notice is about when it is clicked.
/* global self */
self.addEventListener("install", () => {
  self.skipWaiting();
});

self.addEventListener("activate", (event) => {
  event.waitUntil(self.clients.claim());
});

self.addEventListener("push", (event) => {
  let data;
  try {
    data = event.data ? event.data.json() : {};
  } catch {
    data = { subject: event.data ? event.data.text() : "" };
  }
  const title = data.subject || "Mediarr";
  const options = {
    body: data.message || "",
    icon: "favicon.svg",
    badge: "favicon.svg",
    image: data.image || undefined,
    tag: data.requestId ? `request-${data.requestId}` : data.issueId ? `issue-${data.issueId}` : undefined,
    data: { url: data.actionUrl || "./" },
    actions: data.actionUrl ? [{ action: "open", title: data.actionUrlTitle || "View" }] : [],
  };
  event.waitUntil(self.registration.showNotification(title, options));
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = (event.notification.data && event.notification.data.url) || "./";
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      for (const client of windows) {
        if (client.url === url && "focus" in client) return client.focus();
      }
      return self.clients.openWindow ? self.clients.openWindow(url) : undefined;
    }),
  );
});
