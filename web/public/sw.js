// The service worker of Mediarr: it shows the push messages of request and issue notices, and
// opens the page a notice is about when it is clicked.
/* global self, URL */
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
  // The address can be one relative to Mediarr, such as "requests"; a window tells its whole one,
  // with the filters of its page behind it.
  const target = new URL((event.notification.data && event.notification.data.url) || "./", self.location.href);
  const shows = (address) => {
    const open = new URL(address);
    return open.origin === target.origin && open.pathname === target.pathname && (target.search === "" || open.search === target.search);
  };
  event.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((windows) => {
      for (const client of windows) {
        if (shows(client.url) && "focus" in client) return client.focus();
      }
      return self.clients.openWindow ? self.clients.openWindow(target.href) : undefined;
    }),
  );
});
