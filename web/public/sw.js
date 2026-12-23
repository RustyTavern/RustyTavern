// SPDX-License-Identifier: AGPL-3.0-or-later
// Offline shell for the installed app. Caches only the app's own files:
// API responses are never cached here (the server owns all data, and a
// stale cached answer could hide a newer message).
const CACHE = 'rt-shell-v1';

self.addEventListener('install', (e) => {
  e.waitUntil(
    caches
      .open(CACHE)
      .then(async (c) => {
        await c.addAll(['/', '/manifest.webmanifest', '/icon.svg']);
        // The page that installs this loaded its own files before there was a
        // cache. Without them the app cannot start offline after a first visit.
        const page = await (await c.match('/')).text();
        await c.addAll([...new Set(page.match(/\/assets\/[^"']+/g) ?? [])]);
      })
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches
      .keys()
      .then((keys) => Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== 'GET' || url.origin !== location.origin || url.pathname.startsWith('/api/') || url.pathname.startsWith('/st/')) return;
  if (e.request.mode === 'navigate') {
    // Newest app when online, last known app when not.
    e.respondWith(
      fetch(e.request)
        .then((res) => {
          const copy = res.clone();
          if (res.ok) void caches.open(CACHE).then((c) => c.put('/', copy));
          return res;
        })
        .catch(() => caches.match('/').then((r) => r || Response.error())),
    );
    return;
  }
  if (url.pathname.startsWith('/assets/')) {
    // File names carry a content hash, so a cached copy is always right.
    e.respondWith(
      caches.match(e.request).then(
        (hit) =>
          hit ||
          fetch(e.request).then((res) => {
            const copy = res.clone();
            if (res.ok) void caches.open(CACHE).then((c) => c.put(e.request, copy));
            return res;
          }),
      ),
    );
  }
});
