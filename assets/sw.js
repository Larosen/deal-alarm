// Deal-Alarm Service Worker: macht die App auf dem Home-Bildschirm unabhängig vom Netz nutzbar.
// Immer zuerst das Netz (aktuelle Preise); nur wenn der Server nicht erreichbar ist (z. B. unterwegs ohne
// Heimnetz), kommt der zuletzt geladene Stand aus dem Zwischenspeicher. Läuft nur über HTTPS.
const CACHE = "deal-alarm-v2";
const SHELL = ["/", "/static/style.css", "/static/js/main.js", "/static/js/core.js", "/static/js/board.js",
  "/static/js/watch.js", "/static/js/stores.js", "/static/js/settings.js", "/static/js/log.js"];

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).catch(() => {}).then(() => self.skipWaiting()));
});
self.addEventListener("activate", (event) => {
  event.waitUntil(caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
    .then(() => self.clients.claim()));
});
self.addEventListener("fetch", (event) => {
  const req = event.request;
  const url = new URL(req.url);
  // Nur eigene GET-Anfragen: Oberfläche, Zustand und Quellen
  if (req.method !== "GET" || url.origin !== location.origin) return;
  const cacheable = url.pathname === "/" || url.pathname.startsWith("/static/") || url.pathname === "/api/state" || url.pathname === "/api/sources";
  if (!cacheable) return;
  event.respondWith(fetch(req).then((res) => {
    if (res.ok) {
      const copy = res.clone();
      // /api/state ohne Abfrage-Parameter merken, damit der Offline-Stand immer derselbe Eintrag ist
      caches.open(CACHE).then((c) => c.put(url.pathname === "/api/state" ? "/api/state" : req, copy));
    }
    return res;
  }).catch(async () => {
    const hit = await caches.match(url.pathname === "/api/state" ? "/api/state" : req);
    if (!hit) throw new Error("offline");
    // Kennzeichnen, dass es der gespeicherte Stand ist
    if (url.pathname === "/api/state") {
      const data = await hit.json();
      data.offline = true;
      return new Response(JSON.stringify(data), { status: 200, headers: { "Content-Type": "application/json" } });
    }
    return hit;
  }));
});

// Web-Push vom Deal-Alarm: als Mitteilung anzeigen; Tippen öffnet das Angebot bzw. die App
self.addEventListener("push", (event) => {
  let data = {};
  try { data = event.data ? event.data.json() : {}; } catch { data = { body: event.data ? event.data.text() : "" }; }
  event.waitUntil(self.registration.showNotification(data.title || "Deal-Alarm", {
    body: data.body || "",
    icon: "/static/icons/icon-192.png",
    badge: "/static/icons/icon-192.png",
    tag: data.tag || "deal-alarm",
    data: { url: data.url || "/" },
  }));
});
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const url = (event.notification.data && event.notification.data.url) || "/";
  event.waitUntil((async () => {
    // Link auf die App selbst: ein offenes, vom Service Worker gesteuertes Fenster nutzen
    if (url.startsWith(self.location.origin) || url.startsWith("/")) {
      const all = await self.clients.matchAll({ type: "window" });
      const win = all.find((c) => c.url.startsWith(self.location.origin));
      if (win) {
        try {
          await win.focus();
          if (await win.navigate(url)) return;
        } catch { /* nicht navigierbar: neues Fenster */ }
      }
    }
    return self.clients.openWindow(url);
  })());
});
