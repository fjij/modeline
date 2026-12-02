// An app's service worker: keeps the app opening with no network. It keeps the app's page and the files the
// page names, and answers only for those. Every other request, GitHub's API included, is left to the network.
const page = self.registration.scope;
// Apps on one site each keep their own files.
const CACHE = page;

// The app's files that its page names: scripts, wasm, styles, pictures and the manifest.
const named = (html) => [...html.matchAll(/["']([^"']+\.(?:js|wasm|css|png|webmanifest))["']/g)].map((found) => new URL(found[1], page).href).filter((url) => url.startsWith(page));

// Fetches the page afresh, keeps it and the files it names, and drops the files it names no longer. Built
// files have their contents in their names, so a new build is new files.
async function refresh() {
  const response = await fetch(page, { cache: 'no-store' });
  if (!response.ok) return response;
  const cache = await caches.open(CACHE);
  const files = named(await response.clone().text());
  await cache.put(page, response.clone());
  await Promise.all(files.map(async (url) => (await cache.match(url)) || cache.add(url)));
  for (const kept of await cache.keys()) if (kept.url !== page && !files.includes(kept.url)) await cache.delete(kept);
  return response;
}

self.addEventListener('install', (event) => { self.skipWaiting(); event.waitUntil(refresh().catch(() => {})); });
self.addEventListener('activate', (event) => event.waitUntil(self.clients.claim()));

self.addEventListener('fetch', (event) => {
  const { request } = event;
  if (request.method !== 'GET' || !request.url.startsWith(page)) return;
  const kept = () => caches.open(CACHE).then((cache) => cache.match(request.mode === 'navigate' ? page : request));
  if (request.mode === 'navigate') {
    // The network first, so a new build shows on the next load. The kept page when there's no network.
    event.respondWith(refresh().catch(kept));
  } else {
    event.respondWith(kept().then((found) => found || fetch(request)));
  }
});
